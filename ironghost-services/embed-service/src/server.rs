// src/server.rs

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};
use anyhow::{anyhow, bail, Context, Result};
use tracing::{error, info, warn};
use tokio::{
    io::{
        AsyncRead,
        AsyncWrite,
    },
    net::{
        TcpListener,
        TcpStream,
        UnixListener,
        UnixStream,
    },
    signal,
    task,
};

use crate::embed_engine::EmbeddingEngine;
use crate::protocol::{
    FrameType,
    read_frame,
    write_frame,
    write_json_frame,
    EmbedRequest,
    EmbedResponse,
    DescribeResponse,
    HealthResponse,
    EndResponse,
    ErrorResponse,
};

// ============================================================================
// Request validation
// ============================================================================

fn validate_texts(
    texts           : &[String],
    max_inputs      : usize,
    max_input_bytes : usize,
) -> Result<()> {
    if texts.is_empty() {
        bail!("[EMBED] texts must not be empty");
    }

    if texts.len() > max_inputs {
        bail!(
            "[EMBED] too many inputs: {}, maximum is {}",
            texts.len(),
            max_inputs
        );
    }

    for (index, text) in texts.iter().enumerate() {
        if text.trim().is_empty() {
            bail!("[EMBED] texts[{index}] must not be empty");
        }

        if text.len() > max_input_bytes {
            bail!(
                "[EMBED] texts[{index}] is too large: {} bytes, maximum is {}",
                text.len(),
                max_input_bytes
            );
        }
    }

    Ok(())
}

// ============================================================================
// Connection handling
// ============================================================================

async fn handle_connection<S>(
    mut stream      : S,
    engine          : Arc<Mutex<EmbeddingEngine>>,
    max_inputs      : usize,
    max_input_bytes : usize,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let frame = read_frame(&mut stream).await?;

    if frame.kind != FrameType::Request {
        let response = ErrorResponse {
            code    : "invalid_frame",
            message : format!(
                "[EMBED] expected REQUEST, received {:?}",
                frame.kind
            ),
        };

        write_json_frame(
            &mut stream,
            FrameType::Error,
            &response,
        )
        .await?;

        return Ok(());
    }

    let request: EmbedRequest = match serde_json::from_slice( &frame.payload ) {
        Ok(request) => request,

        Err(parse_error) => {
            let response = ErrorResponse {
                code    : "invalid_request",
                message : parse_error.to_string(),
            };

            write_json_frame(
                &mut stream,
                FrameType::Error,
                &response,
            )
            .await?;

            return Ok(());
        }
    };

    let result = process_request(
        request,
        engine,
        max_inputs,
        max_input_bytes,
    )
    .await;

    match result {
        Ok(content) => {
            write_frame(
                &mut stream,
                FrameType::Content,
                &content,
            )
            .await?;

            write_json_frame(
                &mut stream,
                FrameType::End,
                &EndResponse { reason: "ok" },
            )
            .await?;
        }

        Err(request_error) => {
            error!(
                error = %request_error,
                "[EMBED] embedding request failed"
            );

            let response = ErrorResponse {
                code    : "embedding_error",
                message : format!("{request_error:#}"),
            };

            write_json_frame(
                &mut stream,
                FrameType::Error,
                &response,
            )
            .await?;
        }
    }

    Ok(())
}

async fn process_request(
    request         : EmbedRequest,
    engine          : Arc<Mutex<EmbeddingEngine>>,
    max_inputs      : usize,
    max_input_bytes : usize,
) -> Result<Vec<u8>> {
    match request {
        EmbedRequest::Embed { texts } => {
            validate_texts(
                &texts,
                max_inputs,
                max_input_bytes,
            )?;

            let started = Instant::now();

            let engine_for_task = engine.clone();

            let response = task::spawn_blocking(move || {
                let mut engine = engine_for_task
                    .lock()
                    .map_err(|_| {
                        anyhow!("[EMBED] embedding engine mutex is poisoned")
                    })?;

                let embeddings = engine.embed(&texts)?;

                Ok::<EmbedResponse, anyhow::Error>(
                    EmbedResponse {
                        model_id    : engine.model_id.clone(),
                        dimensions  : engine.dimensions,
                        normalized  : true,
                        embeddings,
                    }
                )
            })
            .await
            .context("[EMBED] embedding worker task panicked")??;

            info!(
                count       = response.embeddings.len(),
                dimensions  = response.dimensions,
                elapsed_ms  = started.elapsed().as_millis(),
                "[EMBED] embedding batch completed"
            );

            serde_json::to_vec(&response)
                .context("[EMBED] failed to serialize embedding response")
        }

        EmbedRequest::Describe => {
            let engine = engine
                .lock()
                .map_err(|_| {
                    anyhow!("[EMBED] embedding engine mutex is poisoned")
                })?;

            let response = DescribeResponse {
                service     : "ironghost-embed-service",
                model_id    : engine.model_id.clone(),
                dimensions  : engine.dimensions,
                normalized  : true,
                max_length  : engine.max_length,
                batch_size  : engine.batch_size,
                pooling     : engine.pooling_name(),
            };

            serde_json::to_vec(&response)
                .context("[EMBED] failed to serialize describe response")
        }

        EmbedRequest::Health => {
            serde_json::to_vec(
                &HealthResponse { status: "ok" }
            )
            .context("[EMBED] failed to serialize health response")
        }
    }
}

