//! A request tab: the editable form of one request and the state of its
//! last execution.

use std::sync::Arc;
use std::time::Instant;

use gpui::{App, AppContext as _, Context, Entity, Subscription, UniformListScrollHandle, Window};
use gpui_base::input::{EditorState, InputEvent, InputState, TabSize};
use relay_core::ExecutionHandle;
use relay_core::domain::{
    ApiKeyPlacement, Auth, Body, ExecutionError, ExecutionState, KeyValue, Method, MultipartField,
    MultipartValue, RawKind, RequestDefinition, RequestSettings, Response, Variable,
};

use crate::app::RelayApp;
use crate::response::ViewData;

/// Which part of the interface an input belongs to; tells the application
/// what to recompute when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Url(u64),
    Params(u64),
    /// Any other field of the request in tab `.0`.
    Request(u64),
    /// The body editor of tab `.0`.
    Body(u64),
    /// Environment and workspace variable editors.
    Variables,
    /// Fields that only feed the view: filters, dialogs.
    View,
}

/// A single-line input and the subscription that reports its changes.
pub struct Field {
    pub state: Entity<InputState>,
    _subscription: Subscription,
}

impl Field {
    pub fn new(
        placeholder: &str,
        value: &str,
        owner: Owner,
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) -> Self {
        Self::build(placeholder, value, owner, false, window, cx)
    }

    /// A field whose value is drawn as dots.
    pub fn masked(
        placeholder: &str,
        value: &str,
        owner: Owner,
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) -> Self {
        Self::build(placeholder, value, owner, true, window, cx)
    }

    fn build(
        placeholder: &str,
        value: &str,
        owner: Owner,
        masked: bool,
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) -> Self {
        let placeholder = placeholder.to_string();
        let state =
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).masked(masked));
        if !value.is_empty() {
            let value = value.to_string();
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        let subscription =
            cx.subscribe_in(&state, window, move |this, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => this.input_changed(owner, window, cx),
                    InputEvent::PressEnter { .. } => this.input_enter(owner, window, cx),
                    _ => {}
                }
            });
        Self { state, _subscription: subscription }
    }

    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).value().to_string()
    }

    /// Replaces the value without reporting a change.
    pub fn set(&self, value: &str, window: &mut Window, cx: &mut App) {
        if self.state.read(cx).value().as_ref() != value {
            let value = value.to_string();
            self.state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.state.update(cx, |state, cx| state.focus(window, cx));
    }
}

/// A code editor and the subscription that reports its changes.
pub struct CodeField {
    pub state: Entity<EditorState>,
    _subscription: Subscription,
}

impl CodeField {
    pub fn new(
        language: &str,
        value: &str,
        owner: Owner,
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) -> Self {
        let palette = relay_ui::pal(cx);
        let language = language.to_string();
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .folding(true)
                .soft_wrap(false)
                .tab_size(TabSize { tab_size: 2, hard_tabs: false });
            state.set_highlighter_factory(crate::highlight::factory(palette), cx);
            state
        });
        if !value.is_empty() {
            let value = value.to_string();
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        let subscription =
            cx.subscribe_in(&state, window, move |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.input_changed(owner, window, cx);
                }
            });
        Self { state, _subscription: subscription }
    }

    pub fn text(&self, cx: &App) -> String {
        self.state.read(cx).value().to_string()
    }

    pub fn set(&self, value: &str, window: &mut Window, cx: &mut App) {
        if self.state.read(cx).value().as_ref() != value {
            let value = value.to_string();
            self.state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
    }

    /// Replaces the text as one undoable edit.
    pub fn replace_all(&self, value: &str, window: &mut Window, cx: &mut App) {
        let value = value.to_string();
        self.state.update(cx, |state, cx| state.replace_all(value, window, cx));
    }

    pub fn set_language(&self, language: &str, cx: &mut App) {
        let language = language.to_string();
        self.state.update(cx, |state, cx| {
            if state.language_name().as_ref() != language {
                state.set_highlighter(language, cx);
            }
        });
    }

    /// Re-tints the editor after a theme change.
    pub fn retheme(&self, cx: &mut App) {
        let palette = relay_ui::pal(cx);
        self.state.update(cx, |state, cx| {
            state.set_highlighter_factory(crate::highlight::factory(palette), cx);
            let language = state.language_name();
            state.set_highlighter(language, cx);
        });
    }
}

