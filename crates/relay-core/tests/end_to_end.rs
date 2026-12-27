//! The whole core without a user interface: a workspace on disk, a request
//! resolved against its scopes, sent to a local server and remembered.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use relay_core::domain::ports::{RequestRepository, SecretStore, WorkspaceRepository};
use relay_core::domain::{
    Auth, Body, Environment, ExecutionErrorKind, ExecutionState, FolderConfig, HistoryFilter,
    KeyValue, Method, RawKind, RequestDefinition, SecretReference, Variable,
};
use relay_core::workspace::FsWorkspace;
use relay_core::{ExecutionEvent, Relay, RequestScope, RunInfo};

/// Answers every request with a JSON echo of its head and body.
fn echo_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            std::thread::spawn(move || {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(read) = stream.read(&mut chunk) else { return };
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
                    let length: usize = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().to_string())
                        })
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    if buffer.len() < end + 4 + length {
                        continue;
                    }
                    if head.starts_with("GET /slow") {
                        std::thread::sleep(std::time::Duration::from_secs(20));
                    }
                    let body =
                        String::from_utf8_lossy(&buffer[end + 4..end + 4 + length]).into_owned();
                    let payload = serde_json::json!({ "head": head, "body": body }).to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                        payload.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    return;
                }
            });
        }
    });
    format!("http://{addr}")
}

