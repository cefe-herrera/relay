//! Drawing. Everything here reads the application state and builds elements;
//! changes go through the methods in `app` and `overlays`.

mod request;
mod sidebar;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, MouseButton, SharedString, Window, WindowControlArea, anchored, canvas,
    deferred, div, point, px, svg,
};
use relay_core::domain::ExecutionState;
use relay_ui::{
    ColorExt, IconName, MenuEntry, font, icon, icon_button, kbd, layout, menu_panel, pal,
    popup_frame, radius, scroll_thumb, strip_tab, text, tip, tip_keys,
};

use crate::app::{BottomTab, Drag, RelayApp, Section, ToastKind, act};
use crate::overlays::{self, EnvTarget, PaletteMode};
use crate::tab::KvTable;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableKind {
    Params,
    Headers,
    Form,
    Multipart,
    Variables,
}

/// Names a key/value table so a row's controls can find it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableRef {
    Tab(u64, TableKind),
    Modal,
}

impl RelayApp {
    pub fn table_mut(&mut self, table: TableRef) -> Option<&mut KvTable> {
        match table {
            TableRef::Tab(key, kind) => {
                let tab = self.tab_by_key(key)?;
                Some(match kind {
                    TableKind::Params => &mut tab.params,
                    TableKind::Headers => &mut tab.headers,
                    TableKind::Form => &mut tab.form,
                    TableKind::Multipart => &mut tab.multipart,
                    TableKind::Variables => &mut tab.variables,
                })
            }
            TableRef::Modal => self.modal.as_mut()?.table_mut(),
        }
    }