pub struct KvRow {
    pub id: u64,
    pub enabled: bool,
    pub key: Field,
    pub value: Field,
    pub description: Field,
    /// Multipart only: the value is a file path.
    pub is_file: bool,
}

/// An editable key/value table. It always ends in a blank row, so typing in
/// the last row is how rows are added.
pub struct KvTable {
    pub owner: Owner,
    pub rows: Vec<KvRow>,
    pub key_label: &'static str,
    pub value_label: &'static str,
    /// When set, the table is edited as `key: value` lines.
    pub bulk: Option<CodeField>,
    next_id: u64,
}

impl KvTable {
    pub fn new(owner: Owner, key_label: &'static str, value_label: &'static str) -> Self {
        Self { owner, rows: Vec::new(), key_label, value_label, bulk: None, next_id: 1 }
    }

    fn push_row(
        &mut self,
        item: &KeyValue,
        is_file: bool,
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) {
        let id = self.next_id;
        self.next_id += 1;
        self.rows.push(KvRow {
            id,
            enabled: item.enabled,
            key: Field::new(self.key_label, &item.key, self.owner, window, cx),
            value: Field::new(self.value_label, &item.value, self.owner, window, cx),
            description: Field::new("Description", &item.description, self.owner, window, cx),
            is_file,
        });
    }

    /// Shows `items`, reusing the rows that exist so focus and cursors survive.
    pub fn load(&mut self, items: &[KeyValue], window: &mut Window, cx: &mut Context<RelayApp>) {
        self.load_with_files(items, &[], window, cx);
    }

    pub fn load_with_files(
        &mut self,
        items: &[KeyValue],
        files: &[bool],
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) {
        self.rows.truncate(items.len());
        for (index, item) in items.iter().enumerate() {
            let is_file = files.get(index).copied().unwrap_or(false);
            if let Some(row) = self.rows.get_mut(index) {
                row.enabled = item.enabled;
                row.is_file = is_file;
                row.key.set(&item.key, window, cx);
                row.value.set(&item.value, window, cx);
                row.description.set(&item.description, window, cx);
            } else {
                self.push_row(item, is_file, window, cx);
            }
        }
        self.ensure_blank(window, cx);
        if let Some(bulk) = &self.bulk {
            bulk.set(&bulk_text(items), window, cx);
        }
    }

    /// Keeps exactly one blank row at the end.
    pub fn ensure_blank(&mut self, window: &mut Window, cx: &mut Context<RelayApp>) {
        let last_blank = self.rows.last().is_some_and(|row| row_is_blank(row, cx));
        if !last_blank {
            self.push_row(&KeyValue::new("", ""), false, window, cx);
        }
    }

    /// The rows that hold something.
    pub fn items(&self, cx: &App) -> Vec<KeyValue> {
        if let Some(bulk) = &self.bulk {
            return parse_bulk(&bulk.text(cx));
        }
        self.rows
            .iter()
            .filter(|row| !row_is_blank(row, cx))
            .map(|row| KeyValue {
                key: row.key.text(cx),
                value: row.value.text(cx),
                enabled: row.enabled,
                description: row.description.text(cx),
            })
            .collect()
    }

    /// The `is_file` flag of every row that holds something.
    pub fn files(&self, cx: &App) -> Vec<bool> {
        self.rows.iter().filter(|row| !row_is_blank(row, cx)).map(|row| row.is_file).collect()
    }

