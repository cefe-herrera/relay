use relay_domain::ports::{ImportError, ImportPreview, ImportedCollection, RequestImporter};
use relay_domain::{
    Auth, Body, KeyValue, Method, MultipartField, MultipartValue, RawKind, RequestDefinition, query,
};

pub struct CurlImporter;

impl RequestImporter for CurlImporter {
    fn format(&self) -> &'static str {
        "cURL"
    }

    fn detect(&self, content: &str) -> bool {
        let trimmed = content.trim_start();
        ["curl ", "curl.exe ", "curl\t", "curl\\"].iter().any(|prefix| trimmed.starts_with(prefix))
    }

    fn import(&self, content: &str) -> Result<ImportPreview, ImportError> {
        let (request, warnings) = parse_curl(content)?;
        Ok(ImportPreview {
            collections: vec![ImportedCollection {
                name: "cURL import".into(),
                requests: vec![request],
                ..Default::default()
            }],
            warnings,
            ..Default::default()
        })
    }
}

/// Splits a command line into words the way a POSIX shell would, without
/// running anything: no expansion, no substitution.
fn tokenize(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => current.push(inner),
                        None => return Err("a single quote is never closed".into()),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => current.push(escaped),
                            Some('\n') => {}
                            Some(other) => {
                                current.push('\\');
                                current.push(other);
                            }
                            None => return Err("a double quote is never closed".into()),
                        },
                        Some(inner) => current.push(inner),
                        None => return Err("a double quote is never closed".into()),
                    }
                }
            }
            '$' if chars.peek() == Some(&'\'') => {
                // ANSI-C quoting, as browsers' "Copy as cURL" produce.
                chars.next();
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => current.push('\n'),
                            Some('r') => current.push('\r'),
                            Some('t') => current.push('\t'),
                            Some(other) => current.push(other),
                            None => return Err("a quote is never closed".into()),
                        },
                        Some(inner) => current.push(inner),
                        None => return Err("a quote is never closed".into()),
                    }
                }
            }
            '\\' | '^' | '`' if matches!(chars.peek(), Some('\n') | Some('\r')) => {
                // Line continuation (sh, cmd, PowerShell).
                while matches!(chars.peek(), Some('\n') | Some('\r')) {
                    chars.next();
                }
            }
            '\\' => {
                if let Some(escaped) = chars.next() {
                    in_word = true;
                    current.push(escaped);
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            other => {
                in_word = true;
                current.push(other);
            }
        }
    }
    if in_word {
        words.push(current);
    }
    Ok(words)
}

/// Options that take a value Relay has no use for.
const SKIPPED_WITH_VALUE: [&str; 22] = [
    "-o",
    "--output",
    "-w",
    "--write-out",
    "--connect-timeout",
    "--retry",
    "--retry-delay",
    "--retry-max-time",
    "-c",
    "--cookie-jar",
    "--cacert",
    "--capath",
    "-E",
    "--cert",
    "--key",
    "--cert-type",
    "-x",
    "--proxy",
    "--resolve",
    "-T",
    "--upload-file",
    "--limit-rate",
];

/// Flags without a value that change nothing for Relay.
const IGNORED_FLAGS: [&str; 14] = [
    "--compressed",
    "-s",
    "--silent",
    "-S",
    "--show-error",
    "-v",
    "--verbose",
    "-i",
    "--include",
    "-f",
    "--fail",
    "--http1.1",
    "--http2",
    "-#",
];

