use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, MouseButton, SharedString, Window, div, px, uniform_list};
use relay_core::domain::{Folder, RequestId, Workspace};
use relay_core::workspace::COLLECTIONS_DIR;
use relay_ui::{
    ButtonKind, ColorExt, IconName, MenuEntry, button, empty_state, field, font, icon, icon_button,
    layout, method_label, pal, scroll_thumb, text, tip, tip_keys,
};

use crate::app::{Dragged, RelayApp, RenameTarget, Section, act};
use crate::overlays::EnvTarget;
use crate::views::DragChip;

#[derive(Clone)]
enum NodeKind {
    Folder {
        path: String,
        open: bool,
        count: usize,
    },
    Request {
        id: RequestId,
        method: String,
        file: String,
        favorite: bool,
    },
    /// A group heading that is not a folder on disk.
    Heading,
}

#[derive(Clone)]
struct Node {
    depth: usize,
    name: String,
    kind: NodeKind,
}

fn folder_matches(folder: &Folder, needle: &str) -> bool {
    folder.requests.iter().any(|r| request_matches(&r.definition.name, &r.definition.url, needle))
        || folder.folders.iter().any(|f| folder_matches(f, needle))
}

fn request_matches(name: &str, url: &str, needle: &str) -> bool {
    name.to_lowercase().contains(needle) || url.to_lowercase().contains(needle)
}

impl RelayApp {
    fn push_folder(&self, folder: &Folder, depth: usize, needle: &str, out: &mut Vec<Node>) {
        let filtering = !needle.is_empty();
        if filtering && !folder_matches(folder, needle) {
            return;
        }
        let open = filtering || self.expanded.contains(&folder.path);
        out.push(Node {
            depth,
            name: folder.name.clone(),
            kind: NodeKind::Folder {
                path: folder.path.clone(),
                open,
                count: folder.request_count(),
            },
        });
        if !open {
            return;
        }
        for child in &folder.folders {
            self.push_folder(child, depth + 1, needle, out);
        }
        for entry in &folder.requests {
            let definition = &entry.definition;
            if filtering && !request_matches(&definition.name, &definition.url, needle) {
                continue;
            }
            out.push(Node {
                depth: depth + 1,
                name: definition.name.clone(),
                kind: NodeKind::Request {
                    id: definition.id,
                    method: definition.method.to_string(),
                    file: entry.file.clone(),
                    favorite: self.favorites.contains(&definition.id),
                },
            });
        }
    }

    fn tree_nodes(&self, workspace: &Workspace, needle: &str) -> Vec<Node> {
        let mut nodes = Vec::new();
        if needle.is_empty() && !self.favorites.is_empty() {
            let mut favorites = Vec::new();
            workspace.tree.walk_requests(&mut |entry, _| {
                if self.favorites.contains(&entry.definition.id) {
                    favorites.push(Node {
                        depth: 1,
                        name: entry.definition.name.clone(),
                        kind: NodeKind::Request {
                            id: entry.definition.id,
                            method: entry.definition.method.to_string(),
                            file: entry.file.clone(),
                            favorite: true,
                        },
                    });
                }
            });
            if !favorites.is_empty() {
                nodes.push(Node { depth: 0, name: "Favorites".into(), kind: NodeKind::Heading });
                nodes.extend(favorites);
                nodes.push(Node { depth: 0, name: "Collections".into(), kind: NodeKind::Heading });
            }
        }
        for collection in workspace.collections() {
            self.push_folder(collection, 0, needle, &mut nodes);
        }
        nodes
    }

