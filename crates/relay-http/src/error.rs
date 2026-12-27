use std::error::Error;

use relay_domain::{ExecutionError, ExecutionErrorKind};

fn chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        let message = inner.to_string();
        if !text.contains(&message) {
            text.push_str(": ");
            text.push_str(&message);
        }
        source = inner.source();
    }
    text
}

/// Turns a transport error into something the user can act on. `host` is the
/// host the request was going to.
pub(crate) fn map(error: reqwest::Error, host: &str) -> ExecutionError {
    let detail = chain(&error);
    let lower = detail.to_ascii_lowercase();
    let (kind, message) = if error.is_timeout() {
        (ExecutionErrorKind::Timeout, format!("{host} did not answer in time."))
    } else if lower.contains("dns error") || lower.contains("failed to lookup address") {
        (ExecutionErrorKind::Dns, format!("The host `{host}` could not be found."))
    } else if lower.contains("certificate")
        || lower.contains("tls")
        || lower.contains("handshake")
        || lower.contains("unknownissuer")
    {
        (
            ExecutionErrorKind::Tls,
            format!(
                "The TLS connection to {host} failed. If the server uses a self-signed certificate, turn off TLS verification for this request."
            ),
        )
    } else if error.is_connect() {
        (ExecutionErrorKind::Connect, format!("Could not connect to {host}."))
    } else if error.is_body() || error.is_decode() {
        (ExecutionErrorKind::Body, "The connection broke while the response was being read.".into())
    } else if error.is_builder() || error.is_request() {
        (ExecutionErrorKind::InvalidRequest, "The request could not be sent.".into())
    } else {
        (ExecutionErrorKind::Other, "The request failed.".into())
    };
    ExecutionError::new(kind, message).with_detail(detail)
}
