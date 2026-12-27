use std::path::{Path, PathBuf};

use bytes::Bytes;
use relay_domain::ports::SecretStore;
use relay_domain::{
    Auth, Body, ExecutionError, ExecutionErrorKind, ExecutionLimits, Folder, MultipartValue,
    RequestDefinition, ResolvedBody, ResolvedPart, ResolvedPartValue, ResolvedRequest, Variable,
    VariableLayer, VariableScope, Workspace,
};
use relay_variables::{ResolveProblem, Resolver, SecretLookup, UsedVariable};

/// Where a request sits: everything outside the request that shapes how it
/// resolves. All fields are optional so a scratch request with no workspace
/// still runs.
#[derive(Clone, Copy, Default)]
pub struct RequestScope<'a> {
    pub workspace: Option<&'a Workspace>,
    /// The folders that contain the request, outermost (the collection) first.
    pub folders: &'a [&'a Folder],
    /// `@name = value` lines at the top of the request's file.
    pub file_variables: &'a [Variable],
    /// The request file's path relative to `.relay`; relative body files
    /// resolve against its directory.
    pub file: Option<&'a str>,
    pub environment: Option<&'a str>,
    /// Values set for this run only (the Execution scope).
    pub execution_variables: &'a [Variable],
    pub globals: &'a [Variable],
}

/// The variable layers that apply to `request`, highest priority first.
pub fn layers_for(request: &RequestDefinition, scope: &RequestScope<'_>) -> Vec<VariableLayer> {
    let mut layers =
        vec![VariableLayer::new(VariableScope::Request, "request", request.variables.clone())];
    if !scope.file_variables.is_empty() {
        layers.push(VariableLayer::new(
            VariableScope::Request,
            "file",
            scope.file_variables.to_vec(),
        ));
    }
    if !scope.execution_variables.is_empty() {
        layers.push(VariableLayer::new(
            VariableScope::Execution,
            "this run",
            scope.execution_variables.to_vec(),
        ));
    }
    // Nearest folder first; the outermost folder is the collection.
    for (depth, folder) in scope.folders.iter().enumerate().rev() {
        let kind = if depth == 0 { VariableScope::Collection } else { VariableScope::Folder };
        layers.push(VariableLayer::new(kind, folder.name.clone(), folder.config.variables.clone()));
    }
    if let Some(workspace) = scope.workspace {
        if let Some(environment) = scope.environment.and_then(|name| workspace.environment(name)) {
            layers.push(VariableLayer::new(
                VariableScope::Environment,
                environment.name.clone(),
                environment.variables.clone(),
            ));
        }
        layers.push(VariableLayer::new(
            VariableScope::Workspace,
            workspace.config.name.clone(),
            workspace.config.variables.clone(),
        ));
    }
    layers.push(VariableLayer::new(VariableScope::Global, "global", scope.globals.to_vec()));
    layers
}

/// The auth that applies after inheritance: request, then folders from the
/// nearest out, then the workspace.
pub(crate) fn effective_auth<'a>(
    request: &'a RequestDefinition,
    scope: &RequestScope<'a>,
) -> &'a Auth {
    let mut chain: Vec<&Auth> = vec![&request.auth];
    chain.extend(scope.folders.iter().rev().map(|folder| &folder.config.auth));
    if let Some(workspace) = scope.workspace {
        chain.push(&workspace.config.auth);
    }
    Auth::effective(chain)
}

struct StoreLookup<'a> {
    store: &'a dyn SecretStore,
    scope: &'a RequestScope<'a>,
}

impl SecretLookup for StoreLookup<'_> {
    fn secret(&self, name: &str) -> Result<Option<String>, String> {
        let Some(workspace) = self.scope.workspace else { return Ok(None) };
        relay_secrets::lookup(self.store, workspace.config.id, self.scope.environment, name)
            .map_err(|error| error.to_string())
    }
}

/// A request ready to send, and how it got that way.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub request: ResolvedRequest,
    /// Variables that were substituted, with their origin.
    pub used: Vec<UsedVariable>,
    pub auth: Auth,
}

struct Collector<'a> {
    resolver: Resolver<'a>,
    reveal: bool,
    used: Vec<UsedVariable>,
    problems: Vec<ResolveProblem>,
    secrets: Vec<String>,
}

impl Collector<'_> {
    fn resolve(&mut self, template: &str) -> String {
        let resolution = if self.reveal {
            self.resolver.resolve(template)
        } else {
            self.resolver.preview(template)
        };
        for used in resolution.used {
            if !self.used.iter().any(|u| u.name == used.name) {
                self.used.push(used);
            }
        }
        for problem in resolution.problems {
            if !self.problems.contains(&problem) {
                self.problems.push(problem);
            }
        }
        self.secrets.extend(resolution.secret_values);
        resolution.text
    }
}