    fn sidebar_header(
        &self,
        title: &'static str,
        actions: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = pal(cx);
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.0))
            .pl(px(12.0))
            .pr(px(6.0))
            .gap(px(2.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(text::XS))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(p.text_muted.h())
                    .child(title),
            )
            .children(actions)
            .into_any_element()
    }

    pub fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let content = match self.layout.section {
            Section::Collections => self.render_collections(window, cx),
            Section::History => self.render_history(window, cx),
            Section::Environments => self.render_environments(cx),
            Section::Search => self.render_search(window, cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(self.layout.sidebar_width))
            .h_full()
            .bg(p.bg_secondary.h())
            .child(content)
            .into_any_element()
    }

    fn render_collections(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(workspace) = self.workspace.clone() else {
            let recent = self.relay.recent_workspaces();
            let mut panel = div()
                .flex()
                .flex_col()
                .size_full()
                .child(self.sidebar_header("COLLECTIONS", Vec::new(), cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .pt(px(4.0))
                        .child(div().text_size(px(text::SM)).text_color(p.text_secondary.h()).child(
                            "Open a folder to keep requests as .http files next to your code. Requests in tabs work without one.",
                        ))
                        .child(
                            button("open-workspace", ButtonKind::Primary, cx)
                                .child(icon(IconName::FolderOpen))
                                .child("Open folder")
                                .on_click(cx.listener(|this, _, window, cx| this.prompt_open_workspace(window, cx))),
                        ),
                );
            if !recent.is_empty() {
                let mut list = div().flex().flex_col().mt(px(12.0)).child(
                    div()
                        .px(px(12.0))
                        .pb(px(4.0))
                        .text_size(px(text::XS))
                        .text_color(p.text_muted.h())
                        .child("RECENT"),
                );
                for (index, workspace) in recent.into_iter().take(8).enumerate() {
                    let root = workspace.root.clone();
                    list = list.child(
                        div()
                            .id(("recent", index))
                            .flex()
                            .flex_col()
                            .px(px(12.0))
                            .py(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(p.bg_hover.h()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_workspace(root.clone(), window, cx)
                            }))
                            .child(
                                div()
                                    .text_size(px(text::SM))
                                    .text_color(p.text_primary.h())
                                    .child(workspace.name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(text::XS))
                                    .text_color(p.text_muted.h())
                                    .child(workspace.root.display().to_string()),
                            ),
                    );
                }
                panel = panel.child(list);
            }
            return panel.into_any_element();
        };

        let needle = self.tree_filter.text(cx).trim().to_lowercase();
        let nodes = Rc::new(self.tree_nodes(&workspace, &needle));
        let actions = vec![
            icon_button("tree-new-request", IconName::FilePlus, cx)
                .tooltip(tip_keys("New request", "Ctrl+N"))
                .on_click(
                    cx.listener(|this, _, window, cx| this.run_command("request.new", window, cx)),
                )
                .into_any_element(),
            icon_button("tree-new-collection", IconName::FolderPlus, cx)
                .tooltip(tip("New collection"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.prompt_new_folder(COLLECTIONS_DIR.to_string(), window, cx)
                }))
                .into_any_element(),
            icon_button("tree-import", IconName::Import, cx)
                .tooltip(tip("Import"))
                .on_click(cx.listener(|this, _, window, cx| this.open_import(window, cx)))
                .into_any_element(),
        ];
        let header = self.sidebar_header("COLLECTIONS", actions, cx);
        let filter = div().flex_none().px(px(8.0)).pb(px(6.0)).child(
            field("tree-filter", &self.tree_filter.state, window, cx).h(px(26.0)).child(
                div().flex_none().text_color(p.text_muted.h()).child(icon(IconName::Filter)),
            ),
        );

        let body: AnyElement = if nodes.is_empty() {
            if needle.is_empty() {
                empty_state(
                    IconName::Folder,
                    "No collections yet",
                    "A collection is a folder of requests. Create one, or import from cURL, Postman or OpenAPI.",
                    cx,
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .mt(px(8.0))
                        .child(
                            button("empty-new-collection", ButtonKind::Secondary, cx).child("New collection").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.prompt_new_folder(COLLECTIONS_DIR.to_string(), window, cx)
                                }),
                            ),
                        )
                        .child(
                            button("empty-import", ButtonKind::Ghost, cx)
                                .child("Import")
                                .on_click(cx.listener(|this, _, window, cx| this.open_import(window, cx))),
                        ),
                )
                .into_any_element()
            } else {
                empty_state(
                    IconName::Filter,
                    "No request matches",
                    "The filter looks at request names and URLs.",
                    cx,
                )
                .into_any_element()
            }
        } else {
            let active_id = self.tab().filter(|t| t.is_saved()).map(|t| t.baseline.id);
            let dirty: Vec<RequestId> = self
                .tabs
                .iter()
                .filter(|t| t.is_saved() && t.dirty)
                .map(|t| t.baseline.id)
                .collect();
            let count = nodes.len();
            let list = uniform_list(
                "collections-tree",
                count,
                cx.processor(move |this, range: Range<usize>, window, cx| {
                    range
                        .map(|index| {
                            this.render_tree_row(
                                index,
                                &nodes[index],
                                active_id,
                                &dirty,
                                window,
                                cx,
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.tree_scroll)
            .size_full();
            div().size_full().child(list).into_any_element()
        };

        div()
            .id("collections-panel")
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(filter)
            .child(
                div()
                    .id("collections-drop")
                    .flex_1()
                    .min_h_0()
                    // Dropping on empty space moves the item to the top level.
                    .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                        if let Dragged::TreeItem { path, .. } = dragged
                            && !path.ends_with(".http")
                        {
                            this.move_item(path.clone(), COLLECTIONS_DIR.to_string(), window, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.selected_folder = None;
                            cx.notify();
                        }),
                    )
                    .child(body),
            )
            .into_any_element()
    }

    fn render_tree_row(
        &mut self,
        index: usize,
        node: &Node,
        active_id: Option<RequestId>,
        dirty: &[RequestId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = pal(cx);
        let indent = 8.0 + node.depth as f32 * 12.0;
        let base = div()
            .id(("tree-node", index))
            .group("tree-row")
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(layout::ROW))
            .pl(px(indent))
            .pr(px(6.0))
            .text_size(px(text::SM));
        match &node.kind {
            NodeKind::Heading => base
                .pl(px(12.0))
                .text_size(px(text::XS))
                .text_color(p.text_muted.h())
                .child(node.name.to_uppercase())
                .into_any_element(),
            NodeKind::Folder { path, open, count } => {
                let renaming = matches!(&self.renaming, Some(r) if matches!(&r.target, RenameTarget::Folder(target) if target == path));
                let selected = self.selected_folder.as_ref() == Some(path);
                let (toggle_path, menu_path, drop_path, drag_path) =
                    (path.clone(), path.clone(), path.clone(), path.clone());
                let label: SharedString = node.name.clone().into();
                let drag_label = label.clone();
                base.cursor_pointer()
                    .text_color(p.text_primary.h())
                    .when(selected, |d| d.bg(p.bg_selected.h()))
                    .hover(|s| s.bg(p.bg_hover.h()))
                    .drag_over::<Dragged>(move |style, _, _, _| style.bg(p.accent.a(0.16)))
                    .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                        if let Dragged::TreeItem { path, .. } = dragged {
                            this.move_item(path.clone(), drop_path.clone(), window, cx);
                        }
                    }))
                    .on_drag(
                        Dragged::TreeItem { path: drag_path, label: drag_label.to_string() },
                        |dragged, _, _, cx| {
                            let label = match dragged {
                                Dragged::TreeItem { label, .. } => label.clone(),
                                _ => String::new(),
                            };
                            cx.new(|_| DragChip(label.into()))
                        },
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded.remove(&toggle_path) {
                            this.expanded.insert(toggle_path.clone());
                        }
                        this.selected_folder = Some(toggle_path.clone());
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            this.selected_folder = Some(menu_path.clone());
                            let items = this.folder_menu(menu_path.clone());
                            this.open_menu(event.position, 200.0, items, cx);
                        }),
                    )
                    .child(div().flex_none().text_color(p.text_muted.h()).child(
                        relay_ui::icon_sized(
                            if *open { IconName::ChevronDown } else { IconName::ChevronRight },
                            12.0,
                        ),
                    ))
                    .child(
                        div().flex_none().text_color(p.text_secondary.h()).child(icon(if *open {
                            IconName::FolderOpen
                        } else {
                            IconName::Folder
                        })),
                    )
                    .map(|d| {
                        if renaming && let Some(renaming) = &self.renaming {
                            d.child(
                                div().flex_1().min_w_0().child(
                                    field(("rename", index), &renaming.field.state, window, cx)
                                        .h(px(22.0))
                                        .px(px(4.0)),
                                ),
                            )
                        } else {
                            d.child(div().flex_1().min_w_0().truncate().child(label)).child(
                                div()
                                    .flex_none()
                                    .text_size(px(text::XS))
                                    .text_color(p.text_muted.h())
                                    .child(count.to_string()),
                            )
                        }
                    })
                    .into_any_element()
            }
            NodeKind::Request { id, method, file, favorite } => {
                let id = *id;
                let renaming = matches!(&self.renaming, Some(r) if matches!(r.target, RenameTarget::Request(target) if target == id));
                let active = active_id == Some(id);
                let is_dirty = dirty.contains(&id);
                let favorite = *favorite;
                let (menu_file, drag_file) = (file.clone(), file.clone());
                let label: SharedString = if node.name.trim().is_empty() {
                    "Untitled".into()
                } else {
                    node.name.clone().into()
                };
                let drag_label = label.to_string();
                base.cursor_pointer()
                    .text_color(if active { p.text_primary.h() } else { p.text_secondary.h() })
                    .when(active, |d| d.bg(p.bg_selected.h()))
                    .hover(|s| s.bg(p.bg_hover.h()).text_color(p.text_primary.h()))
                    .on_drag(
                        Dragged::TreeItem { path: drag_file, label: drag_label },
                        |dragged, _, _, cx| {
                            let label = match dragged {
                                Dragged::TreeItem { label, .. } => label.clone(),
                                _ => String::new(),
                            };
                            cx.new(|_| DragChip(label.into()))
                        },
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_request(id, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            let items = this.request_menu(id, menu_file.clone(), favorite);
                            this.open_menu(event.position, 200.0, items, cx);
                        }),
                    )
                    .child(method_label(method, cx))
                    .map(|d| {
                        if renaming && let Some(renaming) = &self.renaming {
                            d.child(
                                div().flex_1().min_w_0().child(
                                    field(("rename", index), &renaming.field.state, window, cx)
                                        .h(px(22.0))
                                        .px(px(4.0)),
                                ),
                            )
                        } else {
                            d.child(div().flex_1().min_w_0().truncate().child(label))
                        }
                    })
                    .when(favorite, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_color(p.warning.h())
                                .child(relay_ui::icon_sized(IconName::Star, 11.0)),
                        )
                    })
                    .when(is_dirty, |d| {
                        d.child(div().flex_none().size(px(6.0)).rounded_full().bg(p.warning.h()))
                    })
                    .into_any_element()
            }
        }
    }

    fn folder_menu(&self, path: String) -> Vec<(MenuEntry, Option<crate::app::Act>)> {
        let (new_request, new_folder, rename, settings, reveal, delete) =
            (path.clone(), path.clone(), path.clone(), path.clone(), path.clone(), path.clone());
        vec![
            (
                MenuEntry::new("New request").icon(IconName::FilePlus),
                act(move |this, window, cx| {
                    this.create_request_in(new_request.clone(), window, cx)
                }),
            ),
            (
                MenuEntry::new("New folder").icon(IconName::FolderPlus),
                act(move |this, window, cx| this.prompt_new_folder(new_folder.clone(), window, cx)),
            ),
            (MenuEntry::separator(), None),
            (
                MenuEntry::new("Auth and variables").icon(IconName::SlidersHorizontal),
                act(move |this, window, cx| {
                    this.open_folder_settings(settings.clone(), window, cx)
                }),
            ),
            (
                MenuEntry::new("Rename").icon(IconName::Pencil),
                act(move |this, window, cx| {
                    this.start_rename(RenameTarget::Folder(rename.clone()), window, cx)
                }),
            ),
            (
                MenuEntry::new("Show in file manager").icon(IconName::ExternalLink),
                act(move |this, _, cx| this.reveal(&reveal, cx)),
            ),
            (MenuEntry::separator(), None),
            (
                MenuEntry::new("Delete").icon(IconName::Trash2).danger(),
                act(move |this, _, cx| this.confirm_delete_folder(delete.clone(), cx)),
            ),
        ]
    }

    fn request_menu(
        &self,
        id: RequestId,
        file: String,
        favorite: bool,
    ) -> Vec<(MenuEntry, Option<crate::app::Act>)> {
        vec![
            (
                MenuEntry::new("Open").icon(IconName::File),
                act(move |this, window, cx| this.open_request(id, window, cx)),
            ),
            (
                MenuEntry::new(if favorite { "Remove from favorites" } else { "Add to favorites" })
                    .icon(IconName::Star),
                act(move |this, _, cx| this.toggle_favorite(id, cx)),
            ),
            (MenuEntry::separator(), None),
            (
                MenuEntry::new("Rename").icon(IconName::Pencil),
                act(move |this, window, cx| {
                    this.start_rename(RenameTarget::Request(id), window, cx)
                }),
            ),
            (
                MenuEntry::new("Duplicate").icon(IconName::CopyPlus),
                act(move |this, window, cx| this.duplicate_request(id, window, cx)),
            ),
            (
                MenuEntry::new("Show in file manager").icon(IconName::ExternalLink),
                act(move |this, _, cx| this.reveal(&file, cx)),
            ),
            (MenuEntry::separator(), None),
            (
                MenuEntry::new("Delete").icon(IconName::Trash2).danger(),
                act(move |this, _, cx| this.confirm_delete_request(id, cx)),
            ),
        ]
    }

    fn render_history(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let theme = relay_ui::active_theme(cx).clone();
        let actions = vec![
            icon_button("history-clear", IconName::Trash2, cx)
                .tooltip(tip("Clear history"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.modal = Some(crate::overlays::Modal::confirm(
                        "Clear history",
                        "Every recorded execution for this workspace will be removed from this computer.",
                        "Clear",
                        true,
                        Rc::new(|this: &mut RelayApp, window: &mut Window, cx: &mut Context<RelayApp>| this.clear_history(window, cx)),
                    ));
                    cx.notify();
                }))
                .into_any_element(),
        ];
        let mut list = div()
            .id("history-list")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.side_scroll);
        if self.history.is_empty() {
            let filtered = !self.history_filter.text(cx).trim().is_empty();
            list = list.child(empty_state(
                IconName::History,
                if filtered { "Nothing matches" } else { "No history yet" },
                if filtered {
                    "The filter looks at names and URLs."
                } else {
                    "Each request you send is recorded here, on this computer only, with secrets masked."
                },
                cx,
            ));
        }
        for (index, entry) in self.history.iter().enumerate() {
            let outcome: (String, relay_ui::Color) = match entry.status {
                Some(status) => (status.to_string(), relay_theme::status_color(&theme, status)),
                None => (entry.state.label().to_string(), p.error),
            };
            list =
                list.child(
                    div()
                        .id(("history", index))
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap(px(1.0))
                        .px(px(10.0))
                        .py(px(5.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.bg_hover.h()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_history_entry(index, window, cx)
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(method_label(&entry.method, cx))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(text::SM))
                                        .text_color(p.text_primary.h())
                                        .child(if entry.name.trim().is_empty() {
                                            entry.url.clone()
                                        } else {
                                            entry.name.clone()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .font_family(font::MONO)
                                        .text_size(px(text::XS))
                                        .text_color(outcome.1.h())
                                        .child(outcome.0),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .text_size(px(text::XS))
                                .text_color(p.text_muted.h())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(font::MONO)
                                        .child(entry.url.clone()),
                                )
                                .child(div().flex_none().child(crate::response::short_date(
                                    entry.metrics.started_at_ms,
                                ))),
                        ),
                );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.sidebar_header("HISTORY", actions, cx))
            .child(
                div().flex_none().px(px(8.0)).pb(px(6.0)).child(
                    field("history-filter", &self.history_filter.state, window, cx).h(px(26.0)),
                ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .children(scroll_thumb(&self.side_scroll, cx)),
            )
            .into_any_element()
    }

    fn render_environments(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let actions = vec![
            icon_button("environment-new", IconName::Plus, cx)
                .tooltip(tip("New environment"))
                .on_click(
                    cx.listener(|this, _, window, cx| this.prompt_new_environment(window, cx)),
                )
                .into_any_element(),
        ];
        let row = |id: &'static str, index: usize| {
            div()
                .id((id, index))
                .group("environment-row")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.0))
                .h(px(28.0))
                .px(px(10.0))
                .text_size(px(text::SM))
                .cursor_pointer()
                .hover(|s| s.bg(p.bg_hover.h()))
        };
        let radio = |on: bool| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(12.0))
                .rounded_full()
                .border_1()
                .border_color(if on { p.accent.h() } else { p.border_default.h() })
                .when(on, |d| d.child(div().size(px(6.0)).rounded_full().bg(p.accent.h())))
        };
        let mut list =
            div().id("environment-list").flex().flex_col().size_full().overflow_y_scroll();
        list = list.child(
            row("environment-none", 0)
                .on_click(cx.listener(|this, _, _, cx| this.select_environment(None, cx)))
                .child(radio(self.environment.is_none()))
                .child(div().flex_1().text_color(p.text_secondary.h()).child("No environment")),
        );
        if let Some(workspace) = self.workspace.clone() {
            for (index, environment) in workspace.environments.iter().enumerate() {
                let name = environment.name.clone();
                let (select, edit, delete) = (name.clone(), name.clone(), name.clone());
                let active = self.environment.as_ref() == Some(&name);
                list = list.child(
                    row("environment", index)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_environment(Some(select.clone()), cx)
                        }))
                        .child(radio(active))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(p.text_primary.h())
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(text::XS))
                                .text_color(p.text_muted.h())
                                .child(format!(
                                    "{} vars{}",
                                    environment.variables.len(),
                                    if environment.secrets.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" \u{00b7} {} secrets", environment.secrets.len())
                                    }
                                )),
                        )
                        .child(
                            icon_button(("environment-edit", index), IconName::Pencil, cx)
                                .tooltip(tip("Edit variables and secrets"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_environment(
                                        EnvTarget::Environment(edit.clone()),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            icon_button(("environment-delete", index), IconName::Trash2, cx)
                                .tooltip(tip("Delete environment"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.confirm_delete_environment(delete.clone(), cx);
                                })),
                        ),
                );
            }
            if workspace.environments.is_empty() {
                list = list.child(
                    div().px(px(12.0)).py(px(8.0)).text_size(px(text::SM)).text_color(p.text_muted.h()).child(
                        "An environment is a named set of variables, such as local or staging. Its secrets stay in the system credential store.",
                    ),
                );
            }
        } else {
            list = list.child(
                div().px(px(12.0)).py(px(8.0)).text_size(px(text::SM)).text_color(p.text_muted.h()).child(
                    "Environments belong to a workspace. Global variables below work everywhere.",
                ),
            );
        }
        list = list.child(div().mt(px(8.0)).mx(px(10.0)).h(px(1.0)).bg(p.border_subtle.h())).child(
            div()
                .px(px(12.0))
                .pt(px(8.0))
                .pb(px(2.0))
                .text_size(px(text::XS))
                .text_color(p.text_muted.h())
                .child("OTHER SCOPES"),
        );
        if self.workspace.is_some() {
            list = list.child(
                row("scope-workspace", 0)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_environment(EnvTarget::Workspace, window, cx)
                    }))
                    .child(
                        div()
                            .flex_none()
                            .text_color(p.text_secondary.h())
                            .child(icon(IconName::Variable)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(p.text_primary.h())
                            .child("Workspace variables and auth"),
                    ),
            );
        }
        list = list.child(
            row("scope-global", 0)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_environment(EnvTarget::Globals, window, cx)
                }))
                .child(
                    div().flex_none().text_color(p.text_secondary.h()).child(icon(IconName::Globe)),
                )
                .child(div().flex_1().text_color(p.text_primary.h()).child("Global variables")),
        );
        list = list.child(
            div()
                .px(px(12.0))
                .pt(px(10.0))
                .text_size(px(text::XS))
                .text_color(p.text_muted.h())
                .child("Priority: request, folder, collection, environment, workspace, global."),
        );
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.sidebar_header("ENVIRONMENTS", actions, cx))
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }

    fn render_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let query = self.search.text(cx);
        let mut list = div().id("search-list").flex().flex_col().size_full().overflow_y_scroll();
        if self.workspace.is_none() {
            list = list.child(empty_state(
                IconName::Search,
                "No workspace open",
                "Search looks through the requests of the open workspace.",
                cx,
            ));
        } else if query.trim().is_empty() {
            list = list.child(empty_state(
                IconName::Search,
                "Search all requests",
                "Matches names, URLs, headers and bodies across every collection.",
                cx,
            ));
        } else if self.search_hits.is_empty() {
            list = list.child(empty_state(
                IconName::Search,
                "No matches",
                "Try a shorter or different term.",
                cx,
            ));
        }
        for (index, hit) in self.search_hits.iter().enumerate() {
            let id = hit.request;
            list = list.child(
                div()
                    .id(("search-hit", index))
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(1.0))
                    .px(px(10.0))
                    .py(px(5.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.bg_hover.h()))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_request(id, window, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(method_label(&hit.method, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(text::SM))
                                    .text_color(p.text_primary.h())
                                    .child(hit.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(text::XS))
                                    .text_color(p.text_muted.h())
                                    .child(hit.field.label()),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(font::MONO)
                            .text_size(px(text::XS))
                            .text_color(p.text_secondary.h())
                            .child(hit.excerpt.clone()),
                    )
                    .when(!hit.location.is_empty(), |d| {
                        d.child(
                            div()
                                .truncate()
                                .text_size(px(text::XS))
                                .text_color(p.text_muted.h())
                                .child(hit.location.clone()),
                        )
                    }),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.sidebar_header("SEARCH", Vec::new(), cx))
            .child(
                div()
                    .flex_none()
                    .px(px(8.0))
                    .pb(px(6.0))
                    .child(field("global-search", &self.search.state, window, cx).h(px(26.0))),
            )
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }
}
