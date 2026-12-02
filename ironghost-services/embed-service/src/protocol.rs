// src/protocol.rs

use anyhow::{anyhow, bail, Context, Result};
use tokio::io::{
    AsyncRead,
    AsyncReadExt,
    AsyncWrite,
    AsyncWriteExt,
};
use serde::{Deserialize, Serialize};

// ============================================================================
// IronGhost framing protocol
// ============================================================================

const FRAME_HEADER_SIZE : usize = 5;

// JSON embeddings can be larger than 1 Mio => max 64 Mio per frame.
const MAX_FRAME_SIZE    : usize = 64 * 1024 * 1024;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    Request = 0x01,
    Content = 0x02,
    End     = 0x03,
    Error   = 0x04,
    Status  = 0x05,
    Cancel  = 0x06,
}

impl TryFrom<u8> for FrameType {
    type Error = anyhow::Error;

    fn try_from(value: u8) -> Result<Self> {
        match value {
            0x01 => Ok(Self::Request),
            0x02 => Ok(Self::Content),
            0x03 => Ok(Self::End),
            0x04 => Ok(Self::Error),
            0x05 => Ok(Self::Status),
            0x06 => Ok(Self::Cancel),

            other => Err(anyhow!("[EMBED] unknown frame type: 0x{other:02x}")),
        }
    }
}

#[derive(Debug)]
pub struct Frame {
    pub kind    : FrameType,
    pub payload : Vec<u8>,
}

pub async fn read_frame<R>(stream: &mut R) -> Result<Frame>
where
    R: AsyncRead + Unpin + ?Sized,
{
    let mut header = [0_u8; FRAME_HEADER_SIZE];

    stream
        .read_exact(&mut header)
        .await
        .context("[EMBED] failed to read frame header")?;

    let kind = FrameType::try_from(header[0])?;

    let length = u32::from_be_bytes([
        header[1],
        header[2],
        header[3],
        header[4],
    ]) as usize;

    if length > MAX_FRAME_SIZE {
        bail!("[EMBED] frame too large: {length} bytes, maximum is {MAX_FRAME_SIZE}");
    }

    let mut payload = vec![0_u8; length];

    if length > 0 {
        stream
            .read_exact(&mut payload)
            .await
            .context("[EMBED] failed to read frame payload")?;
    }

    Ok(Frame { kind, payload })
}

pub async fn write_frame<W>(
    stream: &mut W,
    kind: FrameType,
    payload: &[u8],
) -> Result<()>
where
    W: AsyncWrite + Unpin + ?Sized,
{
    if payload.len() > MAX_FRAME_SIZE {
        bail!(
            "[EMBED] frame too large: {} bytes, maximum is {}",
            payload.len(),
            MAX_FRAME_SIZE
        );
    }

    let length = u32::try_from(payload.len())
        .context("[EMBED] frame payload does not fit in u32")?;

    let mut header = [0_u8; FRAME_HEADER_SIZE];

    header[0] = kind as u8;
    header[1..5].copy_from_slice(&length.to_be_bytes());

    stream
        .write_all(&header)
        .await
        .context("[EMBED] failed to write frame header")?;

    if !payload.is_empty() {
        stream
            .write_all(payload)
            .await
            .context("[EMBED] failed to write frame payload")?;
    }

    stream
        .flush()
        .await
        .context("[EMBED] failed to flush frame")?;

    Ok(())
}

pub async fn write_json_frame<W, T>(
    stream: &mut W,
    kind: FrameType,
    value: &T,
) -> Result<()>
where
    W: AsyncWrite + Unpin + ?Sized,
    T: Serialize + ?Sized,
{
    let payload = serde_json::to_vec(value)
        .context("[EMBED] failed to serialize frame payload")?;

    write_frame(stream, kind, &payload).await
}

// ============================================================================
// Application protocol
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EmbedRequest {
    Embed { texts: Vec<String> },
    Describe,
    Health,
}

#[derive(Debug, Serialize)]
pub struct EmbedResponse {
    pub model_id    : String,
    pub dimensions  : usize,
    pub normalized  : bool,
    pub embeddings  : Vec<Vec<f32>>,
}

#[derive(Debug, Serialize)]
pub struct DescribeResponse {
    pub service     : &'static str,
    pub model_id    : String,
    pub dimensions  : usize,
    pub normalized  : bool,
    pub max_length  : usize,
    pub batch_size  : usize,
    pub pooling     : &'static str,
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status      : &'static str,
}

#[derive(Debug, Serialize)]
pub struct EndResponse {
    pub reason      : &'static str,
}

#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub code        : &'static str,
    pub message     : String,
}