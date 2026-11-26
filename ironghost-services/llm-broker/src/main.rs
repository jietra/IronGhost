// src/main.rs

pub mod endpoint;
pub mod async_stream;
pub mod server;
pub mod service_pool;
pub mod config;

use std::sync::Arc;
use service_pool::ServicePool;
use endpoint::LlmEndpoint;
use server::serve;
use config::BrokerConfig;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config_path = std::env::args()
        .nth(1)
        .ok_or_else(|| {anyhow::anyhow!(
            "usage: llm-broker <config.yaml>"
        )})?;

    let config = BrokerConfig::load(config_path)?;

    let mut tasks = Vec::new();

    for (name, service) in config.services {
        let endpoints = service.instances.into_values().collect();

        let pool = Arc::new(ServicePool::new(
            name,
            endpoints,
        ).map_err(anyhow::Error::msg)?);

        let socket_path =
            match service.endpoint {
                LlmEndpoint::Unix { path } => {
                    path
                }

                LlmEndpoint::Tcp { .. } => {
                    return Err(anyhow::anyhow!(
                        "broker public endpoints must currently be Unix sockets"
                    ));
                }
            };

        tasks.push(
            tokio::spawn(
                serve(
                    socket_path,
                    pool,
                )
            )
        );
    }

    for task in tasks {
        task.await??;
    }

    Ok(())
}