//! Syntax highlighting for the code editors.
//!
//! Small hand-written lexers: the languages a request body is written in do
//! not need a parser generator, and lexing a whole body is far cheaper than a
//! frame. Above [`MAX_HIGHLIGHT_BYTES`] text is shown plain.

use std::ops::Range;
use std::rc::Rc;

use gpui::{Context, HighlightStyle, SharedString, Window};
use gpui_base::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope,
};
use relay_ui::{ColorExt, Palette};

pub const MAX_HIGHLIGHT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Key,
    String,
    Number,
    Keyword,
    Punctuation,
    Comment,
    Variable,
    Tag,
}

pub type Span = (Range<usize>, Token);

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

/// The end of a quoted string that starts at `start` (on the quote).
fn string_end(bytes: &[u8], start: usize, multiline: bool) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'\n' if !multiline => return i,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn number_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'+' | b'-' | b'_'))
    {
        // A sign belongs to the number only right after an exponent.
        if matches!(bytes[i], b'+' | b'-') && i > start && !matches!(bytes[i - 1], b'e' | b'E') {
            break;
        }
        i += 1;
    }
    i
}

pub fn lex_json(text: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let end = string_end(bytes, i, false);
                // A string followed by a colon is a key.
                let mut after = end;
                while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                    after += 1;
                }
                let token =
                    if bytes.get(after) == Some(&b':') { Token::Key } else { Token::String };
                spans.push((i..end, token));
                i = end;
            }
            b'-' | b'0'..=b'9' => {
                let end = number_end(bytes, i + 1).max(i + 1);
                spans.push((i..end, Token::Number));
                i = end;
            }
            b'{' | b'}' | b'[' | b']' | b':' | b',' => {
                spans.push((i..i + 1, Token::Punctuation));
                i += 1;
            }
            c if c.is_ascii_alphabetic() => {
                let mut end = i;
                while end < bytes.len() && is_ident(bytes[end]) {
                    end += 1;
                }
                if matches!(&text[i..end], "true" | "false" | "null") {
                    spans.push((i..end, Token::Keyword));
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    spans
}

const JS_KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
];

pub fn lex_javascript(text: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                let end = text[i..].find('\n').map_or(bytes.len(), |n| i + n);
                spans.push((i..end, Token::Comment));
                i = end;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = text[i + 2..].find("*/").map_or(bytes.len(), |n| i + 2 + n + 2);
                spans.push((i..end, Token::Comment));
                i = end;
            }
            b'"' | b'\'' | b'`' => {
                let end = string_end(bytes, i, bytes[i] == b'`');
                spans.push((i..end, Token::String));
                i = end;
            }
            b'0'..=b'9' => {
                let end = number_end(bytes, i);
                spans.push((i..end, Token::Number));
                i = end;
            }
            c if c.is_ascii_alphabetic() || c == b'_' || c == b'$' => {
                let mut end = i;
                while end < bytes.len() && is_ident(bytes[end]) {
                    end += 1;
                }
                if JS_KEYWORDS.contains(&&text[i..end]) {
                    spans.push((i..end, Token::Keyword));
                }
                i = end;
            }
            b'{' | b'}' | b'[' | b']' | b'(' | b')' | b';' | b',' => {
                spans.push((i..i + 1, Token::Punctuation));
                i += 1;
            }
            _ => i += 1,
        }
    }
    spans
}

pub fn lex_markup(text: &str) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if text[i..].starts_with("<!--") {
            let end = text[i + 4..].find("-->").map_or(bytes.len(), |n| i + 4 + n + 3);
            spans.push((i..end, Token::Comment));
            i = end;
            continue;
        }
        // Inside a tag: name, attributes, strings.
        let mut j = i + 1;
        while j < bytes.len() && matches!(bytes[j], b'/' | b'?' | b'!') {
            j += 1;
        }
        spans.push((i..j, Token::Punctuation));
        let name_start = j;
        while j < bytes.len() && (is_ident(bytes[j]) || matches!(bytes[j], b':' | b'-' | b'.')) {
            j += 1;
        }
        if j > name_start {
            spans.push((name_start..j, Token::Tag));
        }
        while j < bytes.len() && bytes[j] != b'>' {
            match bytes[j] {
                b'"' | b'\'' => {
                    let end = string_end(bytes, j, true);
                    spans.push((j..end, Token::String));
                    j = end;
                }
                c if c.is_ascii_alphabetic() => {
                    let start = j;
                    while j < bytes.len() && (is_ident(bytes[j]) || matches!(bytes[j], b':' | b'-'))
                    {
                        j += 1;
                    }
                    spans.push((start..j, Token::Key));
                }
                b'<' => break,
                _ => j += 1,
            }
        }
        if j < bytes.len() && bytes[j] == b'>' {
            let start = if j > 0 && matches!(bytes[j - 1], b'/' | b'?') { j - 1 } else { j };
            spans.push((start..j + 1, Token::Punctuation));
            j += 1;
        }
        i = j.max(i + 1);
    }
    spans
}

