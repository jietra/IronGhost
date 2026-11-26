// src/server.rs

use std::sync::Arc;
use std::path::Path;
use tokio::fs;
use tokio::net::{UnixListener, UnixStream};
use crate::service_pool::ServicePool;
use crate::endpoint::LlmEndpoint;
use crate::async_stream::connect_backend;

pub async fn serve(
    socket_path : String,
    pool        : Arc<ServicePool>,
) -> std::io::Result<()> {
    prepare_socket_path(&socket_path).await?;
    
    let listener = UnixListener::bind(socket_path.clone())?;

    println!(
        "[BROKER] {} listening on unix:{}",
        pool.name,
        socket_path
    );

    loop {
        let (client, _) = listener.accept().await?;

        let pool = pool.clone();

        tokio::spawn(async move {
            handle_client(client, pool).await;
        });
    }
}

async fn handle_client(
    client  : UnixStream,
    pool    : Arc<ServicePool>,
) {
    let (index, endpoint) = pool.acquire().await;

    println!(
        "[BROKER] {} -> {}",
        pool.name,
        endpoint
    );

    let result = proxy(client, &endpoint).await;

    pool.release(index).await;

    if let Err(error) = result {
        eprintln!(
            "[BROKER] backend {} failed: {}",
            endpoint,
            error
        );
    }
}

async fn proxy(
    mut client  : UnixStream,
    endpoint    : &LlmEndpoint,
) -> std::io::Result<()> {
    let mut backend = connect_backend(endpoint).await?;

    tokio::io::copy_bidirectional(
        &mut client,
        backend.as_mut(),
    )
    .await?;

    Ok(())
}

async fn prepare_socket_path(socket_path: &str,) -> std::io::Result<()> {
    let path = Path::new(socket_path);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await?;
    }

    match fs::remove_file(path).await {
        Ok(()) => {}

        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound => {}

        Err(error) => return Err(error),
    }

    Ok(())
}