// src/embed_engine.rs

use std::{
    fs,
    path::Path,
};
use fastembed::{
    InitOptionsUserDefined,
    TextEmbedding,
    TokenizerFiles,
    UserDefinedEmbeddingModel,
};
use anyhow::{anyhow, bail, Context, Result};

use crate::config::PoolingArg;

// ============================================================================
// Local model engine
// ============================================================================

pub struct EmbeddingEngine {
    model       : TextEmbedding,

    pub model_id    : String,
    pub dimensions  : usize,

    pub max_length  : usize,
    pub batch_size  : usize,
    pooling     : PoolingArg,
}

impl EmbeddingEngine {
    pub fn load(
        model_dir   : &Path,
        model_id    : String,
        max_length  : usize,
        batch_size  : usize,
        pooling     : PoolingArg,
    ) -> Result<Self> {
        if max_length == 0 {
            bail!("[EMBED] max_length must be greater than zero");
        }

        if batch_size == 0 {
            bail!("[EMBED] batch_size must be greater than zero");
        }

        let onnx_file = read_required_file(
            &model_dir.join("onnx").join("model.onnx"),
            //&model_dir.join("model.onnx"),
        )?;

        let tokenizer_files = TokenizerFiles {
            tokenizer_file: read_required_file(
                &model_dir.join("tokenizer.json"),
            )?,

            config_file: read_required_file(
                &model_dir.join("config.json"),
            )?,

            special_tokens_map_file: read_required_file(
                &model_dir.join("special_tokens_map.json"),
            )?,

            tokenizer_config_file: read_required_file(
                &model_dir.join("tokenizer_config.json"),
            )?,
        };

        let user_model = UserDefinedEmbeddingModel::new(
            onnx_file,
            tokenizer_files,
        )
        .with_pooling(pooling.into());

        let options = InitOptionsUserDefined::new()
            .with_max_length(max_length);

        let mut model = TextEmbedding::try_new_from_user_defined(
            user_model,
            options,
        )
        .context("[EMBED] failed to initialize local ONNX embedding model")?;

        // inference controls
        let mut probe = model
            .embed(
                ["[EMBED] IronGhost embedding dimension probe"],
                Some(1),
            )
            .context("[EMBED] embedding model failed startup probe")?;

        if probe.len() != 1 {
            bail!(
                "[EMBED] startup probe returned {} embeddings instead of one",
                probe.len()
            );
        }

        let mut probe_vector = probe
            .pop()
            .ok_or_else(|| anyhow!("[EMBED] startup probe returned no vector"))?;

        normalize_l2(&mut probe_vector)?;

        let dimensions = probe_vector.len();

        if dimensions == 0 {
            bail!("[EMBED] embedding model returned an empty vector");
        }

        Ok(Self {
            model,
            model_id,
            dimensions,
            max_length,
            batch_size,
            pooling,
        })
    }

    pub fn embed(
        &mut self,
        texts: &[String],
    ) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            bail!("[EMBED] embedding request contains no texts");
        }

        let mut embeddings = self
            .model
            .embed(
                texts,
                Some(self.batch_size),
            )
            .context("[EMBED] embedding inference failed")?;

        if embeddings.len() != texts.len() {
            bail!(
                "[EMBED] model returned {} vectors for {} inputs",
                embeddings.len(),
                texts.len()
            );
        }

        for (index, vector) in embeddings.iter_mut().enumerate() {
            if vector.len() != self.dimensions {
                bail!(
                    "[EMBED] embedding {index} has dimension {}, expected {}",
                    vector.len(),
                    self.dimensions
                );
            }

            normalize_l2(vector)
                .with_context(|| {
                    format!("[EMBED] failed to normalize embedding {index}")
                })?;
        }

        Ok(embeddings)
    }

    pub fn pooling_name(&self) -> &'static str {
        match self.pooling {
            PoolingArg::Mean => "mean",
            PoolingArg::Cls  => "cls",
        }
    }
}

fn read_required_file(path: &Path) -> Result<Vec<u8>> {
    let metadata = fs::metadata(path)
        .with_context(|| {
            format!(
                "[EMBED] required model file does not exist: {}",
                path.display()
            )
        })?;

    if !metadata.is_file() {
        bail!(
            "[EMBED] required model path is not a regular file: {}",
            path.display()
        );
    }

    if metadata.len() == 0 {
        bail!(
            "[EMBED] required model file is empty: {}",
            path.display()
        );
    }

    fs::read(path)
        .with_context(|| {
            format!(
                "[EMBED] failed to read model file: {}",
                path.display()
            )
        })
}

fn normalize_l2(vector: &mut [f32]) -> Result<()> {
    let squared_norm = vector
        .iter()
        .map(|value| {
            let value = f64::from(*value);
            value * value
        })
        .sum::<f64>();

    if !squared_norm.is_finite() {
        bail!("[EMBED] embedding contains non-finite values");
    }

    if squared_norm <= f64::EPSILON {
        bail!("[EMBED] embedding has zero norm");
    }

    let inverse_norm = 1.0_f64 / squared_norm.sqrt();

    for value in vector {
        let normalized = f64::from(*value) * inverse_norm;

        if !normalized.is_finite() {
            bail!("[EMBED] embedding normalization produced a non-finite value");
        }

        *value = normalized as f32;
    }

    Ok(())
}