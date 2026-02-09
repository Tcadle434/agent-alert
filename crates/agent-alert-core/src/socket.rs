use crate::protocol::{DaemonRequest, DaemonResponse};
use anyhow::{anyhow, Context, Result};
use std::path::Path;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

pub async fn send_request(socket_path: &Path, request: &DaemonRequest) -> Result<DaemonResponse> {
    let stream = UnixStream::connect(socket_path)
        .await
        .with_context(|| format!("failed connecting to daemon at {}", socket_path.display()))?;

    let (reader, mut writer) = stream.into_split();
    let mut buffered_reader = BufReader::new(reader);

    let payload = serde_json::to_string(request).context("failed serializing request")?;
    writer
        .write_all(payload.as_bytes())
        .await
        .context("failed writing request payload")?;
    writer
        .write_all(b"\n")
        .await
        .context("failed writing request newline")?;
    writer.flush().await.context("failed flushing request")?;

    let mut line = String::new();
    let bytes = buffered_reader
        .read_line(&mut line)
        .await
        .context("failed reading response")?;

    if bytes == 0 {
        return Err(anyhow!("daemon returned empty response"));
    }

    let response = serde_json::from_str::<DaemonResponse>(line.trim())
        .context("failed deserializing daemon response")?;
    Ok(response)
}
