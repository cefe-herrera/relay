//! Transient surfaces: the command palette, dialogs, and the command
//! registry they and the keyboard share.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, SharedString, Window, actions, div, px};
use relay_core::domain::ports::{ImportPreview, WorkspaceRepository};
use relay_core::domain::{Environment, RequestId, SecretReference};
use relay_core::workspace::FsWorkspace;
use relay_ui::{
    ButtonKind, ColorExt, IconName, MenuEntry, button, checkbox, code_editor, field, font, icon,
    icon_button, kbd, label, method_label, pal, popup_frame, radius, scroll_thumb, text, tip,
};

use crate::app::{Act, BottomTab, RelayApp, Section, ToastKind, act};
use crate::tab::{
    AuthForm, CodeField, Field, KvTable, Owner, rows_as_variables, variables_as_rows,
};
use crate::views::TableRef;

actions!(
    relay,
    [
        Send,
        Cancel,
        NewRequest,
        NewTab,
        Save,
        CloseTab,
        ReopenTab,
        NextTab,
        PrevTab,
        OpenPalette,
        QuickOpen,
        ToggleSidebar,
        ToggleBottom,
        Find,
        GlobalSearch,
        Duplicate,
        OpenSettings,
        FormatBody,
        FocusUrl
    ]
);

/// Something Relay can do, reachable from the palette and, when it has
/// keys, from the keyboard.
pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static str,
    pub icon: IconName,
    pub run: fn(&mut RelayApp, &mut Window, &mut Context<RelayApp>),
}

pub const COMMANDS: &[Command] = &[
    Command {
        id: "request.send",
        title: "Send Request",
        keys: "Ctrl+Enter",
        icon: IconName::Send,
        run: |a, w, cx| a.send(w, cx),
    },
    Command {
        id: "request.cancel",
        title: "Cancel Request",
        keys: "Esc",
        icon: IconName::Square,
        run: |a, _, cx| a.cancel_run(cx),
    },
    Command {
        id: "request.new",
        title: "New Request",
        keys: "Ctrl+N",
        icon: IconName::FilePlus,
        run: |a, w, cx| {
            let folder = a.target_folder();
            a.create_request_in(folder, w, cx)
        },
    },
    Command {
        id: "tab.new",
        title: "New Tab",
        keys: "Ctrl+T",
        icon: IconName::Plus,
        run: |a, w, cx| a.new_request_tab(w, cx),
    },
    Command {
        id: "request.save",
        title: "Save Request",
        keys: "Ctrl+S",
        icon: IconName::Save,
        run: |a, w, cx| a.save(w, cx),
    },
    Command {
        id: "request.duplicate",
        title: "Duplicate Request",
        keys: "Ctrl+D",
        icon: IconName::CopyPlus,
        run: |a, w, cx| {
            if let Some(key) = a.tab().map(|t| t.key) {
                a.duplicate_tab(key, w, cx)
            }
        },
    },
    Command {
        id: "request.copy_curl",
        title: "Copy as cURL",
        keys: "",
        icon: IconName::Terminal,
        run: |a, _, cx| a.copy_as("curl", cx),
    },
    Command {
        id: "request.snippet",
        title: "Generate Code Snippet",
        keys: "",
        icon: IconName::Code,
        run: |a, w, cx| a.open_snippet("curl", w, cx),
    },
    Command {
        id: "body.format",
        title: "Format Body",
        keys: "Alt+Shift+F",
        icon: IconName::Braces,
        run: |a, w, cx| a.format_body(w, cx),
    },
    Command {
        id: "request.focus_url",
        title: "Focus URL",
        keys: "Ctrl+L",
        icon: IconName::Globe,
        run: |a, w, cx| {
            if let Some(tab) = a.tab() {
                tab.url.focus(w, cx);
            }
        },
    },
    Command {
        id: "tab.close",
        title: "Close Tab",
        keys: "Ctrl+W",
        icon: IconName::X,
        run: |a, w, cx| {
            if let Some(key) = a.tab().map(|t| t.key) {
                a.close_tab(key, w, cx)
            }
        },
    },
    Command {
        id: "tab.close_others",
        title: "Close Other Tabs",
        keys: "",
        icon: IconName::X,
        run: |a, w, cx| {
            if let Some(key) = a.tab().map(|t| t.key) {
                a.close_tabs_where(move |tab| tab.key == key, w, cx)
            }
        },
    },
    Command {
        id: "tab.close_all",
        title: "Close All Tabs",
        keys: "",
        icon: IconName::X,
        run: |a, w, cx| a.close_tabs_where(|_| false, w, cx),
    },
    Command {
        id: "tab.reopen",
        title: "Reopen Closed Tab",
        keys: "Ctrl+Shift+T",
        icon: IconName::RefreshCw,
        run: |a, w, cx| a.reopen_closed(w, cx),
    },
    Command {
        id: "tab.next",
        title: "Next Tab",
        keys: "Ctrl+Tab",
        icon: IconName::ChevronRight,
        run: |a, _, cx| a.cycle_tab(true, cx),
    },
    Command {
        id: "tab.previous",
        title: "Previous Tab",
        keys: "Ctrl+Shift+Tab",
        icon: IconName::ChevronRight,
        run: |a, _, cx| a.cycle_tab(false, cx),
    },
    Command {
        id: "palette.commands",
        title: "Command Palette",
        keys: "Ctrl+K",
        icon: IconName::Command,
        run: |a, w, cx| a.open_palette(PaletteMode::Commands, w, cx),
    },
    Command {
        id: "palette.requests",
        title: "Go to Request",
        keys: "Ctrl+P",
        icon: IconName::Search,
        run: |a, w, cx| a.open_palette(PaletteMode::Requests, w, cx),
    },
    Command {
        id: "view.sidebar",
        title: "Toggle Sidebar",
        keys: "Ctrl+B",
        icon: IconName::PanelLeft,
        run: |a, _, cx| {
            a.layout.sidebar_open = !a.layout.sidebar_open;
            a.persist_layout();
            cx.notify();
        },
    },
    Command {
        id: "view.bottom",
        title: "Toggle Bottom Panel",
        keys: "Ctrl+J",
        icon: IconName::PanelBottom,
        run: |a, _, cx| {
            a.layout.bottom_open = !a.layout.bottom_open;
            a.persist_layout();
            cx.notify();
        },
    },
    Command {
        id: "view.problems",
        title: "Show Problems",
        keys: "",
        icon: IconName::TriangleAlert,
        run: |a, _, cx| {
            a.layout.bottom_open = true;
            a.layout.bottom_tab = BottomTab::Problems;
            cx.notify();
        },
    },
    Command {
        id: "view.split",
        title: "Toggle Response Beside / Below",
        keys: "",
        icon: IconName::Columns2,
        run: |a, _, cx| {
            a.layout.side_by_side = !a.layout.side_by_side;
            a.persist_layout();
            cx.notify();
        },
    },
    Command {
        id: "view.collections",
        title: "Show Collections",
        keys: "",
        icon: IconName::Folder,
        run: |a, w, cx| a.reveal_section(Section::Collections, w, cx),
    },
    Command {
        id: "view.history",
        title: "Show History",
        keys: "",
        icon: IconName::History,
        run: |a, w, cx| a.reveal_section(Section::History, w, cx),
    },
    Command {
        id: "view.environments",
        title: "Show Environments",
        keys: "",
        icon: IconName::Layers,
        run: |a, w, cx| a.reveal_section(Section::Environments, w, cx),
    },
    Command {
        id: "search.find",
        title: "Find in Sidebar",
        keys: "Ctrl+F",
        icon: IconName::Filter,
        run: |a, w, cx| {
            a.reveal_section(Section::Collections, w, cx);
            a.tree_filter.focus(w, cx);
        },
    },
    Command {
        id: "search.global",
        title: "Search All Requests",
        keys: "Ctrl+Shift+F",
        icon: IconName::Search,
        run: |a, w, cx| a.reveal_section(Section::Search, w, cx),
    },
    Command {
        id: "workspace.open",
        title: "Open Workspace Folder",
        keys: "",
        icon: IconName::FolderOpen,
        run: |a, w, cx| a.prompt_open_workspace(w, cx),
    },
    Command {
        id: "workspace.close",
        title: "Close Workspace",
        keys: "",
        icon: IconName::X,
        run: |a, w, cx| a.close_workspace(w, cx),
    },
    Command {
        id: "workspace.reload",
        title: "Reload Workspace from Disk",
        keys: "",
        icon: IconName::RefreshCw,
        run: |a, w, cx| a.reload_workspace(w, cx),
    },
    Command {
        id: "workspace.variables",
        title: "Edit Workspace Variables",
        keys: "",
        icon: IconName::Variable,
        run: |a, w, cx| a.open_environment(EnvTarget::Workspace, w, cx),
    },
    Command {
        id: "globals.edit",
        title: "Edit Global Variables",
        keys: "",
        icon: IconName::Globe,
        run: |a, w, cx| a.open_environment(EnvTarget::Globals, w, cx),
    },
    Command {
        id: "environment.new",
        title: "New Environment",
        keys: "",
        icon: IconName::Plus,
        run: |a, w, cx| a.prompt_new_environment(w, cx),
    },
    Command {
        id: "import.open",
        title: "Import cURL, Postman or OpenAPI",
        keys: "",
        icon: IconName::Import,
        run: |a, w, cx| a.open_import(w, cx),
    },
    Command {
        id: "history.clear",
        title: "Clear History",
        keys: "",
        icon: IconName::Trash2,
        run: |a, w, cx| a.clear_history(w, cx),
    },
    Command {
        id: "settings.open",
        title: "Settings",
        keys: "Ctrl+,",
        icon: IconName::Settings,
        run: |a, w, cx| a.open_settings(w, cx),
    },
];