fn body_path(scope: &RequestScope<'_>, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match (scope.workspace, scope.file) {
        (Some(workspace), Some(file)) => {
            let directory = Path::new(file).parent().unwrap_or(Path::new(""));
            workspace.root.join(relay_workspace::RELAY_DIR).join(directory).join(path)
        }
        _ => path.to_path_buf(),
    }
}

/// Resolves `request` against its scope into what goes on the wire.
///
/// With `reveal` off, secrets are never read and appear as `••••••`: that is
/// the mode for previews and for snippets meant to be shared.
pub fn prepare(
    request: &RequestDefinition,
    scope: &RequestScope<'_>,
    secrets: &dyn SecretStore,
    defaults: &ExecutionLimits,
    reveal: bool,
) -> Result<Prepared, ExecutionError> {
    let layers = layers_for(request, scope);
    let lookup = StoreLookup { store: secrets, scope };
    let mut collector = Collector {
        resolver: Resolver::new(&layers).with_secrets(&lookup),
        reveal,
        used: Vec::new(),
        problems: Vec::new(),
        secrets: Vec::new(),
    };

    let url = collector.resolve(request.url.trim());
    let mut headers: Vec<(String, String)> = Vec::new();
    for header in request.headers.iter().filter(|h| h.enabled && !h.key.trim().is_empty()) {
        headers.push((collector.resolve(header.key.trim()), collector.resolve(&header.value)));
    }

    let has_content_type =
        headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
    let body = match &request.body {
        Body::None => ResolvedBody::None,
        Body::Raw { content, .. } => ResolvedBody::Bytes(Bytes::from(collector.resolve(content))),
        Body::Form { fields } => ResolvedBody::Form(
            fields
                .iter()
                .filter(|f| f.enabled && !f.key.is_empty())
                .map(|f| (collector.resolve(&f.key), collector.resolve(&f.value)))
                .collect(),
        ),
        Body::Multipart { fields } => ResolvedBody::Multipart(
            fields
                .iter()
                .filter(|f| f.enabled && !f.name.is_empty())
                .map(|field| ResolvedPart {
                    name: collector.resolve(&field.name),
                    value: match &field.value {
                        MultipartValue::Text(text) => {
                            ResolvedPartValue::Text(collector.resolve(text))
                        }
                        MultipartValue::File(path) => {
                            ResolvedPartValue::File(body_path(scope, &collector.resolve(path)))
                        }
                    },
                    content_type: field.content_type.clone(),
                })
                .collect(),
        ),
        Body::Binary { path } => ResolvedBody::File(body_path(scope, &collector.resolve(path))),
    };
    if !has_content_type
        && !matches!(body, ResolvedBody::None | ResolvedBody::Form(_))
        && let Some(content_type) = request.body.default_content_type()
    {
        headers.push(("Content-Type".into(), content_type.to_string()));
    }

    let auth = match effective_auth(request, scope) {
        Auth::Inherit | Auth::None => Auth::None,
        Auth::Bearer { token } => Auth::Bearer { token: collector.resolve(token) },
        Auth::Basic { username, password } => Auth::Basic {
            username: collector.resolve(username),
            password: collector.resolve(password),
        },
        Auth::ApiKey { key, value, placement } => Auth::ApiKey {
            key: collector.resolve(key),
            value: collector.resolve(value),
            placement: *placement,
        },
    };

    if !collector.problems.is_empty() {
        let list: Vec<String> = collector.problems.iter().map(ToString::to_string).collect();
        let message = match list.as_slice() {
            [single] => format!("The request was not sent: {single}."),
            many => {
                format!("The request was not sent: {} variables could not be resolved.", many.len())
            }
        };
        return Err(ExecutionError::new(ExecutionErrorKind::UnresolvedVariable, message)
            .with_detail(list.join("\n")));
    }

    let mut limits = defaults.clone();
    if let Some(timeout) = request.settings.timeout_ms {
        limits.timeout_ms = timeout;
    }
    if let Some(follow) = request.settings.follow_redirects {
        limits.follow_redirects = follow;
    }
    if let Some(max) = request.settings.max_redirects {
        limits.max_redirects = max;
    }
    if let Some(verify) = request.settings.verify_tls {
        limits.verify_tls = verify;
    }

    // What the user typed into a credential field is a secret whether or not
    // it came from the store.
    match &auth {
        Auth::Bearer { token } => collector.secrets.push(token.clone()),
        Auth::Basic { password, .. } => collector.secrets.push(password.clone()),
        Auth::ApiKey { value, .. } => collector.secrets.push(value.clone()),
        Auth::Inherit | Auth::None => {}
    }
    collector.secrets.retain(|s| !s.is_empty());
    collector.secrets.sort();
    collector.secrets.dedup();

    let mut resolved = ResolvedRequest {
        method: request.method.clone(),
        url,
        headers,
        body,
        limits,
        secret_values: collector.secrets,
    };
    crate::auth::apply(&auth, &mut resolved)?;
    Ok(Prepared { request: resolved, used: collector.used, auth })
}

