use std::fmt;

/// Errors of the model itself (invalid names, malformed values).
#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    #[error("`{0}` is not a valid HTTP method")]
    InvalidMethod(String),
    #[error("the URL is empty")]
    EmptyUrl,
    #[error("`{url}` is not a valid URL: {reason}")]
    InvalidUrl { url: String, reason: String },
    #[error("`{0}` is not a valid name: use letters, digits, spaces, `-`, `_` and `.`")]
    InvalidName(String),
}

/// What went wrong with an execution, in terms the interface can act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionErrorKind {
    /// The request could not be built: bad URL, missing file, bad header.
    InvalidRequest,
    /// A `{{variable}}` or secret could not be resolved.
    UnresolvedVariable,
    Dns,
    Connect,
    Tls,
    Timeout,
    Cancelled,
    TooManyRedirects,
    /// The connection broke while the response was being read.
    Body,
    Io,
    Other,
}

#[derive(Clone, Debug)]
pub struct ExecutionError {
    pub kind: ExecutionErrorKind,
    /// One sentence for the user.
    pub message: String,
    /// The underlying error chain, for the console.
    pub detail: Option<String>,
}

impl ExecutionError {
    pub fn new(kind: ExecutionErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), detail: None }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn cancelled() -> Self {
        Self::new(ExecutionErrorKind::Cancelled, "The request was cancelled.")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ExecutionErrorKind::InvalidRequest, message)
    }
}

impl fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExecutionError {}
