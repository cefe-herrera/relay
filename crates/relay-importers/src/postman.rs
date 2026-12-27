use relay_domain::ports::{ImportError, ImportPreview, ImportedCollection, RequestImporter};
use relay_domain::{
    ApiKeyPlacement, Auth, Body, Environment, KeyValue, Method, MultipartField, MultipartValue,
    RawKind, RequestDefinition, Variable,
};
use serde_json::Value;

use crate::parse_document;

const COLLECTION: &str = "Postman Collection v2.1";
const ENVIRONMENT: &str = "Postman Environment";

pub struct PostmanCollectionImporter;

impl RequestImporter for PostmanCollectionImporter {
    fn format(&self) -> &'static str {
        COLLECTION
    }

    fn detect(&self, content: &str) -> bool {
        let head = &content[..content.len().min(4096)];
        head.contains("schema.getpostman.com/json/collection")
            || head.contains("schema.postman.com/json/collection")
    }

    fn import(&self, content: &str) -> Result<ImportPreview, ImportError> {
        let document = parse_document(content, COLLECTION)?;
        let schema = document["info"]["schema"].as_str().unwrap_or("");
        if !schema.contains("/v2.") {
            return Err(ImportError::Invalid {
                format: COLLECTION,
                reason: "only collection format v2.0 and v2.1 are supported; export the collection again as v2.1".into(),
            });
        }
        let mut warnings = Vec::new();
        let mut collection = ImportedCollection {
            name: text(&document["info"]["name"]).unwrap_or_else(|| "Postman import".into()),
            auth: auth(&document["auth"], &mut warnings),
            variables: document["variable"]
                .as_array()
                .map(|variables| {
                    variables
                        .iter()
                        .filter_map(|v| {
                            Some(Variable::new(
                                text(&v["key"])?,
                                text(&v["value"]).unwrap_or_default(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            ..Default::default()
        };
        items(&document["item"], &mut collection, &mut warnings);
        let scripted = count_scripts(&collection);
        if scripted > 0 {
            warnings.push(format!(
                "{scripted} request(s) carry Postman scripts. They were kept as text and are not run."
            ));
        }
        Ok(ImportPreview { collections: vec![collection], warnings, ..Default::default() })
    }
}

fn count_scripts(collection: &ImportedCollection) -> usize {
    collection
        .requests
        .iter()
        .filter(|r| !r.pre_request_script.is_empty() || !r.post_response_script.is_empty())
        .count()
        + collection.folders.iter().map(count_scripts).sum::<usize>()
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn disabled(value: &Value) -> bool {
    value["disabled"].as_bool().unwrap_or(false)
}

fn description(value: &Value) -> String {
    match &value["description"] {
        Value::String(text) => text.lines().next().unwrap_or("").to_string(),
        Value::Object(object) => object
            .get("content")
            .and_then(Value::as_str)
            .and_then(|t| t.lines().next())
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

fn items(list: &Value, parent: &mut ImportedCollection, warnings: &mut Vec<String>) {
    for item in list.as_array().map(Vec::as_slice).unwrap_or_default() {
        let name = text(&item["name"]).unwrap_or_else(|| "Untitled".into());
        if item.get("item").is_some() {
            let mut folder = ImportedCollection {
                name,
                auth: auth(&item["auth"], warnings),
                ..Default::default()
            };
            items(&item["item"], &mut folder, warnings);
            parent.folders.push(folder);
        } else if item.get("request").is_some() {
            match request(&name, item, warnings) {
                Some(request) => parent.requests.push(request),
                None => warnings.push(format!("`{name}` has no usable request and was skipped.")),
            }
        }
    }
}

fn key_values(list: &Value) -> Vec<KeyValue> {
    list.as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            Some(KeyValue {
                key: text(&row["key"])?,
                value: text(&row["value"]).unwrap_or_default(),
                enabled: !disabled(row),
                description: description(row),
            })
        })
        .collect()
}

fn request(name: &str, item: &Value, warnings: &mut Vec<String>) -> Option<RequestDefinition> {
    let source = &item["request"];
    let mut request = RequestDefinition::new(name);

    // A request may be just a URL string.
    let (method, url) = match source {
        Value::String(url) => ("GET".to_string(), Value::String(url.clone())),
        _ => (text(&source["method"]).unwrap_or_else(|| "GET".into()), source["url"].clone()),
    };
    request.method = Method::new(&method)?;
    let raw_url = match &url {
        Value::String(raw) => raw.clone(),
        other => text(&other["raw"]).unwrap_or_default(),
    };
    // Postman writes path variables as `:id`; Relay uses `{{id}}`.
    let mut raw_url = raw_url;
    for variable in url["variable"].as_array().map(Vec::as_slice).unwrap_or_default() {
        if let Some(key) = text(&variable["key"]) {
            raw_url = raw_url.replace(&format!("/:{key}"), &format!("/{{{{{key}}}}}"));
            if let Some(value) = text(&variable["value"]).filter(|v| !v.is_empty()) {
                request.variables.push(Variable::new(key, value));
            }
        }
    }
    request.set_url(raw_url);
    // Disabled query rows live only in the structured form.
    let structured = key_values(&url["query"]);
    if structured.iter().any(|row| !row.enabled || !row.description.is_empty()) {
        request.set_params(structured);
    }

    request.headers = key_values(&source["header"]);
    request.auth = auth(&source["auth"], warnings);

    let body = &source["body"];
    request.body = match body["mode"].as_str() {
        Some("raw") => {
            let content = text(&body["raw"]).unwrap_or_default();
            let kind = match body["options"]["raw"]["language"].as_str() {
                Some("json") => RawKind::Json,
                Some("xml") => RawKind::Xml,
                Some("html") => RawKind::Html,
                Some("javascript") => RawKind::JavaScript,
                Some(_) => RawKind::Text,
                None => request
                    .header("content-type")
                    .and_then(RawKind::from_content_type)
                    .unwrap_or(if content.trim_start().starts_with(['{', '[']) {
                        RawKind::Json
                    } else {
                        RawKind::Text
                    }),
            };
            if content.is_empty() { Body::None } else { Body::Raw { kind, content } }
        }
        Some("urlencoded") => Body::Form { fields: key_values(&body["urlencoded"]) },
        Some("formdata") => Body::Multipart {
            fields: body["formdata"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter_map(|row| {
                    let value = if row["type"].as_str() == Some("file") {
                        let path = match &row["src"] {
                            Value::Array(paths) => paths.first().and_then(text).unwrap_or_default(),
                            other => text(other).unwrap_or_default(),
                        };
                        MultipartValue::File(path)
                    } else {
                        MultipartValue::Text(text(&row["value"]).unwrap_or_default())
                    };
                    Some(MultipartField {
                        name: text(&row["key"])?,
                        value,
                        enabled: !disabled(row),
                        content_type: text(&row["contentType"]),
                    })
                })
                .collect(),
        },
        Some("file") => Body::Binary { path: text(&body["file"]["src"]).unwrap_or_default() },
        Some("graphql") => {
            let payload = serde_json::json!({
                "query": text(&body["graphql"]["query"]).unwrap_or_default(),
                "variables": text(&body["graphql"]["variables"])
                    .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                    .unwrap_or(Value::Null),
            });
            Body::Raw {
                kind: RawKind::Json,
                content: serde_json::to_string_pretty(&payload).unwrap_or_default(),
            }
        }
        Some(other) => {
            warnings.push(format!(
                "`{name}`: the body mode `{other}` is not supported; the body was dropped."
            ));
            Body::None
        }
        None => Body::None,
    };

    for event in item["event"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let script = match &event["script"]["exec"] {
            Value::Array(lines) => {
                lines.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")
            }
            Value::String(script) => script.clone(),
            _ => String::new(),
        };
        if script.trim().is_empty() {
            continue;
        }
        match event["listen"].as_str() {
            Some("prerequest") => request.pre_request_script = script,
            Some("test") => request.post_response_script = script,
            _ => {}
        }
    }
    Some(request)
}

/// Postman stores auth fields as `[{key, value}]` (v2.1) or `{key: value}` (v2.0).
fn auth_field(section: &Value, key: &str) -> String {
    match section {
        Value::Array(fields) => fields
            .iter()
            .find(|f| f["key"].as_str() == Some(key))
            .and_then(|f| text(&f["value"]))
            .unwrap_or_default(),
        Value::Object(fields) => fields.get(key).and_then(text).unwrap_or_default(),
        _ => String::new(),
    }
}

fn auth(value: &Value, warnings: &mut Vec<String>) -> Auth {
    match value["type"].as_str() {
        None => Auth::Inherit,
        Some("noauth") => Auth::None,
        Some("bearer") => Auth::Bearer { token: auth_field(&value["bearer"], "token") },
        Some("basic") => Auth::Basic {
            username: auth_field(&value["basic"], "username"),
            password: auth_field(&value["basic"], "password"),
        },
        Some("apikey") => Auth::ApiKey {
            key: auth_field(&value["apikey"], "key"),
            value: auth_field(&value["apikey"], "value"),
            placement: if auth_field(&value["apikey"], "in") == "query" {
                ApiKeyPlacement::Query
            } else {
                ApiKeyPlacement::Header
            },
        },
        Some(other) => {
            let note =
                format!("The `{other}` authentication is not supported yet and was left out.");
            if !warnings.contains(&note) {
                warnings.push(note);
            }
            Auth::Inherit
        }
    }
}

pub struct PostmanEnvironmentImporter;

impl RequestImporter for PostmanEnvironmentImporter {
    fn format(&self) -> &'static str {
        ENVIRONMENT
    }

    fn detect(&self, content: &str) -> bool {
        let head = &content[..content.len().min(4096)];
        head.contains("_postman_variable_scope")
            || (head.contains("\"values\"") && head.contains("\"enabled\""))
    }

    fn import(&self, content: &str) -> Result<ImportPreview, ImportError> {
        let document = parse_document(content, ENVIRONMENT)?;
        let Some(values) = document["values"].as_array() else {
            return Err(ImportError::Invalid {
                format: ENVIRONMENT,
                reason: "there is no `values` list".into(),
            });
        };
        let name: String = text(&document["name"])
            .unwrap_or_else(|| "imported".into())
            .chars()
            .map(
                |c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') { c } else { '-' },
            )
            .collect();
        let mut environment = Environment {
            name: name.clone(),
            variables: Vec::new(),
            secrets: Vec::new(),
            protected: false,
        };
        let mut preview = ImportPreview::default();
        for value in values {
            let Some(key) = text(&value["key"]) else { continue };
            let content = text(&value["value"]).unwrap_or_default();
            let enabled = value["enabled"].as_bool().unwrap_or(true);
            if value["type"].as_str() == Some("secret") {
                // The value goes to the credential store; the file only
                // points at it, so `{{key}}` keeps working.
                environment.secrets.push(key.clone());
                environment.variables.push(Variable {
                    name: key.clone(),
                    value: format!("{{{{secret:{key}}}}}"),
                    enabled,
                });
                if !content.is_empty() {
                    preview.secrets.push((name.clone(), key, content));
                }
            } else {
                environment.variables.push(Variable { name: key, value: content, enabled });
            }
        }
        if !environment.secrets.is_empty() {
            preview.warnings.push(format!(
                "{} secret value(s) will be stored in the system credential store, not in the environment file.",
                environment.secrets.len()
            ));
        }
        preview.environments.push(environment);
        Ok(preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLLECTION_JSON: &str = r#"{
      "info": {"name": "Shop", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
      "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "{{token}}", "type": "string"}]},
      "variable": [{"key": "base_url", "value": "https://shop.test"}],
      "item": [
        {"name": "Customers", "item": [
          {"name": "List", "request": {
            "method": "GET",
            "header": [{"key": "Accept", "value": "application/json"}, {"key": "X-Debug", "value": "1", "disabled": true}],
            "url": {"raw": "{{base_url}}/customers/:id?page=1", "query": [
              {"key": "page", "value": "1", "description": "1-based"},
              {"key": "limit", "value": "50", "disabled": true}],
              "variable": [{"key": "id", "value": "42"}]}
          }},
          {"name": "Create", "event": [{"listen": "test", "script": {"exec": ["pm.test('ok', () => {});"]}}],
           "request": {
            "method": "POST", "auth": {"type": "basic", "basic": [{"key": "username", "value": "ana"}, {"key": "password", "value": "{{pw}}"}]},
            "header": [],
            "body": {"mode": "raw", "raw": "{\"name\": \"Armando\"}", "options": {"raw": {"language": "json"}}},
            "url": "{{base_url}}/customers"
          }}
        ]},
        {"name": "Upload", "request": {"method": "POST", "auth": {"type": "oauth2"},
          "body": {"mode": "formdata", "formdata": [
            {"key": "title", "value": "x", "type": "text"},
            {"key": "file", "type": "file", "src": ["/tmp/a.png"]}]},
          "url": {"raw": "{{base_url}}/upload"}}},
        {"name": "Login", "request": {"method": "POST",
          "body": {"mode": "urlencoded", "urlencoded": [{"key": "user", "value": "ana"}, {"key": "old", "value": "1", "disabled": true}]},
          "url": {"raw": "{{base_url}}/login"}}}
      ]
    }"#;

    #[test]
    fn collections_import_with_folders_auth_and_bodies() {
        assert!(PostmanCollectionImporter.detect(COLLECTION_JSON));
        let preview = PostmanCollectionImporter.import(COLLECTION_JSON).expect("imports");
        assert_eq!(preview.request_count(), 4);
        let collection = &preview.collections[0];
        assert_eq!(collection.name, "Shop");
        assert_eq!(collection.auth, Auth::Bearer { token: "{{token}}".into() });
        assert_eq!(collection.variables, vec![Variable::new("base_url", "https://shop.test")]);

        let list = &collection.folders[0].requests[0];
        assert_eq!(list.url, "{{base_url}}/customers/{{id}}?page=1");
        assert_eq!(list.variables, vec![Variable::new("id", "42")]);
        assert_eq!(list.params.len(), 2);
        assert_eq!(list.params[0].description, "1-based");
        assert!(!list.params[1].enabled);
        assert!(!list.headers[1].enabled);
        assert_eq!(list.auth, Auth::Inherit);

        let create = &collection.folders[0].requests[1];
        assert_eq!(create.auth, Auth::Basic { username: "ana".into(), password: "{{pw}}".into() });
        assert_eq!(
            create.body,
            Body::Raw { kind: RawKind::Json, content: "{\"name\": \"Armando\"}".into() }
        );
        assert_eq!(create.post_response_script, "pm.test('ok', () => {});");

        match &collection.requests[0].body {
            Body::Multipart { fields } => {
                assert_eq!(fields[1].value, MultipartValue::File("/tmp/a.png".into()))
            }
            other => panic!("unexpected body {other:?}"),
        }
        match &collection.requests[1].body {
            Body::Form { fields } => assert!(fields[0].enabled && !fields[1].enabled),
            other => panic!("unexpected body {other:?}"),
        }
        assert!(preview.warnings.iter().any(|w| w.contains("oauth2")));
        assert!(preview.warnings.iter().any(|w| w.contains("not run")));
    }

    #[test]
    fn old_and_broken_collections_are_refused() {
        let v1 = r#"{"info":{"name":"Old","schema":"https://schema.getpostman.com/json/collection/v1.0.0/collection.json"}}"#;
        assert!(matches!(PostmanCollectionImporter.import(v1), Err(ImportError::Invalid { .. })));
        assert!(matches!(
            PostmanCollectionImporter.import("{ not json"),
            Err(ImportError::Invalid { .. })
        ));
    }

    #[test]
    fn environment_secrets_never_reach_the_file_model() {
        let source = r#"{"name": "Staging/EU", "_postman_variable_scope": "environment", "values": [
            {"key": "base_url", "value": "https://staging.test", "enabled": true},
            {"key": "api_key", "value": "sk-live-123", "type": "secret", "enabled": true},
            {"key": "off", "value": "x", "enabled": false}]}"#;
        assert!(PostmanEnvironmentImporter.detect(source));
        let preview = PostmanEnvironmentImporter.import(source).expect("imports");
        let environment = &preview.environments[0];
        assert_eq!(environment.name, "Staging-EU");
        assert_eq!(environment.secrets, vec!["api_key".to_string()]);
        assert_eq!(environment.variables[1].value, "{{secret:api_key}}");
        assert!(!environment.variables[2].enabled);
        assert!(!format!("{environment:?}").contains("sk-live-123"));
        assert_eq!(
            preview.secrets,
            vec![("Staging-EU".to_string(), "api_key".to_string(), "sk-live-123".to_string())]
        );
    }
}
