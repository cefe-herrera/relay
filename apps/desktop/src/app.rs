//! The application view: its state and everything that changes it. Drawing
//! lives in the `views` modules; they only read this state and call back
//! into the methods here.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, FocusHandle, PathPromptOptions, Pixels, Point,
    ScrollHandle, SharedString, UniformListScrollHandle, Window, px,
};
use relay_core::domain::ports::{RepositoryError, RequestRepository, WorkspaceRepository};
use relay_core::domain::{
    ExecutionError, ExecutionState, Folder, HistoryEntry, HistoryFilter, Method, RequestDefinition,
    RequestId, Response, Workspace,
};
use relay_core::workspace::{COLLECTIONS_DIR, FsWorkspace, WorkspaceWatcher};
use relay_core::{ExecutionEvent, RecentWorkspace, Relay, RequestScope, RunInfo};
use relay_ui::{IconName, MenuEntry};
use serde::{Deserialize, Serialize};

use crate::overlays::{Modal, PaletteState};
use crate::response::ViewData;
use crate::tab::{EditorTab, Field, Origin, Owner, RequestTab};

pub type Act = Rc<dyn Fn(&mut RelayApp, &mut Window, &mut Context<RelayApp>)>;

pub fn act(
    f: impl Fn(&mut RelayApp, &mut Window, &mut Context<RelayApp>) + 'static,
) -> Option<Act> {
    Some(Rc::new(f))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Section {
    Collections,
    History,
    Environments,
    Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BottomTab {
    Console,
    Problems,
}

/// Window layout that survives restarts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub section: Section,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    pub bottom_open: bool,
    pub bottom_height: f32,
    pub bottom_tab: BottomTab,
    /// The response sits beside the request instead of below it.
    pub side_by_side: bool,
    /// Share of the request/response area the request editor takes.
    pub editor_share: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            section: Section::Collections,
            sidebar_open: true,
            sidebar_width: relay_ui::layout::SIDEBAR,
            bottom_open: false,
            bottom_height: relay_ui::layout::BOTTOM_PANEL,
            bottom_tab: BottomTab::Console,
            side_by_side: false,
            editor_share: 0.45,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Sidebar,
    Bottom,
    Split,
}

/// What is dragged around the collections tree and the tab bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dragged {
    /// A request file or a folder, by its path relative to `.relay`.
    TreeItem {
        path: String,
        label: String,
    },
    Tab {
        key: u64,
        label: String,
    },
    Row {
        table: crate::views::TableRef,
        id: u64,
    },
}

pub struct Menu {
    pub at: Point<Pixels>,
    pub entries: Vec<MenuEntry>,
    pub acts: Vec<Option<Act>>,
    pub min_width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub message: SharedString,
}

pub struct ConsoleLine {
    pub at: String,
    pub method: String,
    pub url: String,
    pub outcome: String,
    pub status: Option<u16>,
    pub failed: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub error: bool,
    pub source: String,
    pub message: String,
}

pub enum RenameTarget {
    Request(RequestId),
    Folder(String),
}

pub struct Renaming {
    pub target: RenameTarget,
    pub field: Field,
}

