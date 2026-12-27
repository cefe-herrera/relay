//! Importers: foreign formats into Relay's model.
//!
//! Importing only reads. Input is parsed as data: a cURL command is never
//! handed to a shell, and imported scripts are stored, never run.

mod curl;
mod openapi;
mod postman;

use relay_domain::ports::{ImportError, ImportPreview, RequestImporter};

pub use curl::{CurlImporter, parse_curl};
pub use openapi::OpenApiImporter;
pub use postman::{PostmanCollectionImporter, PostmanEnvironmentImporter};

/// Every importer, in detection order.
pub fn importers() -> Vec<Box<dyn RequestImporter>> {
    vec![
        Box::new(CurlImporter),
        Box::new(PostmanCollectionImporter),
        Box::new(PostmanEnvironmentImporter),
        Box::new(OpenApiImporter),
    ]
}

/// Imports `content` with the first importer that recognizes it.
pub fn import_any(content: &str) -> Result<(&'static str, ImportPreview), ImportError> {
    for importer in importers() {
        if importer.detect(content) {
            return importer.import(content).map(|preview| (importer.format(), preview));
        }
    }
    Err(ImportError::NotRecognized {
        format: "a supported format",
        reason:
            "expected a cURL command, a Postman collection or environment, or an OpenAPI document"
                .into(),
    })
}

/// Parses JSON, or YAML when it is not JSON.
pub(crate) fn parse_document(
    content: &str,
    format: &'static str,
) -> Result<serde_json::Value, ImportError> {
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('{') {
        return serde_json::from_str(trimmed)
            .map_err(|e| ImportError::Invalid { format, reason: e.to_string() });
    }
    serde_yaml::from_str(trimmed)
        .map_err(|e| ImportError::Invalid { format, reason: e.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_is_routed_to_the_right_importer() {
        assert_eq!(import_any("curl https://a.test").expect("imports").0, "cURL");
        assert_eq!(
            import_any(r#"{"info":{"name":"X","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},"item":[]}"#)
                .expect("imports")
                .0,
            "Postman Collection v2.1"
        );
        assert_eq!(
            import_any("openapi: 3.0.0\ninfo:\n  title: T\n  version: '1'\npaths: {}\n")
                .expect("imports")
                .0,
            "OpenAPI"
        );
        assert!(matches!(import_any("hello"), Err(ImportError::NotRecognized { .. })));
    }
}
