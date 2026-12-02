pub mod config;
pub mod endpoint;
pub mod protocol;
pub mod embed_engine;
pub mod server;

use std::sync::{Arc, Mutex};
use anyhow::Result;
use clap::Parser;
use tracing::info;

use crate::endpoint::ListenEndpoint;
use crate::config::{
    Args
};
use crate::embed_engine::EmbeddingEngine;
use crate::server::{serve_unix, serve_tcp};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| {
                    "[EMBED] ironghost_embed_service=info".into()
                }),
        )
        .compact()
        .init();

    let args = Args::parse();

    info!(
        model_dir   = %args.model_dir.display(),
        model_id    = %args.model_id,
        max_length  = args.max_length,
        batch_size  = args.batch_size,
        pooling     = ?args.pooling,
        "[EMBED] loading embedding model"
    );

    let engine = EmbeddingEngine::load(
        &args.model_dir,
        args.model_id,
        args.max_length,
        args.batch_size,
        args.pooling,
    )?;

    info!(
        model_id    = %engine.model_id,
        dimensions  = engine.dimensions,
        normalized  = true,
        "[EMBED] embedding model loaded"
    );

    let shared_engine = Arc::new(Mutex::new(engine));

    match args.listen {
        ListenEndpoint::Unix(socket_path) => {
            serve_unix(
                socket_path,
                shared_engine,
                args.max_inputs,
                args.max_input_bytes,
            )
            .await
        }

        ListenEndpoint::Tcp(address) => {
            serve_tcp(
                address,
                shared_engine,
                args.max_inputs,
                args.max_input_bytes,
            )
            .await
        }
    }
}