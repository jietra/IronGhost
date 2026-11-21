// src/llm/endpoint.rs

use std::fmt;

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LlmEndpoint {
    Unix {
        path: String,
    },

    Tcp {
        host: String,
        port: u16,
    },
}

impl fmt::Display for LlmEndpoint {
    fn fmt(
        &self,
        formatter: &mut fmt::Formatter<'_>,
    ) -> fmt::Result {
        match self {
            Self::Unix { path } => {
                write!(formatter, "unix:{path}")
            }

            Self::Tcp { host, port } => {
                write!(formatter, "tcp:{host}:{port}")
            }
        }
    }
}