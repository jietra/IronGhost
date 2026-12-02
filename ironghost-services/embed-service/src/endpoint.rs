// src/endpoint.rs

use std::{
    path::PathBuf,
    str::FromStr,
};

use anyhow::{bail, Result};

#[derive(Debug, Clone)]
pub enum ListenEndpoint {
    Unix( PathBuf ),
    Tcp(  String  ),
}

impl FromStr for ListenEndpoint {
    type Err = anyhow::Error;

    fn from_str(raw: &str) -> Result<Self> {
        if let Some(path) = raw.strip_prefix("unix:") {
            if path.is_empty() {
                bail!("[EMBED] empty Unix socket path");
            }

            return Ok(Self::Unix(PathBuf::from(path)));
        }

        if let Some(address) = raw.strip_prefix("tcp:") {
            if address.is_empty() {
                bail!("[EMBED] empty TCP address");
            }

            return Ok(Self::Tcp(address.to_owned()));
        }

        bail!(
            "[EMBED] invalid endpoint '{raw}'; expected unix:/path/to/socket or tcp:host:port"
        )
    }
}