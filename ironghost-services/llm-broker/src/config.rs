// src/config.rs

use std::{
    fs,
    path::Path,
    collections::HashMap,
};
use serde::Deserialize;

use crate::endpoint::LlmEndpoint;

#[derive(Debug, Deserialize)]
pub struct BrokerConfig {
    pub services : HashMap<String, ServiceConfig>,
}

#[derive(Debug, Deserialize)]
pub struct ServiceConfig {
    pub endpoint : LlmEndpoint,
    pub instances: HashMap<String, LlmEndpoint>,
}


impl BrokerConfig {
    pub fn load(path: impl AsRef<Path>) -> anyhow::Result<Self> {
        let yaml   = fs::read_to_string(path)?;
        let config = serde_yaml::from_str(&yaml)?;

        Ok(config)
    }
}