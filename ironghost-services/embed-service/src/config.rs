// src/config.rs

use fastembed::{
    Pooling,
};
use std::{
    path::PathBuf,
};
use clap::{Parser, ValueEnum};

use crate::endpoint::ListenEndpoint;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum PoolingArg {
    Mean,
    Cls,
}

impl From<PoolingArg> for Pooling {
    fn from(value: PoolingArg) -> Self {
        match value {
            PoolingArg::Mean => Pooling::Mean,
            PoolingArg::Cls  => Pooling::Cls,
        }
    }
}

#[derive(Debug, Parser)]
#[command(
    name    = "ironghost-embed-service",
    version,
    about   = "Local embedding inference service for IronGhost"
)]
pub struct Args {
    // model directory (model.onnx and tokenizer files)
    #[arg(long)]
    pub model_dir   : PathBuf,

    #[arg(long, default_value = "local-onnx-embedding")]
    pub model_id    : String,

    // listening endpoint (unix:/run/ironghost/embed.sock || tcp:127.0.0.1:9400)
    #[arg(long)]
    pub listen      : ListenEndpoint,

    // max length
    #[arg(long, default_value_t = 512)]
    pub max_length  : usize,

    // batch size
    #[arg(long, default_value_t = 32)]
    pub batch_size  : usize,

    // pooling for embeddings token
    #[arg(long, value_enum, default_value_t = PoolingArg::Cls)]
    pub pooling     : PoolingArg,

    // max nb of text per request
    #[arg(long, default_value_t = 256)]
    pub max_inputs  : usize,

    // max text size in bytes UTF-8.
    #[arg(long, default_value_t = 256 * 1024)]
    pub max_input_bytes: usize,
}