// ============================================================================
// UDS server
// ============================================================================

pub async fn serve_unix(
    socket_path     : PathBuf,
    engine          : Arc<Mutex<EmbeddingEngine>>,
    max_inputs      : usize,
    max_input_bytes : usize,
) -> Result<()> {
    if let Some(parent) = socket_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| {
                format!(
                    "[EMBED] failed to create socket parent directory: {}",
                    parent.display()
                )
            })?;
    }

    match tokio::fs::remove_file(&socket_path).await {
        Ok(()) => {}

        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound =>
        {
        }

        Err(error) => {
            return Err(error).with_context(|| {
                format!(
                    "[EMBED] failed to remove existing socket: {}",
                    socket_path.display()
                )
            });
        }
    }

    let listener = UnixListener::bind(&socket_path)
        .with_context(|| {
            format!(
                "[EMBED] failed to bind Unix socket: {}",
                socket_path.display()
            )
        })?;

    info!(
        endpoint = %format!("[EMBED] unix:{}", socket_path.display()),
        "[EMBED] embed service listening"
    );

    loop {
        tokio::select! {
            result = listener.accept() => {
                let (stream, _) = result
                    .context("[EMBED] failed to accept Unix connection")?;

                spawn_connection(
                    stream,
                    engine.clone(),
                    max_inputs,
                    max_input_bytes,
                );
            }

            result = signal::ctrl_c() => {
                result.context(
                    "[EMBED] failed to listen for shutdown signal"
                )?;

                info!("[EMBED] shutdown requested");
                break;
            }
        }
    }

    if let Err(error) = tokio::fs::remove_file(&socket_path).await {
        if error.kind() != std::io::ErrorKind::NotFound {
            warn!(
                path    = %socket_path.display(),
                error   = %error,
                "[EMBED] failed to remove Unix socket during shutdown"
            );
        }
    }

    Ok(())
}

// ============================================================================
// TCP server
// ============================================================================

pub async fn serve_tcp(
    address         : String,
    engine          : Arc<Mutex<EmbeddingEngine>>,
    max_inputs      : usize,
    max_input_bytes : usize,
) -> Result<()> {
    let listener = TcpListener::bind(&address)
        .await
        .with_context(|| {
            format!(
                "[EMBED] failed to bind TCP address: {address}"
            )
        })?;

    info!(
        endpoint = %format!("[EMBED] tcp:{address}"),
        "[EMBED] embed service listening"
    );

    loop {
        tokio::select! {
            result = listener.accept() => {
                let (stream, peer) = result
                    .context("[EMBED] failed to accept TCP connection")?;

                info!(
                    peer = %peer,
                    "[EMBED] accepted embedding client"
                );

                spawn_connection(
                    stream,
                    engine.clone(),
                    max_inputs,
                    max_input_bytes,
                );
            }

            result = signal::ctrl_c() => {
                result.context(
                    "[EMBED] failed to listen for shutdown signal"
                )?;

                info!("[EMBED] shutdown requested");
                break;
            }
        }
    }

    Ok(())
}

fn spawn_connection<S>(
    stream          : S,
    engine          : Arc<Mutex<EmbeddingEngine>>,
    max_inputs      : usize,
    max_input_bytes : usize,
)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        if let Err(connection_error) = handle_connection(
            stream,
            engine,
            max_inputs,
            max_input_bytes,
        )
        .await
        {
            error!(
                error = %connection_error,
                "[EMBED] embedding client connection failed"
            );
        }
    });
}

// optional
#[allow(dead_code)]
fn assert_stream_types(
    _unix   : Option<UnixStream>,
    _tcp    : Option<TcpStream>,
) {
}
