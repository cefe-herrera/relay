use relay_domain::ports::{ImportError, ImportPreview, ImportedCollection, RequestImporter};
use relay_domain::{
    ApiKeyPlacement, Auth, Body, KeyValue, Method, RawKind, RequestDefinition, Variable,
};
use serde_json::{Map, Value, json};

use crate::parse_document;

const FORMAT: &str = "OpenAPI";

/// How deep generated example bodies follow nested schemas.
const EXAMPLE_DEPTH: usize = 6;

/// OpenAPI 3.x and Swagger 2.0, JSON or YAML.
pub struct OpenApiImporter;

impl RequestImporter for OpenApiImporter {
    fn format(&self) -> &'static str {
        FORMAT
    }

    fn detect(&self, content: &str) -> bool {
        let head = &content[..content.len().min(2048)];
        ["\"openapi\"", "\"swagger\"", "openapi:", "swagger:"]
            .iter()
            .any(|marker| head.contains(marker))
    }

    fn import(&self, content: &str) -> Result<ImportPreview, ImportError> {
        let document = parse_document(content, FORMAT)?;
        let is_v3 = document.get("openapi").is_some();
        if !is_v3 && document.get("swagger").is_none() {
            return Err(ImportError::NotRecognized {
                format: "an OpenAPI document",
                reason: "there is no `openapi` or `swagger` field".into(),
            });
        }
        let Some(paths) = document["paths"].as_object() else {
            return Err(ImportError::Invalid {
                format: FORMAT,
                reason: "there is no `paths` object".into(),
            });
        };

        let mut warnings = Vec::new();
        let mut collection = ImportedCollection {
            name: document["info"]["title"].as_str().unwrap_or("OpenAPI import").to_string(),
            variables: vec![Variable::new("base_url", base_url(&document, is_v3))],
            auth: security(&document, is_v3, &mut warnings),
            ..Default::default()
        };

        for (path, item) in paths {
            let item = resolve(&document, item);
            let shared = item["parameters"].as_array().cloned().unwrap_or_default();
            for method in Method::STANDARD {
                let operation = &item[method.to_ascii_lowercase()];
                if !operation.is_object() {
                    continue;
                }
                let request = operation_request(&document, path, method, operation, &shared, is_v3);
                let tag =
                    operation["tags"].as_array().and_then(|t| t.first()).and_then(Value::as_str);
                match tag {
                    Some(tag) => match collection.folders.iter_mut().find(|f| f.name == tag) {
                        Some(folder) => folder.requests.push(request),
                        None => collection.folders.push(ImportedCollection {
                            name: tag.to_string(),
                            requests: vec![request],
                            ..Default::default()
                        }),
                    },
                    None => collection.requests.push(request),
                }
            }
        }
        if collection.request_count() == 0 {
            warnings.push("The document describes no operations.".into());
        }
        Ok(ImportPreview { collections: vec![collection], warnings, ..Default::default() })
    }
}

fn base_url(document: &Value, is_v3: bool) -> String {
    if is_v3 {
        let server = &document["servers"][0];
        let mut url = server["url"].as_str().unwrap_or("http://localhost").to_string();
        if let Some(variables) = server["variables"].as_object() {
            for (name, variable) in variables {
                if let Some(default) = variable["default"].as_str() {
                    url = url.replace(&format!("{{{name}}}"), default);
                }
            }
        }
        return url.trim_end_matches('/').to_string();
    }
    let scheme = document["schemes"][0].as_str().unwrap_or("https");
    let host = document["host"].as_str().unwrap_or("localhost");
    let base_path = document["basePath"].as_str().unwrap_or("");
    format!("{scheme}://{host}{}", base_path.trim_end_matches('/'))
}

/// Follows a `$ref` inside the same document; anything else is returned as is.
fn resolve<'a>(document: &'a Value, value: &'a Value) -> &'a Value {
    let mut current = value;
    for _ in 0..8 {
        let Some(reference) = current["$ref"].as_str().and_then(|r| r.strip_prefix("#/")) else {
            return current;
        };
        let mut target = document;
        for segment in reference.split('/') {
            let key = segment.replace("~1", "/").replace("~0", "~");
            target = &target[key.as_str()];
        }
        current = target;
    }
    current
}

