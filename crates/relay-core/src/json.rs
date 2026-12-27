//! JSON helpers for the editors and the response viewer.

/// Where a JSON document stops being valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonError {
    /// 1-based.
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.message)
    }
}

fn error_of(error: &serde_json::Error) -> JsonError {
    let text = error.to_string();
    // serde_json appends " at line L column C".
    let message = text.split(" at line ").next().unwrap_or(&text).to_string();
    JsonError { line: error.line(), column: error.column(), message }
}

/// Checks that `text` is one JSON value.
pub fn validate(text: &str) -> Result<(), JsonError> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).map(|_| ()).map_err(|e| error_of(&e))
}

/// Re-indents `text` with two spaces. Key order is kept and numbers keep
/// every digit (no float rounding); an exponent is written with its sign.
pub fn format(text: &str) -> Result<String, JsonError> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| error_of(&e))?;
    serde_json::to_string_pretty(&value).map_err(|e| error_of(&e))
}

/// Removes insignificant whitespace.
pub fn minify(text: &str) -> Result<String, JsonError> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| error_of(&e))?;
    serde_json::to_string(&value).map_err(|e| error_of(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_keeps_order_and_digits() {
        let source =
            "{\"b\":1,\"a\":[1.50,1e+3,12345678901234567890123],\"c\":{\"é\":\"\\u00e9\\n\"}}";
        let pretty = format(source).expect("formats");
        assert_eq!(
            pretty,
            "{\n  \"b\": 1,\n  \"a\": [\n    1.50,\n    1e+3,\n    12345678901234567890123\n  ],\n  \"c\": {\n    \"é\": \"é\\n\"\n  }\n}"
        );
        assert_eq!(minify(&pretty).expect("minifies"), source.replace("\\u00e9", "é"));
        assert_eq!(format(&pretty).expect("formats"), pretty);
    }

    #[test]
    fn errors_carry_a_position() {
        let error = validate("{\n  \"a\": 1,\n  \"b\": }\n").expect_err("invalid");
        assert_eq!((error.line, error.column), (3, 8));
        assert!(!error.message.contains("line"), "{}", error.message);
        assert!(validate("[1, 2] trailing").is_err());
        assert!(validate("  {\"ok\": true}  ").is_ok());
        assert!(validate("").is_err());
    }
}
