//! Exporters: a resolved request rendered as a command or a code snippet.
//!
//! Every generator works from the same [`ResolvedRequest`], so a snippet sends
//! exactly what Relay would send.

mod snippets;

use relay_domain::ports::RequestExporter;
use relay_domain::{ResolvedBody, ResolvedPartValue, ResolvedRequest};

pub use snippets::{Axios, Curl, Fetch, Go, JavaHttpClient, PythonRequests, Rust, SpringWebClient};

/// Every exporter, in menu order.
pub fn exporters() -> Vec<Box<dyn RequestExporter>> {
    vec![
        Box::new(Curl),
        Box::new(Rust),
        Box::new(JavaHttpClient),
        Box::new(SpringWebClient),
        Box::new(Fetch),
        Box::new(Axios),
        Box::new(PythonRequests),
        Box::new(Go),
    ]
}

pub fn exporter(id: &str) -> Option<Box<dyn RequestExporter>> {
    exporters().into_iter().find(|exporter| exporter.id() == id)
}

/// The body in the terms a snippet can express.
pub(crate) enum Payload {
    None,
    Text(String),
    /// Bytes that are not text; snippets reference a file instead.
    Binary(usize),
    Form(Vec<(String, String)>),
    Multipart(Vec<(String, Part)>),
    File(String),
}

pub(crate) enum Part {
    Text(String),
    File(String),
}

pub(crate) struct View {
    pub method: String,
    pub url: String,
    /// Headers to write, with the ones the body implies added.
    pub headers: Vec<(String, String)>,
    pub payload: Payload,
}

impl View {
    pub(crate) fn of(request: &ResolvedRequest) -> Self {
        let mut headers: Vec<(String, String)> = request
            .headers
            .iter()
            .filter(|(name, _)| !name.eq_ignore_ascii_case("content-length"))
            .cloned()
            .collect();
        let has_content_type =
            headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        let payload = match &request.body {
            ResolvedBody::None => Payload::None,
            ResolvedBody::Bytes(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => Payload::Text(text.to_string()),
                Err(_) => Payload::Binary(bytes.len()),
            },
            ResolvedBody::Form(fields) => Payload::Form(fields.clone()),
            ResolvedBody::Multipart(parts) => {
                // The client library writes the boundary.
                headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
                Payload::Multipart(
                    parts
                        .iter()
                        .map(|part| {
                            let value = match &part.value {
                                ResolvedPartValue::Text(text) => Part::Text(text.clone()),
                                ResolvedPartValue::File(path) => {
                                    Part::File(path.display().to_string())
                                }
                            };
                            (part.name.clone(), value)
                        })
                        .collect(),
                )
            }
            ResolvedBody::File(path) => Payload::File(path.display().to_string()),
        };
        if matches!(payload, Payload::Form(_)) && !has_content_type {
            headers.push(("Content-Type".into(), "application/x-www-form-urlencoded".into()));
        }
        Self { method: request.method.to_string(), url: request.url.clone(), headers, payload }
    }

    pub(crate) fn form_encoded(fields: &[(String, String)]) -> String {
        let mut encoder = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in fields {
            encoder.append_pair(key, value);
        }
        encoder.finish()
    }
}

/// A double-quoted string literal valid in Rust, Java, Go and JavaScript.
pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A POSIX shell word: single-quoted, with embedded quotes spliced in.
pub(crate) fn shell(text: &str) -> String {
    let plain = !text.is_empty()
        && text.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '-' | '_' | '.' | '/' | ':' | '=' | '@' | '%' | '+' | ',')
        });
    if plain { text.to_string() } else { format!("'{}'", text.replace('\'', "'\\''")) }
}

#[cfg(test)]
mod tests {
    use relay_domain::{ExecutionLimits, Method, ResolvedPart};

    use super::*;