    /// An invisible child that records its parent's bounds under `name`, so a
    /// menu can open aligned with the control.
    pub fn anchor(&self, name: &'static str) -> impl IntoElement + use<> {
        let anchors = self.anchors.clone();
        canvas(
            move |bounds, _, _| {
                anchors.borrow_mut().insert(name, bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }
}

/// The chip that follows the pointer while something is dragged.
pub struct DragChip(pub SharedString);

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        div()
            .px(px(8.0))
            .h(px(22.0))
            .flex()
            .items_center()
            .rounded(px(radius::MD))
            .bg(p.bg_elevated.h())
            .border_1()
            .border_color(p.border_default.h())
            .font_family(font::UI)
            .text_size(px(text::SM))
            .text_color(p.text_primary.h())
            .child(self.0.clone())
    }
}

const WIN_MIN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M3 8.5h10"/></svg>"#;
const WIN_MAX: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><rect x="3.5" y="3.5" width="9" height="9"/></svg>"#;
const WIN_RESTORE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="M5.5 3.5h7v7"/><rect x="3.5" y="5.5" width="7" height="7"/></svg>"#;
const WIN_CLOSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1"><path d="m3.5 3.5 9 9m0-9-9 9"/></svg>"#;
const LOGO: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 5h7.5a3 3 0 0 1 0 6H6"/><path d="m5 2.5-2.5 2.5L5 7.5"/><path d="m8 8.5-2.5 2.5L8 13.5"/></svg>"#;

impl RelayApp {
    fn render_title_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let workspace_name: SharedString = match &self.workspace {
            Some(workspace) => workspace.config.name.clone().into(),
            None => "No workspace".into(),
        };
        let environment: SharedString = match &self.environment {
            Some(name) => name.clone().into(),
            None => "No environment".into(),
        };
        let has_environment = self.environment.is_some();
        let drag = || div().flex_1().h_full().window_control_area(WindowControlArea::Drag);
        let chip = |id: &'static str, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .h(px(24.0))
                .px(px(8.0))
                .rounded(px(radius::MD))
                .text_size(px(text::SM))
                .text_color(pal(cx).text_secondary.h())
                .cursor_pointer()
                .hover(|s| s.bg(p.bg_hover.h()).text_color(p.text_primary.h()))
        };
        let window_button =
            |id: &'static str, data: &'static [u8], area: WindowControlArea, close: bool| {
                let hover = if close { p.window_close.h() } else { p.bg_hover.h() };
                let hover_ink = if close { gpui::white() } else { p.text_primary.h() };
                div()
                    .id(id)
                    .group(id)
                    .window_control_area(area)
                    .w(px(layout::WINDOW_BUTTON))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |s| s.bg(hover))
                    .child(
                        svg()
                            .data(data)
                            .size(px(16.0))
                            .text_color(p.text_secondary.h())
                            .group_hover(id, move |s| s.text_color(hover_ink)),
                    )
            };

        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(layout::TITLE_BAR))
            .w_full()
            .bg(p.bg_secondary.h())
            .border_b_1()
            .border_color(p.border_subtle.h())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(layout::ACTIVITY_BAR))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .child(svg().data(LOGO).size(px(16.0)).text_color(p.accent.h())),
            )
            .child(
                chip("workspace-select", cx)
                    .text_color(p.text_primary.h())
                    .child(workspace_name)
                    .child(
                        div()
                            .text_color(p.text_muted.h())
                            .child(relay_ui::icon_sized(IconName::ChevronsUpDown, 12.0)),
                    )
                    .child(self.anchor("workspace"))
                    .tooltip(tip("Switch workspace"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_workspace_menu(window, cx)),
                    ),
            )
            .child(drag())
            .child(
                div()
                    .id("palette-trigger")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.0))
                    .w(px(340.0))
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(radius::MD))
                    .border_1()
                    .border_color(p.border_subtle.h())
                    .bg(p.bg_primary.h())
                    .text_size(px(text::SM))
                    .text_color(p.text_muted.h())
                    .cursor_pointer()
                    .hover(|s| {
                        s.border_color(p.border_default.h()).text_color(p.text_secondary.h())
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_palette(PaletteMode::Commands, window, cx)
                    }))
                    .child(icon(IconName::Search))
                    .child(div().flex_1().child("Search requests and commands"))
                    .child(kbd("Ctrl+K", cx)),
            )
            .child(drag())
            .child(
                chip("environment-select", cx)
                    .child(div().size(px(6.0)).rounded_full().bg(if has_environment {
                        p.accent.h()
                    } else {
                        p.text_muted.a(0.5)
                    }))
                    .child(
                        div()
                            .text_color(if has_environment {
                                p.text_primary.h()
                            } else {
                                p.text_secondary.h()
                            })
                            .child(environment),
                    )
                    .child(
                        div()
                            .text_color(p.text_muted.h())
                            .child(relay_ui::icon_sized(IconName::ChevronsUpDown, 12.0)),
                    )
                    .child(self.anchor("environment"))
                    .tooltip(tip("Active environment"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_environment_menu(window, cx)),
                    ),
            )
            .child(div().w(px(8.0)).h_full().window_control_area(WindowControlArea::Drag))
            .when(cfg!(not(target_os = "macos")), |bar| {
                bar.child(window_button("win-min", WIN_MIN, WindowControlArea::Min, false))
                    .child(window_button(
                        "win-max",
                        if window.is_maximized() { WIN_RESTORE } else { WIN_MAX },
                        WindowControlArea::Max,
                        false,
                    ))
                    .child(window_button("win-close", WIN_CLOSE, WindowControlArea::Close, true))
            })
            .into_any_element()
    }

    fn open_workspace_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = Vec::new();
        let current = self.root();
        for recent in self.relay.recent_workspaces().into_iter().take(8) {
            let root = recent.root.clone();
            let is_current = current.as_ref() == Some(&recent.root);
            items.push((
                MenuEntry::new(recent.name.clone()).checked(is_current).hint(
                    recent
                        .root
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default()
                        .to_string(),
                ),
                act(move |this, window, cx| {
                    if !is_current {
                        this.open_workspace(root.clone(), window, cx)
                    }
                }),
            ));
        }
        if !items.is_empty() {
            items.push((MenuEntry::separator(), None));
        }
        items.push((
            MenuEntry::new("Open folder\u{2026}").icon(IconName::FolderOpen),
            act(|this, window, cx| this.prompt_open_workspace(window, cx)),
        ));
        if self.workspace.is_some() {
            items.push((
                MenuEntry::new("Workspace variables and auth").icon(IconName::Variable),
                act(|this, window, cx| this.open_environment(EnvTarget::Workspace, window, cx)),
            ));
            items.push((
                MenuEntry::new("Show in file manager").icon(IconName::ExternalLink),
                act(|this, _, cx| this.reveal("workspace.toml", cx)),
            ));
            items.push((
                MenuEntry::new("Close workspace").icon(IconName::X),
                act(|this, window, cx| this.close_workspace(window, cx)),
            ));
        }
        self.open_menu_under("workspace", 260.0, items, window, cx);
    }

    fn open_environment_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = vec![(
            MenuEntry::new("No environment").checked(self.environment.is_none()),
            act(|this, _, cx| this.select_environment(None, cx)),
        )];
        if let Some(workspace) = &self.workspace {
            for environment in &workspace.environments {
                let name = environment.name.clone();
                items.push((
                    MenuEntry::new(name.clone()).checked(self.environment.as_ref() == Some(&name)),
                    act(move |this, _, cx| this.select_environment(Some(name.clone()), cx)),
                ));
            }
        }
        items.push((MenuEntry::separator(), None));
        if let Some(name) = self.environment.clone() {
            items.push((
                MenuEntry::new(format!("Edit {name}")).icon(IconName::Pencil),
                act(move |this, window, cx| {
                    this.open_environment(EnvTarget::Environment(name.clone()), window, cx)
                }),
            ));
        }
        items.push((
            MenuEntry::new("New environment\u{2026}")
                .icon(IconName::Plus)
                .disabled(self.workspace.is_none()),
            act(|this, window, cx| this.prompt_new_environment(window, cx)),
        ));
        items.push((
            MenuEntry::new("Global variables").icon(IconName::Globe),
            act(|this, window, cx| this.open_environment(EnvTarget::Globals, window, cx)),
        ));
        self.open_menu_under("environment", 220.0, items, window, cx);
    }

    fn render_activity_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let item = |section: Section, name: &'static str, this: &Self, cx: &mut Context<Self>| {
            let active = this.layout.sidebar_open && this.layout.section == section;
            div()
                .id(name)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w_full()
                .h(px(38.0))
                .cursor_pointer()
                .text_color(if active { p.text_primary.h() } else { p.text_muted.h() })
                .hover(|s| s.text_color(p.text_primary.h()))
                .tooltip(tip(name))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.show_section(section, window, cx)),
                )
                .when(active, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(8.0))
                            .bottom(px(8.0))
                            .w(px(2.0))
                            .bg(p.accent.h()),
                    )
                })
                .child(relay_ui::icon_sized(RelayApp::icon_for_section(section), 17.0))
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(layout::ACTIVITY_BAR))
            .h_full()
            .bg(p.bg_secondary.h())
            .border_r_1()
            .border_color(p.border_subtle.h())
            .pt(px(4.0))
            .child(item(Section::Collections, "Collections", self, cx))
            .child(item(Section::History, "History", self, cx))
            .child(item(Section::Environments, "Environments", self, cx))
            .child(item(Section::Search, "Search", self, cx))
            .child(div().flex_1())
            .child(
                div()
                    .id("activity-import")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(38.0))
                    .cursor_pointer()
                    .text_color(p.text_muted.h())
                    .hover(|s| s.text_color(p.text_primary.h()))
                    .tooltip(tip("Import"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_import(window, cx)))
                    .child(relay_ui::icon_sized(IconName::Import, 17.0)),
            )
            .child(
                div()
                    .id("activity-settings")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(38.0))
                    .mb(px(4.0))
                    .cursor_pointer()
                    .text_color(p.text_muted.h())
                    .hover(|s| s.text_color(p.text_primary.h()))
                    .tooltip(tip_keys("Settings", "Ctrl+,"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
                    .child(relay_ui::icon_sized(IconName::Settings, 17.0)),
            )
            .into_any_element()
    }

    fn render_bottom_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let tab = self.layout.bottom_tab;
        let errors = self.problems.len();
        let mut list = div()
            .id("bottom-list")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.bottom_scroll);
        match tab {
            BottomTab::Console => {
                if self.console.is_empty() {
                    list = list.child(
                        div()
                            .p(px(10.0))
                            .text_size(px(text::SM))
                            .text_color(p.text_muted.h())
                            .child("Requests you send are logged here, with secret values masked."),
                    );
                }
                let theme = relay_ui::active_theme(cx).clone();
                for line in self.console.iter().rev() {
                    let outcome_color = match line.status {
                        Some(status) => relay_theme::status_color(&theme, status),
                        None if line.failed => p.error,
                        None => p.text_secondary,
                    };
                    list = list.child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(10.0))
                            .h(px(22.0))
                            .px(px(10.0))
                            .font_family(font::MONO)
                            .text_size(px(text::SM))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(p.text_muted.h())
                                    .child(line.at.clone()),
                            )
                            .child(relay_ui::method_label(&line.method, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.text_secondary.h())
                                    .child(line.url.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(outcome_color.h())
                                    .child(line.outcome.clone()),
                            ),
                    );
                    if !line.detail.is_empty() {
                        list = list.child(
                            div()
                                .flex_none()
                                .pl(px(86.0))
                                .pr(px(10.0))
                                .pb(px(3.0))
                                .font_family(font::MONO)
                                .text_size(px(text::SM))
                                .text_color(p.text_muted.h())
                                .child(line.detail.clone()),
                        );
                    }
                }
            }
            BottomTab::Problems => {
                if self.problems.is_empty() {
                    list = list.child(
                        div().p(px(10.0)).text_size(px(text::SM)).text_color(p.text_muted.h()).child(
                            "No problems. Unresolved variables, invalid JSON bodies and unreadable files show up here.",
                        ),
                    );
                }
                for problem in &self.problems {
                    list = list.child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(8.0))
                            .min_h(px(22.0))
                            .px(px(10.0))
                            .text_size(px(text::SM))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(if problem.error {
                                        p.error.h()
                                    } else {
                                        p.warning.h()
                                    })
                                    .child(icon(if problem.error {
                                        IconName::CircleAlert
                                    } else {
                                        IconName::TriangleAlert
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(p.text_primary.h())
                                    .child(problem.message.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .max_w(px(260.0))
                                    .truncate()
                                    .text_color(p.text_muted.h())
                                    .child(problem.source.clone()),
                            ),
                    );
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .h(px(self.layout.bottom_height))
            .bg(p.bg_secondary.h())
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(28.0))
                    .px(px(4.0))
                    .border_b_1()
                    .border_color(p.border_subtle.h())
                    .child(
                        strip_tab("bottom-console", "Console", None, tab == BottomTab::Console, cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.layout.bottom_tab = BottomTab::Console;
                                cx.notify();
                            })),
                    )
                    .child(
                        strip_tab(
                            "bottom-problems",
                            "Problems",
                            Some(errors),
                            tab == BottomTab::Problems,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layout.bottom_tab = BottomTab::Problems;
                            cx.notify();
                        })),
                    )
                    .child(div().flex_1())
                    .when(tab == BottomTab::Console, |d| {
                        d.child(
                            icon_button("console-clear", IconName::Trash2, cx)
                                .tooltip(tip("Clear console"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.console.clear();
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        icon_button("bottom-close", IconName::X, cx)
                            .tooltip(tip_keys("Close panel", "Ctrl+J"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.run_command("view.bottom", window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .children(scroll_thumb(&self.bottom_scroll, cx)),
            )
            .into_any_element()
    }

    fn render_status_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let running = self.relay.active_executions();
        let state = self.tab().map(|tab| tab.run.state).unwrap_or(ExecutionState::Idle);
        let (dirty, saved) = match self.tab() {
            Some(tab) if tab.conflicted => ("Changed on disk", false),
            Some(tab) if tab.dirty => ("Unsaved changes", false),
            Some(tab) if tab.is_saved() => ("Saved", true),
            _ => ("Not saved to a file", true),
        };
        let problems = self.problems.len();
        let cell = |cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.0))
                .h_full()
                .px(px(8.0))
                .text_color(pal(cx).text_secondary.h())
        };
        let workspace: SharedString = match &self.workspace {
            Some(workspace) => workspace.root.display().to_string().into(),
            None => "No workspace open".into(),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(layout::STATUS_BAR))
            .w_full()
            .bg(p.bg_secondary.h())
            .border_t_1()
            .border_color(p.border_subtle.h())
            .text_size(px(text::XS))
            .child(
                cell(cx)
                    .max_w(px(420.0))
                    .child(icon(IconName::Folder).size(px(12.0)))
                    .child(div().truncate().child(workspace)),
            )
            .child(
                cell(cx)
                    .id("status-problems")
                    .cursor_pointer()
                    .hover(|s| s.bg(p.bg_hover.h()))
                    .text_color(if problems > 0 { p.warning.h() } else { p.text_secondary.h() })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let showing = this.layout.bottom_open
                            && this.layout.bottom_tab == BottomTab::Problems;
                        this.layout.bottom_open = !showing;
                        this.layout.bottom_tab = BottomTab::Problems;
                        cx.notify();
                    }))
                    .child(icon(IconName::TriangleAlert).size(px(12.0)))
                    .child(problems.to_string()),
            )
            .child(div().flex_1())
            .when(running > 0, |d| {
                d.child(cell(cx).text_color(p.accent.h()).child(format!(
                    "{running} request{} running",
                    if running == 1 { "" } else { "s" }
                )))
            })
            .child(cell(cx).child(state.label()))
            .child(
                cell(cx)
                    .text_color(if saved { p.text_secondary.h() } else { p.warning.h() })
                    .child(dirty),
            )
            .child(
                cell(cx)
                    .text_color(p.text_muted.h())
                    .child(format!("Relay {}", relay_core::VERSION)),
            )
            .into_any_element()
    }

    fn render_toasts(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = pal(cx);
        if self.toasts.is_empty() {
            return None;
        }
        let mut stack = div()
            .absolute()
            .right(px(12.0))
            .bottom(px(layout::STATUS_BAR + 10.0))
            .flex()
            .flex_col()
            .gap(px(6.0));
        for toast in &self.toasts {
            let (ink, name) = match toast.kind {
                ToastKind::Info => (p.info, IconName::Info),
                ToastKind::Success => (p.success, IconName::CircleCheck),
                ToastKind::Error => (p.error, IconName::CircleAlert),
            };
            let id = toast.id;
            stack = stack.child(
                popup_frame(cx)
                    .id(("toast", id as usize))
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .w(px(340.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.dismiss_toast(id, cx)))
                    .child(div().flex_none().pt(px(1.0)).text_color(ink.h()).child(icon(name)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(text::SM))
                            .child(toast.message.clone()),
                    ),
            );
        }
        Some(stack.into_any_element())
    }

    fn render_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let entity = cx.entity().downgrade();
        let panel = menu_panel(
            "menu",
            &menu.entries,
            menu.min_width,
            move |index, window, cx| {
                let _ = entity.update(cx, |this, cx| this.pick_menu(index, window, cx));
            },
            cx,
        )
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.menu = None;
            cx.notify();
        }));
        Some(
            deferred(anchored().position(menu.at).snap_to_window_with_margin(px(8.0)).child(panel))
                .with_priority(3)
                .into_any_element(),
        )
    }

    fn render_autocomplete(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = pal(cx);
        let autocomplete = self.autocomplete.as_ref()?;
        let bounds = *self.anchors.borrow().get("url")?;
        let mut panel = popup_frame(cx).flex().flex_col().w(px(420.0)).py(px(4.0));
        for (index, (name, origin)) in autocomplete.items.iter().enumerate() {
            panel = panel.child(
                div()
                    .id(("autocomplete", index))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(layout::ROW))
                    .mx(px(4.0))
                    .px(px(8.0))
                    .rounded(px(radius::SM))
                    .cursor_pointer()
                    .when(index == autocomplete.selected, |d| d.bg(p.bg_selected.h()))
                    .hover(|s| s.bg(p.bg_hover.h()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(autocomplete) = &mut this.autocomplete {
                            autocomplete.selected = index;
                        }
                        this.accept_autocomplete(window, cx);
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(font::MONO)
                            .text_color(p.syntax_variable.h())
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(text::XS))
                            .text_color(p.text_muted.h())
                            .child(origin.clone()),
                    ),
            );
        }
        Some(
            deferred(
                anchored()
                    .position(point(
                        bounds.origin.x,
                        bounds.origin.y + bounds.size.height + px(3.0),
                    ))
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    fn handle(
        &self,
        drag: Drag,
        vertical: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = pal(cx);
        let active = self.drag == Some(drag);
        // A 1px rule with a wider invisible grip around it.
        let rule = div().bg(if active { p.accent.h() } else { p.border_subtle.h() });
        div()
            .id(match drag {
                Drag::Sidebar => "handle-sidebar",
                Drag::Bottom => "handle-bottom",
                Drag::Split => "handle-split",
            })
            .relative()
            .flex_none()
            .map(|d| if vertical { d.w(px(1.0)).h_full() } else { d.h(px(1.0)).w_full() })
            .child(rule.absolute().inset_0())
            .child(
                div()
                    .id("grip")
                    .absolute()
                    .map(|d| {
                        if vertical {
                            d.top_0().bottom_0().left(px(-3.0)).w(px(7.0)).cursor_col_resize()
                        } else {
                            d.left_0().right_0().top(px(-3.0)).h(px(7.0)).cursor_row_resize()
                        }
                    })
                    .hover(|s| s.bg(p.accent.a(0.35)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.drag = Some(drag);
                            cx.notify();
                        }),
                    ),
            )
    }
}