#[test]
fn a_saved_request_resolves_runs_and_is_remembered() {
    let server = echo_server();
    let project = tempfile::tempdir().expect("temp dir");
    let data = tempfile::tempdir().expect("temp dir");
    let secrets = Arc::new(relay_secrets::MemoryStore::new());
    let relay = Relay::with_secrets(data.path(), secrets.clone()).expect("core opens");

    // Build a workspace the way the interface would.
    let root = project.path();
    let created = FsWorkspace.create(root, "Shop").expect("workspace");
    FsWorkspace
        .save_environment(
            root,
            &Environment {
                name: "local".into(),
                variables: vec![Variable::new("base_url", server.clone())],
                secrets: vec!["api_key".into()],
                protected: false,
            },
        )
        .expect("environment");
    secrets
        .set(
            &SecretReference {
                workspace: created.config.id,
                environment: Some("local".into()),
                name: "api_key".into(),
            },
            "sk-live-42",
        )
        .expect("secret");
    FsWorkspace.create_folder(root, "collections/customers").expect("folder");
    FsWorkspace
        .save_folder_config(
            root,
            "collections/customers",
            &FolderConfig {
                auth: Auth::Bearer { token: "{{secret:api_key}}".into() },
                variables: vec![Variable::new("resource", "customers")],
                ..Default::default()
            },
        )
        .expect("folder config");
    let mut definition = RequestDefinition::new("Create customer");
    definition.method = Method::post();
    definition.set_url("{{base_url}}/{{resource}}?source=relay");
    definition.headers = vec![KeyValue::new("X-Request", "{{$uuid}}")];
    definition.body = Body::Raw { kind: RawKind::Json, content: "{\"name\": \"Armando\"}".into() };
    FsWorkspace.create_request(root, "collections/customers", &definition).expect("request");

    // Reload from disk: files are the source of truth.
    let workspace = FsWorkspace.load(root).expect("loads");
    assert!(workspace.problems.is_empty(), "{:?}", workspace.problems);
    let (entry, folders) = workspace.find_request(definition.id).expect("request on disk");
    assert_eq!(entry.definition, relay_core::workspace::normalize(&definition));
    let scope = RequestScope {
        workspace: Some(&workspace),
        folders: &folders,
        file_variables: &entry.file_variables,
        file: Some(&entry.file),
        environment: Some("local"),
        ..Default::default()
    };

    let prepared = relay.prepare(&entry.definition, &scope, true).expect("prepares");
    assert_eq!(prepared.request.url, format!("{server}/customers?source=relay"));
    let handle = relay.execute(
        prepared,
        RunInfo {
            workspace: Some(workspace.config.id),
            environment: Some("local".into()),
            definition: Some(entry.definition.clone()),
        },
    );
    let mut saw_running = false;
    let response = loop {
        match handle.events.recv_blocking().expect("event") {
            ExecutionEvent::State(ExecutionState::Running) => saw_running = true,
            ExecutionEvent::Finished(result) => break result.expect("response"),
            _ => {}
        }
    };
    assert!(saw_running);
    assert_eq!(response.status, 200);
    let echo: serde_json::Value = serde_json::from_slice(response.body.bytes()).expect("json");
    let head = echo["head"].as_str().expect("head").to_ascii_lowercase();
    assert!(head.starts_with("post /customers?source=relay"), "{head}");
    assert!(head.contains("authorization: bearer sk-live-42"));
    assert!(head.contains("content-type: application/json"));
    assert_eq!(echo["body"], "{\"name\": \"Armando\"}");
    assert_eq!(relay.active_executions(), 0);

    // The history has the run, without the secret.
    let history = relay
        .history(&HistoryFilter { workspace: Some(workspace.config.id), ..Default::default() })
        .expect("history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].status, Some(200));
    assert_eq!(history[0].environment.as_deref(), Some("local"));
    let stored = serde_json::to_string(&history[0]).expect("json");
    assert!(!stored.contains("sk-live-42"), "the secret leaked into the history: {stored}");

    // A snippet for sharing never reads the secret either.
    let shared = relay.prepare(&entry.definition, &scope, false).expect("prepares");
    let curl = relay_core::exporters::exporter("curl").expect("curl").export(&shared.request);
    assert!(curl.contains("/customers?source=relay") && !curl.contains("sk-live-42"), "{curl}");
}

#[test]
fn executions_cancel_and_settings_persist() {
    let server = echo_server();
    let data = tempfile::tempdir().expect("temp dir");
    {
        let relay = Relay::with_secrets(data.path(), Arc::new(relay_secrets::MemoryStore::new()))
            .expect("opens");
        let mut slow = RequestDefinition::new("Slow");
        slow.url = format!("{server}/slow");
        let prepared = relay.prepare(&slow, &RequestScope::default(), true).expect("prepares");
        let started = std::time::Instant::now();
        let handle = relay
            .execute(prepared, RunInfo { definition: Some(slow.clone()), ..Default::default() });
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert_eq!(relay.active_executions(), 1);
        handle.cancel();
        let error = handle.wait_blocking().expect_err("cancelled");
        assert_eq!(error.kind, ExecutionErrorKind::Cancelled);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        let history = relay.history(&HistoryFilter::default()).expect("history");
        assert_eq!(history[0].state, ExecutionState::Cancelled);

        relay
            .update_settings(|settings| {
                settings.timeout_ms = 1234;
                settings.save_history = false;
                settings.globals = vec![Variable::new("tenant", "acme")];
            })
            .expect("saved");
        let mut global = RequestDefinition::new("Global");
        global.url = format!("{server}/{{{{tenant}}}}");
        let prepared = relay.prepare(&global, &RequestScope::default(), true).expect("prepares");
        assert!(prepared.request.url.ends_with("/acme"));
        assert_eq!(prepared.request.limits.timeout_ms, 1234);
        relay
            .execute(prepared, RunInfo { definition: Some(global), ..Default::default() })
            .wait_blocking()
            .expect("response");
        assert_eq!(
            relay.history(&HistoryFilter::default()).expect("history").len(),
            1,
            "history is off"
        );
    }
    let reopened = Relay::with_secrets(data.path(), Arc::new(relay_secrets::MemoryStore::new()))
        .expect("reopens");
    assert_eq!(reopened.settings().timeout_ms, 1234);
    assert_eq!(reopened.settings().globals.len(), 1);
}

#[test]
fn imports_land_in_the_workspace_without_overwriting() {
    let project = tempfile::tempdir().expect("temp dir");
    let root = project.path();
    let workspace = FsWorkspace.create(root, "Imports").expect("workspace");
    let secrets = relay_secrets::MemoryStore::new();

    let (format, preview) = relay_core::importers::import_any(
        "curl -X POST https://a.test/customers -H 'Content-Type: application/json' -d '{\"a\":1}'",
    )
    .expect("imports");
    assert_eq!(format, "cURL");
    let outcome = relay_core::apply_import(root, &workspace, &preview, &secrets).expect("applies");
    assert_eq!(outcome.folders, vec!["collections/curl-import".to_string()]);

    let environment = r#"{"name":"staging","_postman_variable_scope":"environment","values":[
        {"key":"base_url","value":"https://s.test","enabled":true},
        {"key":"token","value":"tok-1","type":"secret","enabled":true}]}"#;
    let (_, preview) = relay_core::importers::import_any(environment).expect("imports");
    let workspace = FsWorkspace.load(root).expect("loads");
    let first = relay_core::apply_import(root, &workspace, &preview, &secrets).expect("applies");
    assert_eq!(first.environments, vec!["staging".to_string()]);
    assert_eq!(first.secrets_stored, 1);
    let workspace = FsWorkspace.load(root).expect("loads");
    let second = relay_core::apply_import(root, &workspace, &preview, &secrets).expect("applies");
    assert_eq!(second.environments, vec!["staging-2".to_string()]);

    let workspace = FsWorkspace.load(root).expect("loads");
    assert_eq!(workspace.request_count(), 1);
    assert_eq!(workspace.environments.len(), 2);
    let file =
        std::fs::read_to_string(root.join(".relay/environments/staging.toml")).expect("file");
    assert!(!file.contains("tok-1"), "{file}");
    assert_eq!(
        relay_secrets::lookup(&secrets, workspace.config.id, Some("staging"), "token")
            .expect("reads")
            .as_deref(),
        Some("tok-1")
    );

    let hits = relay_core::search::search(&workspace, "CUSTOMERS", 10);
    assert_eq!(hits.len(), 2, "{hits:?}");
}
