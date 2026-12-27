//! Keeps a URL template's query string and the params table in step.
//!
//! Text is handled raw: nothing is decoded or re-encoded here, so `{{vars}}`,
//! repeated keys and whatever encoding the user typed all survive a round
//! trip. Encoding of characters that are not valid in a URL happens once, when
//! the request is sent.

use crate::KeyValue;

/// Splits `url` into (everything before `?`, query without `?`, fragment with `#`).
pub fn split_url(url: &str) -> (&str, &str, &str) {
    // A `?` or `#` inside `{{...}}` belongs to the template, not the URL.
    let mut depth = 0usize;
    let mut query_start = None;
    let mut fragment_start = None;
    let bytes = url.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' && bytes.get(i + 1) == Some(&b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'}' && bytes.get(i + 1) == Some(&b'}') && depth > 0 {
            depth -= 1;
            i += 2;
            continue;
        }
        if depth == 0 {
            if bytes[i] == b'?' && query_start.is_none() {
                query_start = Some(i);
            } else if bytes[i] == b'#' {
                fragment_start = Some(i);
                break;
            }
        }
        i += 1;
    }
    let end = fragment_start.unwrap_or(url.len());
    let fragment = &url[end..];
    match query_start {
        Some(q) => (&url[..q], &url[q + 1..end], fragment),
        None => (&url[..end], "", fragment),
    }
}

/// The enabled rows a query string describes, in order, duplicates kept.
pub fn parse_query(query: &str) -> Vec<KeyValue> {
    split_pairs(query)
        .into_iter()
        .map(|pair| match split_once_outside_template(pair, b'=') {
            Some((key, value)) => KeyValue::new(key, value),
            None => KeyValue::new(pair, ""),
        })
        .collect()
}

/// The query string of the enabled, non-blank rows.
pub fn build_query(params: &[KeyValue]) -> String {
    let mut out = String::new();
    for param in params.iter().filter(|p| p.enabled && !(p.key.is_empty() && p.value.is_empty())) {
        if !out.is_empty() {
            out.push('&');
        }
        out.push_str(&param.key);
        if !param.value.is_empty() {
            out.push('=');
            out.push_str(&param.value);
        }
    }
    out
}

/// `url` with its query replaced by the enabled rows of `params`.
pub fn url_with_params(url: &str, params: &[KeyValue]) -> String {
    let (base, _, fragment) = split_url(url);
    let query = build_query(params);
    if query.is_empty() { format!("{base}{fragment}") } else { format!("{base}?{query}{fragment}") }
}

/// The params table after the URL was edited by hand: enabled rows follow the
/// URL's query, disabled rows stay where they were, and descriptions follow
/// their key.
pub fn merge_params_from_url(url: &str, previous: &[KeyValue]) -> Vec<KeyValue> {
    let (_, query, _) = split_url(url);
    let mut fresh = parse_query(query).into_iter();
    let mut old_enabled: Vec<&KeyValue> = previous.iter().filter(|p| p.enabled).collect();
    let mut take_description = |key: &str| -> String {
        match old_enabled.iter().position(|p| p.key == key) {
            Some(index) => old_enabled.remove(index).description.clone(),
            None => String::new(),
        }
    };

    let mut merged = Vec::new();
    // Walk the old table so disabled rows keep their relative position.
    for row in previous {
        if row.enabled {
            if let Some(mut next) = fresh.next() {
                next.description = take_description(&next.key);
                merged.push(next);
            }
        } else {
            merged.push(row.clone());
        }
    }
    for mut next in fresh {
        next.description = take_description(&next.key);
        merged.push(next);
    }
    merged
}

fn split_pairs(query: &str) -> Vec<&str> {
    let mut pairs = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let bytes = query.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' && bytes.get(i + 1) == Some(&b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'}' && bytes.get(i + 1) == Some(&b'}') && depth > 0 {
            depth -= 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'&' && depth == 0 {
            if i > start {
                pairs.push(&query[start..i]);
            }
            start = i + 1;
        }
        i += 1;
    }
    if start < query.len() {
        pairs.push(&query[start..]);
    }
    pairs
}

fn split_once_outside_template(text: &str, separator: u8) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' && bytes.get(i + 1) == Some(&b'{') {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'}' && bytes.get(i + 1) == Some(&b'}') && depth > 0 {
            depth -= 1;
            i += 2;
            continue;
        }
        if bytes[i] == separator && depth == 0 {
            return Some((&text[..i], &text[i + 1..]));
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_base_query_and_fragment() {
        assert_eq!(
            split_url("https://a.test/x?b=1&c=2#top"),
            ("https://a.test/x", "b=1&c=2", "#top")
        );
        assert_eq!(split_url("{{base_url}}/x"), ("{{base_url}}/x", "", ""));
        assert_eq!(split_url("{{a?b}}/x?y=1"), ("{{a?b}}/x", "y=1", ""));
    }

    #[test]
    fn repeated_keys_and_encoding_survive_a_round_trip() {
        let url = "https://a.test/s?tag=a&tag=b&q=hello%20world&flag&v={{page}}";
        let params = parse_query(split_url(url).1);
        assert_eq!(params.len(), 5);
        assert_eq!(params[0], KeyValue::new("tag", "a"));
        assert_eq!(params[1], KeyValue::new("tag", "b"));
        assert_eq!(params[2].value, "hello%20world");
        assert_eq!(params[3], KeyValue::new("flag", ""));
        assert_eq!(url_with_params(url, &params), url);
    }

    #[test]
    fn disabled_rows_are_left_out_of_the_url_and_keep_their_place() {
        let params =
            vec![KeyValue::new("a", "1"), KeyValue::disabled("b", "2"), KeyValue::new("c", "3")];
        let url = url_with_params("https://a.test/x#f", &params);
        assert_eq!(url, "https://a.test/x?a=1&c=3#f");

        let merged = merge_params_from_url("https://a.test/x?a=9&c=3&d=4#f", &params);
        let keys: Vec<_> =
            merged.iter().map(|p| (p.key.as_str(), p.value.as_str(), p.enabled)).collect();
        assert_eq!(
            keys,
            vec![("a", "9", true), ("b", "2", false), ("c", "3", true), ("d", "4", true)]
        );
    }

    #[test]
    fn descriptions_follow_their_key_when_the_url_changes() {
        let mut page = KeyValue::new("page", "1");
        page.description = "1-based".into();
        let merged = merge_params_from_url("https://a.test/?size=10&page=2", &[page]);
        assert_eq!(merged[0].key, "size");
        assert_eq!(merged[0].description, "");
        assert_eq!(merged[1].description, "1-based");
    }

    #[test]
    fn removing_every_param_removes_the_question_mark() {
        assert_eq!(url_with_params("https://a.test/x?a=1", &[]), "https://a.test/x");
    }
}