impl Render for RelayApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Shortcuts are dispatched along the focus path: never leave it empty.
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        self.sync_viewer(window, cx);
        let p = pal(cx);
        let side_by_side = self.layout.side_by_side;
        let share = self.layout.editor_share;

        let editor = self.render_editor(window, cx);
        let response = self.render_response(window, cx);
        let work = div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .map(|d| if side_by_side { d.flex_row() } else { d.flex_col() })
            .child(
                div()
                    .flex_none()
                    .min_h_0()
                    .min_w_0()
                    .map(|d| {
                        if side_by_side {
                            d.w(gpui::relative(share)).h_full()
                        } else {
                            d.h(gpui::relative(share)).w_full()
                        }
                    })
                    .child(editor),
            )
            .child(self.handle(Drag::Split, side_by_side, cx))
            .child(div().flex_1().min_h_0().min_w_0().bg(p.bg_primary.h()).child(response));

        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_tab_bar(cx))
            .child(self.render_request_bar(window, cx))
            .child(work)
            .when(self.layout.bottom_open, |d| {
                d.child(self.handle(Drag::Bottom, false, cx)).child(self.render_bottom_panel(cx))
            });

        div()
            .id("relay")
            .key_context("Relay")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg_primary.h())
            .text_color(p.text_primary.h())
            .font_family(font::UI)
            .text_size(px(text::MD))
            .on_action(cx.listener(|this, _: &overlays::Send, window, cx| {
                if this.modal.is_none() && this.palette.is_none() {
                    this.send(window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &overlays::Cancel, window, cx| {
                if !this.dismiss_top(window, cx) {
                    this.cancel_run(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &overlays::NewRequest, window, cx| {
                this.run_command("request.new", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::NewTab, window, cx| {
                this.run_command("tab.new", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::Save, window, cx| {
                this.run_command("request.save", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::CloseTab, window, cx| {
                this.run_command("tab.close", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::ReopenTab, window, cx| {
                this.run_command("tab.reopen", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::NextTab, window, cx| {
                this.run_command("tab.next", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::PrevTab, window, cx| {
                this.run_command("tab.previous", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::OpenPalette, window, cx| {
                this.run_command("palette.commands", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::QuickOpen, window, cx| {
                this.run_command("palette.requests", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::ToggleSidebar, window, cx| {
                this.run_command("view.sidebar", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::ToggleBottom, window, cx| {
                this.run_command("view.bottom", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::Find, window, cx| {
                this.run_command("search.find", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::GlobalSearch, window, cx| {
                this.run_command("search.global", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::Duplicate, window, cx| {
                this.run_command("request.duplicate", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::OpenSettings, window, cx| {
                this.run_command("settings.open", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::FormatBody, window, cx| {
                this.run_command("body.format", window, cx)
            }))
            .on_action(cx.listener(|this, _: &overlays::FocusUrl, window, cx| {
                this.run_command("request.focus_url", window, cx)
            }))
            // Keys a text input would otherwise keep for itself.
            .capture_action(cx.listener(|this, _: &gpui_base::input::Escape, window, cx| {
                if this.dismiss_top(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &gpui_base::input::MoveDown, _, cx| {
                if this.move_autocomplete(true, cx) || this.move_palette(true, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &gpui_base::input::MoveUp, _, cx| {
                if this.move_autocomplete(false, cx) || this.move_palette(false, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &gpui_base::input::IndentInline, window, cx| {
                if this.autocomplete.is_some() {
                    this.accept_autocomplete(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                if this.drag.is_some() {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_to(event.position, window, cx);
                    } else {
                        this.drag = None;
                        this.persist_layout();
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.drag.take().is_some() {
                        this.persist_layout();
                        cx.notify();
                    }
                }),
            )
            .child(self.render_title_bar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_activity_bar(cx))
                    .when(self.layout.sidebar_open, |d| {
                        d.child(self.render_sidebar(window, cx)).child(self.handle(
                            Drag::Sidebar,
                            true,
                            cx,
                        ))
                    })
                    .child(main),
            )
            .child(self.render_status_bar(cx))
            .children(self.render_autocomplete(cx))
            .children(self.render_palette(window, cx))
            .children(self.render_modal(window, cx))
            .children(self.render_toasts(cx))
            .children(self.render_menu(cx))
    }
}
