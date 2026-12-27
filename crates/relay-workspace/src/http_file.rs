//! The `.http` request format.
//!
//! Compatible with the JetBrains / VS Code REST Client conventions where they
//! exist (`###` separators, `# @name`, `@var = value`, `< file`, `> {% %}`),
//! with Relay-specific data carried in `# @directive` comment lines that other
//! tools ignore.

use relay_domain::{
    ApiKeyPlacement, Auth, Body, KeyValue, Method, MultipartField, MultipartValue, RawKind,
    RequestDefinition, RequestId, RequestSettings, Variable, query,
};

/// Boundary Relay writes for multipart bodies.
const BOUNDARY: &str = "RelayBoundary";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpFile {
    /// Comment lines above the first request.
    pub preamble: Vec<String>,
    /// `@name = value` lines above the first request.
    pub variables: Vec<Variable>,
    pub requests: Vec<RequestDefinition>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseProblem {
    /// 1-based line.
    pub line: usize,
    pub message: String,
}

/// Parses a file. Parsing is lenient: what cannot be understood is reported
/// in the problems and skipped, never guessed.
///
/// `relative_path` seeds the ids of requests that carry no `# @id` yet.
pub fn parse(source: &str, relative_path: &str) -> (HttpFile, Vec<ParseProblem>) {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let lines: Vec<&str> = source.lines().collect();
    let mut file = HttpFile::default();
    let mut problems = Vec::new();

    // Split into blocks at `###` lines.
    let mut blocks: Vec<(usize, Vec<&str>)> = Vec::new();
    let mut current: (usize, Vec<&str>) = (0, Vec::new());
    for (index, line) in lines.iter().enumerate() {
        if line.starts_with("###") {
            blocks.push(std::mem::replace(&mut current, (index, vec![line])));
        } else {
            current.1.push(line);
        }
    }
    blocks.push(current);

    for (block_index, (start, block)) in blocks.into_iter().enumerate() {
        let is_preamble = block_index == 0 && !block.first().is_some_and(|l| l.starts_with("###"));
        let position = file.requests.len();
        match parse_block(&block, start, relative_path, position, &mut problems) {
            Block::Request(request) => file.requests.push(*request),
            Block::Empty { comments, variables } => {
                if is_preamble {
                    file.preamble = comments;
                    file.variables = variables;
                } else if !comments.is_empty() || !variables.is_empty() {
                    problems.push(ParseProblem {
                        line: start + 1,
                        message: "this block has no request line and was skipped".into(),
                    });
                }
            }
        }
    }
    (file, problems)
}

enum Block {
    Request(Box<RequestDefinition>),
    Empty { comments: Vec<String>, variables: Vec<Variable> },
}

fn parse_block(
    lines: &[&str],
    start: usize,
    relative_path: &str,
    position: usize,
    problems: &mut Vec<ParseProblem>,
) -> Block {
    let mut name = String::new();
    let mut comments = Vec::new();
    let mut directives: Vec<(String, String)> = Vec::new();
    let mut variables = Vec::new();
    let mut pre_script = String::new();
    let mut i = 0;

    if let Some(first) = lines.first()
        && let Some(rest) = first.strip_prefix("###")
    {
        name = rest.trim().to_string();
        i = 1;
    }

    // Head: comments, directives, variables, pre-request script.
    let mut request_line = None;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some(comment) = comment_text(trimmed) {
            match comment.strip_prefix('@') {
                Some(directive) => {
                    let (key, value) = match directive.split_once(char::is_whitespace) {
                        Some((key, value)) => (key, value.trim()),
                        None => (directive, ""),
                    };
                    directives.push((key.to_string(), value.to_string()));
                }
                None => comments.push(line.to_string()),
            }
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('@')
            && let Some((key, value)) = rest.split_once('=')
            && is_variable_name(key.trim())
        {
            variables.push(Variable::new(key.trim(), value.trim()));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("< {%") {
            let (script, next) = read_script(lines, i, rest);
            pre_script = script;
            i = next;
            continue;
        }
        request_line = Some(i);
        break;
    }

    let Some(request_index) = request_line else {
        return Block::Empty { comments, variables };
    };

    // Request line, with indented `?a=1` / `&b=2` continuation lines.
    let mut target = lines[request_index].trim().to_string();
    i = request_index + 1;
    while i < lines.len() {
        let line = lines[i];
        let continuation =
            line.starts_with([' ', '\t']) && line.trim_start().starts_with(['?', '&']);
        if !continuation {
            break;
        }
        target.push_str(line.trim());
        i += 1;
    }
    let (method, url) = split_request_line(&target);
    let method = match Method::new(&method) {
        Some(method) => method,
        None => {
            problems.push(ParseProblem {
                line: start + request_index + 1,
                message: format!("`{method}` is not an HTTP method; GET is used"),
            });
            Method::get()
        }
    };

    // Headers until the first blank line.
    let mut headers = Vec::new();
    while i < lines.len() {
        let line = lines[i];
        if line.trim().is_empty() {
            i += 1;
            break;
        }
        if comment_text(line.trim()).is_some() {
            comments.push(line.to_string());
        } else if let Some((key, value)) = line.split_once(':') {
            headers.push(KeyValue::new(key.trim(), value.trim()));
        } else {
            problems.push(ParseProblem {
                line: start + i + 1,
                message: format!("`{}` is not a `Name: value` header and was skipped", line.trim()),
            });
        }
        i += 1;
    }

    // Body, with an optional `> {% ... %}` response handler at its end.
    let mut body_lines: Vec<&str> = lines[i.min(lines.len())..].to_vec();
    let mut post_script = String::new();
    if let Some(at) = body_lines.iter().position(|l| l.trim_start().starts_with("> {%")) {
        let rest = body_lines[at].trim_start().trim_start_matches("> {%");
        let (script, _) = read_script(&body_lines, at, rest);
        post_script = script;
        body_lines.truncate(at);
    }
    while body_lines.last().is_some_and(|l| l.trim().is_empty()) {
        body_lines.pop();
    }
    let body_text = body_lines.join("\n");

    let mut request = RequestDefinition::new(name);
    request.method = method;
    request.url = url;
    request.headers = headers;
    request.variables = variables;
    request.comments = comments;
    request.pre_request_script = pre_script;
    request.post_response_script = post_script;

    let mut id = None;
    let mut auth_kind: Option<String> = None;
    let mut auth_fields: Vec<(String, String)> = Vec::new();
    let mut body_kind: Option<String> = None;
    let mut disabled_params: Vec<(usize, KeyValue)> = Vec::new();
    let mut disabled_headers: Vec<(usize, KeyValue)> = Vec::new();
    let mut disabled_form: Vec<(usize, KeyValue)> = Vec::new();
    let mut param_docs: Vec<(String, String)> = Vec::new();
    let mut header_docs: Vec<(String, String)> = Vec::new();

    for (key, value) in directives {
        match key.as_str() {
            "id" => id = RequestId::parse(&value),
            "name" if request.name.is_empty() => request.name = value,
            "auth" => auth_kind = Some(value.to_ascii_lowercase()),
            "auth-token" | "auth-username" | "auth-password" | "auth-key" | "auth-value"
            | "auth-in" => auth_fields.push((key, value)),
            "timeout" => request.settings.timeout_ms = value.parse().ok(),
            "no-redirect" => request.settings.follow_redirects = Some(false),
            "follow-redirects" => request.settings.follow_redirects = Some(true),
            "max-redirects" => request.settings.max_redirects = value.parse().ok(),
            "insecure" => request.settings.verify_tls = Some(false),
            "verify-tls" => request.settings.verify_tls = Some(true),
            "body" => body_kind = Some(value.to_ascii_lowercase()),
            "disabled-param" => {
                if let Some(row) = indexed_row(&value, '=') {
                    disabled_params.push(row);
                }
            }
            "disabled-header" => {
                if let Some(row) = indexed_row(&value, ':') {
                    disabled_headers.push(row);
                }
            }
            "disabled-form" => {
                if let Some(row) = indexed_row(&value, '=') {
                    disabled_form.push(row);
                }
            }
            "disabled-var" => {
                if let Some((name, value)) = value.split_once('=') {
                    let mut variable = Variable::new(name.trim(), value.trim());
                    variable.enabled = false;
                    request.variables.push(variable);
                }
            }
            "param-doc" => {
                if let Some((name, text)) = value.split_once(':') {
                    param_docs.push((name.trim().to_string(), text.trim().to_string()));
                }
            }
            "header-doc" => {
                if let Some((name, text)) = value.split_once(':') {
                    header_docs.push((name.trim().to_string(), text.trim().to_string()));
                }
            }
            _ => request.extra_directives.push((key, value)),
        }
    }

    request.id = id.unwrap_or_else(|| RequestId::derived(relative_path, position));
    if request.name.is_empty() {
        request.name = default_name(&request.method, &request.url);
    }
    request.auth = build_auth(auth_kind.as_deref(), &auth_fields);

    insert_rows(&mut request.headers, disabled_headers);
    apply_docs(&mut request.headers, header_docs);

    let mut params = query::parse_query(query::split_url(&request.url).1);
    insert_rows(&mut params, disabled_params);
    apply_docs(&mut params, param_docs);
    request.params = params;

    request.body = parse_body(&body_text, body_kind.as_deref(), &request, disabled_form);
    Block::Request(Box::new(request))
}

fn comment_text(trimmed: &str) -> Option<&str> {
    if trimmed.starts_with("###") {
        return None;
    }
    trimmed.strip_prefix('#').or_else(|| trimmed.strip_prefix("//")).map(str::trim)
}

fn is_variable_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Reads a `{% ... %}` script that starts on line `at`; `rest` is that line
/// after the opening marker. Returns the script and the next line index.
fn read_script(lines: &[&str], at: usize, rest: &str) -> (String, usize) {
    if let Some(inline) = rest.trim().strip_suffix("%}") {
        return (inline.trim().to_string(), at + 1);
    }
    let mut script = Vec::new();
    if !rest.trim().is_empty() {
        script.push(rest.trim_start().to_string());
    }
    let mut i = at + 1;
    while i < lines.len() {
        let line = lines[i];
        if line.trim() == "%}" {
            return (script.join("\n"), i + 1);
        }
        if let Some(last) = line.trim_end().strip_suffix("%}") {
            script.push(last.to_string());
            return (script.join("\n"), i + 1);
        }
        script.push(line.to_string());
        i += 1;
    }
    (script.join("\n"), i)
}

fn split_request_line(line: &str) -> (String, String) {
    let line = line.trim();
    // `METHOD target [HTTP/x]`; a line that is only a target means GET.
    let (first, rest) = match line.split_once(char::is_whitespace) {
        Some((first, rest)) => (first, rest.trim()),
        None => return ("GET".into(), line.to_string()),
    };
    let looks_like_method =
        first.chars().all(|c| c.is_ascii_alphabetic()) && !first.contains("://");
    if !looks_like_method {
        return ("GET".into(), strip_http_version(line).to_string());
    }
    (first.to_string(), strip_http_version(rest).to_string())
}

fn strip_http_version(target: &str) -> &str {
    match target.rsplit_once(char::is_whitespace) {
        Some((url, version)) if version.starts_with("HTTP/") => url.trim_end(),
        _ => target,
    }
}

fn default_name(method: &Method, url: &str) -> String {
    let (base, _, _) = query::split_url(url);
    let path = base.split("://").last().unwrap_or(base);
    let path = path.split_once('/').map(|(_, p)| p).unwrap_or("");
    if path.is_empty() { format!("{method} request") } else { format!("{method} /{path}") }
}

/// `2: key=value` (or `key=value`, appended at the end).
fn indexed_row(value: &str, separator: char) -> Option<(usize, KeyValue)> {
    let (index, rest) = match value.split_once(':') {
        Some((index, rest)) if index.trim().parse::<usize>().is_ok() => {
            (index.trim().parse().unwrap_or(usize::MAX), rest.trim())
        }
        _ => (usize::MAX, value.trim()),
    };
    if rest.is_empty() {
        return None;
    }
    let (key, value) = match rest.split_once(separator) {
        Some((key, value)) => (key.trim(), value.trim()),
        None => (rest, ""),
    };
    Some((index, KeyValue::disabled(key, value)))
}

fn insert_rows(rows: &mut Vec<KeyValue>, mut disabled: Vec<(usize, KeyValue)>) {
    disabled.sort_by_key(|(index, _)| *index);
    for (index, row) in disabled {
        let at = index.min(rows.len());
        rows.insert(at, row);
    }
}

fn apply_docs(rows: &mut [KeyValue], docs: Vec<(String, String)>) {
    for (name, text) in docs {
        if let Some(row) = rows.iter_mut().find(|r| r.key == name && r.description.is_empty()) {
            row.description = text;
        }
    }
}

fn build_auth(kind: Option<&str>, fields: &[(String, String)]) -> Auth {
    let field = |name: &str| {
        fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_default()
    };
    match kind {
        None | Some("inherit") => Auth::Inherit,
        Some("none") => Auth::None,
        Some("bearer") => Auth::Bearer { token: field("auth-token") },
        Some("basic") => {
            Auth::Basic { username: field("auth-username"), password: field("auth-password") }
        }
        Some("apikey") => Auth::ApiKey {
            key: field("auth-key"),
            value: field("auth-value"),
            placement: if field("auth-in") == "query" {
                ApiKeyPlacement::Query
            } else {
                ApiKeyPlacement::Header
            },
        },
        Some(_) => Auth::Inherit,
    }
}

fn parse_body(
    text: &str,
    declared: Option<&str>,
    request: &RequestDefinition,
    disabled_form: Vec<(usize, KeyValue)>,
) -> Body {
    let content_type = request.header("content-type").unwrap_or("").to_string();
    let mime = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();

    let kind = declared.map(str::to_string).unwrap_or_else(|| {
        if text.is_empty() && disabled_form.is_empty() {
            "none".into()
        } else if text.starts_with("< ") && !text.contains('\n') {
            "binary".into()
        } else if mime == "application/x-www-form-urlencoded" {
            "form".into()
        } else if mime == "multipart/form-data" {
            "multipart".into()
        } else if let Some(kind) = RawKind::from_content_type(&content_type) {
            raw_kind_name(kind).into()
        } else if text.trim_start().starts_with(['{', '[']) {
            "json".into()
        } else {
            "text".into()
        }
    });

    match kind.as_str() {
        "none" => Body::None,
        "binary" => Body::Binary { path: text.trim().trim_start_matches('<').trim().to_string() },
        "form" => {
            let joined: String = text.lines().map(str::trim).collect();
            let mut fields = query::parse_query(&joined);
            insert_rows(&mut fields, disabled_form);
            Body::Form { fields }
        }
        "multipart" => Body::Multipart { fields: parse_multipart(text, &content_type) },
        "json" => Body::Raw { kind: RawKind::Json, content: text.to_string() },
        "xml" => Body::Raw { kind: RawKind::Xml, content: text.to_string() },
        "javascript" => Body::Raw { kind: RawKind::JavaScript, content: text.to_string() },
        "html" => Body::Raw { kind: RawKind::Html, content: text.to_string() },
        _ => Body::Raw { kind: RawKind::Text, content: text.to_string() },
    }
}

fn raw_kind_name(kind: RawKind) -> &'static str {
    match kind {
        RawKind::Json => "json",
        RawKind::Xml => "xml",
        RawKind::Text => "text",
        RawKind::JavaScript => "javascript",
        RawKind::Html => "html",
    }
}

fn boundary_of(content_type: &str) -> Option<String> {
    content_type.split(';').skip(1).find_map(|part| {
        let (key, value) = part.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("boundary")
            .then(|| value.trim().trim_matches('"').to_string())
    })
}

fn parse_multipart(text: &str, content_type: &str) -> Vec<MultipartField> {
    let boundary = boundary_of(content_type).unwrap_or_else(|| BOUNDARY.to_string());
    let delimiter = format!("--{boundary}");
    let mut fields = Vec::new();
    let mut part: Option<Vec<&str>> = None;
    let mut flush = |lines: Vec<&str>| {
        let mut name = String::new();
        let mut filename = None;
        let mut part_type = None;
        let mut enabled = true;
        let mut i = 0;
        while i < lines.len() && !lines[i].trim().is_empty() {
            let line = lines[i];
            if let Some(comment) = comment_text(line.trim()) {
                if comment == "@disabled" {
                    enabled = false;
                }
            } else if let Some((key, value)) = line.split_once(':') {
                if key.trim().eq_ignore_ascii_case("content-disposition") {
                    for attribute in value.split(';') {
                        if let Some((k, v)) = attribute.split_once('=') {
                            let v = v.trim().trim_matches('"').to_string();
                            match k.trim() {
                                "name" => name = v,
                                "filename" => filename = Some(v),
                                _ => {}
                            }
                        }
                    }
                } else if key.trim().eq_ignore_ascii_case("content-type") {
                    part_type = Some(value.trim().to_string());
                }
            }
            i += 1;
        }
        let mut content: Vec<&str> = lines[(i + 1).min(lines.len())..].to_vec();
        while content.last().is_some_and(|l| l.trim().is_empty()) {
            content.pop();
        }
        let single = content.len() == 1;
        let value = match content.first() {
            Some(first) if single && first.starts_with("< ") => {
                MultipartValue::File(first[2..].trim().to_string())
            }
            _ if filename.is_some() && content.is_empty() => {
                MultipartValue::File(filename.clone().unwrap_or_default())
            }
            _ => MultipartValue::Text(content.join("\n")),
        };
        if !name.is_empty() {
            fields.push(MultipartField { name, value, enabled, content_type: part_type });
        }
    };
    for line in text.lines() {
        let trimmed = line.trim_end();
        if trimmed == delimiter || trimmed == format!("{delimiter}--") {
            if let Some(lines) = part.take() {
                flush(lines);
            }
            if trimmed == delimiter {
                part = Some(Vec::new());
            }
        } else if let Some(lines) = part.as_mut() {
            lines.push(line);
        }
    }
    if let Some(lines) = part.take() {
        flush(lines);
    }
    fields
}

/// The request as the format can hold it: what [`parse`] returns for what
/// [`serialize`] writes. Saving normalizes first, so nothing changes silently.
pub fn normalize(request: &RequestDefinition) -> RequestDefinition {
    let mut out = request.clone();
    out.name = out.name.replace(['\n', '\r'], " ").trim().to_string();
    if out.name.is_empty() {
        out.name = default_name(&out.method, &out.url);
    }
    out.url = out.url.replace(['\n', '\r'], "").trim().to_string();
    out.headers.retain(|h| !h.key.trim().is_empty());
    for header in &mut out.headers {
        header.key = header.key.trim().to_string();
        header.value = header.value.replace(['\n', '\r'], " ").trim().to_string();
        header.description = header.description.replace(['\n', '\r'], " ").trim().to_string();
    }
    out.params.retain(|p| !(p.key.is_empty() && p.value.is_empty()));
    for param in &mut out.params {
        param.description = param.description.replace(['\n', '\r'], " ").trim().to_string();
    }
    out.variables.retain(|v| is_variable_name(v.name.trim()));
    for variable in &mut out.variables {
        variable.name = variable.name.trim().to_string();
        variable.value = variable.value.replace(['\n', '\r'], " ").trim().to_string();
    }
    out.body = match out.body {
        Body::Raw { kind, content } => {
            let content = content.replace("\r\n", "\n").trim_end_matches('\n').to_string();
            if content.is_empty() { Body::None } else { Body::Raw { kind, content } }
        }
        Body::Form { mut fields } => {
            fields.retain(|f| !(f.key.is_empty() && f.value.is_empty()));
            for field in &mut fields {
                field.description.clear();
            }
            if fields.is_empty() { Body::None } else { Body::Form { fields } }
        }
        Body::Multipart { mut fields } => {
            fields.retain(|f| !f.name.trim().is_empty());
            if fields.is_empty() { Body::None } else { Body::Multipart { fields } }
        }
        Body::Binary { path } => {
            let path = path.trim().to_string();
            if path.is_empty() { Body::None } else { Body::Binary { path } }
        }
        Body::None => Body::None,
    };
    out.pre_request_script = out.pre_request_script.replace("\r\n", "\n").trim().to_string();
    out.post_response_script = out.post_response_script.replace("\r\n", "\n").trim().to_string();
    // The enabled params are whatever the URL says.
    out.params = query::merge_params_from_url(&out.url, &out.params);
    out
}

/// Writes a file. The output depends only on the input: the same requests
/// always give the same bytes.
pub fn serialize(file: &HttpFile) -> String {
    let mut out = String::new();
    for line in &file.preamble {
        out.push_str(line.trim_end());
        out.push('\n');
    }
    for variable in file.variables.iter().filter(|v| v.enabled) {
        out.push_str(&format!("@{} = {}\n", variable.name, variable.value));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    for (index, request) in file.requests.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        write_request(&mut out, &normalize(request));
    }
    out
}

fn write_request(out: &mut String, request: &RequestDefinition) {
    out.push_str(&format!("### {}\n", request.name));
    for comment in &request.comments {
        out.push_str(comment.trim_end());
        out.push('\n');
    }
    out.push_str(&format!("# @id {}\n", request.id));

    match &request.auth {
        Auth::Inherit => {}
        Auth::None => out.push_str("# @auth none\n"),
        Auth::Bearer { token } => {
            out.push_str("# @auth bearer\n");
            out.push_str(&format!("# @auth-token {token}\n"));
        }
        Auth::Basic { username, password } => {
            out.push_str("# @auth basic\n");
            out.push_str(&format!("# @auth-username {username}\n"));
            out.push_str(&format!("# @auth-password {password}\n"));
        }
        Auth::ApiKey { key, value, placement } => {
            out.push_str("# @auth apikey\n");
            out.push_str(&format!("# @auth-key {key}\n"));
            out.push_str(&format!("# @auth-value {value}\n"));
            if *placement == ApiKeyPlacement::Query {
                out.push_str("# @auth-in query\n");
            }
        }
    }

    let settings: &RequestSettings = &request.settings;
    if let Some(timeout) = settings.timeout_ms {
        out.push_str(&format!("# @timeout {timeout}\n"));
    }
    match settings.follow_redirects {
        Some(false) => out.push_str("# @no-redirect\n"),
        Some(true) => out.push_str("# @follow-redirects\n"),
        None => {}
    }
    if let Some(max) = settings.max_redirects {
        out.push_str(&format!("# @max-redirects {max}\n"));
    }
    match settings.verify_tls {
        Some(false) => out.push_str("# @insecure\n"),
        Some(true) => out.push_str("# @verify-tls\n"),
        None => {}
    }

    // The body kind is written only when the headers would not imply it.
    let mut scratch = request.clone();
    scratch.body = Body::None;
    let body_text = body_text(&request.body);
    let inferred = parse_body(&body_text, None, &scratch, disabled_rows(&request.body));
    if inferred != request.body {
        out.push_str(&format!("# @body {}\n", body_kind_name(&request.body)));
    }

    for (index, param) in request.params.iter().enumerate().filter(|(_, p)| !p.enabled) {
        out.push_str(&format!("# @disabled-param {index}: {}={}\n", param.key, param.value));
    }
    for param in request.params.iter().filter(|p| !p.description.is_empty()) {
        out.push_str(&format!("# @param-doc {}: {}\n", param.key, param.description));
    }
    for (index, header) in request.headers.iter().enumerate().filter(|(_, h)| !h.enabled) {
        out.push_str(&format!("# @disabled-header {index}: {}: {}\n", header.key, header.value));
    }
    for header in request.headers.iter().filter(|h| !h.description.is_empty()) {
        out.push_str(&format!("# @header-doc {}: {}\n", header.key, header.description));
    }
    if let Body::Form { fields } = &request.body {
        for (index, field) in fields.iter().enumerate().filter(|(_, f)| !f.enabled) {
            out.push_str(&format!("# @disabled-form {index}: {}={}\n", field.key, field.value));
        }
    }
    for (key, value) in &request.extra_directives {
        if value.is_empty() {
            out.push_str(&format!("# @{key}\n"));
        } else {
            out.push_str(&format!("# @{key} {value}\n"));
        }
    }
    for variable in &request.variables {
        if variable.enabled {
            out.push_str(&format!("@{} = {}\n", variable.name, variable.value));
        } else {
            out.push_str(&format!("# @disabled-var {} = {}\n", variable.name, variable.value));
        }
    }
    if !request.pre_request_script.is_empty() {
        out.push_str("< {%\n");
        out.push_str(&request.pre_request_script);
        out.push_str("\n%}\n");
    }

    out.push_str(&format!("{} {}\n", request.method, request.url));
    for header in request.headers.iter().filter(|h| h.enabled) {
        out.push_str(&format!("{}: {}\n", header.key, header.value));
    }
    if !body_text.is_empty() {
        out.push('\n');
        out.push_str(&body_text);
        out.push('\n');
    }
    if !request.post_response_script.is_empty() {
        out.push_str("\n> {%\n");
        out.push_str(&request.post_response_script);
        out.push_str("\n%}\n");
    }
}

fn disabled_rows(body: &Body) -> Vec<(usize, KeyValue)> {
    match body {
        Body::Form { fields } => fields
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.enabled)
            .map(|(index, f)| (index, f.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

fn body_kind_name(body: &Body) -> &'static str {
    match body {
        Body::None => "none",
        Body::Raw { kind, .. } => raw_kind_name(*kind),
        Body::Form { .. } => "form",
        Body::Multipart { .. } => "multipart",
        Body::Binary { .. } => "binary",
    }
}

fn body_text(body: &Body) -> String {
    match body {
        Body::None => String::new(),
        Body::Raw { content, .. } => content.clone(),
        Body::Form { fields } => query::build_query(fields),
        Body::Binary { path } => format!("< {path}"),
        Body::Multipart { fields } => {
            let mut out = String::new();
            for field in fields {
                out.push_str(&format!("--{BOUNDARY}\n"));
                if !field.enabled {
                    out.push_str("# @disabled\n");
                }
                match &field.value {
                    MultipartValue::Text(text) => {
                        out.push_str(&format!(
                            "Content-Disposition: form-data; name=\"{}\"\n",
                            field.name
                        ));
                        if let Some(content_type) = &field.content_type {
                            out.push_str(&format!("Content-Type: {content_type}\n"));
                        }
                        out.push('\n');
                        out.push_str(text);
                        out.push('\n');
                    }
                    MultipartValue::File(path) => {
                        let filename = path.rsplit(['/', '\\']).next().unwrap_or(path);
                        out.push_str(&format!(
                            "Content-Disposition: form-data; name=\"{}\"; filename=\"{filename}\"\n",
                            field.name
                        ));
                        if let Some(content_type) = &field.content_type {
                            out.push_str(&format!("Content-Type: {content_type}\n"));
                        }
                        out.push_str(&format!("\n< {path}\n"));
                    }
                }
            }
            out.push_str(&format!("--{BOUNDARY}--"));
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(source: &str) -> RequestDefinition {
        let (file, problems) = parse(source, "collections/x.http");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(file.requests.len(), 1);
        file.requests.into_iter().next().expect("one request")
    }

    #[test]
    fn parses_the_documented_get_example() {
        let request = one(
            "### Get customers\nGET {{base_url}}/customers?page={{page}}\nAuthorization: Bearer {{token}}\nAccept: application/json\n",
        );
        assert_eq!(request.name, "Get customers");
        assert_eq!(request.method.as_str(), "GET");
        assert_eq!(request.url, "{{base_url}}/customers?page={{page}}");
        assert_eq!(request.params, vec![KeyValue::new("page", "{{page}}")]);
        assert_eq!(request.headers.len(), 2);
        assert_eq!(request.body, Body::None);
        assert_eq!(request.auth, Auth::Inherit);
    }

    #[test]
    fn parses_the_documented_post_example() {
        let request = one(
            "### Create customer\nPOST {{base_url}}/customers\nContent-Type: application/json\nAuthorization: Bearer {{token}}\n\n{\n    \"name\": \"Armando\",\n    \"country\": \"Argentina\"\n}\n",
        );
        assert_eq!(request.method.as_str(), "POST");
        match &request.body {
            Body::Raw { kind: RawKind::Json, content } => {
                assert!(content.starts_with("{\n    \"name\""));
                assert!(content.ends_with('}'));
            }
            other => panic!("unexpected body {other:?}"),
        }
    }

    #[test]
    fn ids_without_a_directive_are_stable() {
        let a = one("GET https://a.test/x\n");
        let b = one("GET https://a.test/x\n");
        assert_eq!(a.id, b.id);
        assert_eq!(a.name, "GET /x");
    }

    #[test]
    fn a_file_may_hold_several_requests_and_file_variables() {
        let source = "# Customers API\n@host = localhost\n\n### One\nGET http://{{host}}/1\n\n### Two\n@page = 2\nPOST http://{{host}}/2 HTTP/1.1\nContent-Type: text/plain\n\nhello\n";
        let (file, problems) = parse(source, "c.http");
        assert!(problems.is_empty());
        assert_eq!(file.preamble, vec!["# Customers API".to_string()]);
        assert_eq!(file.variables, vec![Variable::new("host", "localhost")]);
        assert_eq!(file.requests.len(), 2);
        assert_eq!(file.requests[1].url, "http://{{host}}/2");
        assert_eq!(file.requests[1].variables, vec![Variable::new("page", "2")]);
        assert_ne!(file.requests[0].id, file.requests[1].id);
    }

    #[test]
    fn everything_round_trips() {
        let mut request = RequestDefinition::new("Search");
        request.method = Method::post();
        request.comments = vec!["# Finds customers.".into()];
        request.headers = vec![
            KeyValue::new("Accept", "application/json"),
            KeyValue::disabled("X-Debug", "1"),
            KeyValue { description: "tenant".into(), ..KeyValue::new("X-Tenant", "{{tenant}}") },
        ];
        request.set_url("https://a.test/s?tag=a&tag=b&q=hello%20world");
        let mut params = request.params.clone();
        params.insert(1, KeyValue::disabled("limit", "10"));
        params[0].description = "repeatable".into();
        request.set_params(params);
        request.auth = Auth::ApiKey {
            key: "X-API-Key".into(),
            value: "{{secret:api_key}}".into(),
            placement: ApiKeyPlacement::Query,
        };
        request.settings = RequestSettings {
            timeout_ms: Some(5000),
            follow_redirects: Some(false),
            max_redirects: Some(3),
            verify_tls: Some(false),
        };
        request.variables = vec![Variable::new("tenant", "acme"), {
            let mut v = Variable::new("old", "1");
            v.enabled = false;
            v
        }];
        request.body = Body::Raw { kind: RawKind::Json, content: "{\n  \"a\": 1\n}".into() };
        request.pre_request_script = "relay.variables.set(\"x\", 1);".into();
        request.post_response_script = "relay.test(\"ok\", () => {});\n// done".into();
        request.extra_directives = vec![("no-log".into(), String::new())];

        let text = serialize(&HttpFile { requests: vec![request.clone()], ..Default::default() });
        let (file, problems) = parse(&text, "x.http");
        assert!(problems.is_empty(), "{problems:?}\n{text}");
        assert_eq!(file.requests[0], normalize(&request), "{text}");
        // Deterministic: writing what was read gives the same bytes.
        assert_eq!(serialize(&file), text);
    }

    #[test]
    fn body_kinds_round_trip() {
        let bodies = vec![
            Body::None,
            Body::Raw { kind: RawKind::Text, content: "plain\n\ntext".into() },
            Body::Raw { kind: RawKind::Xml, content: "<a/>".into() },
            Body::Raw { kind: RawKind::Html, content: "<p>x</p>".into() },
            Body::Raw { kind: RawKind::JavaScript, content: "let a = 1;".into() },
            Body::Raw { kind: RawKind::Text, content: "{not json but text}".into() },
            Body::Form {
                fields: vec![
                    KeyValue::new("a", "1"),
                    KeyValue::disabled("b", "2"),
                    KeyValue::new("c", "x y"),
                ],
            },
            Body::Binary { path: "./payload.bin".into() },
            Body::Multipart {
                fields: vec![
                    MultipartField {
                        name: "title".into(),
                        value: MultipartValue::Text("hello".into()),
                        enabled: true,
                        content_type: None,
                    },
                    MultipartField {
                        name: "file".into(),
                        value: MultipartValue::File("./data/a.json".into()),
                        enabled: false,
                        content_type: Some("application/json".into()),
                    },
                ],
            },
        ];
        for body in bodies {
            let mut request = RequestDefinition::new("Body");
            request.method = Method::post();
            request.url = "https://a.test/".into();
            request.body = body.clone();
            let text =
                serialize(&HttpFile { requests: vec![request.clone()], ..Default::default() });
            let (file, problems) = parse(&text, "x.http");
            assert!(problems.is_empty(), "{problems:?}");
            assert_eq!(file.requests[0].body, body, "{text}");
        }
    }

    #[test]
    fn content_type_headers_select_the_body_kind_without_a_directive() {
        let mut request = RequestDefinition::new("Typed");
        request.method = Method::post();
        request.url = "https://a.test/".into();
        request.headers = vec![KeyValue::new("Content-Type", "application/json")];
        request.body = Body::Raw { kind: RawKind::Json, content: "[1]".into() };
        let text = serialize(&HttpFile { requests: vec![request], ..Default::default() });
        assert!(!text.contains("@body"), "{text}");
    }

    #[test]
    fn invalid_input_is_reported_not_guessed() {
        let (file, problems) = parse(
            "### Broken\nGET https://a.test\nnot a header\n\n### Empty\n# only a comment\n",
            "x.http",
        );
        assert_eq!(file.requests.len(), 1);
        assert_eq!(problems.len(), 2);
        assert_eq!(problems[0].line, 3);

        let (file, problems) = parse("", "x.http");
        assert!(file.requests.is_empty() && problems.is_empty());

        let (file, _) = parse("\u{feff}GET https://a.test\r\nAccept: */*\r\n\r\n", "x.http");
        assert_eq!(file.requests[0].headers[0].value, "*/*");
    }

    #[test]
    fn multi_line_queries_and_bare_urls_are_understood() {
        let request = one("GET https://a.test/s\n    ?a=1\n    &b=2\nAccept: */*\n");
        assert_eq!(request.url, "https://a.test/s?a=1&b=2");
        let request = one("https://a.test/only-url\n");
        assert_eq!(request.method.as_str(), "GET");
    }

    #[test]
    fn foreign_multipart_bodies_are_read() {
        let request = one(
            "POST https://a.test/upload\nContent-Type: multipart/form-data; boundary=WebAppBoundary\n\n--WebAppBoundary\nContent-Disposition: form-data; name=\"field\"\n\nvalue\n--WebAppBoundary\nContent-Disposition: form-data; name=\"file\"; filename=\"a.json\"\nContent-Type: application/json\n\n< ./a.json\n--WebAppBoundary--\n",
        );
        match request.body {
            Body::Multipart { fields } => {
                assert_eq!(fields.len(), 2);
                assert_eq!(fields[0].value, MultipartValue::Text("value".into()));
                assert_eq!(fields[1].value, MultipartValue::File("./a.json".into()));
                assert_eq!(fields[1].content_type.as_deref(), Some("application/json"));
            }
            other => panic!("unexpected body {other:?}"),
        }
    }
}