/// Variable-name completion under the URL field.
pub struct Autocomplete {
    pub tab: u64,
    /// Byte range of the partial name being typed, after `{{`.
    pub range: std::ops::Range<usize>,
    pub items: Vec<(String, String)>,
    pub selected: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SessionTab {
    /// The request's id when it is saved in the workspace.
    saved: Option<RequestId>,
    /// The form's content, kept for scratch tabs and unsaved edits.
    definition: Option<RequestDefinition>,
    pinned: bool,
    editor_tab: EditorTab,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Session {
    tabs: Vec<SessionTab>,
    active: usize,
    environment: Option<String>,
    expanded: Vec<String>,
    favorites: Vec<RequestId>,
}

pub struct RelayApp {
    pub relay: Relay,
    pub focus: FocusHandle,
    pub workspace: Option<Arc<Workspace>>,
    watcher: Option<WorkspaceWatcher>,
    pub environment: Option<String>,
    pub tabs: Vec<RequestTab>,
    pub active: usize,
    closed: Vec<(Origin, RequestDefinition)>,
    next_key: u64,
    pub layout: Layout,
    pub drag: Option<Drag>,
    pub themes: Vec<relay_ui::Theme>,

    pub expanded: HashSet<String>,
    pub selected_folder: Option<String>,
    pub favorites: HashSet<RequestId>,
    pub tree_filter: Field,
    pub renaming: Option<Renaming>,
    pub history: Vec<HistoryEntry>,
    pub history_filter: Field,
    pub search: Field,
    pub search_hits: Vec<relay_core::search::Hit>,
    pub problems: Vec<Problem>,
    pub console: Vec<ConsoleLine>,

    pub menu: Option<Menu>,
    pub palette: Option<PaletteState>,
    pub modal: Option<Modal>,
    pub toasts: Vec<Toast>,
    pub autocomplete: Option<Autocomplete>,
    /// Bounds of controls that menus drop from, recorded while painting.
    pub anchors: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,

    pub tree_scroll: UniformListScrollHandle,
    pub side_scroll: ScrollHandle,
    pub editor_scroll: ScrollHandle,
    pub response_scroll: ScrollHandle,
    pub bottom_scroll: ScrollHandle,
    pub tabs_scroll: ScrollHandle,
    pub modal_scroll: ScrollHandle,
    last_progress_paint: Instant,
    next_toast: u64,
}

fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

impl RelayApp {
    pub fn new(relay: Relay, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let layout =
            relay.storage().get_value::<Layout>("app", "layout").ok().flatten().unwrap_or_default();
        let mut app = Self {
            relay,
            focus: cx.focus_handle(),
            workspace: None,
            watcher: None,
            environment: None,
            tabs: Vec::new(),
            active: 0,
            closed: Vec::new(),
            next_key: 1,
            layout,
            drag: None,
            themes: Vec::new(),
            expanded: HashSet::new(),
            selected_folder: None,
            favorites: HashSet::new(),
            tree_filter: Field::new("Filter requests", "", Owner::View, window, cx),
            renaming: None,
            history: Vec::new(),
            history_filter: Field::new("Filter history", "", Owner::View, window, cx),
            search: Field::new("Search names, URLs, headers, bodies", "", Owner::View, window, cx),
            search_hits: Vec::new(),
            problems: Vec::new(),
            console: Vec::new(),
            menu: None,
            palette: None,
            modal: None,
            toasts: Vec::new(),
            autocomplete: None,
            anchors: Rc::new(RefCell::new(HashMap::new())),
            tree_scroll: UniformListScrollHandle::new(),
            side_scroll: ScrollHandle::new(),
            editor_scroll: ScrollHandle::new(),
            response_scroll: ScrollHandle::new(),
            bottom_scroll: ScrollHandle::new(),
            tabs_scroll: ScrollHandle::new(),
            modal_scroll: ScrollHandle::new(),
            last_progress_paint: Instant::now(),
            next_toast: 1,
        };
        app.load_themes(cx);
        app.restore_session(None, window, cx);
        app.refresh_history(window, cx);
        window.focus(&app.focus, cx);
        app
    }

    // ---- themes -------------------------------------------------------

    pub fn themes_dir(&self) -> PathBuf {
        self.relay.data_dir().join("themes")
    }

    /// Built-in themes plus every `*.toml` in the themes folder.
    pub fn load_themes(&mut self, cx: &mut Context<Self>) {
        let mut themes = relay_ui::Theme::builtin();
        if let Ok(entries) = std::fs::read_dir(self.themes_dir()) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "toml"))
                .collect();
            files.sort();
            for file in files {
                let id = file.file_stem().and_then(|s| s.to_str()).unwrap_or("custom").to_string();
                match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|source| {
                    relay_ui::Theme::from_toml(&id, &source).map_err(|e| e.to_string())
                }) {
                    Ok(theme) => themes.push(theme),
                    Err(error) => self.problems.push(Problem {
                        error: false,
                        source: file.display().to_string(),
                        message: format!("Theme not loaded: {error}"),
                    }),
                }
            }
        }
        self.themes = themes;
        let wanted = self.relay.settings().theme;
        let theme = self
            .themes
            .iter()
            .find(|t| t.id == wanted)
            .cloned()
            .unwrap_or_else(relay_ui::Theme::dark);
        relay_ui::set_theme(theme, cx);
    }

    pub fn apply_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(theme) = self.themes.iter().find(|t| t.id == id).cloned() else { return };
        relay_ui::set_theme(theme, cx);
        for tab in &self.tabs {
            tab.retheme(cx);
        }
        let id = id.to_string();
        if let Err(error) = self.relay.update_settings(|settings| settings.theme = id) {
            self.toast(ToastKind::Error, format!("The theme choice was not saved: {error}"), cx);
        }
        cx.notify();
    }

    // ---- small helpers ------------------------------------------------

    pub fn tab(&self) -> Option<&RequestTab> {
        self.tabs.get(self.active)
    }

    pub fn tab_mut(&mut self) -> Option<&mut RequestTab> {
        self.tabs.get_mut(self.active)
    }

    pub fn tab_by_key(&mut self, key: u64) -> Option<&mut RequestTab> {
        self.tabs.iter_mut().find(|tab| tab.key == key)
    }

    pub fn root(&self) -> Option<PathBuf> {
        self.workspace.as_ref().map(|w| w.root.clone())
    }

    pub fn toast(
        &mut self,
        kind: ToastKind,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_toast;
        self.next_toast += 1;
        self.toasts.push(Toast { id, kind, message: message.into() });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        let linger = if kind == ToastKind::Error { 7 } else { 3 };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(linger)).await;
            let _ = this.update(cx, |this, cx| {
                this.toasts.retain(|toast| toast.id != id);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn dismiss_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|toast| toast.id != id);
        cx.notify();
    }

    pub fn copy(&mut self, text: impl Into<String>, what: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        self.toast(ToastKind::Info, format!("{what} copied"), cx);
    }

    pub fn open_menu(
        &mut self,
        at: Point<Pixels>,
        min_width: f32,
        items: Vec<(MenuEntry, Option<Act>)>,
        cx: &mut Context<Self>,
    ) {
        let (entries, acts) = items.into_iter().unzip();
        self.menu = Some(Menu { at, entries, acts, min_width });
        cx.notify();
    }

    /// Opens a menu under the control recorded as `anchor`.
    pub fn open_menu_under(
        &mut self,
        anchor: &'static str,
        min_width: f32,
        items: Vec<(MenuEntry, Option<Act>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = match self.anchors.borrow().get(anchor) {
            Some(bounds) => {
                gpui::point(bounds.origin.x, bounds.origin.y + bounds.size.height + px(3.0))
            }
            None => window.mouse_position(),
        };
        let width = self
            .anchors
            .borrow()
            .get(anchor)
            .map_or(min_width, |b| f32::from(b.size.width).max(min_width));
        self.open_menu(at, width, items, cx);
    }

    pub fn pick_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else { return };
        if let Some(Some(action)) = menu.acts.get(index) {
            action(self, window, cx);
        }
        cx.notify();
    }

    /// Runs `work` off the UI thread and hands its result back to the view.
    pub fn background<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let receiver = self.relay.background(work);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(value) = receiver.recv().await {
                let _ = this.update_in(cx, |this, window, cx| done(this, value, window, cx));
            }
        })
        .detach();
    }

    pub fn persist_layout(&self) {
        if let Err(error) = self.relay.storage().set_value("app", "layout", &self.layout) {
            tracing::warn!(%error, "layout not saved");
        }
    }

    // ---- session ------------------------------------------------------

    fn session_key(root: Option<&Path>) -> String {
        match root {
            Some(root) => format!("session:{}", root.display()),
            None => "session:scratch".to_string(),
        }
    }

    pub fn save_session(&self, cx: &App) {
        let session = Session {
            tabs: self
                .tabs
                .iter()
                .map(|tab| SessionTab {
                    saved: tab.is_saved().then_some(tab.baseline.id),
                    definition: (!tab.is_saved() || tab.dirty).then(|| tab.definition(cx)),
                    pinned: tab.pinned,
                    editor_tab: tab.editor_tab,
                })
                .collect(),
            active: self.active,
            environment: self.environment.clone(),
            expanded: self.expanded.iter().cloned().collect(),
            favorites: self.favorites.iter().copied().collect(),
        };
        let key = Self::session_key(self.root().as_deref());
        if let Err(error) = self.relay.storage().set_value("app", &key, &session) {
            tracing::warn!(%error, "session not saved");
        }
        self.persist_layout();
    }

    fn restore_session(
        &mut self,
        root: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = Self::session_key(root);
        let session = self
            .relay
            .storage()
            .get_value::<Session>("app", &key)
            .ok()
            .flatten()
            .unwrap_or_default();
        self.tabs.clear();
        self.environment = session
            .environment
            .filter(|name| self.workspace.as_ref().is_some_and(|w| w.environment(name).is_some()));
        self.expanded = session.expanded.into_iter().collect();
        self.favorites = session.favorites.into_iter().collect();
        for saved in session.tabs {
            let on_disk = saved.saved.and_then(|id| {
                let workspace = self.workspace.as_ref()?;
                let (entry, _) = workspace.find_request(id)?;
                Some((
                    Origin::Saved {
                        file: entry.file.clone(),
                        index: entry.index,
                        hash: entry.file_hash,
                    },
                    entry.definition.clone(),
                ))
            });
            let key = self.next_key;
            let mut tab = match (on_disk, saved.definition) {
                (Some((origin, disk)), edited) => {
                    let mut tab = RequestTab::new(key, origin, &disk, window, cx);
                    if let Some(edited) = edited {
                        tab.load(&edited, window, cx);
                        tab.refresh_dirty(cx);
                    }
                    tab
                }
                (None, Some(definition)) => {
                    RequestTab::new(key, Origin::Scratch, &definition, window, cx)
                }
                // The request was deleted while Relay was closed.
                (None, None) => continue,
            };
            self.next_key += 1;
            tab.pinned = saved.pinned;
            tab.editor_tab = saved.editor_tab;
            self.tabs.push(tab);
        }
        if self.tabs.is_empty() {
            self.new_request_tab(window, cx);
        }
        self.active = session.active.min(self.tabs.len().saturating_sub(1));
        if self.expanded.is_empty()
            && let Some(workspace) = &self.workspace
        {
            self.expanded.extend(workspace.collections().iter().map(|c| c.path.clone()));
        }
        self.refresh_problems(cx);
    }

    // ---- workspace ----------------------------------------------------

    pub fn prompt_open_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(root) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| this.open_workspace(root, window, cx));
        })
        .detach();
    }

    /// Opens the workspace at `root`, creating `.relay` there if the folder
    /// does not have one yet.
    pub fn open_workspace(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.save_session(cx);
        let target = root.clone();
        self.background(
            window,
            cx,
            move || {
                if FsWorkspace::is_workspace(&target) {
                    FsWorkspace.load(&target)
                } else {
                    let name = target
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Workspace")
                        .to_string();
                    FsWorkspace.create(&target, &name).and_then(|_| FsWorkspace.load(&target))
                }
            },
            move |this, result, window, cx| match result {
                Ok(workspace) => this.adopt_workspace(workspace, window, cx),
                Err(error) => {
                    this.relay.forget_workspace(&root);
                    this.toast(
                        ToastKind::Error,
                        format!("The workspace could not be opened: {error}"),
                        cx,
                    );
                }
            },
        );
    }

    fn adopt_workspace(
        &mut self,
        workspace: Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = workspace.root.clone();
        self.relay.remember_workspace(RecentWorkspace {
            name: workspace.config.name.clone(),
            root: root.clone(),
        });
        self.workspace = Some(Arc::new(workspace));
        self.selected_folder = None;
        self.renaming = None;
        self.restore_session(Some(&root), window, cx);
        self.watch(&root, window, cx);
        self.refresh_history(window, cx);
        self.layout.section = Section::Collections;
        cx.notify();
    }

    pub fn close_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_session(cx);
        self.workspace = None;
        self.watcher = None;
        self.restore_session(None, window, cx);
        self.refresh_history(window, cx);
        cx.notify();
    }

    fn watch(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let (sender, receiver) = async_channel::unbounded::<()>();
        self.watcher = match relay_core::workspace::watch(root, move |_| {
            let _ = sender.try_send(());
        }) {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                self.problems.push(Problem {
                    error: false,
                    source: "Workspace".into(),
                    message: format!("External changes are not being watched: {error}"),
                });
                None
            }
        };
        let watched = root.to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            while receiver.recv().await.is_ok() {
                // Editors and git write in bursts: wait for the burst to end.
                cx.background_executor().timer(Duration::from_millis(200)).await;
                while receiver.try_recv().is_ok() {}
                let alive = this.update_in(cx, |this, window, cx| {
                    if this.root().as_deref() != Some(watched.as_path()) {
                        return false;
                    }
                    this.reload_workspace(window, cx);
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Re-reads the workspace from disk and reconciles the open tabs with it.
    pub fn reload_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root() else { return };
        let target = root.clone();
        self.background(
            window,
            cx,
            move || FsWorkspace.load(&target),
            move |this, result, window, cx| {
                if this.root().as_deref() != Some(root.as_path()) {
                    return;
                }
                match result {
                    Ok(workspace) => {
                        this.workspace = Some(Arc::new(workspace));
                        this.reconcile_tabs(window, cx);
                        if this.environment.as_ref().is_some_and(|name| {
                            this.workspace.as_ref().is_some_and(|w| w.environment(name).is_none())
                        }) {
                            this.environment = None;
                        }
                        this.refresh_problems(cx);
                        this.refresh_search(cx);
                    }
                    Err(error) => this.toast(
                        ToastKind::Error,
                        format!("The workspace could not be re-read: {error}"),
                        cx,
                    ),
                }
                cx.notify();
            },
        );
    }

    fn reconcile_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.clone() else { return };
        for tab in &mut self.tabs {
            if !tab.is_saved() {
                continue;
            }
            match workspace.find_request(tab.baseline.id) {
                Some((entry, _)) => {
                    let changed_on_disk = entry.definition != tab.baseline;
                    tab.origin = Origin::Saved {
                        file: entry.file.clone(),
                        index: entry.index,
                        hash: entry.file_hash,
                    };
                    if changed_on_disk {
                        if tab.dirty {
                            tab.conflicted = true;
                        } else {
                            tab.baseline = entry.definition.clone();
                            tab.load(&entry.definition, window, cx);
                        }
                    }
                }
                None => {
                    // Deleted or moved out: keep the content as an unsaved tab.
                    tab.origin = Origin::Scratch;
                    tab.dirty = true;
                }
            }
        }
    }

    // ---- tabs ---------------------------------------------------------

    fn push_tab(
        &mut self,
        origin: Origin,
        definition: &RequestDefinition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let key = self.next_key;
        self.next_key += 1;
        let tab = RequestTab::new(key, origin, definition, window, cx);
        // New tabs open after the active one, pinned tabs stay first.
        let pinned = self.tabs.iter().filter(|t| t.pinned).count();
        let position = if self.tabs.is_empty() {
            0
        } else {
            (self.active + 1).max(pinned).min(self.tabs.len())
        };
        self.tabs.insert(position, tab);
        self.active = position;
        self.autocomplete = None;
        self.refresh_problems(cx);
        cx.notify();
        key
    }

    pub fn new_request_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut definition = RequestDefinition::new("");
        definition.method = Method::get();
        self.push_tab(Origin::Scratch, &definition, window, cx);
        if let Some(tab) = self.tab() {
            tab.url.focus(window, cx);
        }
    }

    pub fn open_scratch(
        &mut self,
        definition: &RequestDefinition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        self.push_tab(Origin::Scratch, definition, window, cx)
    }

    /// Opens the saved request `id`, or focuses its tab if it is open.
    pub fn open_request(&mut self, id: RequestId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(position) = self.tabs.iter().position(|t| t.is_saved() && t.baseline.id == id) {
            self.activate(position, cx);
            return;
        }
        let Some(workspace) = self.workspace.clone() else { return };
        let Some((entry, _)) = workspace.find_request(id) else { return };
        let origin =
            Origin::Saved { file: entry.file.clone(), index: entry.index, hash: entry.file_hash };
        self.push_tab(origin, &entry.definition, window, cx);
    }

    pub fn activate(&mut self, position: usize, cx: &mut Context<Self>) {
        if position < self.tabs.len() {
            self.active = position;
            self.autocomplete = None;
            self.refresh_problems(cx);
            cx.notify();
        }
    }

    pub fn cycle_tab(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.tabs.len();
        if count > 1 {
            let next =
                if forward { (self.active + 1) % count } else { (self.active + count - 1) % count };
            self.activate(next, cx);
        }
    }

    /// Closes the tab, asking first when it has unsaved edits.
    pub fn close_tab(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| t.key == key) else { return };
        // An untouched scratch tab holds nothing worth asking about.
        let empty_scratch = !tab.is_saved()
            && tab.definition(cx)
                == RequestDefinition { id: tab.baseline.id, ..RequestDefinition::new("") };
        if tab.dirty && !empty_scratch {
            let title = tab.title(cx);
            self.modal = Some(Modal::confirm(
                "Unsaved changes",
                format!("\u{201c}{title}\u{201d} has changes that are not saved."),
                "Discard",
                true,
                Rc::new(
                    move |this: &mut RelayApp, window: &mut Window, cx: &mut Context<RelayApp>| {
                        this.force_close_tab(key, window, cx)
                    },
                ),
            ));
            cx.notify();
            return;
        }
        self.force_close_tab(key, window, cx);
    }

    pub fn force_close_tab(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(position) = self.tabs.iter().position(|t| t.key == key) else { return };
        let tab = self.tabs.remove(position);
        if let Some(handle) = &tab.run.handle {
            handle.cancel();
        }
        self.closed.push((tab.origin.clone(), tab.definition(cx)));
        if self.closed.len() > 20 {
            self.closed.remove(0);
        }
        if position < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        if self.tabs.is_empty() {
            self.new_request_tab(window, cx);
        }
        self.autocomplete = None;
        self.refresh_problems(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn close_tabs_where(
        &mut self,
        keep: impl Fn(&RequestTab) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let doomed: Vec<u64> =
            self.tabs.iter().filter(|t| !keep(t) && !t.pinned).map(|t| t.key).collect();
        let dirty = self.tabs.iter().filter(|t| doomed.contains(&t.key) && t.dirty).count();
        if dirty > 0 {
            let keys = doomed.clone();
            self.modal = Some(Modal::confirm(
                "Unsaved changes",
                format!("{dirty} of the tabs to close have changes that are not saved."),
                "Discard and close",
                true,
                Rc::new(
                    move |this: &mut RelayApp, window: &mut Window, cx: &mut Context<RelayApp>| {
                        for key in &keys {
                            this.force_close_tab(*key, window, cx);
                        }
                    },
                ),
            ));
            cx.notify();
            return;
        }
        for key in doomed {
            self.force_close_tab(key, window, cx);
        }
    }

    pub fn reopen_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((origin, definition)) = self.closed.pop() else { return };
        match origin {
            Origin::Saved { .. }
                if self
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.find_request(definition.id).is_some()) =>
            {
                self.open_request(definition.id, window, cx);
                if let Some(tab) = self.tab_mut() {
                    tab.load(&definition, window, cx);
                    tab.refresh_dirty(cx);
                }
            }
            _ => {
                self.open_scratch(&definition, window, cx);
            }
        }
    }

    pub fn duplicate_tab(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| t.key == key) else { return };
        let mut definition = tab.definition(cx);
        definition.id = RequestId::new();
        if !definition.name.is_empty() {
            definition.name = format!("{} copy", definition.name);
        }
        self.open_scratch(&definition, window, cx);
        if let Some(tab) = self.tab_mut() {
            tab.dirty = true;
        }
    }

    pub fn toggle_pin(&mut self, key: u64, cx: &mut Context<Self>) {
        let active_key = self.tab().map(|t| t.key);
        if let Some(tab) = self.tab_by_key(key) {
            tab.pinned = !tab.pinned;
        }
        // Pinned tabs sit first, in the order they were pinned.
        self.tabs.sort_by_key(|tab| !tab.pinned);
        if let Some(active) = active_key {
            self.active = self.tabs.iter().position(|t| t.key == active).unwrap_or(0);
        }
        cx.notify();
    }

    pub fn move_tab(&mut self, key: u64, before: u64, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (
            self.tabs.iter().position(|t| t.key == key),
            self.tabs.iter().position(|t| t.key == before),
        ) else {
            return;
        };
        if from == to || self.tabs[from].pinned != self.tabs[to].pinned {
            return;
        }
        let active_key = self.tab().map(|t| t.key);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if let Some(active) = active_key {
            self.active = self.tabs.iter().position(|t| t.key == active).unwrap_or(0);
        }
        cx.notify();
    }

    // ---- editing ------------------------------------------------------

    /// An input changed. Keeps derived state (the URL/params mirror, dirty
    /// marks, problems, filters) in step with it.
    pub fn input_changed(&mut self, owner: Owner, window: &mut Window, cx: &mut Context<Self>) {
        match owner {
            Owner::Url(key) => {
                self.sync_params_from_url(key, window, cx);
                self.update_autocomplete(key, cx);
                self.maybe_import_curl(key, window, cx);
                self.request_edited(key, window, cx);
            }
            Owner::Params(key) => {
                self.sync_url_from_params(key, window, cx);
                self.request_edited(key, window, cx);
            }
            Owner::Body(key) => {
                if let Some(tab) = self.tab_by_key(key) {
                    tab.refresh_body_error(cx);
                }
                self.request_edited(key, window, cx);
            }
            Owner::Request(key) => self.request_edited(key, window, cx),
            Owner::Variables => {
                if let Some(modal) = &mut self.modal {
                    modal.edited(window, cx);
                }
            }
            Owner::View => {
                if let Some(palette) = &mut self.palette {
                    palette.selected = 0;
                }
                if let Some(modal) = &mut self.modal {
                    modal.edited(window, cx);
                }
                match self.layout.section {
                    Section::History => self.refresh_history(window, cx),
                    Section::Search => self.refresh_search(cx),
                    _ => {}
                }
            }
        }
        cx.notify();
    }

    fn request_edited(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.key == key) {
            for table in [
                &mut tab.params,
                &mut tab.headers,
                &mut tab.form,
                &mut tab.multipart,
                &mut tab.variables,
            ] {
                if table.bulk.is_none() {
                    table.ensure_blank(window, cx);
                }
            }
            tab.refresh_dirty(cx);
        }
        self.refresh_problems(cx);
    }

    fn sync_params_from_url(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.key == key) else { return };
        if tab.syncing {
            return;
        }
        let url = tab.url.text(cx);
        let previous = tab.params.items(cx);
        let merged = relay_core::domain::query::merge_params_from_url(&url, &previous);
        if merged != previous {
            tab.syncing = true;
            tab.params.load(&merged, window, cx);
            tab.syncing = false;
        }
    }

    fn sync_url_from_params(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.key == key) else { return };
        if tab.syncing {
            return;
        }
        let url = tab.url.text(cx);
        let next = relay_core::domain::query::url_with_params(&url, &tab.params.items(cx));
        if next != url {
            tab.syncing = true;
            tab.url.set(&next, window, cx);
            tab.syncing = false;
        }
    }

    /// A cURL command pasted into the URL field becomes the request.
    fn maybe_import_curl(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.key == key) else { return };
        let text = tab.url.text(cx);
        let trimmed = text.trim_start();
        if !(trimmed.starts_with("curl ") || trimmed.starts_with("curl.exe ")) || trimmed.len() < 10
        {
            return;
        }
        match relay_core::importers::parse_curl(trimmed) {
            Ok((mut parsed, _)) => {
                parsed.id = tab.baseline.id;
                parsed.name = tab.name.clone();
                tab.load(&parsed, window, cx);
                if !parsed.body.is_none() {
                    tab.editor_tab = EditorTab::Body;
                }
                tab.refresh_dirty(cx);
                self.toast(ToastKind::Success, "cURL command imported", cx);
            }
            Err(error) => {
                // Still being typed, most likely: say nothing until it looks complete.
                tracing::debug!(%error, "the URL field holds an incomplete cURL command");
            }
        }
    }

    pub fn input_enter(&mut self, owner: Owner, window: &mut Window, cx: &mut Context<Self>) {
        match owner {
            Owner::Url(_) if self.autocomplete.is_some() => self.accept_autocomplete(window, cx),
            Owner::Url(_) | Owner::Params(_) | Owner::Request(_) | Owner::Body(_) => {
                self.send(window, cx)
            }
            Owner::Variables | Owner::View => self.confirm_top(window, cx),
        }
    }

    /// Enter in a filter, a rename field, the palette or a dialog.
    pub fn confirm_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.palette_accept(window, cx);
        } else if self.renaming.is_some() {
            self.commit_rename(window, cx);
        } else if self.modal.is_some() {
            self.modal_confirm(window, cx);
        }
    }

    /// Closes the topmost transient surface. Returns whether there was one.
    pub fn dismiss_top(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.menu.take().is_some() {
            cx.notify();
            return true;
        }
        if self.autocomplete.take().is_some() {
            // The input keeps its focus: the person is still typing.
            cx.notify();
            return true;
        }
        let closed = self.palette.take().is_some()
            || self.renaming.take().is_some()
            || self.modal.take().is_some();
        if closed {
            window.focus(&self.focus, cx);
            cx.notify();
        }
        closed
    }

    // ---- variables ----------------------------------------------------

    /// Runs `f` with the scope the active tab's request resolves in.
    pub fn with_scope<R>(&self, tab: &RequestTab, f: impl FnOnce(&RequestScope<'_>) -> R) -> R {
        let workspace = self.workspace.as_deref();
        let found = workspace.and_then(|w| w.find_request(tab.baseline.id));
        let (folders, file_variables, file): (Vec<&Folder>, &[_], Option<&str>) = match &found {
            Some((entry, folders)) => {
                (folders.clone(), &entry.file_variables, Some(entry.file.as_str()))
            }
            None => (Vec::new(), &[], None),
        };
        f(&RequestScope {
            workspace,
            folders: &folders,
            file_variables,
            file,
            environment: self.environment.as_deref(),
            ..Default::default()
        })
    }

    /// Names that can follow `{{` in the active tab, with where they come from.
    pub fn variable_names(&self, tab: &RequestTab, cx: &App) -> Vec<(String, String)> {
        let definition = tab.definition(cx);
        let globals = self.relay.settings().globals;
        let mut names: Vec<(String, String)> = self.with_scope(tab, |scope| {
            let scope = RequestScope { globals: &globals, ..*scope };
            let layers = relay_core::layers_for(&definition, &scope);
            relay_core::variables::Resolver::new(&layers)
                .names()
                .into_iter()
                .map(|(name, scope, source)| (name, format!("{} \u{00b7} {source}", scope.label())))
                .collect()
        });
        if let Some(workspace) = &self.workspace {
            let mut secrets: Vec<&String> = workspace
                .environments
                .iter()
                .filter(|e| Some(&e.name) == self.environment.as_ref())
                .flat_map(|e| e.secrets.iter())
                .collect();
            secrets.sort();
            secrets.dedup();
            names
                .extend(secrets.into_iter().map(|s| (format!("secret:{s}"), "Secret".to_string())));
        }
        names.extend(
            relay_core::variables::DYNAMIC_VARIABLES
                .iter()
                .map(|(name, what)| (format!("${name}"), what.to_string())),
        );
        names
    }

    fn update_autocomplete(&mut self, key: u64, cx: &mut Context<Self>) {
        self.autocomplete = None;
        let Some(tab) = self.tabs.iter().find(|tab| tab.key == key) else { return };
        let text = tab.url.text(cx);
        let cursor = tab.url.state.read(cx).cursor().min(text.len());
        if !text.is_char_boundary(cursor) {
            return;
        }
        let before = &text[..cursor];
        let Some(open) = before.rfind("{{") else { return };
        let partial = &before[open + 2..];
        if partial.contains("}}") || partial.contains(char::is_whitespace) {
            return;
        }
        let ranked = relay_core::fuzzy::rank(partial, self.variable_names(tab, cx), |(name, _)| {
            name.clone()
        });
        let items: Vec<(String, String)> =
            ranked.into_iter().map(|(item, _)| item).take(8).collect();
        if !items.is_empty() {
            self.autocomplete =
                Some(Autocomplete { tab: key, range: open + 2..cursor, items, selected: 0 });
        }
    }

    pub fn accept_autocomplete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(autocomplete) = self.autocomplete.take() else { return };
        let Some((name, _)) = autocomplete.items.get(autocomplete.selected).cloned() else {
            return;
        };
        let Some(tab) = self.tabs.iter().find(|tab| tab.key == autocomplete.tab) else { return };
        let text = tab.url.text(cx);
        let closes = text[autocomplete.range.end..].starts_with("}}");
        let insert = if closes { name } else { format!("{name}}}}}") };
        let state = tab.url.state.clone();
        let range = autocomplete.range.clone();
        state.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(insert, window, cx);
        });
        let key = autocomplete.tab;
        self.sync_params_from_url(key, window, cx);
        self.request_edited(key, window, cx);
        self.autocomplete = None;
        cx.notify();
    }

    pub fn move_autocomplete(&mut self, down: bool, cx: &mut Context<Self>) -> bool {
        let Some(autocomplete) = &mut self.autocomplete else { return false };
        let count = autocomplete.items.len();
        autocomplete.selected = if down {
            (autocomplete.selected + 1) % count
        } else {
            (autocomplete.selected + count - 1) % count
        };
        cx.notify();
        true
    }

    /// Recomputes what the Problems panel lists for the active tab.
    pub fn refresh_problems(&mut self, cx: &App) {
        let mut problems: Vec<Problem> =
            self.problems.iter().filter(|p| p.source.ends_with(".toml")).cloned().collect();
        if let Some(workspace) = &self.workspace {
            problems.extend(workspace.problems.iter().map(|(file, message)| Problem {
                error: true,
                source: file.clone(),
                message: message.clone(),
            }));
        }
        if let Some(tab) = self.tab() {
            let source = tab.title(cx);
            if let Some(error) = &tab.body_error {
                problems.push(Problem {
                    error: true,
                    source: source.clone(),
                    message: format!("Body is not valid JSON: {error}"),
                });
            }
            if tab.conflicted {
                problems.push(Problem {
                    error: false,
                    source: source.clone(),
                    message: "The file changed on disk while this tab had unsaved edits.".into(),
                });
            }
            let definition = tab.definition(cx);
            if !definition.url.trim().is_empty() {
                let outcome =
                    self.with_scope(tab, |scope| self.relay.prepare(&definition, scope, false));
                if let Err(error) = outcome {
                    match error.detail {
                        Some(detail) => problems.extend(detail.lines().map(|line| Problem {
                            error: true,
                            source: source.clone(),
                            message: line.to_string(),
                        })),
                        None => {
                            problems.push(Problem { error: true, source, message: error.message })
                        }
                    }
                }
            }
        }
        self.problems = problems;
    }

    // ---- sending ------------------------------------------------------

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let environment = self.environment.clone();
        let workspace = self.workspace.clone();
        let relay = self.relay.clone();
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if tab.run.state.is_active() {
            return;
        }
        let definition = tab.definition(cx);
        if definition.url.trim().is_empty() {
            tab.url.focus(window, cx);
            self.toast(ToastKind::Info, "Enter a URL to send the request", cx);
            return;
        }
        let key = tab.key;
        tab.run.generation += 1;
        let generation = tab.run.generation;
        tab.run.state = ExecutionState::Preparing;
        tab.run.started = Some(Instant::now());
        tab.run.received = 0;
        tab.run.total = None;
        tab.run.error = None;
        tab.viewer_shows = None;
        self.autocomplete = None;
        cx.notify();

        // Resolving reads the credential store, so it runs off the UI thread
        // together with starting the execution.
        let started = self.relay.background(move || {
            let found = workspace.as_deref().and_then(|w| w.find_request(definition.id));
            let (folders, file_variables, file): (Vec<&Folder>, &[_], Option<&str>) = match &found {
                Some((entry, folders)) => {
                    (folders.clone(), &entry.file_variables, Some(entry.file.as_str()))
                }
                None => (Vec::new(), &[], None),
            };
            let scope = RequestScope {
                workspace: workspace.as_deref(),
                folders: &folders,
                file_variables,
                file,
                environment: environment.as_deref(),
                ..Default::default()
            };
            let prepared = relay.prepare(&definition, &scope, true)?;
            let sent = crate::response::sent_text(&prepared.request);
            let info = RunInfo {
                workspace: workspace.as_ref().map(|w| w.config.id),
                environment: environment.clone(),
                definition: Some(definition.clone()),
            };
            let summary = (
                prepared.request.method.to_string(),
                prepared.request.redact(&prepared.request.url),
            );
            Ok::<_, ExecutionError>((relay.execute(prepared, info), sent, summary))
        });

        cx.spawn_in(window, async move |this, cx| {
            let Ok(outcome) = started.recv().await else { return };
            let (handle, sent, summary) = match outcome {
                Ok(started) => started,
                Err(error) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.finish_run(key, generation, Err(error), None, None, window, cx)
                    });
                    return;
                }
            };
            let events = handle.events.clone();
            let live = this.update_in(cx, |this, _, cx| {
                let Some(tab) = this.tab_by_key(key).filter(|tab| tab.run.generation == generation)
                else {
                    handle.cancel();
                    return false;
                };
                tab.run.state = ExecutionState::Running;
                tab.run.sent = Some(sent);
                tab.run.handle = Some(handle);
                cx.notify();
                true
            });
            if !matches!(live, Ok(true)) {
                return;
            }
            while let Ok(event) = events.recv().await {
                match event {
                    ExecutionEvent::State(_) => {}
                    ExecutionEvent::Progress { received, total } => {
                        let _ = this.update(cx, |this, cx| {
                            let repaint =
                                this.last_progress_paint.elapsed() > Duration::from_millis(80);
                            if let Some(tab) =
                                this.tab_by_key(key).filter(|tab| tab.run.generation == generation)
                            {
                                tab.run.received = received;
                                tab.run.total = total;
                            }
                            if repaint {
                                this.last_progress_paint = Instant::now();
                                cx.notify();
                            }
                        });
                    }
                    ExecutionEvent::Finished(result) => {
                        let result = *result;
                        // Decoding and formatting a large body is not UI-thread work.
                        let data = match &result {
                            Ok(response) => {
                                let response = response.clone();
                                Some(
                                    cx.background_executor()
                                        .spawn(async move { ViewData::build(&response) })
                                        .await,
                                )
                            }
                            Err(_) => None,
                        };
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.finish_run(
                                key,
                                generation,
                                result,
                                data,
                                Some(summary),
                                window,
                                cx,
                            )
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_run(
        &mut self,
        key: u64,
        generation: u64,
        result: Result<Response, ExecutionError>,
        data: Option<ViewData>,
        summary: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = relay_core::state_of(&result);
        let (method, url) = summary.unwrap_or_else(|| {
            let tab = self.tabs.iter().find(|t| t.key == key);
            (
                tab.map(|t| t.method.to_string()).unwrap_or_default(),
                tab.map(|t| t.url.text(cx)).unwrap_or_default(),
            )
        });
        let at = jiff_now();
        self.console.push(match &result {
            Ok(response) => ConsoleLine {
                at,
                method,
                url,
                outcome: format!(
                    "{} {} \u{00b7} {} \u{00b7} {}",
                    response.status,
                    response.status_text,
                    crate::response::format_duration(response.metrics.total_ms),
                    crate::response::format_bytes(response.metrics.body_bytes)
                ),
                status: Some(response.status),
                failed: false,
                detail: String::new(),
            },
            Err(error) => ConsoleLine {
                at,
                method,
                url,
                outcome: error.message.clone(),
                status: None,
                failed: state != ExecutionState::Cancelled,
                detail: error.detail.clone().unwrap_or_default(),
            },
        });
        if self.console.len() > 500 {
            self.console.remove(0);
        }
        if let Some(tab) = self.tab_by_key(key).filter(|tab| tab.run.generation == generation) {
            tab.run.state = state;
            tab.run.handle = None;
            tab.viewer_shows = None;
            match result {
                Ok(response) => {
                    tab.run.response = Some(Arc::new(response));
                    tab.run.view_data = data.map(Arc::new);
                    tab.run.error = None;
                    tab.tree_expanded.clear();
                    tab.tree_expanded.insert("$".to_string());
                }
                Err(error) => {
                    tab.run.error = Some(error);
                    tab.run.response = None;
                    tab.run.view_data = None;
                }
            }
        }
        self.refresh_history(window, cx);
        cx.notify();
    }

    pub fn cancel_run(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab_mut() {
            match &tab.run.handle {
                Some(handle) => handle.cancel(),
                // Still preparing: drop the result when it arrives.
                None if tab.run.state == ExecutionState::Preparing => {
                    tab.run.generation += 1;
                    tab.run.state = ExecutionState::Cancelled;
                    tab.run.error = Some(ExecutionError::cancelled());
                }
                None => {}
            }
        }
        cx.notify();
    }

    // ---- saving -------------------------------------------------------

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        match tab.origin.clone() {
            Origin::Saved { file, index, hash } => {
                self.save_to(tab.key, file, index, Some(hash), false, window, cx)
            }
            Origin::Scratch => self.open_save_as(window, cx),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_to(
        &mut self,
        key: u64,
        file: String,
        index: usize,
        expected: Option<u64>,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root() else { return };
        let Some(tab) = self.tabs.iter().find(|t| t.key == key) else { return };
        let definition = tab.definition(cx);
        let saved = definition.clone();
        let target = file.clone();
        self.background(
            window,
            cx,
            move || FsWorkspace.save_request(&root, &target, index, &definition, expected, force),
            move |this, result, window, cx| match result {
                Ok(hash) => {
                    if let Some(tab) = this.tab_by_key(key) {
                        tab.baseline = relay_core::workspace::normalize(&saved);
                        tab.origin = Origin::Saved { file: file.clone(), index, hash };
                        tab.conflicted = false;
                        tab.refresh_dirty(cx);
                    }
                    this.reload_workspace(window, cx);
                    cx.notify();
                }
                Err(RepositoryError::Conflict { .. }) => {
                    let overwrite_file = file.clone();
                    this.modal = Some(Modal::confirm_with_alternative(
                        "The file changed on disk",
                        format!("{file} was modified outside Relay after this tab opened it."),
                        "Overwrite",
                        true,
                        Rc::new(
                            move |this: &mut RelayApp,
                                  window: &mut Window,
                                  cx: &mut Context<RelayApp>| {
                                this.save_to(
                                    key,
                                    overwrite_file.clone(),
                                    index,
                                    None,
                                    true,
                                    window,
                                    cx,
                                )
                            },
                        ),
                        "Discard my changes",
                        Rc::new(
                            move |this: &mut RelayApp,
                                  window: &mut Window,
                                  cx: &mut Context<RelayApp>| {
                                this.revert_tab(key, window, cx)
                            },
                        ),
                    ));
                    cx.notify();
                }
                Err(error) => this.toast(ToastKind::Error, format!("Not saved: {error}"), cx),
            },
        );
    }

    /// Drops the tab's edits and shows what is on disk.
    pub fn revert_tab(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.clone() else { return };
        let Some(tab) = self.tabs.iter_mut().find(|t| t.key == key) else { return };
        if let Some((entry, _)) = workspace.find_request(tab.baseline.id) {
            tab.baseline = entry.definition.clone();
            tab.origin = Origin::Saved {
                file: entry.file.clone(),
                index: entry.index,
                hash: entry.file_hash,
            };
            tab.load(&entry.definition, window, cx);
            tab.conflicted = false;
            tab.refresh_dirty(cx);
        }
        self.refresh_problems(cx);
        cx.notify();
    }

    /// Saves a scratch tab as a new request file in `folder`.
    pub fn save_new(
        &mut self,
        key: u64,
        name: String,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root() else { return };
        let taken = self.workspace.as_ref().is_some_and(|w| {
            self.tabs
                .iter()
                .find(|t| t.key == key)
                .is_some_and(|t| w.find_request(t.baseline.id).is_some())
        });
        let Some(tab) = self.tabs.iter_mut().find(|t| t.key == key) else { return };
        tab.name = name.trim().to_string();
        if taken {
            // A copy of a saved request gets an identity of its own.
            tab.baseline.id = RequestId::new();
        }
        let definition = tab.definition(cx);
        let saved = definition.clone();
        self.expanded.insert(folder.clone());
        self.background(
            window,
            cx,
            move || {
                FsWorkspace.create_folder(&root, &folder).or_else(|error| match error {
                    RepositoryError::AlreadyExists(_) => Ok(()),
                    other => Err(other),
                })?;
                FsWorkspace.create_request(&root, &folder, &definition)
            },
            move |this, result, window, cx| match result {
                Ok((file, hash)) => {
                    if let Some(tab) = this.tab_by_key(key) {
                        tab.baseline = relay_core::workspace::normalize(&saved);
                        tab.origin = Origin::Saved { file, index: 0, hash };
                        tab.refresh_dirty(cx);
                    }
                    this.reload_workspace(window, cx);
                    this.toast(ToastKind::Success, "Request saved", cx);
                }
                Err(error) => this.toast(ToastKind::Error, format!("Not saved: {error}"), cx),
            },
        );
    }

    // ---- tree operations ----------------------------------------------

    /// The folder new items go to: the selected one, else the first collection.
    pub fn target_folder(&self) -> String {
        if let Some(folder) = &self.selected_folder {
            return folder.clone();
        }
        self.workspace
            .as_ref()
            .and_then(|w| w.collections().first().map(|c| c.path.clone()))
            .unwrap_or_else(|| format!("{COLLECTIONS_DIR}/requests"))
    }

    /// Every folder path in the workspace, depth first, with its display name.
    pub fn folder_choices(&self) -> Vec<(String, String)> {
        fn walk(folder: &Folder, prefix: &str, out: &mut Vec<(String, String)>) {
            for child in &folder.folders {
                let label = if prefix.is_empty() {
                    child.name.clone()
                } else {
                    format!("{prefix} / {}", child.name)
                };
                out.push((child.path.clone(), label.clone()));
                walk(child, &label, out);
            }
        }
        let mut out = Vec::new();
        if let Some(workspace) = &self.workspace {
            for collection in workspace.collections() {
                out.push((collection.path.clone(), collection.name.clone()));
                walk(collection, &collection.name, &mut out);
            }
        }
        out
    }

    pub fn create_request_in(
        &mut self,
        folder: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root() else {
            self.new_request_tab(window, cx);
            return;
        };
        let mut definition = RequestDefinition::new("New Request");
        definition.method = Method::get();
        let id = definition.id;
        self.expanded.insert(folder.clone());
        self.background(
            window,
            cx,
            move || {
                FsWorkspace.create_folder(&root, &folder).or_else(|error| match error {
                    RepositoryError::AlreadyExists(_) => Ok(()),
                    other => Err(other),
                })?;
                FsWorkspace.create_request(&root, &folder, &definition)?;
                FsWorkspace.load(&root)
            },
            move |this, result, window, cx| match result {
                Ok(workspace) => {
                    this.workspace = Some(Arc::new(workspace));
                    this.open_request(id, window, cx);
                    this.start_rename(RenameTarget::Request(id), window, cx);
                }
                Err(error) => this.toast(
                    ToastKind::Error,
                    format!("The request was not created: {error}"),
                    cx,
                ),
            },
        );
    }

    pub fn create_folder_in(
        &mut self,
        parent: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root() else { return };
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let slug = relay_core::workspace::slugify(&name);
        let path = FsWorkspace::unique_path(&root, &parent, &slug, "");
        self.expanded.insert(parent);
        self.expanded.insert(path.clone());
        self.selected_folder = Some(path.clone());
        self.background(
            window,
            cx,
            move || {
                FsWorkspace.create_folder(&root, &path)?;
                if slug != name {
                    let config =
                        relay_core::domain::FolderConfig { name: Some(name), ..Default::default() };
                    FsWorkspace.save_folder_config(&root, &path, &config)?;
                }
                Ok::<_, RepositoryError>(())
            },
            |this, result, window, cx| match result {
                Ok(()) => this.reload_workspace(window, cx),
                Err(error) => {
                    this.toast(ToastKind::Error, format!("The folder was not created: {error}"), cx)
                }
            },
        );
    }

    pub fn start_rename(
        &mut self,
        target: RenameTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = &self.workspace else { return };
        let current = match &target {
            RenameTarget::Request(id) => {
                workspace.find_request(*id).map(|(entry, _)| entry.definition.name.clone())
            }
            RenameTarget::Folder(path) => workspace.folder(path).map(|folder| folder.name.clone()),
        };
        let Some(current) = current else { return };
        let field = Field::new("Name", &current, Owner::View, window, cx);
        field.focus(window, cx);
        field.state.update(cx, |state, cx| state.select_all(window, cx));
        self.renaming = Some(Renaming { target, field });
        self.layout.section = Section::Collections;
        self.layout.sidebar_open = true;
        cx.notify();
    }

    pub fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        let name = renaming.field.text(cx).trim().to_string();
        window.focus(&self.focus, cx);
        cx.notify();
        let (Some(root), Some(workspace)) = (self.root(), self.workspace.clone()) else { return };
        if name.is_empty() {
            return;
        }
        match renaming.target {
            RenameTarget::Request(id) => {
                let Some((entry, _)) = workspace.find_request(id) else { return };
                if entry.definition.name == name {
                    return;
                }
                // An open tab keeps its unsaved edits: only the name is written.
                if let Some(tab) =
                    self.tabs.iter_mut().find(|t| t.is_saved() && t.baseline.id == id)
                {
                    tab.name = name.clone();
                    tab.baseline.name = name.clone();
                }
                let mut definition = entry.definition.clone();
                definition.name = name;
                let (file, index, hash) = (entry.file.clone(), entry.index, entry.file_hash);
                self.background(
                    window,
                    cx,
                    move || {
                        FsWorkspace.save_request(
                            &root,
                            &file,
                            index,
                            &definition,
                            Some(hash),
                            false,
                        )
                    },
                    |this, result, window, cx| match result {
                        Ok(_) => this.reload_workspace(window, cx),
                        Err(error) => {
                            this.toast(ToastKind::Error, format!("Not renamed: {error}"), cx)
                        }
                    },
                );
            }
            RenameTarget::Folder(path) => {
                let Some(folder) = workspace.folder(&path) else { return };
                if folder.name == name {
                    return;
                }
                let slug = relay_core::workspace::slugify(&name);
                let parent = parent_of(&path).to_string();
                let unchanged_directory = path.rsplit('/').next() == Some(slug.as_str());
                let destination = if unchanged_directory {
                    path.clone()
                } else {
                    FsWorkspace::unique_path(&root, &parent, &slug, "")
                };
                let mut config = folder.config.clone();
                config.name = Some(name).filter(|n| *n != slug);
                if self.expanded.remove(&path) {
                    self.expanded.insert(destination.clone());
                }
                self.background(
                    window,
                    cx,
                    move || {
                        if destination != path {
                            FsWorkspace.rename(&root, &path, &destination)?;
                        }
                        FsWorkspace.save_folder_config(&root, &destination, &config)
                    },
                    |this, result, window, cx| match result {
                        Ok(()) => this.reload_workspace(window, cx),
                        Err(error) => {
                            this.toast(ToastKind::Error, format!("Not renamed: {error}"), cx)
                        }
                    },
                );
            }
        }
    }

    pub fn duplicate_request(
        &mut self,
        id: RequestId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(workspace)) = (self.root(), self.workspace.clone()) else { return };
        let Some((entry, _)) = workspace.find_request(id) else { return };
        let mut definition = entry.definition.clone();
        definition.id = RequestId::new();
        definition.name = format!("{} copy", definition.name);
        let new_id = definition.id;
        let folder = parent_of(&entry.file).to_string();
        self.background(
            window,
            cx,
            move || {
                FsWorkspace.create_request(&root, &folder, &definition)?;
                FsWorkspace.load(&root)
            },
            move |this, result, window, cx| match result {
                Ok(workspace) => {
                    this.workspace = Some(Arc::new(workspace));
                    this.open_request(new_id, window, cx);
                }
                Err(error) => this.toast(ToastKind::Error, format!("Not duplicated: {error}"), cx),
            },
        );
    }

    pub fn confirm_delete_request(&mut self, id: RequestId, cx: &mut Context<Self>) {
        let Some(workspace) = &self.workspace else { return };
        let Some((entry, _)) = workspace.find_request(id) else { return };
        let (file, index, name) = (entry.file.clone(), entry.index, entry.definition.name.clone());
        self.modal = Some(Modal::confirm(
            "Delete request",
            format!(
                "\u{201c}{name}\u{201d} will be removed from {file}. Git keeps the previous version if the file is tracked."
            ),
            "Delete",
            true,
            Rc::new(move |this: &mut RelayApp, window: &mut Window, cx: &mut Context<RelayApp>| {
                let Some(root) = this.root() else { return };
                let file = file.clone();
                if let Some(key) =
                    this.tabs.iter().find(|t| t.is_saved() && t.baseline.id == id).map(|t| t.key)
                {
                    this.force_close_tab(key, window, cx);
                    this.closed.pop();
                }
                this.favorites.remove(&id);
                this.background(
                    window,
                    cx,
                    move || FsWorkspace.delete_request(&root, &file, index),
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

    pub fn confirm_delete_folder(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(workspace) = &self.workspace else { return };
        let Some(folder) = workspace.folder(&path) else { return };
        let (name, count) = (folder.name.clone(), folder.request_count());
        self.modal = Some(Modal::confirm(
            "Delete folder",
            format!(
                "\u{201c}{name}\u{201d} and the {count} request{} inside it will be deleted from disk.",
                if count == 1 { "" } else { "s" }
            ),
            "Delete folder",
            true,
            Rc::new(move |this: &mut RelayApp, window: &mut Window, cx: &mut Context<RelayApp>| {
                let Some(root) = this.root() else { return };
                let path = path.clone();
                if this.selected_folder.as_ref() == Some(&path) {
                    this.selected_folder = None;
                }
                this.background(
                    window,
                    cx,
                    move || FsWorkspace.delete_folder(&root, &path),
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

    /// Moves a request file or a folder into `target`.
    pub fn move_item(
        &mut self,
        from: String,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root() else { return };
        if parent_of(&from) == target {
            return;
        }
        self.expanded.insert(target.clone());
        self.background(
            window,
            cx,
            move || FsWorkspace.move_into(&root, &from, &target),
            |this, result, window, cx| match result {
                Ok(_) => this.reload_workspace(window, cx),
                Err(error) => this.toast(ToastKind::Error, format!("Not moved: {error}"), cx),
            },
        );
    }

    pub fn toggle_favorite(&mut self, id: RequestId, cx: &mut Context<Self>) {
        if !self.favorites.remove(&id) {
            self.favorites.insert(id);
        }
        self.save_session(cx);
        cx.notify();
    }

    pub fn reveal(&mut self, relative: &str, cx: &mut Context<Self>) {
        if let Some(root) = self.root()
            && let Ok(path) = FsWorkspace::resolve(&root, relative)
        {
            cx.reveal_path(&path);
        }
    }

    // ---- history and search -------------------------------------------

    pub fn refresh_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let relay = self.relay.clone();
        let filter = HistoryFilter {
            workspace: self.workspace.as_ref().map(|w| w.config.id),
            search: self.history_filter.text(cx).trim().to_string(),
            limit: 200,
            ..Default::default()
        };
        self.background(
            window,
            cx,
            move || relay.history(&filter),
            |this, result, _, cx| {
                match result {
                    Ok(entries) => this.history = entries,
                    Err(error) => tracing::warn!(%error, "history not read"),
                }
                cx.notify();
            },
        );
    }

    pub fn open_history_entry(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.history.get(index).cloned() else { return };
        // A saved request opens as itself; anything else as a scratch copy.
        let saved =
            self.workspace.as_ref().is_some_and(|w| w.find_request(entry.definition.id).is_some());
        if saved {
            self.open_request(entry.definition.id, window, cx);
        } else {
            self.open_scratch(&entry.definition, window, cx);
        }
        let response = crate::response::response_from_history(&entry);
        if let Some(tab) = self.tab_mut() {
            if let Some(response) = response {
                tab.run.view_data = Some(Arc::new(ViewData::build(&response)));
                tab.run.response = Some(Arc::new(response));
                tab.run.error = None;
                tab.run.state = entry.state;
                tab.tree_expanded.insert("$".to_string());
            } else if let Some(message) = &entry.error {
                tab.run.error = Some(ExecutionError::new(
                    relay_core::domain::ExecutionErrorKind::Other,
                    message.clone(),
                ));
                tab.run.response = None;
                tab.run.state = entry.state;
            }
            tab.viewer_shows = None;
        }
        cx.notify();
    }

    pub fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let relay = self.relay.clone();
        let workspace = self.workspace.as_ref().map(|w| w.config.id);
        self.background(
            window,
            cx,
            move || relay.clear_history(workspace),
            |this, result, window, cx| {
                if let Err(error) = result {
                    this.toast(ToastKind::Error, format!("History not cleared: {error}"), cx);
                }
                this.refresh_history(window, cx);
            },
        );
    }

    pub fn refresh_search(&mut self, cx: &App) {
        let query = self.search.text(cx);
        self.search_hits = match &self.workspace {
            Some(workspace) => relay_core::search::search(workspace, &query, 200),
            None => Vec::new(),
        };
    }

    // ---- layout -------------------------------------------------------

    pub fn show_section(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout.section == section && self.layout.sidebar_open {
            self.layout.sidebar_open = false;
        } else {
            self.layout.section = section;
            self.layout.sidebar_open = true;
            match section {
                Section::History => self.refresh_history(window, cx),
                Section::Search => {
                    self.refresh_search(cx);
                    self.search.focus(window, cx);
                }
                _ => {}
            }
        }
        self.persist_layout();
        cx.notify();
    }

    pub fn drag_to(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag else { return };
        let viewport = window.viewport_size();
        let (x, y) = (f32::from(position.x), f32::from(position.y));
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        use relay_ui::layout as l;
        match drag {
            Drag::Sidebar => {
                self.layout.sidebar_width =
                    (x - l::ACTIVITY_BAR).clamp(l::SIDEBAR_MIN, l::SIDEBAR_MAX.min(width * 0.6));
            }
            Drag::Bottom => {
                self.layout.bottom_height =
                    (height - l::STATUS_BAR - y).clamp(80.0, (height * 0.7).max(80.0));
            }
            Drag::Split => {
                let left = l::ACTIVITY_BAR
                    + if self.layout.sidebar_open { self.layout.sidebar_width } else { 0.0 };
                let top = l::TITLE_BAR + l::TAB_BAR + l::REQUEST_BAR;
                let bottom = l::STATUS_BAR
                    + if self.layout.bottom_open { self.layout.bottom_height } else { 0.0 };
                let share = if self.layout.side_by_side {
                    (x - left) / (width - left).max(1.0)
                } else {
                    (y - top) / (height - top - bottom).max(1.0)
                };
                self.layout.editor_share = share.clamp(0.15, 0.85);
            }
        }
        cx.notify();
    }

    pub fn icon_for_section(section: Section) -> IconName {
        match section {
            Section::Collections => IconName::Folder,
            Section::History => IconName::History,
            Section::Environments => IconName::Layers,
            Section::Search => IconName::Search,
        }
    }
}

/// Local wall-clock time as `HH:MM:SS`.
fn jiff_now() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    crate::response::clock_time(seconds as i64)
}
