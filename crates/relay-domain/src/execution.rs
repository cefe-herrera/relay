use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::{CancelToken, ExecutionId, Method};

/// Lifecycle of one execution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionState {
    #[default]
    Idle,
    Preparing,
    Running,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
}

impl ExecutionState {
    pub fn is_active(self) -> bool {
        matches!(self, ExecutionState::Preparing | ExecutionState::Running)
    }

    pub fn label(self) -> &'static str {
        match self {
            ExecutionState::Idle => "Idle",
            ExecutionState::Preparing => "Preparing",
            ExecutionState::Running => "Running",
            ExecutionState::Completed => "Completed",
            ExecutionState::Failed => "Failed",
            ExecutionState::Cancelled => "Cancelled",
            ExecutionState::TimedOut => "Timed out",
        }
    }
}

/// Engine limits and defaults that apply to an execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionLimits {
    /// Whole-request deadline. `0` disables it.
    pub timeout_ms: u64,
    pub connect_timeout_ms: u64,
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub verify_tls: bool,
    /// Response bytes kept in memory; the rest goes to a temporary file.
    pub max_body_in_memory: u64,
    /// Hard cap on a response; reading stops with an error beyond it.
    pub max_body_total: u64,
    /// `http://host:port` or `socks5://...`; empty uses the system settings.
    pub proxy: String,
    pub store_cookies: bool,
}

impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            connect_timeout_ms: 10_000,
            follow_redirects: true,
            max_redirects: 10,
            verify_tls: true,
            max_body_in_memory: 8 * 1024 * 1024,
            max_body_total: 2 * 1024 * 1024 * 1024,
            proxy: String::new(),
            store_cookies: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedPartValue {
    Text(String),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedPart {
    pub name: String,
    pub value: ResolvedPartValue,
    pub content_type: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ResolvedBody {
    #[default]
    None,
    Bytes(Bytes),
    Form(Vec<(String, String)>),
    Multipart(Vec<ResolvedPart>),
    File(PathBuf),
}

/// A request with every template resolved and auth applied: exactly what goes
/// on the wire. It may hold secrets, so it is never logged or stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: ResolvedBody,
    pub limits: ExecutionLimits,
    /// Secret values that were substituted; used to redact logs and history.
    pub secret_values: Vec<String>,
}

impl ResolvedRequest {
    /// `text` with every secret value replaced by `••••••`.
    pub fn redact(&self, text: &str) -> String {
        redact(text, &self.secret_values)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

pub const REDACTED: &str = "••••••";

pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    // Longest first, so a secret that contains another is masked whole.
    let mut ordered: Vec<&String> = secrets.iter().filter(|s| !s.is_empty()).collect();
    ordered.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in ordered {
        out = out.replace(secret.as_str(), REDACTED);
    }
    out
}

/// Called with (bytes received, total if known) while a body downloads.
pub type ProgressFn = Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

/// Everything one execution carries besides the request.
#[derive(Clone)]
pub struct ExecutionContext {
    pub id: ExecutionId,
    pub cancel: CancelToken,
    pub progress: Option<ProgressFn>,
}

impl ExecutionContext {
    pub fn new() -> Self {
        Self { id: ExecutionId::new(), cancel: CancelToken::new(), progress: None }
    }
}

impl Default for ExecutionContext {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExecutionMetrics {
    /// Wall-clock start, milliseconds since the Unix epoch.
    pub started_at_ms: i64,
    /// From sending until the response headers arrived.
    pub time_to_headers_ms: f64,
    /// From the headers until the last body byte.
    pub download_ms: f64,
    pub total_ms: f64,
    /// Body bytes as received (decompressed).
    pub body_bytes: u64,
    pub header_bytes: u64,
    pub redirects: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineEvent {
    /// Milliseconds since the execution started.
    pub at_ms: f64,
    pub label: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedirectHop {
    pub status: u16,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResponseBody {
    Empty,
    InMemory(Bytes),
    /// The body exceeded the memory limit. The whole body is in `path`; the
    /// first bytes are kept for display.
    Spilled {
        path: PathBuf,
        size: u64,
        preview: Bytes,
    },
}

impl ResponseBody {
    /// The bytes available without touching the disk.
    pub fn bytes(&self) -> &[u8] {
        match self {
            ResponseBody::Empty => &[],
            ResponseBody::InMemory(bytes) => bytes,
            ResponseBody::Spilled { preview, .. } => preview,
        }
    }

    pub fn size(&self) -> u64 {
        match self {
            ResponseBody::Empty => 0,
            ResponseBody::InMemory(bytes) => bytes.len() as u64,
            ResponseBody::Spilled { size, .. } => *size,
        }
    }

    pub fn is_partial(&self) -> bool {
        matches!(self, ResponseBody::Spilled { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub status_text: String,
    pub http_version: String,
    pub headers: Vec<(String, String)>,
    pub body: ResponseBody,
    pub cookies: Vec<Cookie>,
    pub final_url: String,
    pub remote_addr: Option<String>,
    pub redirects: Vec<RedirectHop>,
    pub metrics: ExecutionMetrics,
    pub timeline: Vec<TimelineEvent>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The media type without parameters, lowercase.
    pub fn content_type(&self) -> Option<String> {
        self.header("content-type")
            .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
    }

    pub fn is_json(&self) -> bool {
        self.content_type().is_some_and(|ct| ct == "application/json" || ct.ends_with("+json"))
    }

    pub fn is_image(&self) -> bool {
        self.content_type().is_some_and(|ct| ct.starts_with("image/"))
    }

    /// The body as text, if it is valid UTF-8 (lossy otherwise) and looks textual.
    pub fn text(&self) -> Option<String> {
        let bytes = self.body.bytes();
        if bytes.is_empty() {
            return Some(String::new());
        }
        let sample = &bytes[..bytes.len().min(4096)];
        let binary = sample.iter().filter(|b| **b == 0).count() > 0;
        if binary {
            return None;
        }
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_masks_longest_secret_first() {
        let secrets = vec!["abc".to_string(), "abcdef".to_string(), String::new()];
        assert_eq!(
            redact("token=abcdef&x=abc", &secrets),
            format!("token={REDACTED}&x={REDACTED}")
        );
    }

    #[test]
    fn binary_bodies_have_no_text() {
        let response = Response {
            status: 200,
            status_text: "OK".into(),
            http_version: "HTTP/1.1".into(),
            headers: vec![("Content-Type".into(), "Application/JSON; charset=utf-8".into())],
            body: ResponseBody::InMemory(Bytes::from_static(&[0x89, b'P', 0, 1])),
            cookies: vec![],
            final_url: String::new(),
            remote_addr: None,
            redirects: vec![],
            metrics: ExecutionMetrics::default(),
            timeline: vec![],
        };
        assert!(response.text().is_none());
        assert!(response.is_json());
    }
}