pub fn command(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.id == id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteMode {
    Commands,
    Requests,
}

pub struct PaletteState {
    pub mode: PaletteMode,
    pub field: Field,
    pub selected: usize,
}

#[derive(Clone)]
pub enum PaletteItem {
    Command(&'static Command),
    Request { id: RequestId, name: String, method: String, location: String },
    Theme { id: String, name: String },
    Environment(Option<String>),
    Workspace { name: String, root: std::path::PathBuf },
}

impl PaletteItem {
    fn text(&self) -> String {
        match self {
            PaletteItem::Command(command) => command.title.to_string(),
            PaletteItem::Request { name, location, .. } => format!("{name} {location}"),
            PaletteItem::Theme { name, .. } => format!("Theme: {name}"),
            PaletteItem::Environment(Some(name)) => format!("Environment: {name}"),
            PaletteItem::Environment(None) => "Environment: None".to_string(),
            PaletteItem::Workspace { name, .. } => format!("Open Workspace: {name}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvTarget {
    Workspace,
    Environment(String),
    Globals,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretState {
    Checking,
    Stored,
    Missing,
    Unavailable,
}

pub struct SecretRow {
    pub name: String,
    pub state: SecretState,
    /// A new value to store on save. The stored value is never shown.
    pub value: Field,
}

pub struct EnvForm {
    pub target: EnvTarget,
    pub table: KvTable,
    pub secrets: Vec<SecretRow>,
    pub removed_secrets: Vec<String>,
    pub new_secret: Field,
    pub protected: bool,
    pub auth: Option<AuthForm>,
}

pub struct FolderForm {
    pub path: String,
    pub name: String,
    pub auth: AuthForm,
    pub table: KvTable,
}

pub struct SettingsForm {
    pub timeout: Field,
    pub max_redirects: Field,
    pub proxy: Field,
    pub max_body: Field,
    pub follow_redirects: bool,
    pub verify_tls: bool,
    pub store_cookies: bool,
    pub save_history: bool,
}

pub type PromptAction = Rc<dyn Fn(&mut RelayApp, String, &mut Window, &mut Context<RelayApp>)>;

pub enum Modal {
    Confirm {
        title: SharedString,
        message: SharedString,
        confirm: SharedString,
        danger: bool,
        action: Act,
        alternative: Option<(SharedString, Act)>,
    },
    Prompt {
        title: SharedString,
        confirm: SharedString,
        field: Field,
        action: PromptAction,
    },
    SaveAs {
        key: u64,
        name: Field,
        folder: String,
        folder_label: String,
    },
    Import {
        input: CodeField,
        preview: Option<Result<(&'static str, ImportPreview), String>>,
    },
    Snippet {
        exporter: &'static str,
        code: CodeField,
        note: Option<String>,
    },
    Settings(SettingsForm),
    Environment(Box<EnvForm>),
    Folder(Box<FolderForm>),
}

impl Modal {
    pub fn confirm(
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        confirm: impl Into<SharedString>,
        danger: bool,
        action: Act,
    ) -> Self {
        Modal::Confirm {
            title: title.into(),
            message: message.into(),
            confirm: confirm.into(),
            danger,
            action,
            alternative: None,
        }
    }

    pub fn confirm_with_alternative(
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        confirm: impl Into<SharedString>,
        danger: bool,
        action: Act,
        alternative: impl Into<SharedString>,
        alternative_action: Act,
    ) -> Self {
        Modal::Confirm {
            title: title.into(),
            message: message.into(),
            confirm: confirm.into(),
            danger,
            action,
            alternative: Some((alternative.into(), alternative_action)),
        }
    }

    /// The table a dialog edits, if it has one.
    pub fn table_mut(&mut self) -> Option<&mut KvTable> {
        match self {
            Modal::Environment(form) => Some(&mut form.table),
            Modal::Folder(form) => Some(&mut form.table),
            _ => None,
        }
    }

    /// An input of the dialog changed.
    pub fn edited(&mut self, window: &mut Window, cx: &mut Context<RelayApp>) {
        match self {
            Modal::Import { input, preview } => {
                let text = input.text(cx);
                *preview = if text.trim().is_empty() {
                    None
                } else {
                    Some(
                        relay_core::importers::import_any(&text).map_err(|error| error.to_string()),
                    )
                };
            }
            Modal::Environment(form) => form.table.ensure_blank(window, cx),
            Modal::Folder(form) => form.table.ensure_blank(window, cx),
            _ => {}
        }
    }
}

impl RelayApp {
    pub fn run_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = command(id) {
            (command.run)(self, window, cx);
        }
    }

    pub fn reveal_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // `show_section` toggles; a command always shows.
        if self.layout.section == section && self.layout.sidebar_open {
            self.layout.sidebar_open = false;
        }
        self.show_section(section, window, cx);
    }

    // ---- palette ------------------------------------------------------

    pub fn open_palette(&mut self, mode: PaletteMode, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match mode {
            PaletteMode::Commands => "Run a command",
            PaletteMode::Requests => "Go to request",
        };
        let field = Field::new(placeholder, "", Owner::View, window, cx);
        field.focus(window, cx);
        self.menu = None;
        self.palette = Some(PaletteState { mode, field, selected: 0 });
        cx.notify();
    }

    pub fn palette_items(&self, cx: &App) -> Vec<(PaletteItem, Vec<usize>)> {
        let Some(palette) = &self.palette else { return Vec::new() };
        let query = palette.field.text(cx);
        let mut items: Vec<PaletteItem> = Vec::new();
        if palette.mode == PaletteMode::Commands {
            items.extend(
                COMMANDS.iter().filter(|c| !c.id.starts_with("palette.")).map(PaletteItem::Command),
            );
            items.extend(
                self.themes
                    .iter()
                    .map(|t| PaletteItem::Theme { id: t.id.clone(), name: t.name.clone() }),
            );
            if let Some(workspace) = &self.workspace {
                items.push(PaletteItem::Environment(None));
                items.extend(
                    workspace
                        .environments
                        .iter()
                        .map(|e| PaletteItem::Environment(Some(e.name.clone()))),
                );
            }
            items.extend(
                self.relay
                    .recent_workspaces()
                    .into_iter()
                    .filter(|recent| Some(&recent.root) != self.root().as_ref())
                    .map(|recent| PaletteItem::Workspace { name: recent.name, root: recent.root }),
            );
        }
        if let Some(workspace) = &self.workspace
            && (palette.mode == PaletteMode::Requests || !query.trim().is_empty())
        {
            workspace.tree.walk_requests(&mut |entry, trail| {
                items.push(PaletteItem::Request {
                    id: entry.definition.id,
                    name: entry.definition.name.clone(),
                    method: entry.definition.method.to_string(),
                    location: trail
                        .iter()
                        .skip(1)
                        .map(|f| f.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" / "),
                });
            });
        }
        relay_core::fuzzy::rank(&query, items, PaletteItem::text)
            .into_iter()
            .take(60)
            .map(|(item, matched)| (item, matched.positions))
            .collect()
    }

    pub fn move_palette(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let count = self.palette_items(cx).len();
        let Some(palette) = &mut self.palette else { return false };
        if count > 0 {
            palette.selected = if down {
                (palette.selected + 1) % count
            } else {
                (palette.selected + count - 1) % count
            };
        }
        cx.notify();
        true
    }

    pub fn palette_accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.palette_items(cx);
        let Some(palette) = self.palette.take() else { return };
        window.focus(&self.focus, cx);
        cx.notify();
        let Some((item, _)) = items.into_iter().nth(palette.selected) else { return };
        self.run_palette_item(item, window, cx);
    }

    pub fn run_palette_item(
        &mut self,
        item: PaletteItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.palette = None;
        match item {
            PaletteItem::Command(command) => (command.run)(self, window, cx),
            PaletteItem::Request { id, .. } => self.open_request(id, window, cx),
            PaletteItem::Theme { id, .. } => self.apply_theme(&id, cx),
            PaletteItem::Environment(name) => self.select_environment(name, cx),
            PaletteItem::Workspace { root, .. } => self.open_workspace(root, window, cx),
        }
        cx.notify();
    }

    pub fn select_environment(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.environment = name;
        self.refresh_problems(cx);
        self.save_session(cx);
        cx.notify();
    }

    // ---- request actions that open a dialog -------------------------------

    pub fn format_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        let text = tab.body.text(cx);
        match relay_core::json::format(&text) {
            Ok(formatted) => {
                if formatted != text {
                    tab.body.replace_all(&formatted, window, cx);
                }
            }
            Err(error) => {
                self.toast(ToastKind::Error, format!("The body is not valid JSON ({error})"), cx)
            }
        }
    }

    /// The active request rendered by `exporter`, secrets masked.
    fn snippet(&self, exporter: &str, cx: &App) -> Result<String, String> {
        let tab = self.tab().ok_or("No request is open")?;
        let definition = tab.definition(cx);
        let prepared = self
            .with_scope(tab, |scope| self.relay.prepare(&definition, scope, false))
            .map_err(|error| error.detail.unwrap_or(error.message))?;
        let exporter =
            relay_core::exporters::exporter(exporter).ok_or("Unknown snippet language")?;
        Ok(exporter.export(&prepared.request))
    }

    pub fn copy_as(&mut self, exporter: &'static str, cx: &mut Context<Self>) {
        match self.snippet(exporter, cx) {
            Ok(code) => self.copy(code, "Command (secrets masked)", cx),
            Err(error) => self.toast(ToastKind::Error, error, cx),
        }
    }

    pub fn open_snippet(
        &mut self,
        exporter: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (code, note) = match self.snippet(exporter, cx) {
            Ok(code) => (code, None),
            Err(error) => (String::new(), Some(error)),
        };
        let language =
            relay_core::exporters::exporter(exporter).map(|e| e.language()).unwrap_or("text");
        let language =
            if matches!(language, "javascript" | "json") { language } else { "javascript" };
        let field = CodeField::new(language, &code, Owner::View, window, cx);
        field.state.update(cx, |state, cx| state.set_readonly(true, cx));
        self.modal = Some(Modal::Snippet { exporter, code: field, note });
        cx.notify();
    }

    pub fn open_save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.is_none() {
            self.toast(ToastKind::Info, "Open a workspace folder to save requests as files", cx);
            self.prompt_open_workspace(window, cx);
            return;
        }
        let Some(tab) = self.tab() else { return };
        let suggested =
            if tab.name.trim().is_empty() { "New Request".to_string() } else { tab.name.clone() };
        let key = tab.key;
        let folder = self.target_folder();
        let folder_label = self
            .folder_choices()
            .into_iter()
            .find(|(path, _)| *path == folder)
            .map(|(_, label)| label)
            .unwrap_or_else(|| "requests".to_string());
        let name = Field::new("Request name", &suggested, Owner::View, window, cx);
        name.focus(window, cx);
        name.state.update(cx, |state, cx| state.select_all(window, cx));
        self.modal = Some(Modal::SaveAs { key, name, folder, folder_label });
        cx.notify();
    }

    pub fn open_prompt(
        &mut self,
        title: &'static str,
        placeholder: &'static str,
        confirm: &'static str,
        action: PromptAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = Field::new(placeholder, "", Owner::View, window, cx);
        field.focus(window, cx);
        self.modal =
            Some(Modal::Prompt { title: title.into(), confirm: confirm.into(), field, action });
        cx.notify();
    }

    pub fn prompt_new_folder(
        &mut self,
        parent: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.is_none() {
            self.prompt_open_workspace(window, cx);
            return;
        }
        let is_collection = parent == relay_core::workspace::COLLECTIONS_DIR;
        self.open_prompt(
            if is_collection { "New collection" } else { "New folder" },
            "Name",
            "Create",
            Rc::new(
                move |this: &mut RelayApp,
                      name: String,
                      window: &mut Window,
                      cx: &mut Context<RelayApp>| {
                    this.create_folder_in(parent.clone(), name, window, cx)
                },
            ),
            window,
            cx,
        );
    }

    pub fn prompt_new_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.is_none() {
            self.toast(ToastKind::Info, "Environments belong to a workspace; open one first", cx);
            return;
        }
        self.open_prompt(
            "New environment",
            "Name, for example staging",
            "Create",
            Rc::new(
                |this: &mut RelayApp,
                 name: String,
                 window: &mut Window,
                 cx: &mut Context<RelayApp>| {
                    let name = name.trim().to_string();
                    let (Some(root), Some(workspace)) = (this.root(), this.workspace.clone())
                    else {
                        return;
                    };
                    if name.is_empty() {
                        return;
                    }
                    if workspace.environment(&name).is_some() {
                        this.toast(
                            ToastKind::Error,
                            format!("An environment named {name} already exists"),
                            cx,
                        );
                        return;
                    }
                    let environment = Environment {
                        name: name.clone(),
                        variables: Vec::new(),
                        secrets: Vec::new(),
                        protected: false,
                    };
                    this.background(
                        window,
                        cx,
                        move || {
                            FsWorkspace.save_environment(&root, &environment)?;
                            FsWorkspace.load(&root)
                        },
                        move |this, result, window, cx| match result {
                            Ok(workspace) => {
                                this.workspace = Some(std::sync::Arc::new(workspace));
                                this.environment = Some(name.clone());
                                this.open_environment(
                                    EnvTarget::Environment(name.clone()),
                                    window,
                                    cx,
                                );
                            }
                            Err(error) => {
                                this.toast(ToastKind::Error, format!("Not created: {error}"), cx)
                            }
                        },
                    );
                },
            ),
            window,
            cx,
        );
    }

    pub fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = CodeField::new("json", "", Owner::View, window, cx);
        input.state.update(cx, |state, cx| state.focus(window, cx));
        self.modal = Some(Modal::Import { input, preview: None });
        cx.notify();
    }

    pub fn import_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let read = cx
                .background_executor()
                .spawn(async move {
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    if size > 32 * 1024 * 1024 {
                        return Err("The file is larger than 32 MB".to_string());
                    }
                    std::fs::read_to_string(&path).map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match read {
                Ok(text) => {
                    if let Some(Modal::Import { input, .. }) = &this.modal {
                        input.set(&text, window, cx);
                    }
                    if let Some(modal) = &mut this.modal {
                        modal.edited(window, cx);
                    }
                    cx.notify();
                }
                Err(error) => {
                    this.toast(ToastKind::Error, format!("The file could not be read: {error}"), cx)
                }
            });
        })
        .detach();
    }

    fn apply_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Import { preview: Some(Ok((_, preview))), .. }) = &self.modal else {
            return;
        };
        let preview = preview.clone();
        // A lone cURL command is a request, not a collection: open it as a tab.
        if preview.environments.is_empty()
            && let [collection] = preview.collections.as_slice()
            && collection.folders.is_empty()
            && let [request] = collection.requests.as_slice()
            && collection.name == "cURL import"
        {
            let request = request.clone();
            self.modal = None;
            self.open_scratch(&request, window, cx);
            if let Some(tab) = self.tab_mut() {
                tab.dirty = true;
            }
            return;
        }
        let (Some(root), Some(workspace)) = (self.root(), self.workspace.clone()) else {
            self.toast(ToastKind::Info, "Open a workspace folder to import collections into", cx);
            return;
        };
        let relay = self.relay.clone();
        self.modal = None;
        self.background(
            window,
            cx,
            move || relay_core::apply_import(&root, &workspace, &preview, relay.secrets()),
            |this, result, window, cx| match result {
                Ok(outcome) => {
                    this.expanded.extend(outcome.folders.iter().cloned());
                    let mut message = format!(
                        "Imported {} collection{} and {} environment{}",
                        outcome.folders.len(),
                        if outcome.folders.len() == 1 { "" } else { "s" },
                        outcome.environments.len(),
                        if outcome.environments.len() == 1 { "" } else { "s" }
                    );
                    if outcome.secrets_stored > 0 {
                        message.push_str(&format!(
                            "; {} secret values went to the system credential store",
                            outcome.secrets_stored
                        ));
                    }
                    this.toast(ToastKind::Success, message, cx);
                    for note in outcome.notes {
                        this.toast(ToastKind::Info, note, cx);
                    }
                    this.reload_workspace(window, cx);
                }
                Err(error) => {
                    this.toast(ToastKind::Error, format!("The import failed: {error}"), cx)
                }
            },
        );
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.relay.settings();
        self.modal = Some(Modal::Settings(SettingsForm {
            timeout: Field::new("30000", &settings.timeout_ms.to_string(), Owner::View, window, cx),
            max_redirects: Field::new(
                "10",
                &settings.max_redirects.to_string(),
                Owner::View,
                window,
                cx,
            ),
            proxy: Field::new(
                "http://host:port, or empty for the system setting",
                &settings.proxy,
                Owner::View,
                window,
                cx,
            ),
            max_body: Field::new(
                "8",
                &settings.max_body_in_memory_mb.to_string(),
                Owner::View,
                window,
                cx,
            ),
            follow_redirects: settings.follow_redirects,
            verify_tls: settings.verify_tls,
            store_cookies: settings.store_cookies,
            save_history: settings.save_history,
        }));
        cx.notify();
    }

    fn apply_settings(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::Settings(form)) = &self.modal else { return };
        let timeout: Option<u64> = form.timeout.text(cx).trim().parse().ok().filter(|v| *v > 0);
        let max_redirects: Option<u32> = form.max_redirects.text(cx).trim().parse().ok();
        let max_body: Option<u64> = form.max_body.text(cx).trim().parse().ok().filter(|v| *v > 0);
        let (Some(timeout), Some(max_redirects), Some(max_body)) =
            (timeout, max_redirects, max_body)
        else {
            self.toast(
                ToastKind::Error,
                "Timeout, redirects and memory limit must be whole numbers",
                cx,
            );
            return;
        };
        let proxy = form.proxy.text(cx).trim().to_string();
        let (follow, verify, cookies, history) =
            (form.follow_redirects, form.verify_tls, form.store_cookies, form.save_history);
        match self.relay.update_settings(|settings| {
            settings.timeout_ms = timeout;
            settings.max_redirects = max_redirects;
            settings.max_body_in_memory_mb = max_body;
            settings.proxy = proxy;
            settings.follow_redirects = follow;
            settings.verify_tls = verify;
            settings.store_cookies = cookies;
            settings.save_history = history;
        }) {
            Ok(_) => {
                self.modal = None;
                self.toast(ToastKind::Success, "Settings saved", cx);
            }
            Err(error) => self.toast(ToastKind::Error, format!("Settings not saved: {error}"), cx),
        }
    }

    // ---- variables, environments, folders -----------------------------

    pub fn open_environment(
        &mut self,
        target: EnvTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let (variables, secrets, protected, auth) = match &target {
            EnvTarget::Globals => (self.relay.settings().globals, Vec::new(), false, None),
            EnvTarget::Workspace => {
                let Some(workspace) = &workspace else {
                    self.toast(ToastKind::Info, "Open a workspace folder first", cx);
                    return;
                };
                let auth = AuthForm::new(&workspace.config.auth, Owner::Variables, window, cx);
                (workspace.config.variables.clone(), Vec::new(), false, Some(auth))
            }
            EnvTarget::Environment(name) => {
                let Some(environment) = workspace.as_ref().and_then(|w| w.environment(name)) else {
                    return;
                };
                (
                    environment.variables.clone(),
                    environment.secrets.clone(),
                    environment.protected,
                    None,
                )
            }
        };
        let mut table = KvTable::new(Owner::Variables, "Variable", "Value");
        table.load(&variables_as_rows(&variables), window, cx);
        let rows: Vec<SecretRow> = secrets
            .iter()
            .map(|name| SecretRow {
                name: name.clone(),
                state: SecretState::Checking,
                value: Field::masked("New value", "", Owner::Variables, window, cx),
            })
            .collect();
        self.modal = Some(Modal::Environment(Box::new(EnvForm {
            target: target.clone(),
            table,
            secrets: rows,
            removed_secrets: Vec::new(),
            new_secret: Field::new(
                "Secret name, for example api_key",
                "",
                Owner::Variables,
                window,
                cx,
            ),
            protected,
            auth,
        })));
        cx.notify();

        // Ask the credential store which secrets have a value, without reading them into the view.
        if let (EnvTarget::Environment(name), Some(workspace)) = (&target, workspace) {
            let relay = self.relay.clone();
            let (environment, id) = (name.clone(), workspace.config.id);
            let expected = target.clone();
            self.background(
                window,
                cx,
                move || {
                    secrets
                        .into_iter()
                        .map(|name| {
                            let reference = SecretReference {
                                workspace: id,
                                environment: Some(environment.clone()),
                                name: name.clone(),
                            };
                            let state = match relay.secrets().get(&reference) {
                                Ok(Some(_)) => SecretState::Stored,
                                Ok(None) => SecretState::Missing,
                                Err(_) => SecretState::Unavailable,
                            };
                            (name, state)
                        })
                        .collect::<Vec<_>>()
                },
                move |this, states, _, cx| {
                    if let Some(Modal::Environment(form)) = &mut this.modal
                        && form.target == expected
                    {
                        for (name, state) in states {
                            if let Some(row) = form.secrets.iter_mut().find(|row| row.name == name)
                            {
                                row.state = state;
                            }
                        }
                        cx.notify();
                    }
                },
            );
        }
    }

    pub fn add_secret_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Environment(form)) = &mut self.modal else { return };
        let name = form.new_secret.text(cx).trim().to_string();
        let valid = !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if !valid {
            self.toast(ToastKind::Error, "Secret names use letters, digits, _ - and .", cx);
            return;
        }
        if form.secrets.iter().any(|row| row.name == name) {
            return;
        }
        form.removed_secrets.retain(|removed| *removed != name);
        let value = Field::masked("Value", "", Owner::Variables, window, cx);
        value.focus(window, cx);
        form.secrets.push(SecretRow { name, state: SecretState::Missing, value });
        form.new_secret.set("", window, cx);
        cx.notify();
    }

    fn save_environment_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Environment(form)) = &self.modal else { return };
        let variables = rows_as_variables(form.table.items(cx));
        match form.target.clone() {
            EnvTarget::Globals => {
                match self.relay.update_settings(|settings| settings.globals = variables) {
                    Ok(_) => self.modal = None,
                    Err(error) => self.toast(ToastKind::Error, format!("Not saved: {error}"), cx),
                }
                self.refresh_problems(cx);
                cx.notify();
            }
            EnvTarget::Workspace => {
                let (Some(root), Some(workspace)) = (self.root(), self.workspace.clone()) else {
                    return;
                };
                let mut config = workspace.config.clone();
                config.variables = variables;
                if let Some(auth) = &form.auth {
                    config.auth = auth.auth(cx);
                }
                self.modal = None;
                self.background(
                    window,
                    cx,
                    move || FsWorkspace.save_config(&root, &config),
                    |this, result, window, cx| match result {
                        Ok(()) => this.reload_workspace(window, cx),
                        Err(error) => {
                            this.toast(ToastKind::Error, format!("Not saved: {error}"), cx)
                        }
                    },
                );
            }
            EnvTarget::Environment(name) => {
                let (Some(root), Some(workspace)) = (self.root(), self.workspace.clone()) else {
                    return;
                };
                let environment = Environment {
                    name: name.clone(),
                    variables,
                    secrets: form.secrets.iter().map(|row| row.name.clone()).collect(),
                    protected: form.protected,
                };
                // Values go to the credential store and nowhere else.
                let values: Vec<(String, String)> = form
                    .secrets
                    .iter()
                    .map(|row| (row.name.clone(), row.value.text(cx)))
                    .filter(|(_, value)| !value.is_empty())
                    .collect();
                let removed = form.removed_secrets.clone();
                let relay = self.relay.clone();
                let id = workspace.config.id;
                self.modal = None;
                self.background(
                    window,
                    cx,
                    move || {
                        FsWorkspace.save_environment(&root, &environment).map_err(|e| e.to_string())?;
                        let reference = |secret: &str| SecretReference {
                            workspace: id,
                            environment: Some(name.clone()),
                            name: secret.to_string(),
                        };
                        for (secret, value) in &values {
                            relay.secrets().set(&reference(secret), value).map_err(|e| {
                                format!("the environment was saved, but the secret `{secret}` was not stored: {e}")
                            })?;
                        }
                        for secret in &removed {
                            let _ = relay.secrets().delete(&reference(secret));
                        }
                        Ok::<_, String>(values.len())
                    },
                    |this, result, window, cx| {
                        match result {
                            Ok(0) => {}
                            Ok(count) => this.toast(
                                ToastKind::Success,
                                format!("{count} secret value{} stored in the system credential store", if count == 1 { "" } else { "s" }),
                                cx,
                            ),
                            Err(error) => this.toast(ToastKind::Error, format!("Not saved: {error}"), cx),
                        }
                        this.reload_workspace(window, cx);
                    },
                );
            }
        }
    }

    pub fn confirm_delete_environment(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.clone() else { return };
        let Some(environment) = workspace.environment(&name).cloned() else { return };
        self.modal = Some(Modal::confirm(
            "Delete environment",
            format!(
                "\u{201c}{name}\u{201d}, its variables and its {} stored secret value{} will be deleted.",
                environment.secrets.len(),
                if environment.secrets.len() == 1 { "" } else { "s" }
            ),
            "Delete",
            true,
            Rc::new(move |this: &mut RelayApp, window: &mut Window, cx: &mut Context<RelayApp>| {
                let Some(root) = this.root() else { return };
                let relay = this.relay.clone();
                let environment = environment.clone();
                let id = workspace.config.id;
                if this.environment.as_ref() == Some(&environment.name) {
                    this.environment = None;
                }
                this.background(
                    window,
                    cx,
                    move || {
                        FsWorkspace.delete_environment(&root, &environment.name)?;
                        for secret in &environment.secrets {
                            let _ = relay.secrets().delete(&SecretReference {
                                workspace: id,
                                environment: Some(environment.name.clone()),
                                name: secret.clone(),
                            });
                        }
                        Ok::<_, relay_core::domain::ports::RepositoryError>(())
                    },
                    |this, result, window, cx| match result {
                        Ok(()) => this.reload_workspace(window, cx),
                        Err(error) => {
                            this.toast(ToastKind::Error, format!("Not deleted: {error}"), cx)
                        }
                    },
                );
            }),
        ));
        cx.notify();
    }

    pub fn open_folder_settings(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.workspace.clone() else { return };
        let Some(folder) = workspace.folder(&path) else { return };
        let mut table = KvTable::new(Owner::Variables, "Variable", "Value");
        table.load(&variables_as_rows(&folder.config.variables), window, cx);
        self.modal = Some(Modal::Folder(Box::new(FolderForm {
            path,
            name: folder.name.clone(),
            auth: AuthForm::new(&folder.config.auth, Owner::Variables, window, cx),
            table,
        })));
        cx.notify();
    }

    fn save_folder_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Folder(form)) = &self.modal else { return };
        let (Some(root), Some(workspace)) = (self.root(), self.workspace.clone()) else { return };
        let Some(folder) = workspace.folder(&form.path) else { return };
        let mut config = folder.config.clone();
        config.auth = form.auth.auth(cx);
        config.variables = rows_as_variables(form.table.items(cx));
        let path = form.path.clone();
        self.modal = None;
        self.background(
            window,
            cx,
            move || FsWorkspace.save_folder_config(&root, &path, &config),
            |this, result, window, cx| match result {
                Ok(()) => this.reload_workspace(window, cx),
                Err(error) => this.toast(ToastKind::Error, format!("Not saved: {error}"), cx),
            },
        );
    }

    /// The dialog's primary action.
    pub fn modal_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.modal {
            Some(Modal::Confirm { action, .. }) => {
                let action = action.clone();
                self.modal = None;
                window.focus(&self.focus, cx);
                action(self, window, cx);
            }
            Some(Modal::Prompt { field, action, .. }) => {
                let (value, action) = (field.text(cx), action.clone());
                if value.trim().is_empty() {
                    return;
                }
                self.modal = None;
                window.focus(&self.focus, cx);
                action(self, value, window, cx);
            }
            Some(Modal::SaveAs { key, name, folder, .. }) => {
                let (key, name, folder) = (*key, name.text(cx), folder.clone());
                if name.trim().is_empty() {
                    return;
                }
                self.modal = None;
                window.focus(&self.focus, cx);
                self.save_new(key, name, folder, window, cx);
            }
            Some(Modal::Import { .. }) => self.apply_import(window, cx),
            Some(Modal::Snippet { code, .. }) => {
                let code = code.text(cx);
                self.copy(code, "Snippet", cx);
            }
            Some(Modal::Settings(_)) => self.apply_settings(cx),
            Some(Modal::Environment(_)) => self.save_environment_form(window, cx),
            Some(Modal::Folder(_)) => self.save_folder_form(window, cx),
            None => {}
        }
        cx.notify();
    }

    // ---- drawing ------------------------------------------------------

    pub fn render_palette(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = pal(cx);
        let items = self.palette_items(cx);
        let palette = self.palette.as_ref()?;
        let selected = palette.selected.min(items.len().saturating_sub(1));
        let mut list = div()
            .id("palette-list")
            .flex()
            .flex_col()
            .max_h(px(360.0))
            .overflow_y_scroll()
            .py(px(4.0));
        if items.is_empty() {
            list = list.child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .text_size(px(text::SM))
                    .text_color(p.text_muted.h())
                    .child(match palette.mode {
                        PaletteMode::Commands => "No command matches. Try fewer letters.",
                        PaletteMode::Requests => {
                            "No request matches. Requests come from the open workspace."
                        }
                    }),
            );
        }
        for (index, (item, positions)) in items.into_iter().enumerate() {
            let title = match &item {
                PaletteItem::Request { name, .. } => name.clone(),
                other => other.text(),
            };
            let lead: AnyElement = match &item {
                PaletteItem::Command(command) => div()
                    .text_color(p.text_secondary.h())
                    .child(icon(command.icon))
                    .into_any_element(),
                PaletteItem::Request { method, .. } => method_label(method, cx).into_any_element(),
                PaletteItem::Theme { .. } => div()
                    .text_color(p.text_secondary.h())
                    .child(icon(IconName::Palette))
                    .into_any_element(),
                PaletteItem::Environment(_) => div()
                    .text_color(p.text_secondary.h())
                    .child(icon(IconName::Layers))
                    .into_any_element(),
                PaletteItem::Workspace { .. } => div()
                    .text_color(p.text_secondary.h())
                    .child(icon(IconName::FolderOpen))
                    .into_any_element(),
            };
            let trailing: Option<String> = match &item {
                PaletteItem::Command(command) if !command.keys.is_empty() => {
                    Some(command.keys.to_string())
                }
                PaletteItem::Request { location, .. } if !location.is_empty() => {
                    Some(location.clone())
                }
                PaletteItem::Workspace { root, .. } => Some(root.display().to_string()),
                _ => None,
            };
            // Matched letters are drawn brighter; the rest of the title stays calm.
            let mut label_row = div().flex().flex_1().min_w_0().truncate();
            let mut run = String::new();
            let mut run_matched = false;
            let flush = |row: gpui::Div, run: &mut String, matched: bool| {
                if run.is_empty() {
                    return row;
                }
                let piece = std::mem::take(run);
                row.child(
                    div()
                        .flex_none()
                        .text_color(if matched { p.accent.h() } else { p.text_primary.h() })
                        .child(piece),
                )
            };
            for (char_index, character) in title.chars().enumerate() {
                let matched = positions.contains(&char_index)
                    && matches!(item, PaletteItem::Command(_) | PaletteItem::Request { .. });
                if matched != run_matched {
                    label_row = flush(label_row, &mut run, run_matched);
                    run_matched = matched;
                }
                // A flex row trims plain spaces at run edges; a non-breaking space survives.
                run.push(if character == ' ' { '\u{00a0}' } else { character });
            }
            label_row = flush(label_row, &mut run, run_matched);
            let chosen = item.clone();
            list = list.child(
                div()
                    .id(("palette-item", index))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(30.0))
                    .mx(px(4.0))
                    .px(px(8.0))
                    .rounded(px(radius::MD))
                    .cursor_pointer()
                    .when(index == selected, |d| d.bg(p.bg_selected.h()))
                    .hover(|s| s.bg(p.bg_hover.h()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.run_palette_item(chosen.clone(), window, cx);
                    }))
                    .child(div().flex().flex_none().w(px(36.0)).child(lead))
                    .child(label_row)
                    .when_some(trailing, |d, trailing| {
                        d.child(
                            div().flex_none().max_w(px(260.0)).truncate().child(kbd(trailing, cx)),
                        )
                    }),
            );
        }
        let panel = popup_frame(cx)
            .w(px(600.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(40.0))
                    .px(px(12.0))
                    .border_b_1()
                    .border_color(p.border_subtle.h())
                    .child(div().text_color(p.text_muted.h()).child(icon(IconName::Search)))
                    .child(
                        relay_ui::bare_field("palette-input", &palette.field.state, cx)
                            .text_size(px(text::MD)),
                    )
                    .child(kbd("Esc", cx)),
            )
            .child(list);
        Some(
            div()
                .id("palette-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .pt(px(88.0))
                .bg(p.bg_primary.a(0.55))
                .occlude()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dismiss_top(window, cx);
                }))
                .child(
                    div()
                        .id("palette-panel")
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(panel),
                )
                .into_any_element(),
        )
    }

    pub fn render_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = pal(cx);
        let modal = self.modal.as_ref()?;
        let (title, width): (SharedString, f32) = match modal {
            Modal::Confirm { title, .. } => (title.clone(), 440.0),
            Modal::Prompt { title, .. } => (title.clone(), 420.0),
            Modal::SaveAs { .. } => ("Save request".into(), 440.0),
            Modal::Import { .. } => ("Import".into(), 720.0),
            Modal::Snippet { .. } => ("Code snippet".into(), 720.0),
            Modal::Settings(_) => ("Settings".into(), 600.0),
            Modal::Environment(form) => (
                match &form.target {
                    EnvTarget::Workspace => "Workspace variables and auth".into(),
                    EnvTarget::Globals => "Global variables".into(),
                    EnvTarget::Environment(name) => format!("Environment: {name}").into(),
                },
                760.0,
            ),
            Modal::Folder(form) => (format!("Folder: {}", form.name).into(), 760.0),
        };

        let section = |name: &'static str| {
            div().mt(px(6.0)).text_size(px(text::XS)).text_color(p.text_muted.h()).child(name)
        };
        let note = |message: String| {
            div().text_size(px(text::SM)).text_color(p.text_muted.h()).child(message)
        };
        let mut body = div().flex().flex_col().gap(px(10.0)).p(px(14.0));
        let mut footer: Vec<AnyElement> = Vec::new();
        let cancel = |cx: &mut Context<Self>| {
            button("modal-cancel", ButtonKind::Ghost, cx)
                .child("Cancel")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.modal = None;
                    window.focus(&this.focus, cx);
                    cx.notify();
                }))
                .into_any_element()
        };
        let primary = |name: SharedString, danger: bool, enabled: bool, cx: &mut Context<Self>| {
            let control = button(
                "modal-confirm",
                if danger { ButtonKind::Danger } else { ButtonKind::Primary },
                cx,
            )
            .child(name);
            if enabled {
                control
                    .on_click(cx.listener(|this, _, window, cx| this.modal_confirm(window, cx)))
                    .into_any_element()
            } else {
                relay_ui::disabled(control).into_any_element()
            }
        };

        match modal {
            Modal::Confirm { message, confirm, danger, alternative, .. } => {
                body = body.child(
                    div()
                        .text_size(px(text::MD))
                        .text_color(p.text_secondary.h())
                        .child(message.clone()),
                );
                footer.push(cancel(cx));
                if let Some((name, action)) = alternative {
                    let action = action.clone();
                    footer.push(
                        button("modal-alternative", ButtonKind::Secondary, cx)
                            .child(name.clone())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.modal = None;
                                window.focus(&this.focus, cx);
                                action(this, window, cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                footer.push(primary(confirm.clone(), *danger, true, cx));
            }
            Modal::Prompt { field: input, confirm, .. } => {
                body = body.child(field("prompt-input", &input.state, window, cx));
                footer.push(cancel(cx));
                footer.push(primary(confirm.clone(), false, true, cx));
            }
            Modal::SaveAs { name, folder_label, .. } => {
                let choices = self.folder_choices();
                body = body
                    .child(label("Name", cx))
                    .child(field("save-name", &name.state, window, cx))
                    .child(label("Folder", cx))
                    .child(
                        button("save-folder", ButtonKind::Secondary, cx)
                            .justify_between()
                            .child(folder_label.clone())
                            .child(icon(IconName::ChevronDown))
                            .child(self.anchor("save-folder"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let items = choices
                                    .iter()
                                    .map(|(path, name)| {
                                        let (path, name) = (path.clone(), name.clone());
                                        (
                                            MenuEntry::new(name.clone()).icon(IconName::Folder),
                                            act(move |this, _, cx| {
                                                if let Some(Modal::SaveAs {
                                                    folder,
                                                    folder_label,
                                                    ..
                                                }) = &mut this.modal
                                                {
                                                    *folder = path.clone();
                                                    *folder_label = name.clone();
                                                }
                                                cx.notify();
                                            }),
                                        )
                                    })
                                    .collect();
                                this.open_menu_under("save-folder", 260.0, items, window, cx);
                            })),
                    )
                    .child(note(
                        "The request is written as a .http file inside .relay, ready to commit."
                            .into(),
                    ));
                footer.push(cancel(cx));
                footer.push(primary("Save".into(), false, true, cx));
            }
            Modal::Import { input, preview } => {
                body = body
                    .child(note(
                        "Paste a cURL command, a Postman collection or environment (v2.x), or an OpenAPI 3 / Swagger 2 document. \
                         Nothing is executed: the text is only read."
                            .into(),
                    ))
                    .child(
                        div()
                            .h(px(220.0))
                            .rounded(px(radius::MD))
                            .border_1()
                            .border_color(p.border_default.h())
                            .bg(p.bg_primary.h())
                            .overflow_hidden()
                            .child(code_editor("import-input", &input.state, cx)),
                    );
                let ready = matches!(preview, Some(Ok(_)));
                match preview {
                    None => {}
                    Some(Err(error)) => {
                        body = body.child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .text_size(px(text::SM))
                                .text_color(p.error.h())
                                .child(icon(IconName::CircleAlert))
                                .child(div().flex_1().child(error.clone())),
                        )
                    }
                    Some(Ok((format, preview))) => {
                        let mut summary =
                            div().flex().flex_col().gap(px(3.0)).text_size(px(text::SM));
                        summary = summary.child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .items_center()
                                .child(relay_ui::badge(*format, p.info))
                                .child(div().text_color(p.text_primary.h()).child(format!(
                                    "{} request{} in {} collection{}, {} environment{}",
                                    preview.request_count(),
                                    if preview.request_count() == 1 { "" } else { "s" },
                                    preview.collections.len(),
                                    if preview.collections.len() == 1 { "" } else { "s" },
                                    preview.environments.len(),
                                    if preview.environments.len() == 1 { "" } else { "s" },
                                ))),
                        );
                        for collection in preview.collections.iter().take(6) {
                            summary = summary.child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .items_center()
                                    .text_color(p.text_secondary.h())
                                    .child(icon(IconName::Folder))
                                    .child(format!(
                                        "{} ({})",
                                        collection.name,
                                        collection.request_count()
                                    )),
                            );
                        }
                        if !preview.secrets.is_empty() {
                            summary = summary.child(
                                div().flex().gap(px(6.0)).items_center().text_color(p.text_secondary.h()).child(icon(IconName::Lock)).child(
                                    format!(
                                        "{} secret value{} will go to the system credential store, not to files",
                                        preview.secrets.len(),
                                        if preview.secrets.len() == 1 { "" } else { "s" }
                                    ),
                                ),
                            );
                        }
                        for warning in preview.warnings.iter().take(5) {
                            summary = summary.child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .text_color(p.warning.h())
                                    .child(icon(IconName::TriangleAlert))
                                    .child(div().flex_1().child(warning.clone())),
                            );
                        }
                        if preview.warnings.len() > 5 {
                            summary = summary.child(note(format!(
                                "and {} more notes",
                                preview.warnings.len() - 5
                            )));
                        }
                        summary = summary.child(note(
                            "Existing collections and environments are never overwritten; name clashes get a suffix.".into(),
                        ));
                        body = body.child(summary);
                    }
                }
                footer.push(
                    button("import-file", ButtonKind::Secondary, cx)
                        .child(icon(IconName::File))
                        .child("Choose file")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.import_from_file(window, cx)),
                        )
                        .into_any_element(),
                );
                footer.push(div().flex_1().into_any_element());
                footer.push(cancel(cx));
                footer.push(primary("Import".into(), false, ready, cx));
            }
            Modal::Snippet { exporter, code, note: problem } => {
                let current =
                    relay_core::exporters::exporter(exporter).map(|e| e.label()).unwrap_or("cURL");
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                button("snippet-language", ButtonKind::Secondary, cx)
                                    .child(current)
                                    .child(icon(IconName::ChevronDown))
                                    .child(self.anchor("snippet-language"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let items = relay_core::exporters::exporters()
                                            .into_iter()
                                            .map(|exporter| {
                                                let id = exporter.id();
                                                (
                                                    MenuEntry::new(exporter.label()),
                                                    act(move |this, window, cx| {
                                                        this.open_snippet(id, window, cx)
                                                    }),
                                                )
                                            })
                                            .collect();
                                        this.open_menu_under(
                                            "snippet-language",
                                            200.0,
                                            items,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(note("Variables are resolved. Secrets stay masked.".into())),
                    )
                    .when_some(problem.clone(), |d, problem| {
                        d.child(
                            div().text_size(px(text::SM)).text_color(p.error.h()).child(problem),
                        )
                    })
                    .child(
                        div()
                            .h(px(320.0))
                            .rounded(px(radius::MD))
                            .border_1()
                            .border_color(p.border_default.h())
                            .bg(p.bg_primary.h())
                            .overflow_hidden()
                            .child(code_editor("snippet-code", &code.state, cx)),
                    );
                footer.push(cancel(cx));
                footer.push(primary("Copy".into(), false, problem.is_none(), cx));
            }
            Modal::Settings(form) => {
                let toggle = |id: &'static str,
                              name: &'static str,
                              help: &'static str,
                              on: bool,
                              set: fn(&mut SettingsForm),
                              cx: &mut Context<Self>| {
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(Modal::Settings(form)) = &mut this.modal {
                                set(form);
                            }
                            cx.notify();
                        }))
                        .child(checkbox((id, 1usize), on, cx))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(text::SM))
                                        .text_color(p.text_primary.h())
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_size(px(text::XS))
                                        .text_color(p.text_muted.h())
                                        .child(help),
                                ),
                        )
                };
                let active = relay_ui::active_theme(cx).id.clone();
                let mut themes = div().flex().flex_wrap().gap(px(6.0));
                for theme in &self.themes {
                    let id = theme.id.clone();
                    themes = themes.child(
                        relay_ui::segment(
                            SharedString::from(format!("theme-{}", theme.id)),
                            theme.name.clone(),
                            theme.id == active,
                            cx,
                        )
                        .border_1()
                        .border_color(p.border_subtle.h())
                        .on_click(cx.listener(move |this, _, _, cx| this.apply_theme(&id, cx))),
                    );
                }
                let themes_dir = self.themes_dir();
                let number = |name: &'static str,
                              input: &Field,
                              id: &'static str,
                              unit: &'static str,
                              window: &Window,
                              cx: &App| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().w(px(190.0)).child(label(name, cx)))
                        .child(div().w(px(110.0)).child(field(id, &input.state, window, cx)))
                        .child(
                            div().text_size(px(text::SM)).text_color(p.text_muted.h()).child(unit),
                        )
                };
                body = body
                    .child(section("APPEARANCE"))
                    .child(themes)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(note(
                                "Custom themes are TOML files in the themes folder.".into(),
                            ))
                            .child(
                                button("open-themes", ButtonKind::Ghost, cx)
                                    .child("Open folder")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Err(error) = std::fs::create_dir_all(&themes_dir) {
                                            this.toast(
                                            ToastKind::Error,
                                            format!(
                                                "The themes folder could not be created: {error}"
                                            ),
                                            cx,
                                        );
                                            return;
                                        }
                                        cx.open_with_system(&themes_dir);
                                    })),
                            ),
                    )
                    .child(section("REQUESTS"))
                    .child(number("Timeout", &form.timeout, "set-timeout", "ms", window, cx))
                    .child(number(
                        "Maximum redirects",
                        &form.max_redirects,
                        "set-redirects",
                        "",
                        window,
                        cx,
                    ))
                    .child(number(
                        "Keep in memory up to",
                        &form.max_body,
                        "set-body",
                        "MB, larger bodies go to a temporary file",
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().w(px(190.0)).child(label("Proxy", cx)))
                            .child(div().flex_1().child(field(
                                "set-proxy",
                                &form.proxy.state,
                                window,
                                cx,
                            ))),
                    )
                    .child(toggle(
                        "set-follow",
                        "Follow redirects",
                        "Requests can override this in their Settings tab.",
                        form.follow_redirects,
                        |f| f.follow_redirects = !f.follow_redirects,
                        cx,
                    ))
                    .child(toggle(
                        "set-verify",
                        "Verify TLS certificates",
                        "Turn off only for servers you control, such as local self-signed ones.",
                        form.verify_tls,
                        |f| f.verify_tls = !f.verify_tls,
                        cx,
                    ))
                    .child(toggle(
                        "set-cookies",
                        "Keep cookies between requests",
                        "Cookies live in memory until Relay closes.",
                        form.store_cookies,
                        |f| f.store_cookies = !f.store_cookies,
                        cx,
                    ))
                    .child(section("PRIVACY"))
                    .child(toggle(
                        "set-history",
                        "Record request history",
                        "Stored only on this computer, with secret values masked.",
                        form.save_history,
                        |f| f.save_history = !f.save_history,
                        cx,
                    ))
                    .child(note(format!(
                        "Relay {} sends no telemetry and needs no account. Data folder: {}",
                        relay_core::VERSION,
                        self.relay.data_dir().display()
                    )));
                footer.push(cancel(cx));
                footer.push(primary("Save".into(), false, true, cx));
            }
            Modal::Environment(form) => {
                if let Some(auth) = &form.auth {
                    body = body
                        .child(section("AUTHORIZATION INHERITED BY EVERY REQUEST"))
                        .child(self.render_auth_form(auth, AuthSlot::Modal, false, window, cx));
                }
                body = body
                    .child(section("VARIABLES"))
                    .child(match &form.target {
                        EnvTarget::Environment(_) => note("Written to this environment's TOML file. Put passwords and tokens under Secrets instead.".into()),
                        EnvTarget::Workspace => note("Written to workspace.toml and shared with the repository.".into()),
                        EnvTarget::Globals => note("Stored on this computer only and available in every workspace.".into()),
                    })
                    .child(self.render_table(&form.table, TableRef::Modal, false, window, cx));
                if matches!(form.target, EnvTarget::Environment(_)) {
                    body = body.child(section("SECRETS")).child(note(
                        "Only names are written to the environment file. Values live in the system credential store and are used as {{secret:name}}."
                            .into(),
                    ));
                    for (index, row) in form.secrets.iter().enumerate() {
                        let (state_label, state_color) = match row.state {
                            SecretState::Checking => ("Checking", p.text_muted),
                            SecretState::Stored => ("Stored", p.success),
                            SecretState::Missing => ("No value", p.warning),
                            SecretState::Unavailable => ("Store unavailable", p.error),
                        };
                        let name = row.name.clone();
                        body = body.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_color(p.text_muted.h())
                                        .child(icon(IconName::KeyRound)),
                                )
                                .child(
                                    div()
                                        .w(px(190.0))
                                        .truncate()
                                        .font_family(font::MONO)
                                        .text_size(px(text::SM))
                                        .text_color(p.text_primary.h())
                                        .child(row.name.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(120.0))
                                        .child(relay_ui::badge(state_label, state_color)),
                                )
                                .child(div().flex_1().child(field(
                                    ("secret-value", index),
                                    &row.value.state,
                                    window,
                                    cx,
                                )))
                                .child(
                                    icon_button(("secret-remove", index), IconName::Trash2, cx)
                                        .tooltip(tip("Remove the secret and its stored value"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(Modal::Environment(form)) = &mut this.modal
                                            {
                                                form.secrets.retain(|row| row.name != name);
                                                form.removed_secrets.push(name.clone());
                                            }
                                            cx.notify();
                                        })),
                                ),
                        );
                    }
                    body = body.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().w(px(260.0)).child(field(
                                "secret-new",
                                &form.new_secret.state,
                                window,
                                cx,
                            )))
                            .child(
                                button("secret-add", ButtonKind::Secondary, cx)
                                    .child(icon(IconName::Plus))
                                    .child("Add secret")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_secret_row(window, cx)
                                    })),
                            ),
                    );
                }
                footer.push(cancel(cx));
                footer.push(primary("Save".into(), false, true, cx));
            }
            Modal::Folder(form) => {
                body = body
                    .child(section("AUTHORIZATION"))
                    .child(note("Requests in this folder set to \u{201c}Inherit from parent\u{201d} use this.".into()))
                    .child(self.render_auth_form(&form.auth, AuthSlot::Modal, true, window, cx))
                    .child(section("VARIABLES"))
                    .child(self.render_table(&form.table, TableRef::Modal, false, window, cx));
                footer.push(cancel(cx));
                footer.push(primary("Save".into(), false, true, cx));
            }
        }

        let has_spacer = matches!(modal, Modal::Import { .. });
        let panel = popup_frame(cx)
            .w(px(width))
            .max_h(gpui::relative(0.86))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(38.0))
                    .pl(px(14.0))
                    .pr(px(8.0))
                    .border_b_1()
                    .border_color(p.border_subtle.h())
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(text::MD))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        icon_button("modal-close", IconName::X, cx)
                            .tooltip(relay_ui::tip_keys("Close", "Esc"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dismiss_top(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("modal-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.modal_scroll)
                            .child(body),
                    )
                    .children(scroll_thumb(&self.modal_scroll, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(46.0))
                    .px(px(14.0))
                    .border_t_1()
                    .border_color(p.border_subtle.h())
                    .when(!has_spacer, |d| d.justify_end())
                    .children(footer),
            );
        Some(
            div()
                .id("modal-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(p.bg_primary.a(0.6))
                .occlude()
                .child(panel)
                .into_any_element(),
        )
    }
}

/// Which auth form a control belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthSlot {
    Tab(u64),
    Modal,
}

impl RelayApp {
    pub fn auth_form_mut(&mut self, slot: AuthSlot) -> Option<&mut AuthForm> {
        match slot {
            AuthSlot::Tab(key) => self.tab_by_key(key).map(|tab| &mut tab.auth),
            AuthSlot::Modal => match &mut self.modal {
                Some(Modal::Environment(form)) => form.auth.as_mut(),
                Some(Modal::Folder(form)) => Some(&mut form.auth),
                _ => None,
            },
        }
    }
}