    pub fn count(&self, cx: &App) -> usize {
        self.items(cx).iter().filter(|item| item.enabled).count()
    }

    pub fn remove(&mut self, id: u64, window: &mut Window, cx: &mut Context<RelayApp>) {
        self.rows.retain(|row| row.id != id);
        self.ensure_blank(window, cx);
    }

    /// Moves row `id` to where row `before` is.
    pub fn move_row(&mut self, id: u64, before: u64) {
        let (Some(from), Some(to)) = (
            self.rows.iter().position(|r| r.id == id),
            self.rows.iter().position(|r| r.id == before),
        ) else {
            return;
        };
        if from == to {
            return;
        }
        let row = self.rows.remove(from);
        self.rows.insert(to.min(self.rows.len()), row);
    }

    pub fn toggle_bulk(&mut self, window: &mut Window, cx: &mut Context<RelayApp>) {
        match self.bulk.take() {
            Some(bulk) => {
                let items = parse_bulk(&bulk.text(cx));
                self.load(&items, window, cx);
            }
            None => {
                let text = bulk_text(&self.items(cx));
                self.bulk = Some(CodeField::new("text", &text, self.owner, window, cx));
            }
        }
    }
}

fn row_is_blank(row: &KvRow, cx: &App) -> bool {
    row.key.state.read(cx).text().len() == 0
        && row.value.state.read(cx).text().len() == 0
        && row.description.state.read(cx).text().len() == 0
}