/// Parses a cURL command into a request, with notes about what was ignored.
pub fn parse_curl(command: &str) -> Result<(RequestDefinition, Vec<String>), ImportError> {
    let invalid = |reason: String| ImportError::Invalid { format: "cURL", reason };
    let words = tokenize(command.trim()).map_err(invalid)?;
    let mut words = words.into_iter();
    match words.next().as_deref() {
        Some("curl" | "curl.exe") => {}
        _ => {
            return Err(ImportError::NotRecognized {
                format: "a cURL command",
                reason: "it does not start with `curl`".into(),
            });
        }
    }

    let mut warnings = Vec::new();
    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<KeyValue> = Vec::new();
    let mut data: Vec<String> = Vec::new();
    let mut data_file: Option<String> = None;
    let mut urlencoded: Vec<String> = Vec::new();
    let mut form: Vec<MultipartField> = Vec::new();
    let mut json = false;
    let mut get_with_data = false;
    let mut head = false;
    let mut user: Option<String> = None;
    let mut request = RequestDefinition::new("");

    let mut pending: Vec<String> = Vec::new();
    while let Some(word) = if pending.is_empty() { words.next() } else { Some(pending.remove(0)) } {
        // `--opt=value` and bundled short flags (`-sSL`, `-XPOST`).
        let (option, mut inline) = match word.split_once('=') {
            Some((option, value)) if option.starts_with("--") => {
                (option.to_string(), Some(value.to_string()))
            }
            _ => (word.clone(), None),
        };
        if option.starts_with('-') && !option.starts_with("--") && option.len() > 2 {
            let flag = &option[..2];
            let rest = &option[2..];
            let takes_value = matches!(
                flag,
                "-X" | "-H"
                    | "-d"
                    | "-F"
                    | "-u"
                    | "-A"
                    | "-e"
                    | "-b"
                    | "-m"
                    | "-o"
                    | "-w"
                    | "-x"
                    | "-E"
                    | "-T"
                    | "-c"
            );
            if takes_value {
                pending.insert(0, rest.to_string());
            } else {
                pending.insert(0, format!("-{rest}"));
            }
            pending.insert(0, flag.to_string());
            continue;
        }
        let mut value = |name: &str| -> Result<String, ImportError> {
            inline
                .take()
                .or_else(|| if pending.is_empty() { words.next() } else { Some(pending.remove(0)) })
                .ok_or_else(|| ImportError::Invalid {
                    format: "cURL",
                    reason: format!("`{name}` needs a value"),
                })
        };

        match option.as_str() {
            "-X" | "--request" => method = Some(value(&option)?),
            "-H" | "--header" => {
                let header = value(&option)?;
                match header.split_once(':') {
                    Some((key, header_value)) => {
                        headers.push(KeyValue::new(key.trim(), header_value.trim()))
                    }
                    None => warnings
                        .push(format!("The header `{header}` has no value and was skipped.")),
                }
            }
            "-d" | "--data" | "--data-ascii" | "--data-raw" | "--data-binary" => {
                let text = value(&option)?;
                match text.strip_prefix('@') {
                    Some(path) if option != "--data-raw" => data_file = Some(path.to_string()),
                    _ => data.push(text),
                }
            }
            "--json" => {
                json = true;
                data.push(value(&option)?);
            }
            "--data-urlencode" => urlencoded.push(value(&option)?),
            "-F" | "--form" | "--form-string" => {
                let field = value(&option)?;
                let Some((name, field_value)) = field.split_once('=') else {
                    warnings
                        .push(format!("The form field `{field}` has no value and was skipped."));
                    continue;
                };
                let mut parts = field_value.split(';');
                let first = parts.next().unwrap_or("");
                let content_type =
                    parts.find_map(|p| p.trim().strip_prefix("type=").map(str::to_string));
                let field_value = match first.strip_prefix('@').or_else(|| first.strip_prefix('<'))
                {
                    Some(path) if option != "--form-string" => {
                        MultipartValue::File(path.to_string())
                    }
                    _ => MultipartValue::Text(first.to_string()),
                };
                form.push(MultipartField {
                    name: name.to_string(),
                    value: field_value,
                    enabled: true,
                    content_type,
                });
            }
            "-u" | "--user" => user = Some(value(&option)?),
            "-A" | "--user-agent" => headers.push(KeyValue::new("User-Agent", value(&option)?)),
            "-e" | "--referer" => headers.push(KeyValue::new("Referer", value(&option)?)),
            "-b" | "--cookie" => headers.push(KeyValue::new("Cookie", value(&option)?)),
            "-I" | "--head" => head = true,
            "-G" | "--get" => get_with_data = true,
            "-L" | "--location" => request.settings.follow_redirects = Some(true),
            "-k" | "--insecure" => request.settings.verify_tls = Some(false),
            "-m" | "--max-time" => {
                let seconds = value(&option)?;
                match seconds.parse::<f64>() {
                    Ok(seconds) => request.settings.timeout_ms = Some((seconds * 1000.0) as u64),
                    Err(_) => warnings
                        .push(format!("`--max-time {seconds}` is not a number and was ignored.")),
                }
            }
            "--max-redirs" => request.settings.max_redirects = value(&option)?.parse().ok(),
            "--url" => url = Some(value(&option)?),
            option if SKIPPED_WITH_VALUE.contains(&option) => {
                let skipped = value(option)?;
                warnings.push(format!("`{option} {skipped}` has no equivalent and was ignored."));
            }
            option if IGNORED_FLAGS.contains(&option) => {}
            option if option.starts_with('-') && option.len() > 1 => {
                warnings.push(format!("The option `{option}` is not supported and was ignored."));
            }
            _ if url.is_none() => url = Some(word),
            _ => warnings.push(format!("The extra argument `{word}` was ignored.")),
        }
    }

    let Some(mut url) = url else {
        return Err(invalid("the command has no URL".into()));
    };

    let content_type = headers
        .iter()
        .find(|h| h.key.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.clone());
    let has_body =
        !data.is_empty() || !urlencoded.is_empty() || data_file.is_some() || !form.is_empty();

    if get_with_data {
        // `-G` moves the data into the query string.
        let mut pairs: Vec<String> = std::mem::take(&mut data);
        pairs.extend(urlencoded.drain(..).map(|pair| encode_pair(&pair)));
        if !pairs.is_empty() {
            let separator =
                if query::split_url(&url).1.is_empty() && !url.contains('?') { '?' } else { '&' };
            url = format!("{url}{separator}{}", pairs.join("&"));
        }
    } else if !form.is_empty() {
        request.body = Body::Multipart { fields: form };
        headers.retain(|h| !h.key.eq_ignore_ascii_case("content-type"));
    } else if let Some(path) = data_file {
        request.body = Body::Binary { path };
    } else if !data.is_empty() || !urlencoded.is_empty() {
        let mut pieces = data;
        pieces.extend(urlencoded.iter().map(|pair| encode_pair(pair)));
        let text = pieces.join("&");
        let kind = content_type.as_deref().and_then(RawKind::from_content_type);
        let is_form = content_type.as_deref().is_none_or(|ct| {
            ct.to_ascii_lowercase().starts_with("application/x-www-form-urlencoded")
        });
        request.body = if json {
            if content_type.is_none() {
                headers.push(KeyValue::new("Content-Type", "application/json"));
            }
            Body::Raw { kind: RawKind::Json, content: text }
        } else if let Some(kind) = kind {
            Body::Raw { kind, content: text }
        } else if is_form && !text.trim_start().starts_with(['{', '[']) && !text.contains('\n') {
            headers.retain(|h| !h.key.eq_ignore_ascii_case("content-type"));
            Body::Form { fields: query::parse_query(&text) }
        } else if text.trim_start().starts_with(['{', '[']) {
            Body::Raw { kind: RawKind::Json, content: text }
        } else {
            Body::Raw { kind: RawKind::Text, content: text }
        };
    }

    let method = match method {
        Some(method) => method,
        None if head => "HEAD".into(),
        None if has_body && !get_with_data => "POST".into(),
        None => "GET".into(),
    };
    request.method =
        Method::new(&method).ok_or_else(|| invalid(format!("`{method}` is not an HTTP method")))?;

    if let Some(user) = user {
        let (username, password) = user.split_once(':').unwrap_or((&user, ""));
        request.auth =
            Auth::Basic { username: username.to_string(), password: password.to_string() };
    } else if let Some(position) = headers.iter().position(|h| {
        h.key.eq_ignore_ascii_case("authorization")
            && h.value.to_ascii_lowercase().starts_with("bearer ")
    }) {
        let header = headers.remove(position);
        request.auth = Auth::Bearer { token: header.value[7..].trim().to_string() };
    }

    request.headers = headers;
    request.set_url(url);
    let (base, _, _) = query::split_url(&request.url);
    let path = base.split("://").last().unwrap_or(base);
    request.name = format!(
        "{} {}",
        request.method,
        path.split_once('/').map(|(_, p)| format!("/{p}")).unwrap_or_else(|| path.to_string())
    );
    Ok((request, warnings))
}

