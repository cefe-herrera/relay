use relay_domain::{
    ExecutionError, ExecutionMetrics, HistoryEntry, HistoryId, RequestDefinition, ResolvedRequest,
    Response,
};

use crate::engine::{RunInfo, state_of};

/// How much of a response body the history keeps.
pub(crate) const PREVIEW_BYTES: usize = 256 * 1024;

/// Builds the history record of a run. Everything that leaves this function
/// has had the run's secret values masked.
pub(crate) fn build_entry(
    definition: &RequestDefinition,
    request: &ResolvedRequest,
    result: &Result<Response, ExecutionError>,
    info: &RunInfo,
    started_at_ms: i64,
) -> HistoryEntry {
    let (status, metrics, response_headers, response_preview, response_truncated, error) =
        match result {
            Ok(response) => {
                let bytes = response.body.bytes();
                let cut = bytes.len().min(PREVIEW_BYTES);
                let preview = response
                    .text()
                    .map(|_| request.redact(&String::from_utf8_lossy(&bytes[..cut])));
                let headers = response
                    .headers
                    .iter()
                    .map(|(name, value)| {
                        let shown = if name.eq_ignore_ascii_case("set-cookie") {
                            mask_cookie(value)
                        } else {
                            request.redact(value)
                        };
                        (name.clone(), shown)
                    })
                    .collect();
                (
                    Some(response.status),
                    response.metrics.clone(),
                    headers,
                    preview,
                    bytes.len() > cut || response.body.is_partial(),
                    None,
                )
            }
            Err(error) => (
                None,
                ExecutionMetrics { started_at_ms, ..Default::default() },
                Vec::new(),
                None,
                false,
                Some(request.redact(&error.message)),
            ),
        };
    HistoryEntry {
        id: HistoryId::new(),
        workspace: info.workspace,
        request: Some(definition.id),
        name: definition.name.clone(),
        method: request.method.to_string(),
        url: request.redact(&request.url),
        environment: info.environment.clone(),
        state: state_of(result),
        status,
        error,
        metrics,
        definition: definition.clone(),
        response_headers,
        response_preview,
        response_truncated,
    }
}

/// `sid=abc; Path=/` as `sid=••••••; Path=/`: session cookies are credentials.
fn mask_cookie(value: &str) -> String {
    match value.split_once('=') {
        Some((name, rest)) => {
            let attributes = rest.split_once(';').map(|(_, a)| format!(";{a}")).unwrap_or_default();
            format!("{name}={}{attributes}", relay_domain::execution::REDACTED)
        }
        None => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use relay_domain::{ExecutionLimits, ExecutionState, Method, ResolvedBody, ResponseBody};

    use super::*;

    #[test]
    fn secrets_never_reach_the_history() {
        let mut definition = RequestDefinition::new("Login");
        definition.url = "{{base_url}}/login?key={{secret:api_key}}".into();
        let request = ResolvedRequest {
            method: Method::post(),
            url: "https://a.test/login?key=sk-123".into(),
            headers: vec![("Authorization".into(), "Bearer sk-123".into())],
            body: ResolvedBody::None,
            limits: ExecutionLimits::default(),
            secret_values: vec!["sk-123".into()],
        };
        let response = Response {
            status: 200,
            status_text: "OK".into(),
            http_version: "HTTP/1.1".into(),
            headers: vec![
                ("Set-Cookie".into(), "session=topsecret; Path=/; HttpOnly".into()),
                ("X-Echo".into(), "sk-123".into()),
            ],
            body: ResponseBody::InMemory(Bytes::from_static(b"{\"echo\":\"sk-123\"}")),
            cookies: Vec::new(),
            final_url: String::new(),
            remote_addr: None,
            redirects: Vec::new(),
            metrics: ExecutionMetrics::default(),
            timeline: Vec::new(),
        };
        let entry = build_entry(&definition, &request, &Ok(response), &RunInfo::default(), 1);
        let stored = serde_json::to_string(&entry).expect("serializes");
        assert!(!stored.contains("sk-123"), "{stored}");
        assert!(!stored.contains("topsecret"), "{stored}");
        assert!(stored.contains("{{secret:api_key}}"));
        assert_eq!(entry.state, ExecutionState::Completed);
        assert_eq!(entry.url, "https://a.test/login?key=••••••");

        let failed = build_entry(
            &definition,
            &request,
            &Err(ExecutionError::cancelled()),
            &RunInfo::default(),
            7,
        );
        assert_eq!(failed.state, ExecutionState::Cancelled);
        assert_eq!(failed.metrics.started_at_ms, 7);
        assert!(failed.status.is_none());
    }
}