/// `Name: value` lines and a request or status line, for raw HTTP views.
pub fn lex_http(text: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut offset = 0;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let content = line.trim_end_matches(['\n', '\r']);
        if content.is_empty() {
            // The body follows; leave it plain.
            break;
        }
        if index == 0 && !content.contains(": ") {
            let first = content.find(' ').unwrap_or(content.len());
            spans.push((offset..offset + first, Token::Keyword));
        } else if let Some(colon) = content.find(':') {
            spans.push((offset..offset + colon, Token::Key));
            spans.push((offset + colon..offset + colon + 1, Token::Punctuation));
        }
        offset += line.len();
    }
    spans
}

/// `{{variable}}` references anywhere in `text`.
pub fn variable_spans(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find("{{") {
        let start = from + open;
        match text[start + 2..].find("}}") {
            Some(close) if !text[start + 2..start + 2 + close].contains('\n') => {
                let end = start + 2 + close + 2;
                spans.push(start..end);
                from = end;
            }
            _ => from = start + 2,
        }
    }
    spans
}

/// Lays variable references over `spans`: they win wherever they overlap.
pub fn overlay(spans: Vec<Span>, variables: &[Range<usize>]) -> Vec<Span> {
    if variables.is_empty() {
        return spans;
    }
    let mut out = Vec::with_capacity(spans.len() + variables.len() * 2);
    let mut vars = variables.iter().peekable();
    for (range, token) in spans {
        let mut start = range.start;
        while let Some(var) = vars.peek() {
            if var.start >= range.end {
                break;
            }
            if var.end <= start {
                // Entirely before this span: it sat in plain text.
                out.push(((*var).clone(), Token::Variable));
                vars.next();
                continue;
            }
            if var.start > start {
                out.push((start..var.start, token));
            }
            out.push(((*var).clone(), Token::Variable));
            start = var.end.max(start);
            if var.end <= range.end {
                vars.next();
            } else {
                break;
            }
        }
        if start < range.end {
            out.push((start..range.end, token));
        }
    }
    out.extend(vars.map(|var| (var.clone(), Token::Variable)));
    // Keep the result ordered and free of overlaps.
    out.sort_by_key(|(range, _)| (range.start, range.end));
    let mut clean: Vec<Span> = Vec::with_capacity(out.len());
    for (range, token) in out {
        let start = clean.last().map_or(range.start, |(last, _)| range.start.max(last.end));
        if start < range.end {
            clean.push((start..range.end, token));
        }
    }
    clean
}

pub fn lex(language: &str, text: &str) -> Vec<Span> {
    if text.len() > MAX_HIGHLIGHT_BYTES {
        return Vec::new();
    }
    let spans = match language {
        "json" => lex_json(text),
        "javascript" => lex_javascript(text),
        "xml" | "html" => lex_markup(text),
        "http" => lex_http(text),
        _ => Vec::new(),
    };
    overlay(spans, &variable_spans(text))
}

/// Lines where a bracketed block opens and the line it closes on.
pub fn bracket_folds(text: &str) -> Vec<(usize, usize)> {
    if text.len() > MAX_HIGHLIGHT_BYTES {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut folds = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut line = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => line += 1,
            b'"' => {
                i = string_end(bytes, i, false);
                continue;
            }
            b'{' | b'[' => stack.push(line),
            b'}' | b']' => {
                if let Some(start) = stack.pop()
                    && line > start + 1
                {
                    folds.push((start, line - 1));
                }
            }
            _ => {}
        }
        i += 1;
    }
    folds.sort_unstable();
    folds.dedup_by_key(|fold| fold.0);
    folds
}

struct Highlighter {
    language: SharedString,
    palette: Palette,
    spans: Vec<Span>,
}

impl Highlighter {
    fn style(&self, token: Token) -> HighlightStyle {
        let p = &self.palette;
        let color = match token {
            Token::Key => p.syntax_key,
            Token::String => p.syntax_string,
            Token::Number => p.syntax_number,
            Token::Keyword => p.syntax_keyword,
            Token::Punctuation => p.syntax_punctuation,
            Token::Comment => p.syntax_comment,
            Token::Variable => p.syntax_variable,
            Token::Tag => p.syntax_keyword,
        };
        HighlightStyle { color: Some(color.h()), ..Default::default() }
    }
}

impl InputHighlighter for Highlighter {
    fn language(&self) -> SharedString {
        self.language.clone()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.spans = if text.len() > MAX_HIGHLIGHT_BYTES {
            Vec::new()
        } else {
            lex(&self.language, &text.to_string())
        };
    }