    fn request() -> ResolvedRequest {
        ResolvedRequest {
            method: Method::post(),
            url: "https://a.test/customers?page=1&q=it's".into(),
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("Authorization".into(), "Bearer abc".into()),
            ],
            body: ResolvedBody::Bytes(bytes::Bytes::from_static(
                b"{\n  \"name\": \"O'Brien \\\"Jr\\\"\"\n}",
            )),
            limits: ExecutionLimits::default(),
            secret_values: Vec::new(),
        }
    }

    #[test]
    fn every_exporter_names_the_method_url_headers_and_body() {
        let request = request();
        assert_eq!(exporters().len(), 8);
        for exporter in exporters() {
            let text = exporter.export(&request);
            assert!(text.contains("a.test/customers"), "{}: {text}", exporter.id());
            // curl implies POST when there is data, so it does not spell it out.
            if exporter.id() != "curl" {
                assert!(text.to_uppercase().contains("POST"), "{}: {text}", exporter.id());
            }
            assert!(text.contains("Authorization"), "{}: {text}", exporter.id());
            assert!(text.contains("Bearer abc"), "{}: {text}", exporter.id());
            assert!(
                text.contains("O'Brien") || text.contains("O'\\''Brien"),
                "{}: {text}",
                exporter.id()
            );
            assert!(!exporter.label().is_empty() && !exporter.language().is_empty());
        }
        assert!(exporter("curl").is_some() && exporter("nope").is_none());
    }

    #[test]
    fn curl_output_is_one_safe_command() {
        let text = Curl.export(&request());
        assert_eq!(
            text,
            "curl 'https://a.test/customers?page=1&q=it'\\''s' \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer abc' \\\n  --data-raw '{\n  \"name\": \"O'\\''Brien \\\"Jr\\\"\"\n}'"
        );
    }

    #[test]
    fn curl_round_trips_through_the_shell_quoting_rules() {
        assert_eq!(shell("plain-value_1.0"), "plain-value_1.0");
        assert_eq!(shell("a b"), "'a b'");
        assert_eq!(shell("$(rm -rf ~) `x`"), "'$(rm -rf ~) `x`'");
        assert_eq!(shell(""), "''");
    }

    #[test]
    fn get_requests_have_no_body_noise() {
        let mut get = request();
        get.method = Method::get();
        get.body = ResolvedBody::None;
        get.headers.clear();
        assert_eq!(Curl.export(&get), "curl 'https://a.test/customers?page=1&q=it'\\''s'");
        assert!(!Fetch.export(&get).contains("body"));
        assert!(!PythonRequests.export(&get).contains("data="));
    }

    #[test]
    fn forms_files_and_multipart_are_expressed_natively() {
        let mut form = request();
        form.headers.clear();
        form.body = ResolvedBody::Form(vec![
            ("user".into(), "ana maría".into()),
            ("a&b".into(), "1".into()),
        ]);
        let curl = Curl.export(&form);
        assert!(curl.contains("--data-urlencode 'user=ana maría'"), "{curl}");
        assert!(
            PythonRequests.export(&form).contains("data={\"user\": \"ana maría\", \"a&b\": \"1\"}")
        );
        assert!(Go.export(&form).contains("user=ana+mar%C3%ADa&a%26b=1"));

        let mut multipart = request();
        multipart.headers = vec![("Content-Type".into(), "multipart/form-data; boundary=x".into())];
        multipart.body = ResolvedBody::Multipart(vec![
            ResolvedPart {
                name: "title".into(),
                value: ResolvedPartValue::Text("hi".into()),
                content_type: None,
            },
            ResolvedPart {
                name: "file".into(),
                value: ResolvedPartValue::File("/tmp/a.png".into()),
                content_type: None,
            },
        ]);
        let curl = Curl.export(&multipart);
        assert!(curl.contains("-F title=hi") && curl.contains("-F file=@/tmp/a.png"), "{curl}");
        assert!(!curl.contains("boundary"), "{curl}");
        let mut put = request();
        put.method = Method::new("PUT").expect("method");
        assert!(Curl.export(&put).starts_with("curl -X PUT "));
        assert!(Fetch.export(&multipart).contains("form.append(\"title\", \"hi\")"));

        let mut file = request();
        file.body = ResolvedBody::File("/tmp/payload.bin".into());
        assert!(Curl.export(&file).contains("--data-binary @/tmp/payload.bin"));
        assert!(PythonRequests.export(&file).contains("open(\"/tmp/payload.bin\", \"rb\")"));
    }
}
