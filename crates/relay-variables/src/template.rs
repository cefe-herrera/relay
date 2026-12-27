use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SegmentKind {
    Text,
    /// `{{name}}`.
    Variable(String),
    /// `{{secret:name}}`.
    Secret(String),
    /// `{{$name}}`.
    Dynamic(String),
    /// `{{` with no closing `}}`; runs to the end of the text.
    Unclosed,
}

/// A piece of a template. `range` covers the braces too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub range: Range<usize>,
    pub kind: SegmentKind,
}

/// Splits a template into text and references. Used for resolution, syntax
/// coloring and completion alike, so they always agree.
pub fn tokenize(template: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut text_start = 0;
    let mut cursor = 0;
    while let Some(open) = template[cursor..].find("{{").map(|i| i + cursor) {
        let Some(close) = template[open + 2..].find("}}").map(|i| i + open + 2) else {
            if open > text_start {
                segments.push(Segment { range: text_start..open, kind: SegmentKind::Text });
            }
            segments.push(Segment { range: open..template.len(), kind: SegmentKind::Unclosed });
            return segments;
        };
        let inner = template[open + 2..close].trim();
        // An empty or multi-line reference is not one: `{{}}` in a JSON body
        // stays text.
        let kind = if inner.is_empty() || inner.contains('\n') || inner.contains('{') {
            None
        } else if let Some(name) = inner.strip_prefix('$') {
            Some(SegmentKind::Dynamic(name.trim().to_string()))
        } else if let Some(name) = inner.strip_prefix("secret:") {
            Some(SegmentKind::Secret(name.trim().to_string()))
        } else {
            Some(SegmentKind::Variable(inner.to_string()))
        };
        match kind {
            Some(kind) => {
                if open > text_start {
                    segments.push(Segment { range: text_start..open, kind: SegmentKind::Text });
                }
                segments.push(Segment { range: open..close + 2, kind });
                text_start = close + 2;
                cursor = close + 2;
            }
            None => cursor = open + 2,
        }
    }
    if text_start < template.len() {
        segments.push(Segment { range: text_start..template.len(), kind: SegmentKind::Text });
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_text_and_references() {
        let segments = tokenize("a{{x}}b{{ secret:pw }}{{$uuid}}");
        let kinds: Vec<_> = segments.into_iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![
                SegmentKind::Text,
                SegmentKind::Variable("x".into()),
                SegmentKind::Text,
                SegmentKind::Secret("pw".into()),
                SegmentKind::Dynamic("uuid".into()),
            ]
        );
    }

    #[test]
    fn json_braces_are_not_references() {
        let template = "{\"a\": {{}}, \"b\": {\"c\": {}}}";
        let segments = tokenize(template);
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].kind, SegmentKind::Text);
        assert_eq!(segments[0].range, 0..template.len());
    }

    #[test]
    fn ranges_cover_the_whole_template() {
        let template = "x{{a}}y{{b";
        let segments = tokenize(template);
        assert_eq!(segments.first().map(|s| s.range.start), Some(0));
        assert_eq!(segments.last().map(|s| s.range.end), Some(template.len()));
        for pair in segments.windows(2) {
            assert_eq!(pair[0].range.end, pair[1].range.start);
        }
    }
}