    fn styles(
        &self,
        range: &Range<usize>,
        _: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut runs = Vec::new();
        let mut at = range.start;
        let first = self.spans.partition_point(|(span, _)| span.end <= range.start);
        for (span, token) in &self.spans[first..] {
            if span.start >= range.end {
                break;
            }
            let start = span.start.max(range.start);
            let end = span.end.min(range.end);
            if start > at {
                runs.push((at..start, HighlightStyle::default()));
            }
            if end > start {
                runs.push((start..end, self.style(*token)));
                at = end;
            }
        }
        if at < range.end {
            runs.push((at..range.end, HighlightStyle::default()));
        }
        runs
    }

    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        if !matches!(self.language.as_ref(), "json" | "javascript")
            || text.len() > MAX_HIGHLIGHT_BYTES
        {
            return Vec::new();
        }
        bracket_folds(&text.to_string())
            .into_iter()
            .map(|(start, end)| FoldRange::new(start, end))
            .collect()
    }
}

/// The highlighter factory for editors drawn with `palette`.
pub fn factory(palette: Palette) -> InputHighlighterFactory {
    Rc::new(move |language: &str| {
        Some(Box::new(Highlighter {
            language: language.to_string().into(),
            palette,
            spans: Vec::new(),
        }) as Box<dyn InputHighlighter>)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str, spans: &[Span]) -> Vec<(String, Token)> {
        spans.iter().map(|(range, token)| (text[range.clone()].to_string(), *token)).collect()
    }

    #[test]
    fn json_keys_strings_numbers_and_keywords() {
        let text = "{\"name\": \"Ana \\\"A\\\"\", \"n\": -1.5e+3, \"ok\": true, \"x\": null}";
        let spans = lex_json(text);
        let kinds = kinds(text, &spans);
        assert!(kinds.contains(&("\"name\"".into(), Token::Key)));
        assert!(kinds.contains(&("\"Ana \\\"A\\\"\"".into(), Token::String)));
        assert!(kinds.contains(&("-1.5e+3".into(), Token::Number)));
        assert!(kinds.contains(&("true".into(), Token::Keyword)));
        assert!(kinds.contains(&("null".into(), Token::Keyword)));
    }

    #[test]
    fn variables_win_over_the_token_they_sit_in() {
        let text = "{\"url\": \"{{base}}/x\", \"n\": {{count}}}";
        let spans = lex("json", text);
        let kinds = kinds(text, &spans);
        assert!(kinds.contains(&("{{base}}".into(), Token::Variable)));
        assert!(kinds.contains(&("{{count}}".into(), Token::Variable)));
        assert!(kinds.contains(&("\"".into(), Token::String)));
        assert!(kinds.contains(&("/x\"".into(), Token::String)));
        for pair in spans.windows(2) {
            assert!(pair[0].0.end <= pair[1].0.start, "overlap: {pair:?}");
        }
        assert_eq!(kinds_of_plain("{{a}} and {{b}}"), vec!["{{a}}", "{{b}}"]);
    }

    fn kinds_of_plain(text: &str) -> Vec<String> {
        lex("text", text).into_iter().map(|(range, _)| text[range].to_string()).collect()
    }

    #[test]
    fn unterminated_input_never_panics() {
        for text in [
            "\"abc",
            "{\"a\": \"",
            "<a href=\"x",
            "/* open",
            "{{open",
            "`multi\nline",
            "\\",
            "\"\\",
        ] {
            for language in ["json", "javascript", "xml", "http", "text"] {
                let spans = lex(language, text);
                assert!(
                    spans
                        .iter()
                        .all(|(range, _)| range.end <= text.len() && range.start < range.end)
                );
            }
        }
    }

    #[test]
    fn markup_and_javascript_and_http() {
        let xml = "<a href=\"x\"><!-- c --></a>";
        let kinds_xml = kinds(xml, &lex_markup(xml));
        assert!(kinds_xml.contains(&("a".into(), Token::Tag)));
        assert!(kinds_xml.contains(&("href".into(), Token::Key)));
        assert!(kinds_xml.contains(&("<!-- c -->".into(), Token::Comment)));

        let js = "const a = 'x'; // note\nreturn 42;";
        let kinds_js = kinds(js, &lex_javascript(js));
        assert!(kinds_js.contains(&("const".into(), Token::Keyword)));
        assert!(kinds_js.contains(&("// note".into(), Token::Comment)));
        assert!(kinds_js.contains(&("42".into(), Token::Number)));

        let http = "HTTP/1.1 200 OK\nContent-Type: text/plain\n\nbody: not a header";
        let kinds_http = kinds(http, &lex_http(http));
        assert!(kinds_http.contains(&("Content-Type".into(), Token::Key)));
        assert!(!kinds_http.iter().any(|(text, _)| text == "body"));
    }

    #[test]
    fn folds_cover_multi_line_blocks_only() {
        let text =
            "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {\"c\": \"}\"},\n  \"d\": {\n  }\n}";
        assert_eq!(bracket_folds(text), vec![(0, 7), (1, 3)]);
    }
}
