//! Global search across a workspace's requests.

use relay_domain::{Body, Folder, RequestId, Workspace};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Url,
    Header,
    Body,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Field::Name => "Name",
            Field::Url => "URL",
            Field::Header => "Header",
            Field::Body => "Body",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub request: RequestId,
    pub name: String,
    pub method: String,
    /// `collection / folder`.
    pub location: String,
    pub field: Field,
    /// The matching line, trimmed, with the match inside.
    pub excerpt: String,
}

fn excerpt(text: &str, needle: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let at = lower.find(needle)?;
    // Byte offsets of the lowered text can differ from the original's; cut by
    // line, which is offset-safe.
    let line_index = lower[..at].matches('\n').count();
    let line = text.lines().nth(line_index).unwrap_or(text).trim();
    let shown: String = line.chars().take(160).collect();
    Some(shown)
}

/// Requests whose name, URL, headers or body contain `query`
/// (case-insensitive), at most `limit` hits, one per request and field.
pub fn search(workspace: &Workspace, query: &str, limit: usize) -> Vec<Hit> {
    let needle = query.trim().to_lowercase();
    let mut hits = Vec::new();
    if needle.is_empty() {
        return hits;
    }
    workspace.tree.walk_requests(&mut |entry, trail: &[&Folder]| {
        if hits.len() >= limit {
            return;
        }
        let request = &entry.definition;
        let location =
            trail.iter().skip(1).map(|f| f.name.as_str()).collect::<Vec<_>>().join(" / ");
        let mut push = |field: Field, text: Option<String>| {
            if let Some(text) = text
                && hits.len() < limit
            {
                hits.push(Hit {
                    request: request.id,
                    name: request.name.clone(),
                    method: request.method.to_string(),
                    location: location.clone(),
                    field,
                    excerpt: text,
                });
            }
        };
        push(Field::Name, excerpt(&request.name, &needle));
        push(Field::Url, excerpt(&request.url, &needle));
        let headers: String =
            request.headers.iter().map(|h| format!("{}: {}\n", h.key, h.value)).collect();
        push(Field::Header, excerpt(&headers, &needle));
        let body = match &request.body {
            Body::Raw { content, .. } => content.clone(),
            Body::Form { fields } => {
                fields.iter().map(|f| format!("{}={}\n", f.key, f.value)).collect()
            }
            Body::Multipart { fields } => fields.iter().map(|f| format!("{}\n", f.name)).collect(),
            Body::Binary { path } => path.clone(),
            Body::None => String::new(),
        };
        push(Field::Body, excerpt(&body, &needle));
    });
    hits
}