fn security(document: &Value, is_v3: bool, warnings: &mut Vec<String>) -> Auth {
    let Some(name) = document["security"][0].as_object().and_then(|o| o.keys().next()) else {
        return Auth::Inherit;
    };
    let scheme = if is_v3 {
        &document["components"]["securitySchemes"][name.as_str()]
    } else {
        &document["securityDefinitions"][name.as_str()]
    };
    let kind = scheme["type"].as_str().unwrap_or("");
    let http_scheme = scheme["scheme"].as_str().unwrap_or("").to_ascii_lowercase();
    match (kind, http_scheme.as_str()) {
        ("http", "bearer") => Auth::Bearer { token: "{{token}}".into() },
        ("http", "basic") | ("basic", _) => {
            Auth::Basic { username: "{{username}}".into(), password: "{{secret:password}}".into() }
        }
        ("apiKey", _) => Auth::ApiKey {
            key: scheme["name"].as_str().unwrap_or("X-API-Key").to_string(),
            value: "{{secret:api_key}}".into(),
            placement: if scheme["in"].as_str() == Some("query") {
                ApiKeyPlacement::Query
            } else {
                ApiKeyPlacement::Header
            },
        },
        _ => {
            warnings.push(format!(
                "The security scheme `{name}` ({kind}) is not supported yet; requests were imported without authentication."
            ));
            Auth::Inherit
        }
    }
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn operation_request(
    document: &Value,
    path: &str,
    method: &str,
    operation: &Value,
    shared: &[Value],
    is_v3: bool,
) -> RequestDefinition {
    let name = operation["summary"]
        .as_str()
        .or_else(|| operation["operationId"].as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("{method} {path}"));
    let mut request = RequestDefinition::new(name);
    request.method = Method::new(method).unwrap_or_default();

    // `/pets/{id}` becomes `/pets/{{id}}`.
    let templated = path.replace('{', "{{").replace('}', "}}");
    let mut params = Vec::new();
    let mut form_fields = Vec::new();
    let mut body_schema: Option<&Value> = None;

    let own = operation["parameters"].as_array().cloned().unwrap_or_default();
    let all: Vec<&Value> = shared.iter().chain(own.iter()).map(|p| resolve(document, p)).collect();
    for parameter in &all {
        let Some(parameter_name) = parameter["name"].as_str() else { continue };
        let schema = resolve(document, if is_v3 { &parameter["schema"] } else { parameter });
        let value = scalar(&parameter["example"])
            .or_else(|| scalar(&schema["example"]))
            .or_else(|| scalar(&schema["default"]))
            .or_else(|| schema["enum"].as_array().and_then(|e| e.first()).and_then(scalar))
            .unwrap_or_default();
        let required = parameter["required"].as_bool().unwrap_or(false);
        let row = KeyValue {
            key: parameter_name.to_string(),
            value,
            enabled: required,
            description: parameter["description"]
                .as_str()
                .unwrap_or("")
                .lines()
                .next()
                .unwrap_or("")
                .to_string(),
        };
        match parameter["in"].as_str() {
            Some("query") => params.push(row),
            Some("header") => request.headers.push(row),
            Some("path") if !row.value.is_empty() => {
                request.variables.push(Variable::new(parameter_name, row.value));
            }
            Some("formData") => form_fields.push(KeyValue { enabled: true, ..row }),
            Some("body") => body_schema = Some(parameter),
            _ => {}
        }
    }
    request.url = format!("{{{{base_url}}}}{templated}");
    request.set_params(params);

    if is_v3 {
        let content = &resolve(document, &operation["requestBody"])["content"];
        if let Some(media) = content.get("application/json") {
            request.body = json_body(document, media);
            request.headers.push(KeyValue::new("Content-Type", "application/json"));
        } else if let Some(media) = content.get("application/x-www-form-urlencoded") {
            request.body = Body::Form { fields: schema_fields(document, &media["schema"]) };
        } else if let Some((media_type, media)) = content.as_object().and_then(|c| c.iter().next())
            && let Some(kind) = RawKind::from_content_type(media_type)
        {
            let example = scalar(&media["example"]).unwrap_or_default();
            if !example.is_empty() {
                request.body = Body::Raw { kind, content: example };
            }
            request.headers.push(KeyValue::new("Content-Type", media_type.as_str()));
        }
    } else if let Some(parameter) = body_schema {
        request.body = json_body(document, parameter);
        request.headers.push(KeyValue::new("Content-Type", "application/json"));
    } else if !form_fields.is_empty() {
        request.body = Body::Form { fields: form_fields };
    }
    request
}

fn json_body(document: &Value, media: &Value) -> Body {
    let example = match media.get("example") {
        Some(example) => example.clone(),
        None => match media["examples"].as_object().and_then(|e| e.values().next()) {
            Some(first) => resolve(document, first)["value"].clone(),
            None => example_of(document, &media["schema"], EXAMPLE_DEPTH),
        },
    };
    match serde_json::to_string_pretty(&example) {
        Ok(content) if !example.is_null() => Body::Raw { kind: RawKind::Json, content },
        _ => Body::None,
    }
}

fn schema_fields(document: &Value, schema: &Value) -> Vec<KeyValue> {
    let schema = resolve(document, schema);
    schema["properties"]
        .as_object()
        .map(|properties| {
            properties
                .iter()
                .map(|(name, property)| {
                    let example = example_of(document, property, 1);
                    KeyValue::new(name.as_str(), scalar(&example).unwrap_or_default())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A plausible value for a schema: explicit examples and defaults first, then
/// a placeholder of the right type.
fn example_of(document: &Value, schema: &Value, depth: usize) -> Value {
    let schema = resolve(document, schema);
    if let Some(example) = schema.get("example").or_else(|| schema.get("default")) {
        return example.clone();
    }
    if let Some(first) = schema["enum"].as_array().and_then(|e| e.first()) {
        return first.clone();
    }
    if depth == 0 {
        return Value::Null;
    }
    for combinator in ["allOf", "oneOf", "anyOf"] {
        if let Some(parts) = schema[combinator].as_array() {
            if combinator != "allOf" {
                return parts
                    .first()
                    .map(|p| example_of(document, p, depth - 1))
                    .unwrap_or(Value::Null);
            }
            let mut merged = Map::new();
            for part in parts {
                if let Value::Object(object) = example_of(document, part, depth - 1) {
                    merged.extend(object);
                }
            }
            return Value::Object(merged);
        }
    }
    let kind = schema["type"].as_str().unwrap_or(if schema.get("properties").is_some() {
        "object"
    } else {
        ""
    });
    match kind {
        "object" => {
            let mut object = Map::new();
            if let Some(properties) = schema["properties"].as_object() {
                for (name, property) in properties {
                    if resolve(document, property)["readOnly"].as_bool() == Some(true) {
                        continue;
                    }
                    object.insert(name.clone(), example_of(document, property, depth - 1));
                }
            }
            Value::Object(object)
        }
        "array" => json!([example_of(document, &schema["items"], depth - 1)]),
        "string" => match schema["format"].as_str() {
            Some("date-time") => json!("2026-01-01T00:00:00Z"),
            Some("date") => json!("2026-01-01"),
            Some("uuid") => json!("00000000-0000-0000-0000-000000000000"),
            Some("email") => json!("user@example.com"),
            _ => json!(""),
        },
        "integer" => json!(0),
        "number" => json!(0.0),
        "boolean" => json!(false),
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PETSTORE: &str = r##"
openapi: 3.0.3
info: { title: Pet Store, version: "1.0" }
servers:
  - url: "https://{env}.pets.test/v1/"
    variables: { env: { default: api } }
security: [ { bearerAuth: [] } ]
paths:
  /pets:
    parameters:
      - { name: X-Tenant, in: header, required: true, schema: { type: string, default: acme } }
    get:
      summary: List pets
      tags: [pets]
      parameters:
        - { name: limit, in: query, required: true, description: "Page size", schema: { type: integer, default: 20 } }
        - { name: tag, in: query, schema: { type: string } }
    post:
      operationId: createPet
      tags: [pets]
      requestBody:
        content:
          application/json:
            schema: { $ref: "#/components/schemas/NewPet" }
  /pets/{petId}:
    get:
      parameters:
        - { $ref: "#/components/parameters/PetId" }
components:
  parameters:
    PetId: { name: petId, in: path, required: true, schema: { type: integer }, example: 7 }
  securitySchemes:
    bearerAuth: { type: http, scheme: bearer }
  schemas:
    NewPet:
      type: object
      properties:
        id: { type: integer, readOnly: true }
        name: { type: string, example: Rex }
        kind: { type: string, enum: [dog, cat] }
        born: { type: string, format: date }
        owner: { $ref: "#/components/schemas/Owner" }
        tags: { type: array, items: { type: string } }
    Owner:
      allOf:
        - { type: object, properties: { email: { type: string, format: email } } }
        - { type: object, properties: { pets: { type: array, items: { $ref: "#/components/schemas/NewPet" } } } }
"##;

    #[test]
    fn openapi_3_yaml_becomes_tagged_requests() {
        assert!(OpenApiImporter.detect(PETSTORE));
        let preview = OpenApiImporter.import(PETSTORE).expect("imports");
        let collection = &preview.collections[0];
        assert_eq!(collection.name, "Pet Store");
        assert_eq!(
            collection.variables,
            vec![Variable::new("base_url", "https://api.pets.test/v1")]
        );
        assert_eq!(collection.auth, Auth::Bearer { token: "{{token}}".into() });
        assert_eq!(preview.request_count(), 3);

        let pets = &collection.folders[0];
        let list = &pets.requests[0];
        assert_eq!(list.name, "List pets");
        assert_eq!(list.url, "{{base_url}}/pets?limit=20");
        assert_eq!(list.params[0].description, "Page size");
        assert!(!list.params[1].enabled);
        assert_eq!(list.headers[0], KeyValue::new("X-Tenant", "acme"));

        let create = &pets.requests[1];
        assert_eq!(create.name, "createPet");
        let Body::Raw { kind: RawKind::Json, content } = &create.body else {
            panic!("json body expected")
        };
        let body: Value = serde_json::from_str(content).expect("json");
        assert_eq!(body["name"], "Rex");
        assert_eq!(body["kind"], "dog");
        assert_eq!(body["born"], "2026-01-01");
        assert_eq!(body["owner"]["email"], "user@example.com");
        assert!(body.get("id").is_none(), "read-only fields are not sent");
        assert_eq!(body["tags"], json!([""]));

        let by_id = &collection.requests[0];
        assert_eq!(by_id.url, "{{base_url}}/pets/{{petId}}");
        assert_eq!(by_id.variables, vec![Variable::new("petId", "7")]);
        assert_eq!(by_id.name, "GET /pets/{petId}");
    }

    #[test]
    fn recursive_schemas_terminate() {
        let source = r##"{"openapi":"3.1.0","info":{"title":"T","version":"1"},"paths":{"/n":{"post":{"requestBody":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Node"}}}}}}},"components":{"schemas":{"Node":{"type":"object","properties":{"next":{"$ref":"#/components/schemas/Node"}}}}}}"##;
        let preview = OpenApiImporter.import(source).expect("imports");
        assert!(matches!(preview.collections[0].requests[0].body, Body::Raw { .. }));
    }

    #[test]
    fn swagger_2_is_supported() {
        let source = r#"{"swagger":"2.0","info":{"title":"Legacy","version":"1"},"host":"legacy.test","basePath":"/api/","schemes":["http"],
          "securityDefinitions":{"key":{"type":"apiKey","name":"X-Key","in":"query"}},"security":[{"key":[]}],
          "paths":{"/users":{"post":{"summary":"Create user","parameters":[
            {"name":"body","in":"body","schema":{"type":"object","properties":{"name":{"type":"string","default":"ana"}}}}]}},
            "/login":{"post":{"parameters":[{"name":"user","in":"formData","type":"string","default":"ana"}]}}}}"#;
        let preview = OpenApiImporter.import(source).expect("imports");
        let collection = &preview.collections[0];
        assert_eq!(collection.variables[0].value, "http://legacy.test/api");
        assert_eq!(
            collection.auth,
            Auth::ApiKey {
                key: "X-Key".into(),
                value: "{{secret:api_key}}".into(),
                placement: ApiKeyPlacement::Query
            }
        );
        let create = collection.requests.iter().find(|r| r.name == "Create user").expect("request");
        assert!(matches!(&create.body, Body::Raw { content, .. } if content.contains("\"ana\"")));
        let login =
            collection.requests.iter().find(|r| r.url.ends_with("/login")).expect("request");
        assert_eq!(login.body, Body::Form { fields: vec![KeyValue::new("user", "ana")] });
    }

    #[test]
    fn documents_without_paths_are_refused() {
        assert!(matches!(
            OpenApiImporter.import("openapi: 3.0.0\ninfo: {title: T, version: '1'}\n"),
            Err(ImportError::Invalid { .. })
        ));
        assert!(matches!(
            OpenApiImporter.import("openapi: [unclosed"),
            Err(ImportError::Invalid { .. })
        ));
    }
}