/// `--data-urlencode` forms: `content`, `=content`, `name=content`.
fn encode_pair(pair: &str) -> String {
    let encode =
        |text: &str| url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
    match pair.split_once('=') {
        Some(("", content)) => encode(content),
        Some((name, content)) => format!("{name}={}", encode(content)),
        None => encode(pair),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curl(command: &str) -> RequestDefinition {
        let (request, warnings) = parse_curl(command).expect("parses");
        assert!(warnings.is_empty(), "{warnings:?}");
        request
    }

    #[test]
    fn a_plain_url_is_a_get() {
        let request = curl("curl https://a.test/customers?page=2");
        assert_eq!(request.method.as_str(), "GET");
        assert_eq!(request.url, "https://a.test/customers?page=2");
        assert_eq!(request.params, vec![KeyValue::new("page", "2")]);
        assert_eq!(request.name, "GET /customers");
    }

    #[test]
    fn json_posts_with_headers_and_continuations() {
        let request = curl(
            "curl -X POST 'https://a.test/customers' \\\n  -H 'Content-Type: application/json' \\\n  -H \"Accept: application/json\" \\\n  --data-raw '{\"name\": \"Armando\", \"note\": \"it'\\''s\"}'",
        );
        assert_eq!(request.method.as_str(), "POST");
        assert_eq!(request.headers.len(), 2);
        assert_eq!(
            request.body,
            Body::Raw {
                kind: RawKind::Json,
                content: "{\"name\": \"Armando\", \"note\": \"it's\"}".into()
            }
        );
    }

    #[test]
    fn data_implies_post_and_form_encoding() {
        let request =
            curl("curl https://a.test/login -d user=ana -d 'pass=a b' --data-urlencode 'q=x&y'");
        assert_eq!(request.method.as_str(), "POST");
        assert_eq!(
            request.body,
            Body::Form {
                fields: vec![
                    KeyValue::new("user", "ana"),
                    KeyValue::new("pass", "a b"),
                    KeyValue::new("q", "x%26y")
                ]
            }
        );
    }

    #[test]
    fn auth_is_lifted_out_of_flags_and_headers() {
        let basic = curl("curl -u ana:s3cret https://a.test");
        assert_eq!(basic.auth, Auth::Basic { username: "ana".into(), password: "s3cret".into() });
        let bearer = curl("curl -H 'Authorization: Bearer abc.def' https://a.test");
        assert_eq!(bearer.auth, Auth::Bearer { token: "abc.def".into() });
        assert!(bearer.headers.is_empty());
    }

    #[test]
    fn multipart_files_and_flags_are_understood() {
        let request = curl(
            "curl -sSL -k -m 2.5 -F 'title=hello' -F 'file=@./a.png;type=image/png' https://a.test/up",
        );
        assert_eq!(request.settings.verify_tls, Some(false));
        assert_eq!(request.settings.follow_redirects, Some(true));
        assert_eq!(request.settings.timeout_ms, Some(2500));
        match &request.body {
            Body::Multipart { fields } => {
                assert_eq!(fields[0].value, MultipartValue::Text("hello".into()));
                assert_eq!(fields[1].value, MultipartValue::File("./a.png".into()));
                assert_eq!(fields[1].content_type.as_deref(), Some("image/png"));
            }
            other => panic!("unexpected body {other:?}"),
        }
        let upload = curl("curl -XPUT --data-binary @payload.bin https://a.test/blob");
        assert_eq!(upload.method.as_str(), "PUT");
        assert_eq!(upload.body, Body::Binary { path: "payload.bin".into() });
        let head = curl("curl -I https://a.test");
        assert_eq!(head.method.as_str(), "HEAD");
        let get = curl("curl -G https://a.test/s -d q=1 --data-urlencode 'n=a b'");
        assert_eq!(get.method.as_str(), "GET");
        assert_eq!(get.url, "https://a.test/s?q=1&n=a+b");
    }

    #[test]
    fn browser_and_windows_quoting_are_read() {
        let request = curl("curl 'https://a.test/x' -H $'X-Note: line\\tbreak' --compressed");
        assert_eq!(request.headers[0].value, "line\tbreak");
        let request = curl("curl.exe \"https://a.test/x\" ^\r\n -H \"Accept: */*\"");
        assert_eq!(request.headers[0].key, "Accept");
    }

    #[test]
    fn shell_syntax_is_data_never_executed() {
        let request = curl("curl 'https://a.test/$(rm -rf ~)' -H 'X: `whoami`' -d '$HOME;ls'");
        assert_eq!(request.url, "https://a.test/$(rm -rf ~)");
        assert_eq!(request.headers[0].value, "`whoami`");
        assert_eq!(request.body, Body::Form { fields: vec![KeyValue::new("$HOME;ls", "")] });
    }

    #[test]
    fn unsupported_options_are_reported_and_bad_input_is_refused() {
        let (_, warnings) =
            parse_curl("curl --proxy http://p:1 --tlsv1.3 https://a.test extra").expect("parses");
        assert_eq!(warnings.len(), 3, "{warnings:?}");
        assert!(matches!(parse_curl("curl -H"), Err(ImportError::Invalid { .. })));
        assert!(matches!(parse_curl("curl 'unterminated"), Err(ImportError::Invalid { .. })));
        assert!(matches!(parse_curl("curl -X POST"), Err(ImportError::Invalid { .. })));
        assert!(matches!(
            parse_curl("wget https://a.test"),
            Err(ImportError::NotRecognized { .. })
        ));
    }
}
