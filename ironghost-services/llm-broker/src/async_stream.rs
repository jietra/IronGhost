// src/async_stream.rs;

use tokio::io::{
    AsyncRead,
    AsyncWrite,
};
use tokio::net::{
    TcpStream,
    UnixStream,
};
use crate::endpoint::LlmEndpoint;

pub trait AsyncStream:
    AsyncRead + AsyncWrite + Unpin + Send
{
}

impl<T> AsyncStream for T
where
    T: AsyncRead + AsyncWrite + Unpin + Send
{
}

type BoxedStream = Box<dyn AsyncStream>;

pub async fn connect_backend(endpoint: &LlmEndpoint) -> std::io::Result<BoxedStream> {
    match endpoint {
        LlmEndpoint::Unix { path } => {
            let stream = UnixStream::connect(path).await?;

            Ok(Box::new(stream))
        }

        LlmEndpoint::Tcp { host, port } => {
            let stream = TcpStream::connect(
                    (host.as_str(), *port)
                ).await?;

            Ok(Box::new(stream))
        }
    }
}