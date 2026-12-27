use serde::{Deserialize, Serialize};

use crate::{Auth, RequestId, Variable};

/// An HTTP method token. Stored uppercase; custom methods are allowed.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Method(String);

impl Method {
    pub const STANDARD: [&'static str; 7] =
        ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

    /// Accepts any RFC 9110 token; returns `None` for anything else.
    pub fn new(token: &str) -> Option<Self> {
        let token = token.trim();
        let valid = !token.is_empty()
            && token.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
        valid.then(|| Self(token.to_ascii_uppercase()))
    }

    pub fn get() -> Self {
        Self("GET".into())
    }

    pub fn post() -> Self {
        Self("POST".into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether requests with this method usually carry a body.
    pub fn usually_has_body(&self) -> bool {
        matches!(self.0.as_str(), "POST" | "PUT" | "PATCH")
    }
}

impl Default for Method {
    fn default() -> Self {
        Self::get()
    }
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A row of a params, headers or form table.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValue {
    pub key: String,
    pub value: String,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

fn enabled_default() -> bool {
    true
}

impl KeyValue {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self { key: key.into(), value: value.into(), enabled: true, description: String::new() }
    }

    pub fn disabled(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self { enabled: false, ..Self::new(key, value) }
    }

    pub fn is_blank(&self) -> bool {
        self.key.is_empty() && self.value.is_empty() && self.description.is_empty()
    }
}

/// The flavor of a text body; it selects the default `Content-Type` and the
/// editor's language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RawKind {
    Json,
    Xml,
    Text,
    JavaScript,
    Html,
}

impl RawKind {
    pub const ALL: [RawKind; 5] =
        [RawKind::Json, RawKind::Xml, RawKind::Text, RawKind::JavaScript, RawKind::Html];

    pub fn content_type(self) -> &'static str {
        match self {
            RawKind::Json => "application/json",
            RawKind::Xml => "application/xml",
            RawKind::Text => "text/plain",
            RawKind::JavaScript => "application/javascript",
            RawKind::Html => "text/html",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RawKind::Json => "JSON",
            RawKind::Xml => "XML",
            RawKind::Text => "Text",
            RawKind::JavaScript => "JavaScript",
            RawKind::Html => "HTML",
        }
    }

    /// The kind a `Content-Type` value implies, if it is a text kind.
    pub fn from_content_type(value: &str) -> Option<Self> {
        let mime = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if mime == "application/json" || mime.ends_with("+json") {
            Some(RawKind::Json)
        } else if mime == "application/xml" || mime == "text/xml" || mime.ends_with("+xml") {
            Some(RawKind::Xml)
        } else if mime == "text/html" {
            Some(RawKind::Html)
        } else if mime == "application/javascript" || mime == "text/javascript" {
            Some(RawKind::JavaScript)
        } else if mime.starts_with("text/") {
            Some(RawKind::Text)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MultipartValue {
    Text(String),
    /// A file path, relative to the request file or absolute.
    File(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultipartField {
    pub name: String,
    pub value: MultipartValue,
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Body {
    #[default]
    None,
    Raw {
        kind: RawKind,
        content: String,
    },
    /// `application/x-www-form-urlencoded`.
    Form {
        fields: Vec<KeyValue>,
    },
    Multipart {
        fields: Vec<MultipartField>,
    },
    /// A file sent as is; the path is relative to the request file or absolute.
    Binary {
        path: String,
    },
}

impl Body {
    pub fn is_none(&self) -> bool {
        matches!(self, Body::None)
    }

    /// The `Content-Type` Relay adds when the request sets none.
    pub fn default_content_type(&self) -> Option<&'static str> {
        match self {
            Body::None | Body::Multipart { .. } => None,
            Body::Raw { kind, .. } => Some(kind.content_type()),
            Body::Form { .. } => Some("application/x-www-form-urlencoded"),
            Body::Binary { .. } => Some("application/octet-stream"),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Body::None => "None",
            Body::Raw { kind, .. } => kind.label(),
            Body::Form { .. } => "Form URL Encoded",
            Body::Multipart { .. } => "Multipart",
            Body::Binary { .. } => "Binary",
        }
    }
}

/// Per-request overrides of the engine defaults. `None` inherits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_redirects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_redirects: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_tls: Option<bool>,
}

impl RequestSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A request as the user wrote it: templates unresolved, auth possibly
/// inherited. This is what a `.http` file stores.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestDefinition {
    pub id: RequestId,
    pub name: String,
    pub method: Method,
    /// The URL template including the query string of the enabled params.
    pub url: String,
    /// Every params row. The enabled rows always mirror the query of `url`;
    /// see [`crate::query`].
    #[serde(default)]
    pub params: Vec<KeyValue>,
    #[serde(default)]
    pub headers: Vec<KeyValue>,
    #[serde(default)]
    pub body: Body,
    #[serde(default)]
    pub auth: Auth,
    #[serde(default)]
    pub settings: RequestSettings,
    /// Request-scoped variables (`@name = value` lines in the file).
    #[serde(default)]
    pub variables: Vec<Variable>,
    /// Stored and shown, never run by this version.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pre_request_script: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub post_response_script: String,
    /// Comment lines kept verbatim in front of the request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<String>,
    /// `# @key value` lines Relay does not understand, kept verbatim.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_directives: Vec<(String, String)>,
}

impl RequestDefinition {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: RequestId::new(),
            name: name.into(),
            method: Method::get(),
            url: String::new(),
            params: Vec::new(),
            headers: Vec::new(),
            body: Body::None,
            auth: Auth::Inherit,
            settings: RequestSettings::default(),
            variables: Vec::new(),
            pre_request_script: String::new(),
            post_response_script: String::new(),
            comments: Vec::new(),
            extra_directives: Vec::new(),
        }
    }

    /// The first enabled header with this name, case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|h| h.enabled && h.key.eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    }

    /// Sets the URL and re-derives the params rows from its query.
    pub fn set_url(&mut self, url: impl Into<String>) {
        self.url = url.into();
        self.params = crate::query::merge_params_from_url(&self.url, &self.params);
    }

    /// Replaces the params rows and rewrites the query of the URL to match.
    pub fn set_params(&mut self, params: Vec<KeyValue>) {
        self.url = crate::query::url_with_params(&self.url, &params);
        self.params = params;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_accepts_tokens_only() {
        assert_eq!(Method::new("get").map(|m| m.to_string()), Some("GET".into()));
        assert_eq!(Method::new("PURGE").map(|m| m.to_string()), Some("PURGE".into()));
        assert!(Method::new("GE T").is_none());
        assert!(Method::new("").is_none());
    }

    #[test]
    fn raw_kind_is_inferred_from_content_type() {
        assert_eq!(
            RawKind::from_content_type("application/json; charset=utf-8"),
            Some(RawKind::Json)
        );
        assert_eq!(RawKind::from_content_type("application/problem+json"), Some(RawKind::Json));
        assert_eq!(RawKind::from_content_type("text/xml"), Some(RawKind::Xml));
        assert_eq!(RawKind::from_content_type("text/csv"), Some(RawKind::Text));
        assert_eq!(RawKind::from_content_type("image/png"), None);
    }
}