/// `key: value` per line; a leading `#` disables the row.
pub fn bulk_text(items: &[KeyValue]) -> String {
    items
        .iter()
        .map(|item| format!("{}{}: {}", if item.enabled { "" } else { "# " }, item.key, item.value))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_bulk(text: &str) -> Vec<KeyValue> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (enabled, line) = match line.trim_start().strip_prefix('#') {
                Some(rest) => (false, rest.trim_start()),
                None => (true, line.trim_start()),
            };
            let (key, value) = match line.split_once(':') {
                Some((key, value)) => (key.trim(), value.trim()),
                None => match line.split_once('=') {
                    Some((key, value)) => (key.trim(), value.trim()),
                    None => (line.trim(), ""),
                },
            };
            KeyValue {
                key: key.to_string(),
                value: value.to_string(),
                enabled,
                description: String::new(),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyMode {
    None,
    Raw(RawKind),
    Form,
    Multipart,
    Binary,
}

impl BodyMode {
    pub fn label(self) -> &'static str {
        match self {
            BodyMode::None => "None",
            BodyMode::Raw(kind) => kind.label(),
            BodyMode::Form => "Form URL Encoded",
            BodyMode::Multipart => "Multipart Form",
            BodyMode::Binary => "Binary File",
        }
    }

    pub fn all() -> Vec<BodyMode> {
        let mut all = vec![BodyMode::None];
        all.extend(RawKind::ALL.into_iter().map(BodyMode::Raw));
        all.extend([BodyMode::Form, BodyMode::Multipart, BodyMode::Binary]);
        all
    }
}

pub fn language_of(kind: RawKind) -> &'static str {
    match kind {
        RawKind::Json => "json",
        RawKind::Xml => "xml",
        RawKind::Text => "text",
        RawKind::JavaScript => "javascript",
        RawKind::Html => "html",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthMode {
    Inherit,
    None,
    Bearer,
    Basic,
    ApiKey,
}

impl AuthMode {
    pub const ALL: [AuthMode; 5] =
        [AuthMode::Inherit, AuthMode::None, AuthMode::Bearer, AuthMode::Basic, AuthMode::ApiKey];

    pub fn label(self) -> &'static str {
        match self {
            AuthMode::Inherit => "Inherit from parent",
            AuthMode::None => "No Auth",
            AuthMode::Bearer => "Bearer Token",
            AuthMode::Basic => "Basic Auth",
            AuthMode::ApiKey => "API Key",
        }
    }

    pub fn of(auth: &Auth) -> Self {
        match auth {
            Auth::Inherit => AuthMode::Inherit,
            Auth::None => AuthMode::None,
            Auth::Bearer { .. } => AuthMode::Bearer,
            Auth::Basic { .. } => AuthMode::Basic,
            Auth::ApiKey { .. } => AuthMode::ApiKey,
        }
    }
}

/// The inputs of an authentication form. Used by requests, folders and the
/// workspace alike.
pub struct AuthForm {
    pub mode: AuthMode,
    pub token: Field,
    pub username: Field,
    pub password: Field,
    pub key: Field,
    pub value: Field,
    pub placement: ApiKeyPlacement,
}

impl AuthForm {
    pub fn new(auth: &Auth, owner: Owner, window: &mut Window, cx: &mut Context<RelayApp>) -> Self {
        let mut form = Self {
            mode: AuthMode::of(auth),
            token: Field::new("Token or {{secret:name}}", "", owner, window, cx),
            username: Field::new("Username", "", owner, window, cx),
            password: Field::masked("Password or {{secret:name}}", "", owner, window, cx),
            key: Field::new("Header or parameter name", "", owner, window, cx),
            value: Field::new("Value or {{secret:name}}", "", owner, window, cx),
            placement: ApiKeyPlacement::Header,
        };
        form.load(auth, window, cx);
        form
    }

    pub fn load(&mut self, auth: &Auth, window: &mut Window, cx: &mut App) {
        self.mode = AuthMode::of(auth);
        match auth {
            Auth::Bearer { token } => self.token.set(token, window, cx),
            Auth::Basic { username, password } => {
                self.username.set(username, window, cx);
                self.password.set(password, window, cx);
            }
            Auth::ApiKey { key, value, placement } => {
                self.key.set(key, window, cx);
                self.value.set(value, window, cx);
                self.placement = *placement;
            }
            Auth::Inherit | Auth::None => {}
        }
    }

    pub fn auth(&self, cx: &App) -> Auth {
        match self.mode {
            AuthMode::Inherit => Auth::Inherit,
            AuthMode::None => Auth::None,
            AuthMode::Bearer => Auth::Bearer { token: self.token.text(cx) },
            AuthMode::Basic => {
                Auth::Basic { username: self.username.text(cx), password: self.password.text(cx) }
            }
            AuthMode::ApiKey => Auth::ApiKey {
                key: self.key.text(cx),
                value: self.value.text(cx),
                placement: self.placement,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EditorTab {
    Params,
    Auth,
    Headers,
    Body,
    Variables,
    Scripts,
    Settings,
}

impl EditorTab {
    pub const ALL: [EditorTab; 7] = [
        EditorTab::Params,
        EditorTab::Auth,
        EditorTab::Headers,
        EditorTab::Body,
        EditorTab::Variables,
        EditorTab::Scripts,
        EditorTab::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EditorTab::Params => "Params",
            EditorTab::Auth => "Auth",
            EditorTab::Headers => "Headers",
            EditorTab::Body => "Body",
            EditorTab::Variables => "Vars",
            EditorTab::Scripts => "Scripts",
            EditorTab::Settings => "Settings",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResponseTab {
    Body,
    Headers,
    Cookies,
    Timeline,
    Raw,
}

impl ResponseTab {
    pub const ALL: [ResponseTab; 5] = [
        ResponseTab::Body,
        ResponseTab::Headers,
        ResponseTab::Cookies,
        ResponseTab::Timeline,
        ResponseTab::Raw,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ResponseTab::Body => "Body",
            ResponseTab::Headers => "Headers",
            ResponseTab::Cookies => "Cookies",
            ResponseTab::Timeline => "Timeline",
            ResponseTab::Raw => "Raw",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyView {
    Pretty,
    Raw,
    Tree,
    Preview,
}

/// Where a tab's request lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Not saved anywhere yet.
    Scratch,
    /// A request in the workspace: its file relative to `.relay`, its position
    /// in the file and the file's content hash when it was read.
    Saved { file: String, index: usize, hash: u64 },
}

/// The state of a tab's last execution.
pub struct Run {
    pub state: ExecutionState,
    pub handle: Option<ExecutionHandle>,
    pub started: Option<Instant>,
    pub received: u64,
    pub total: Option<u64>,
    pub response: Option<Arc<Response>>,
    pub error: Option<ExecutionError>,
    pub view_data: Option<Arc<ViewData>>,
    /// The request as sent, secrets masked, for the Raw view.
    pub sent: Option<String>,
    /// Counts executions so a late result of an earlier one is ignored.
    pub generation: u64,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            state: ExecutionState::Idle,
            handle: None,
            started: None,
            received: 0,
            total: None,
            response: None,
            error: None,
            view_data: None,
            sent: None,
            generation: 0,
        }
    }
}

pub struct RequestTab {
    pub key: u64,
    pub origin: Origin,
    /// The request as last saved or opened; the tab is dirty when the form
    /// no longer equals it.
    pub baseline: RequestDefinition,
    pub dirty: bool,
    /// The file changed on disk while the tab had unsaved edits.
    pub conflicted: bool,
    pub pinned: bool,
    pub name: String,
    pub method: Method,
    pub url: Field,
    pub params: KvTable,
    pub headers: KvTable,
    pub body_mode: BodyMode,
    pub body: CodeField,
    pub form: KvTable,
    pub multipart: KvTable,
    pub binary: Field,
    pub auth: AuthForm,
    pub variables: KvTable,
    pub pre_script: CodeField,
    pub post_script: CodeField,
    pub timeout: Field,
    pub max_redirects: Field,
    pub follow_redirects: Option<bool>,
    pub verify_tls: Option<bool>,
    pub editor_tab: EditorTab,
    /// Guards the URL <-> params mirror against echoing.
    pub syncing: bool,
    /// A JSON body's syntax error, if any.
    pub body_error: Option<String>,

    pub run: Run,
    pub response_tab: ResponseTab,
    pub body_view: BodyView,
    pub viewer: CodeField,
    /// What the viewer currently shows, so it is only refilled on change.
    pub viewer_shows: Option<(u64, ResponseTab, BodyView)>,
    pub tree_expanded: std::collections::HashSet<String>,
    pub tree_scroll: UniformListScrollHandle,
}

fn kv_to_variables(items: Vec<KeyValue>) -> Vec<Variable> {
    items
        .into_iter()
        .map(|item| Variable { name: item.key, value: item.value, enabled: item.enabled })
        .collect()
}

fn variables_to_kv(variables: &[Variable]) -> Vec<KeyValue> {
    variables
        .iter()
        .map(|v| KeyValue {
            key: v.name.clone(),
            value: v.value.clone(),
            enabled: v.enabled,
            description: String::new(),
        })
        .collect()
}

pub fn variables_as_rows(variables: &[Variable]) -> Vec<KeyValue> {
    variables_to_kv(variables)
}

pub fn rows_as_variables(items: Vec<KeyValue>) -> Vec<Variable> {
    kv_to_variables(items)
}

impl RequestTab {
    pub fn new(
        key: u64,
        origin: Origin,
        definition: &RequestDefinition,
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) -> Self {
        let request = Owner::Request(key);
        let mut tab = Self {
            key,
            origin,
            baseline: relay_core::workspace::normalize(definition),
            dirty: false,
            conflicted: false,
            pinned: false,
            name: definition.name.clone(),
            method: definition.method.clone(),
            url: Field::new("Enter a URL or paste a cURL command", "", Owner::Url(key), window, cx),
            params: KvTable::new(Owner::Params(key), "Parameter", "Value"),
            headers: KvTable::new(request, "Header", "Value"),
            body_mode: BodyMode::None,
            body: CodeField::new("json", "", Owner::Body(key), window, cx),
            form: KvTable::new(request, "Field", "Value"),
            multipart: KvTable::new(request, "Field", "Value or file path"),
            binary: Field::new("Path to a file", "", request, window, cx),
            auth: AuthForm::new(&definition.auth, request, window, cx),
            variables: KvTable::new(request, "Variable", "Value"),
            pre_script: CodeField::new("javascript", "", request, window, cx),
            post_script: CodeField::new("javascript", "", request, window, cx),
            timeout: Field::new("Default", "", request, window, cx),
            max_redirects: Field::new("Default", "", request, window, cx),
            follow_redirects: None,
            verify_tls: None,
            editor_tab: EditorTab::Params,
            syncing: false,
            body_error: None,
            run: Run::default(),
            response_tab: ResponseTab::Body,
            body_view: BodyView::Pretty,
            viewer: CodeField::new("json", "", Owner::View, window, cx),
            viewer_shows: None,
            tree_expanded: std::collections::HashSet::new(),
            tree_scroll: UniformListScrollHandle::new(),
        };
        tab.viewer.state.update(cx, |state, cx| state.set_readonly(true, cx));
        tab.load(definition, window, cx);
        if !definition.body.is_none() {
            tab.editor_tab = EditorTab::Body;
        }
        tab
    }

    /// Fills the form from `definition`.
    pub fn load(
        &mut self,
        definition: &RequestDefinition,
        window: &mut Window,
        cx: &mut Context<RelayApp>,
    ) {
        self.name = definition.name.clone();
        self.method = definition.method.clone();
        self.url.set(&definition.url, window, cx);
        self.params.load(&definition.params, window, cx);
        self.headers.load(&definition.headers, window, cx);
        self.auth.load(&definition.auth, window, cx);
        self.variables.load(&variables_to_kv(&definition.variables), window, cx);
        self.pre_script.set(&definition.pre_request_script, window, cx);
        self.post_script.set(&definition.post_response_script, window, cx);
        self.timeout.set(
            &definition.settings.timeout_ms.map(|v| v.to_string()).unwrap_or_default(),
            window,
            cx,
        );
        self.max_redirects.set(
            &definition.settings.max_redirects.map(|v| v.to_string()).unwrap_or_default(),
            window,
            cx,
        );
        self.follow_redirects = definition.settings.follow_redirects;
        self.verify_tls = definition.settings.verify_tls;
        match &definition.body {
            Body::None => self.body_mode = BodyMode::None,
            Body::Raw { kind, content } => {
                self.body_mode = BodyMode::Raw(*kind);
                self.body.set_language(language_of(*kind), cx);
                self.body.set(content, window, cx);
            }
            Body::Form { fields } => {
                self.body_mode = BodyMode::Form;
                self.form.load(fields, window, cx);
            }
            Body::Multipart { fields } => {
                self.body_mode = BodyMode::Multipart;
                let rows: Vec<KeyValue> = fields
                    .iter()
                    .map(|field| KeyValue {
                        key: field.name.clone(),
                        value: match &field.value {
                            MultipartValue::Text(text) => text.clone(),
                            MultipartValue::File(path) => path.clone(),
                        },
                        enabled: field.enabled,
                        description: field.content_type.clone().unwrap_or_default(),
                    })
                    .collect();
                let files: Vec<bool> = fields
                    .iter()
                    .map(|field| matches!(field.value, MultipartValue::File(_)))
                    .collect();
                self.multipart.load_with_files(&rows, &files, window, cx);
            }
            Body::Binary { path } => {
                self.body_mode = BodyMode::Binary;
                self.binary.set(path, window, cx);
            }
        }
        // Tables not touched above still need their blank row.
        self.form.ensure_blank(window, cx);
        self.multipart.ensure_blank(window, cx);
        self.refresh_body_error(cx);
    }

    /// The request the form describes.
    pub fn definition(&self, cx: &App) -> RequestDefinition {
        let mut definition = self.baseline.clone();
        definition.name = self.name.clone();
        definition.method = self.method.clone();
        definition.url = self.url.text(cx);
        definition.params = self.params.items(cx);
        definition.headers = self.headers.items(cx);
        definition.auth = self.auth.auth(cx);
        definition.variables = kv_to_variables(self.variables.items(cx));
        definition.pre_request_script = self.pre_script.text(cx);
        definition.post_response_script = self.post_script.text(cx);
        definition.settings = RequestSettings {
            timeout_ms: self.timeout.text(cx).trim().parse().ok(),
            follow_redirects: self.follow_redirects,
            max_redirects: self.max_redirects.text(cx).trim().parse().ok(),
            verify_tls: self.verify_tls,
        };
        definition.body = match self.body_mode {
            BodyMode::None => Body::None,
            BodyMode::Raw(kind) => Body::Raw { kind, content: self.body.text(cx) },
            BodyMode::Form => Body::Form { fields: self.form.items(cx) },
            BodyMode::Multipart => {
                let files = self.multipart.files(cx);
                Body::Multipart {
                    fields: self
                        .multipart
                        .items(cx)
                        .into_iter()
                        .enumerate()
                        .map(|(index, item)| MultipartField {
                            name: item.key,
                            value: if files.get(index).copied().unwrap_or(false) {
                                MultipartValue::File(item.value)
                            } else {
                                MultipartValue::Text(item.value)
                            },
                            enabled: item.enabled,
                            content_type: Some(item.description).filter(|c| !c.trim().is_empty()),
                        })
                        .collect(),
                }
            }
            BodyMode::Binary => Body::Binary { path: self.binary.text(cx) },
        };
        definition
    }

    pub fn refresh_dirty(&mut self, cx: &App) {
        self.dirty = relay_core::workspace::normalize(&self.definition(cx)) != self.baseline;
    }

    pub fn refresh_body_error(&mut self, cx: &App) {
        self.body_error = match self.body_mode {
            BodyMode::Raw(RawKind::Json) => {
                let text = self.body.text(cx);
                // Variables stand in for values the template does not know yet.
                if text.trim().is_empty() || text.contains("{{") {
                    None
                } else {
                    relay_core::json::validate(&text).err().map(|error| error.to_string())
                }
            }
            _ => None,
        };
    }

    pub fn is_saved(&self) -> bool {
        matches!(self.origin, Origin::Saved { .. })
    }

    pub fn file(&self) -> Option<&str> {
        match &self.origin {
            Origin::Saved { file, .. } => Some(file),
            Origin::Scratch => None,
        }
    }

    /// The tab title: the request name, or what the URL says when unnamed.
    pub fn title(&self, cx: &App) -> String {
        if !self.name.trim().is_empty() {
            return self.name.clone();
        }
        let url = self.url.text(cx);
        if url.trim().is_empty() { "Untitled".to_string() } else { url }
    }

    pub fn retheme(&self, cx: &mut App) {
        for editor in [&self.body, &self.pre_script, &self.post_script, &self.viewer] {
            editor.retheme(cx);
        }
        for table in [&self.params, &self.headers, &self.form, &self.multipart, &self.variables] {
            if let Some(bulk) = &table.bulk {
                bulk.retheme(cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulk_text_round_trips() {
        let items = vec![
            KeyValue::new("Accept", "application/json"),
            KeyValue::disabled("X-Debug", "1"),
            KeyValue::new("X-Time", "12:30:00"),
        ];
        let text = bulk_text(&items);
        assert_eq!(text, "Accept: application/json\n# X-Debug: 1\nX-Time: 12:30:00");
        assert_eq!(parse_bulk(&text), items);
        assert_eq!(
            parse_bulk("a=1\n\n  b  \n"),
            vec![KeyValue::new("a", "1"), KeyValue::new("b", "")]
        );
    }
}