#[cfg(test)]
mod tests {
    use relay_domain::workspace::FORMAT_VERSION;
    use relay_domain::{
        ApiKeyPlacement, Environment, FolderConfig, KeyValue, Method, RawKind, RequestSettings,
        SecretReference, WorkspaceConfig, WorkspaceId,
    };
    use relay_secrets::MemoryStore;

    use super::*;

    fn workspace() -> Workspace {
        Workspace {
            root: PathBuf::from("/project"),
            config: WorkspaceConfig {
                format_version: FORMAT_VERSION,
                id: WorkspaceId::new(),
                name: "Shop".into(),
                auth: Auth::Bearer { token: "{{token}}".into() },
                variables: vec![
                    Variable::new("base_url", "https://workspace.test"),
                    Variable::new("token", "ws-token"),
                ],
            },
            tree: Folder::default(),
            environments: vec![Environment {
                name: "staging".into(),
                variables: vec![Variable::new("base_url", "https://staging.test")],
                secrets: vec!["password".into()],
                protected: false,
            }],
            problems: Vec::new(),
        }
    }

    fn folder(name: &str, auth: Auth, variables: &[(&str, &str)]) -> Folder {
        Folder {
            path: format!("collections/{name}"),
            name: name.into(),
            config: FolderConfig {
                auth,
                variables: variables.iter().map(|(n, v)| Variable::new(*n, *v)).collect(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn variables_resolve_by_scope_priority() {
        let workspace = workspace();
        let collection =
            folder("customers", Auth::Inherit, &[("page", "1"), ("who", "collection")]);
        let inner = folder("admin", Auth::Inherit, &[("who", "folder")]);
        let folders = [&collection, &inner];
        let globals = [Variable::new("who", "global"), Variable::new("only_global", "g")];
        let run = [Variable::new("page", "9")];
        let mut request = RequestDefinition::new("List");
        request.url = "{{base_url}}/customers?page={{page}}&who={{who}}&g={{only_global}}".into();
        let scope = RequestScope {
            workspace: Some(&workspace),
            folders: &folders,
            environment: Some("staging"),
            execution_variables: &run,
            globals: &globals,
            ..Default::default()
        };
        let prepared =
            prepare(&request, &scope, &MemoryStore::new(), &ExecutionLimits::default(), true)
                .expect("prepares");
        assert_eq!(prepared.request.url, "https://staging.test/customers?page=9&who=folder&g=g");
        let origin = |name: &str| prepared.used.iter().find(|u| u.name == name).map(|u| u.scope);
        assert_eq!(origin("base_url"), Some(VariableScope::Environment));
        assert_eq!(origin("page"), Some(VariableScope::Execution));
        assert_eq!(origin("who"), Some(VariableScope::Folder));

        request.variables = vec![Variable::new("who", "request")];
        let prepared =
            prepare(&request, &scope, &MemoryStore::new(), &ExecutionLimits::default(), true)
                .expect("prepares");
        assert!(prepared.request.url.contains("who=request"));
    }

    #[test]
    fn auth_is_inherited_from_the_nearest_scope_that_sets_one() {
        let workspace = workspace();
        let mut request = RequestDefinition::new("R");
        request.url = "https://a.test".into();
        let defaults = ExecutionLimits::default();
        let store = MemoryStore::new();

        let scope = RequestScope { workspace: Some(&workspace), ..Default::default() };
        let prepared = prepare(&request, &scope, &store, &defaults, true).expect("prepares");
        assert_eq!(prepared.request.header("authorization"), Some("Bearer ws-token"));

        let collection =
            folder("c", Auth::Basic { username: "ana".into(), password: "pw".into() }, &[]);
        let inner = folder("i", Auth::Inherit, &[]);
        let folders = [&collection, &inner];
        let scope =
            RequestScope { workspace: Some(&workspace), folders: &folders, ..Default::default() };
        let prepared = prepare(&request, &scope, &store, &defaults, true).expect("prepares");
        assert_eq!(prepared.request.header("authorization"), Some("Basic YW5hOnB3"));
        assert!(prepared.request.secret_values.contains(&"pw".to_string()));
        assert!(prepared.request.secret_values.contains(&"YW5hOnB3".to_string()));

        request.auth = Auth::None;
        let prepared = prepare(&request, &scope, &store, &defaults, true).expect("prepares");
        assert_eq!(prepared.request.header("authorization"), None);

        request.auth = Auth::ApiKey {
            key: "api key".into(),
            value: "a/b c".into(),
            placement: ApiKeyPlacement::Query,
        };
        request.url = "https://a.test/x?page=1#top".into();
        let prepared = prepare(&request, &scope, &store, &defaults, true).expect("prepares");
        assert_eq!(prepared.request.url, "https://a.test/x?page=1&api+key=a%2Fb+c#top");

        request.auth = Auth::Bearer { token: "explicit".into() };
        request.headers = vec![KeyValue::new("Authorization", "Custom wins")];
        let prepared = prepare(&request, &scope, &store, &defaults, true).expect("prepares");
        assert_eq!(prepared.request.headers.len(), 1);
        assert_eq!(prepared.request.header("authorization"), Some("Custom wins"));
    }

    #[test]
    fn secrets_come_from_the_store_and_are_redactable() {
        let workspace = workspace();
        let store = MemoryStore::new();
        store
            .set(
                &SecretReference {
                    workspace: workspace.config.id,
                    environment: Some("staging".into()),
                    name: "password".into(),
                },
                "hunter2",
            )
            .expect("sets");
        let mut request = RequestDefinition::new("Login");
        request.method = Method::post();
        request.url = "{{base_url}}/login".into();
        request.auth = Auth::None;
        request.body = Body::Raw {
            kind: RawKind::Json,
            content: "{\"password\": \"{{secret:password}}\"}".into(),
        };
        let scope = RequestScope {
            workspace: Some(&workspace),
            environment: Some("staging"),
            ..Default::default()
        };

        let prepared =
            prepare(&request, &scope, &store, &ExecutionLimits::default(), true).expect("prepares");
        assert_eq!(
            prepared.request.body,
            ResolvedBody::Bytes(Bytes::from_static(b"{\"password\": \"hunter2\"}"))
        );
        assert_eq!(prepared.request.header("content-type"), Some("application/json"));
        assert_eq!(prepared.request.redact("pw=hunter2"), "pw=••••••");

        let preview = prepare(&request, &scope, &store, &ExecutionLimits::default(), false)
            .expect("prepares");
        assert_eq!(
            preview.request.body,
            ResolvedBody::Bytes(Bytes::from("{\"password\": \"••••••\"}"))
        );
        assert!(!preview.request.secret_values.contains(&"hunter2".to_string()));

        // The secret belongs to staging only.
        let local =
            RequestScope { workspace: Some(&workspace), environment: None, ..Default::default() };
        let error = prepare(&request, &local, &store, &ExecutionLimits::default(), true)
            .expect_err("missing");
        assert_eq!(error.kind, ExecutionErrorKind::UnresolvedVariable);
        assert!(error.message.contains("password"));
        assert!(!format!("{error:?}").contains("hunter2"));
    }

    #[test]
    fn unresolved_variables_stop_the_request_and_are_all_listed() {
        let mut request = RequestDefinition::new("R");
        request.url = "{{host}}/x".into();
        request.headers =
            vec![KeyValue::new("X-A", "{{a}}"), KeyValue::disabled("X-Off", "{{ignored}}")];
        let error = prepare(
            &request,
            &RequestScope::default(),
            &MemoryStore::new(),
            &ExecutionLimits::default(),
            true,
        )
        .expect_err("unresolved");
        assert_eq!(error.kind, ExecutionErrorKind::UnresolvedVariable);
        let detail = error.detail.expect("detail");
        assert!(
            detail.contains("host") && detail.contains("`{{a}}`") && !detail.contains("ignored"),
            "{detail}"
        );
    }

    #[test]
    fn request_settings_override_the_defaults_and_files_resolve_beside_the_request() {
        let workspace = workspace();
        let mut request = RequestDefinition::new("Upload");
        request.method = Method::post();
        request.url = "https://a.test/up".into();
        request.auth = Auth::None;
        request.settings = RequestSettings {
            timeout_ms: Some(500),
            follow_redirects: Some(false),
            max_redirects: Some(1),
            verify_tls: Some(false),
        };
        request.body = Body::Binary { path: "./data/payload.bin".into() };
        let scope = RequestScope {
            workspace: Some(&workspace),
            file: Some("collections/uploads/upload.http"),
            ..Default::default()
        };
        let prepared =
            prepare(&request, &scope, &MemoryStore::new(), &ExecutionLimits::default(), true)
                .expect("prepares");
        assert_eq!(prepared.request.limits.timeout_ms, 500);
        assert!(!prepared.request.limits.follow_redirects && !prepared.request.limits.verify_tls);
        assert_eq!(prepared.request.limits.max_redirects, 1);
        let ResolvedBody::File(path) = &prepared.request.body else { panic!("file body expected") };
        assert!(
            path.ends_with(Path::new(".relay/collections/uploads/data/payload.bin")),
            "{path:?}"
        );
        assert_eq!(prepared.request.header("content-type"), Some("application/octet-stream"));
    }
}
