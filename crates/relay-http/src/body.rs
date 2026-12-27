use std::path::{Path, PathBuf};

use bytes::{Bytes, BytesMut};
use relay_domain::{
    ExecutionError, ExecutionErrorKind, ExecutionLimits, ProgressFn, ResolvedBody,
    ResolvedPartValue, ResponseBody,
};
use tokio::io::AsyncWriteExt;

use crate::SPILL_PREVIEW_BYTES;

fn file_error(path: &Path, error: std::io::Error) -> ExecutionError {
    ExecutionError::invalid(format!("The file {} could not be read.", path.display()))
        .with_detail(error.to_string())
}

/// Attaches `body` to the request. Files are streamed from disk, never loaded
/// whole.
pub(crate) async fn attach(
    mut builder: reqwest::RequestBuilder,
    body: &ResolvedBody,
    has_content_type: bool,
) -> Result<reqwest::RequestBuilder, ExecutionError> {
    match body {
        ResolvedBody::None => {}
        ResolvedBody::Bytes(bytes) => builder = builder.body(bytes.clone()),
        ResolvedBody::Form(fields) => {
            let mut encoder = url::form_urlencoded::Serializer::new(String::new());
            for (key, value) in fields {
                encoder.append_pair(key, value);
            }
            if !has_content_type {
                builder = builder.header("Content-Type", "application/x-www-form-urlencoded");
            }
            builder = builder.body(encoder.finish());
        }
        ResolvedBody::File(path) => {
            let file = tokio::fs::File::open(path).await.map_err(|e| file_error(path, e))?;
            let length = file.metadata().await.map_err(|e| file_error(path, e))?.len();
            builder = builder.header("Content-Length", length).body(file);
        }
        ResolvedBody::Multipart(parts) => {
            let mut form = reqwest::multipart::Form::new();
            for part in parts {
                let mut piece = match &part.value {
                    ResolvedPartValue::Text(text) => reqwest::multipart::Part::text(text.clone()),
                    ResolvedPartValue::File(path) => {
                        let file =
                            tokio::fs::File::open(path).await.map_err(|e| file_error(path, e))?;
                        let length = file.metadata().await.map_err(|e| file_error(path, e))?.len();
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "file".into());
                        reqwest::multipart::Part::stream_with_length(file, length).file_name(name)
                    }
                };
                if let Some(content_type) = &part.content_type {
                    piece = piece.mime_str(content_type).map_err(|error| {
                        ExecutionError::invalid(format!(
                            "`{content_type}` is not a valid content type for the part `{}`.",
                            part.name
                        ))
                        .with_detail(error.to_string())
                    })?;
                }
                form = form.part(part.name.clone(), piece);
            }
            builder = builder.multipart(form);
        }
    }
    Ok(builder)
}

/// Reads a response body chunk by chunk. Up to `max_body_in_memory` bytes stay
/// in memory; past that the body continues in a temporary file under
/// `spill_dir` and only a preview is kept.
pub(crate) async fn read(
    mut response: reqwest::Response,
    limits: &ExecutionLimits,
    spill_dir: &Path,
    progress: Option<&ProgressFn>,
    host: &str,
) -> Result<ResponseBody, ExecutionError> {
    let total = response.content_length();
    let mut memory = BytesMut::new();
    let mut spill: Option<(tokio::fs::File, PathBuf)> = None;
    let mut received: u64 = 0;

    loop {
        let chunk: Bytes = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) => {
                if let Some((_, path)) = spill.take() {
                    let _ = tokio::fs::remove_file(path).await;
                }
                return Err(crate::error::map(error, host));
            }
        };
        received += chunk.len() as u64;
        if received > limits.max_body_total {
            if let Some((_, path)) = spill.take() {
                let _ = tokio::fs::remove_file(path).await;
            }
            return Err(ExecutionError::new(
                ExecutionErrorKind::Body,
                format!(
                    "The response is larger than the {} MB limit and was not downloaded.",
                    limits.max_body_total / (1024 * 1024)
                ),
            ));
        }

        match spill.as_mut() {
            Some((file, path)) => {
                file.write_all(&chunk).await.map_err(|e| spill_error(path, e))?;
            }
            None if received > limits.max_body_in_memory => {
                tokio::fs::create_dir_all(spill_dir)
                    .await
                    .map_err(|e| spill_error(spill_dir, e))?;
                let path = spill_dir.join(format!("response-{}.bin", uuid_like()));
                let mut file =
                    tokio::fs::File::create(&path).await.map_err(|e| spill_error(&path, e))?;
                file.write_all(&memory).await.map_err(|e| spill_error(&path, e))?;
                file.write_all(&chunk).await.map_err(|e| spill_error(&path, e))?;
                memory.truncate(SPILL_PREVIEW_BYTES.min(memory.len()));
                spill = Some((file, path));
            }
            None => memory.extend_from_slice(&chunk),
        }
        if let Some(progress) = progress {
            progress(received, total);
        }
    }

    match spill {
        Some((mut file, path)) => {
            file.flush().await.map_err(|e| spill_error(&path, e))?;
            Ok(ResponseBody::Spilled { path, size: received, preview: memory.freeze() })
        }
        None if memory.is_empty() => Ok(ResponseBody::Empty),
        None => Ok(ResponseBody::InMemory(memory.freeze())),
    }
}

fn spill_error(path: &Path, error: std::io::Error) -> ExecutionError {
    ExecutionError::new(
        ExecutionErrorKind::Io,
        format!("The response could not be written to {}.", path.display()),
    )
    .with_detail(error.to_string())
}

/// A unique file stem without pulling a UUID dependency into this crate.
fn uuid_like() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos:x}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed))
}
