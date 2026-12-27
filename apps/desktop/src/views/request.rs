use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ElementId, Focusable as _, MouseButton, SharedString, Window, div, px,
};
use relay_core::domain::{ApiKeyPlacement, Method, RawKind};
use relay_ui::{
    ButtonKind, ColorExt, IconName, MenuEntry, bare_field, button, checkbox, code_editor, field,
    font, icon, icon_button, label, layout, method_label, pal, radius, scroll_thumb, segment,
    strip_tab, text, tip, tip_keys,
};

use crate::app::{Dragged, RelayApp, ToastKind, act};
use crate::overlays::AuthSlot;
use crate::tab::{AuthForm, AuthMode, BodyMode, EditorTab, KvTable, language_of};
use crate::views::{DragChip, TableKind, TableRef};

fn eid(prefix: &str, table: TableRef, id: u64) -> ElementId {
    let scope = match table {
        TableRef::Tab(key, kind) => format!("{key}-{kind:?}"),
        TableRef::Modal => "modal".to_string(),
    };
    ElementId::from(SharedString::from(format!("{prefix}-{scope}-{id}")))
}

impl RelayApp {
    pub fn render_tab_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let mut strip = div()
            .id("tab-strip")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .track_scroll(&self.tabs_scroll);
        for (position, tab) in self.tabs.iter().enumerate() {
            let key = tab.key;
            let active = position == self.active;
            let title: SharedString = tab.title(cx).into();
            let drag_title = title.to_string();
            let running = tab.run.state.is_active();
            let method = tab.method.to_string();
            strip = strip.child(
                div()
                    .id(("tab", key as usize))
                    .group("tab")
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0))
                    .h_full()
                    .max_w(px(220.0))
                    .pl(px(10.0))
                    .pr(px(6.0))
                    .border_r_1()
                    .border_color(p.border_subtle.h())
                    .text_size(px(text::SM))
                    .cursor_pointer()
                    .map(|d| {
                        if active {
                            d.bg(p.bg_primary.h()).text_color(p.text_primary.h())
                        } else {
                            d.text_color(p.text_secondary.h()).hover(|s| s.bg(p.bg_hover.h()))
                        }
                    })
                    .when(active, |d| {
                        d.child(
                            div().absolute().top_0().left_0().right_0().h(px(1.0)).bg(p.accent.h()),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(position) = this.tabs.iter().position(|t| t.key == key) {
                            this.activate(position, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| this.close_tab(key, window, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            let pinned =
                                this.tabs.iter().find(|t| t.key == key).is_some_and(|t| t.pinned);
                            this.open_menu(
                                event.position,
                                190.0,
                                vec![
                                    (
                                        MenuEntry::new("Close").hint("Ctrl+W"),
                                        act(move |this, window, cx| {
                                            this.close_tab(key, window, cx)
                                        }),
                                    ),
                                    (
                                        MenuEntry::new("Close others"),
                                        act(move |this, window, cx| {
                                            this.close_tabs_where(
                                                move |tab| tab.key == key,
                                                window,
                                                cx,
                                            )
                                        }),
                                    ),
                                    (
                                        MenuEntry::new("Close all"),
                                        act(|this, window, cx| {
                                            this.close_tabs_where(|_| false, window, cx)
                                        }),
                                    ),
                                    (MenuEntry::separator(), None),
                                    (
                                        MenuEntry::new("Duplicate").hint("Ctrl+D"),
                                        act(move |this, window, cx| {
                                            this.duplicate_tab(key, window, cx)
                                        }),
                                    ),
                                    (
                                        MenuEntry::new(if pinned { "Unpin" } else { "Pin" }),
                                        act(move |this, _, cx| this.toggle_pin(key, cx)),
                                    ),
                                ],
                                cx,
                            );
                        }),
                    )
                    .on_drag(Dragged::Tab { key, label: drag_title }, |dragged, _, _, cx| {
                        let label = match dragged {
                            Dragged::Tab { label, .. } => label.clone(),
                            _ => String::new(),
                        };
                        cx.new(|_| DragChip(label.into()))
                    })
                    .drag_over::<Dragged>(move |style, dragged, _, _| {
                        if matches!(dragged, Dragged::Tab { .. }) {
                            style.bg(p.accent.a(0.16))
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                        if let Dragged::Tab { key: moved, .. } = dragged {
                            this.move_tab(*moved, key, cx);
                        }
                    }))
                    .when(tab.pinned, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_color(p.text_muted.h())
                                .child(relay_ui::icon_sized(IconName::Pin, 11.0)),
                        )
                    })
                    .child(method_label(&method, cx).w_auto())
                    .child(div().min_w_0().truncate().child(title))
                    .child(
                        // One slot: activity or a dirty dot at rest, the close button on hover.
                        div()
                            .relative()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(18.0))
                            .when(running, |d| {
                                d.child(relay_ui::spinner(
                                    ("tab-spinner", key as usize),
                                    p.accent.h(),
                                ))
                            })
                            .when(!running && tab.dirty, |d| {
                                d.child(
                                    div()
                                        .size(px(7.0))
                                        .rounded_full()
                                        .bg(p.warning.h())
                                        .group_hover("tab", |s| s.invisible()),
                                )
                            })
                            .when(!running, |d| {
                                d.child(
                                    div()
                                        .id(("tab-close", key as usize))
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(radius::SM))
                                        .invisible()
                                        .group_hover("tab", |s| s.visible())
                                        .hover(|s| s.bg(p.bg_selected.h()))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.close_tab(key, window, cx);
                                        }))
                                        .child(relay_ui::icon_sized(IconName::X, 12.0)),
                                )
                            }),
                    ),
            );
        }
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(layout::TAB_BAR))
            .w_full()
            .bg(p.bg_secondary.h())
            .border_b_1()
            .border_color(p.border_subtle.h())
            .child(strip)
            .child(
                div().flex().flex_none().items_center().px(px(4.0)).child(
                    icon_button("tab-new", IconName::Plus, cx)
                        .tooltip(tip_keys("New tab", "Ctrl+T"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.new_request_tab(window, cx)),
                        ),
                ),
            )
            .into_any_element()
    }

    pub fn render_request_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = pal(cx);
        let theme = relay_ui::active_theme(cx).clone();
        let Some(tab) = self.tab() else { return div().into_any_element() };
        let key = tab.key;
        let method = tab.method.to_string();
        let method_color = relay_theme::method_color(&theme, &method);
        let running = tab.run.state.is_active();
        let dirty = tab.dirty || !tab.is_saved();
        let url_focused = tab.url.state.read(cx).focus_handle(cx).is_focused(window);

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .h(px(layout::REQUEST_BAR))
            .px(px(8.0))
            .border_b_1()
            .border_color(p.border_subtle.h())
            .child(
                // Method and URL share one frame: they are one sentence.
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .h(px(30.0))
                    .rounded(px(radius::MD))
                    .border_1()
                    .border_color(if url_focused { p.accent.h() } else { p.border_default.h() })
                    .bg(p.bg_secondary.h())
                    .child(
                        div()
                            .id("method-select")
                            .relative()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(4.0))
                            .h_full()
                            .pl(px(10.0))
                            .pr(px(6.0))
                            .font_family(font::MONO)
                            .text_size(px(text::SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(method_color.h())
                            .cursor_pointer()
                            .hover(|s| s.bg(p.bg_hover.h()))
                            .child(method)
                            .child(
                                div()
                                    .text_color(p.text_muted.h())
                                    .child(relay_ui::icon_sized(IconName::ChevronDown, 12.0)),
                            )
                            .child(self.anchor("method"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_method_menu(key, window, cx)
                            })),
                    )
                    .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(p.border_default.h()))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px(px(8.0))
                            .child(
                                bare_field("url-input", &tab.url.state, cx).font_family(font::MONO),
                            )
                            .child(self.anchor("url")),
                    ),
            )
            .child(if running {
                button("send", ButtonKind::Danger, cx)
                    .w(px(84.0))
                    .h(px(30.0))
                    .child(icon(IconName::Square))
                    .child("Stop")
                    .tooltip(tip_keys("Cancel the request", "Esc"))
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_run(cx)))
            } else {
                button("send", ButtonKind::Primary, cx)
                    .w(px(84.0))
                    .h(px(30.0))
                    .child(icon(IconName::Send))
                    .child("Send")
                    .tooltip(tip_keys("Send the request", "Ctrl+Enter"))
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
            })
            .child(
                icon_button("save", IconName::Save, cx)
                    .size(px(30.0))
                    .when(dirty, |d| d.text_color(p.text_primary.h()))
                    .tooltip(tip_keys("Save", "Ctrl+S"))
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
            .child(
                icon_button("request-more", IconName::Ellipsis, cx)
                    .size(px(30.0))
                    .child(self.anchor("request-more"))
                    .tooltip(tip("More actions"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let saved_file = this.tab().and_then(|t| t.file().map(str::to_string));
                        let mut items = vec![
                            (
                                MenuEntry::new("Copy as cURL").icon(IconName::Terminal),
                                act(|this, _, cx| this.copy_as("curl", cx)),
                            ),
                            (
                                MenuEntry::new("Generate code snippet").icon(IconName::Code),
                                act(|this, window, cx| this.open_snippet("curl", window, cx)),
                            ),
                            (MenuEntry::separator(), None),
                            (
                                MenuEntry::new("Duplicate").icon(IconName::CopyPlus).hint("Ctrl+D"),
                                act(move |this, window, cx| this.duplicate_tab(key, window, cx)),
                            ),
                            (
                                MenuEntry::new("Save as new request").icon(IconName::Save),
                                act(|this, window, cx| this.open_save_as(window, cx)),
                            ),
                        ];
                        if let Some(file) = saved_file {
                            items.push((
                                MenuEntry::new("Discard unsaved changes").icon(IconName::RefreshCw),
                                act(move |this, window, cx| this.revert_tab(key, window, cx)),
                            ));
                            items.push((
                                MenuEntry::new("Show file").icon(IconName::ExternalLink),
                                act(move |this, _, cx| this.reveal(&file, cx)),
                            ));
                        }
                        this.open_menu_under("request-more", 220.0, items, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn open_method_menu(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let theme = relay_ui::active_theme(cx).clone();
        let current = self
            .tabs
            .iter()
            .find(|t| t.key == key)
            .map(|t| t.method.to_string())
            .unwrap_or_default();
        let mut items: Vec<_> = Method::STANDARD
            .iter()
            .map(|name| {
                (
                    MenuEntry::new(*name)
                        .color(relay_theme::method_color(&theme, name))
                        .checked(current == *name),
                    act(move |this, window, cx| this.set_method(key, name, window, cx)),
                )
            })
            .collect();
        items.push((MenuEntry::separator(), None));
        items.push((
            MenuEntry::new("Custom method\u{2026}"),
            act(move |this, window, cx| {
                this.open_prompt(
                    "Custom method",
                    "For example PROPFIND",
                    "Use",
                    Rc::new(
                        move |this: &mut RelayApp,
                              name: String,
                              window: &mut Window,
                              cx: &mut Context<RelayApp>| {
                            this.set_method(key, &name, window, cx)
                        },
                    ),
                    window,
                    cx,
                )
            }),
        ));
        self.open_menu_under("method", 150.0, items, window, cx);
    }

    fn set_method(&mut self, key: u64, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        match Method::new(name.trim()) {
            Some(method) => {
                if let Some(tab) = self.tab_by_key(key) {
                    tab.method = method;
                }
                self.input_changed(crate::tab::Owner::Request(key), window, cx);
            }
            None => self.toast(
                ToastKind::Error,
                "A method is letters only, such as GET or PROPFIND",
                cx,
            ),
        }
    }

    pub fn render_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(tab) = self.tab() else { return div().into_any_element() };
        let key = tab.key;
        let current = tab.editor_tab;
        let mut strip = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(30.0))
            .px(px(4.0))
            .border_b_1()
            .border_color(p.border_subtle.h());
        for candidate in EditorTab::ALL {
            let count = match candidate {
                EditorTab::Params => Some(tab.params.count(cx)),
                EditorTab::Headers => Some(tab.headers.count(cx)),
                EditorTab::Variables => Some(tab.variables.count(cx)),
                EditorTab::Body => Some(usize::from(tab.body_mode != BodyMode::None)),
                EditorTab::Auth => {
                    Some(usize::from(!matches!(tab.auth.mode, AuthMode::Inherit | AuthMode::None)))
                }
                _ => None,
            };
            strip = strip.child(
                strip_tab(
                    ("editor-tab", candidate as usize),
                    candidate.label(),
                    count,
                    candidate == current,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(tab) = this.tab_by_key(key) {
                        tab.editor_tab = candidate;
                    }
                    cx.notify();
                })),
            );
        }

        let padded = |content: AnyElement, this: &Self, cx: &mut Context<Self>| {
            div()
                .relative()
                .size_full()
                .child(
                    div()
                        .id("editor-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&this.editor_scroll)
                        .child(div().p(px(10.0)).child(content)),
                )
                .children(scroll_thumb(&this.editor_scroll, cx))
                .into_any_element()
        };
        let content: AnyElement = match current {
            EditorTab::Params => {
                let table = self.render_table(
                    &tab.params,
                    TableRef::Tab(key, TableKind::Params),
                    true,
                    window,
                    cx,
                );
                padded(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(table)
                        .child(div().text_size(px(text::XS)).text_color(p.text_muted.h()).child(
                            "Enabled rows mirror the URL's query string, in order. Repeated names are kept.",
                        ))
                        .into_any_element(),
                    self,
                    cx,
                )
            }
            EditorTab::Headers => {
                let table = self.render_table(
                    &tab.headers,
                    TableRef::Tab(key, TableKind::Headers),
                    true,
                    window,
                    cx,
                );
                padded(table, self, cx)
            }
            EditorTab::Variables => {
                let table = self.render_table(
                    &tab.variables,
                    TableRef::Tab(key, TableKind::Variables),
                    false,
                    window,
                    cx,
                );
                padded(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(table)
                        .child(div().text_size(px(text::XS)).text_color(p.text_muted.h()).child(
                            "Request variables win over folder, collection, environment, workspace and global ones. Use them as {{name}}.",
                        ))
                        .into_any_element(),
                    self,
                    cx,
                )
            }
            EditorTab::Auth => {
                let form = self.render_auth_form(&tab.auth, AuthSlot::Tab(key), true, window, cx);
                padded(form, self, cx)
            }
            EditorTab::Body => self.render_body(window, cx),
            EditorTab::Scripts => self.render_scripts(cx),
            EditorTab::Settings => {
                let settings = self.render_request_settings(window, cx);
                padded(settings, self, cx)
            }
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(strip)
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn render_body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(tab) = self.tab() else { return div().into_any_element() };
        let key = tab.key;
        let mode = tab.body_mode;
        let is_json = mode == BodyMode::Raw(RawKind::Json);
        let toolbar = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .h(px(32.0))
            .px(px(8.0))
            .border_b_1()
            .border_color(p.border_subtle.h())
            .child(
                button("body-mode", ButtonKind::Secondary, cx)
                    .h(px(22.0))
                    .child(mode.label())
                    .child(relay_ui::icon_sized(IconName::ChevronDown, 12.0))
                    .child(self.anchor("body-mode"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let current = this.tabs.iter().find(|t| t.key == key).map(|t| t.body_mode);
                        let items = BodyMode::all()
                            .into_iter()
                            .map(|candidate| {
                                (
                                    MenuEntry::new(candidate.label())
                                        .checked(current == Some(candidate)),
                                    act(move |this, window, cx| {
                                        if let Some(tab) = this.tab_by_key(key) {
                                            tab.body_mode = candidate;
                                            if let BodyMode::Raw(kind) = candidate {
                                                tab.body.set_language(language_of(kind), cx);
                                            }
                                            tab.refresh_body_error(cx);
                                        }
                                        this.input_changed(
                                            crate::tab::Owner::Request(key),
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                            })
                            .collect();
                        this.open_menu_under("body-mode", 190.0, items, window, cx);
                    })),
            )
            .when_some(tab.body_error.clone().filter(|_| is_json), |d, error| {
                d.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(5.0))
                        .text_size(px(text::SM))
                        .text_color(p.error.h())
                        .child(icon(IconName::CircleAlert))
                        .child(div().truncate().child(error)),
                )
            })
            .child(div().flex_1())
            .when(is_json, |d| {
                d.child(
                    button("body-format", ButtonKind::Ghost, cx)
                        .h(px(22.0))
                        .child(icon(IconName::Braces))
                        .child("Format")
                        .tooltip(tip_keys("Format JSON", "Alt+Shift+F"))
                        .on_click(cx.listener(|this, _, window, cx| this.format_body(window, cx))),
                )
            });

        let content: AnyElement = match mode {
            BodyMode::None => relay_ui::empty_state(
                IconName::FileText,
                "No body",
                "This request is sent without a body. Choose a type above to add one.",
                cx,
            )
            .into_any_element(),
            BodyMode::Raw(_) => div().size_full().child(code_editor("body-editor", &tab.body.state, cx)).into_any_element(),
            BodyMode::Form => div()
                .id("form-scroll")
                .size_full()
                .overflow_y_scroll()
                .child(div().p(px(10.0)).child(self.render_table(&tab.form, TableRef::Tab(key, TableKind::Form), false, window, cx)))
                .into_any_element(),
            BodyMode::Multipart => div()
                .id("multipart-scroll")
                .size_full()
                .overflow_y_scroll()
                .child(
                    div().p(px(10.0)).child(self.render_table(
                        &tab.multipart,
                        TableRef::Tab(key, TableKind::Multipart),
                        false,
                        window,
                        cx,
                    )),
                )
                .into_any_element(),
            BodyMode::Binary => div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(10.0))
                .child(label("File sent as the request body", cx))
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .child(div().flex_1().child(field("binary-path", &tab.binary.state, window, cx).font_family(font::MONO)))
                        .child(
                            button("binary-choose", ButtonKind::Secondary, cx)
                                .child(icon(IconName::File))
                                .child("Choose file")
                                .on_click(cx.listener(move |this, _, window, cx| this.choose_file(FileTarget::Binary(key), window, cx))),
                        ),
                )
                .child(div().text_size(px(text::XS)).text_color(p.text_muted.h()).child(
                    "Relative paths resolve from the request's own folder, so the file can live in the repository.",
                ))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(toolbar)
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn render_scripts(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(tab) = self.tab() else { return div().into_any_element() };
        let pane = |title: &'static str,
                    id: &'static str,
                    state: &gpui::Entity<gpui_base::input::EditorState>,
                    cx: &mut Context<Self>| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(26.0))
                        .px(px(10.0))
                        .text_size(px(text::XS))
                        .text_color(p.text_muted.h())
                        .border_b_1()
                        .border_color(p.border_subtle.h())
                        .child(title),
                )
                .child(div().flex_1().min_h_0().child(code_editor(id, state, cx)))
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(26.0))
                    .px(px(10.0))
                    .bg(p.info.a(0.08))
                    .text_size(px(text::SM))
                    .text_color(p.text_secondary.h())
                    .child(div().text_color(p.info.h()).child(icon(IconName::Info)))
                    .child("Scripts are saved with the request. This version of Relay does not run them."),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(pane("PRE-REQUEST", "pre-script", &tab.pre_script.state, cx))
                    .child(div().flex_none().w(px(1.0)).h_full().bg(p.border_subtle.h()))
                    .child(pane("POST-RESPONSE", "post-script", &tab.post_script.state, cx)),
            )
            .into_any_element()
    }

    fn render_request_settings(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(tab) = self.tab() else { return div().into_any_element() };
        let key = tab.key;
        let defaults = self.relay.settings();
        let row = |name: &'static str, help: String, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .min_h(px(34.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w(px(260.0))
                        .child(
                            div()
                                .text_size(px(text::SM))
                                .text_color(p.text_primary.h())
                                .child(name),
                        )
                        .child(
                            div().text_size(px(text::XS)).text_color(p.text_muted.h()).child(help),
                        ),
                )
                .child(control)
        };
        let tri = |id: &'static str,
                   value: Option<bool>,
                   set: fn(&mut crate::tab::RequestTab, Option<bool>),
                   cx: &mut Context<Self>| {
            let mut group = div()
                .flex()
                .gap(px(2.0))
                .p(px(2.0))
                .rounded(px(radius::MD))
                .border_1()
                .border_color(p.border_subtle.h());
            for (index, (name, option)) in
                [("Default", None), ("On", Some(true)), ("Off", Some(false))]
                    .into_iter()
                    .enumerate()
            {
                group = group.child(segment((id, index), name, value == option, cx).on_click(
                    cx.listener(move |this, _, window, cx| {
                        if let Some(tab) = this.tab_by_key(key) {
                            set(tab, option);
                        }
                        this.input_changed(crate::tab::Owner::Request(key), window, cx);
                    }),
                ));
            }
            group.into_any_element()
        };
        let on_off = |value: bool| if value { "on" } else { "off" };
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(row(
                "Timeout (ms)",
                format!("Default: {} ms", defaults.timeout_ms),
                div()
                    .w(px(120.0))
                    .child(field("request-timeout", &tab.timeout.state, window, cx))
                    .into_any_element(),
            ))
            .child(row(
                "Follow redirects",
                format!("Default: {}", on_off(defaults.follow_redirects)),
                tri("follow", tab.follow_redirects, |tab, value| tab.follow_redirects = value, cx),
            ))
            .child(row(
                "Maximum redirects",
                format!("Default: {}", defaults.max_redirects),
                div()
                    .w(px(120.0))
                    .child(field("request-redirects", &tab.max_redirects.state, window, cx))
                    .into_any_element(),
            ))
            .child(row(
                "Verify TLS certificates",
                format!(
                    "Default: {}. Turn off only for servers you control.",
                    on_off(defaults.verify_tls)
                ),
                tri("verify", tab.verify_tls, |tab, value| tab.verify_tls = value, cx),
            ))
            .into_any_element()
    }

    /// An authentication form. `inherit` offers "Inherit from parent".
    pub fn render_auth_form(
        &self,
        form: &AuthForm,
        slot: AuthSlot,
        inherit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = pal(cx);
        let anchor: &'static str = match slot {
            AuthSlot::Tab(_) => "auth-mode",
            AuthSlot::Modal => "auth-mode-modal",
        };
        let prefix = match slot {
            AuthSlot::Tab(_) => "tab",
            AuthSlot::Modal => "modal",
        };
        let id = |name: &str| ElementId::from(SharedString::from(format!("auth-{prefix}-{name}")));
        let line = |name: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().w(px(90.0)).child(label(name, cx)))
                .child(div().flex_1().max_w(px(520.0)).child(control))
        };
        let mode = form.mode;
        let mut panel = div().flex().flex_col().gap(px(8.0)).child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(div().w(px(90.0)).child(label("Type", cx)))
                .child(
                    button(id("mode"), ButtonKind::Secondary, cx)
                        .child(mode.label())
                        .child(relay_ui::icon_sized(IconName::ChevronDown, 12.0))
                        .child(self.anchor(anchor))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let items = AuthMode::ALL
                                .into_iter()
                                .filter(|candidate| inherit || *candidate != AuthMode::Inherit)
                                .map(|candidate| {
                                    (
                                        MenuEntry::new(candidate.label())
                                            .checked(candidate == mode),
                                        act(move |this, window, cx| {
                                            this.set_auth(
                                                slot,
                                                |form| form.mode = candidate,
                                                window,
                                                cx,
                                            )
                                        }),
                                    )
                                })
                                .collect();
                            this.open_menu_under(anchor, 200.0, items, window, cx);
                        })),
                ),
        );
        match mode {
            AuthMode::Inherit => {
                let inherited = match slot {
                    AuthSlot::Tab(_) => self.tab().map(|tab| {
                        let definition = relay_core::domain::RequestDefinition::new("");
                        self.with_scope(tab, |scope| {
                            // What the nearest folder or the workspace provides.
                            let mut chain: Vec<&relay_core::domain::Auth> = vec![&definition.auth];
                            chain.extend(
                                scope.folders.iter().rev().map(|folder| &folder.config.auth),
                            );
                            if let Some(workspace) = scope.workspace {
                                chain.push(&workspace.config.auth);
                            }
                            relay_core::domain::Auth::effective(chain).label().to_string()
                        })
                    }),
                    AuthSlot::Modal => None,
                };
                panel = panel.child(div().text_size(px(text::SM)).text_color(p.text_muted.h()).child(match inherited {
                    Some(name) => format!("Uses the auth of the nearest folder, collection or workspace that sets one. Right now: {name}."),
                    None => "Uses the auth of the nearest parent that sets one.".to_string(),
                }));
            }
            AuthMode::None => {
                panel = panel.child(
                    div()
                        .text_size(px(text::SM))
                        .text_color(p.text_muted.h())
                        .child("No authorization is added to the request."),
                );
            }
            AuthMode::Bearer => {
                panel = panel.child(line(
                    "Token",
                    field(id("token"), &form.token.state, window, cx)
                        .font_family(font::MONO)
                        .into_any_element(),
                ));
            }
            AuthMode::Basic => {
                panel = panel
                    .child(line(
                        "Username",
                        field(id("username"), &form.username.state, window, cx).into_any_element(),
                    ))
                    .child(line(
                        "Password",
                        field(id("password"), &form.password.state, window, cx).into_any_element(),
                    ));
            }
            AuthMode::ApiKey => {
                let placement = form.placement;
                let mut choice = div()
                    .flex()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded(px(radius::MD))
                    .border_1()
                    .border_color(p.border_subtle.h());
                for (name, option) in [
                    ("Header", ApiKeyPlacement::Header),
                    ("Query parameter", ApiKeyPlacement::Query),
                ] {
                    choice =
                        choice.child(segment(id(name), name, placement == option, cx).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.set_auth(slot, |form| form.placement = option, window, cx)
                            }),
                        ));
                }
                panel = panel
                    .child(line(
                        "Name",
                        field(id("key"), &form.key.state, window, cx).into_any_element(),
                    ))
                    .child(line(
                        "Value",
                        field(id("value"), &form.value.state, window, cx)
                            .font_family(font::MONO)
                            .into_any_element(),
                    ))
                    .child(line("Send in", div().flex().child(choice).into_any_element()));
            }
        }
        if !matches!(mode, AuthMode::Inherit | AuthMode::None) {
            panel = panel.child(
                div().flex().gap(px(6.0)).text_size(px(text::XS)).text_color(p.text_muted.h()).child(icon(IconName::Lock).size(px(12.0))).child(
                    "What you type here is saved in the request file. Keep real credentials out of the repository with {{secret:name}}.",
                ),
            );
        }
        panel.into_any_element()
    }

    fn set_auth(
        &mut self,
        slot: AuthSlot,
        change: impl FnOnce(&mut AuthForm),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = self.auth_form_mut(slot) {
            change(form);
        }
        match slot {
            AuthSlot::Tab(key) => self.input_changed(crate::tab::Owner::Request(key), window, cx),
            AuthSlot::Modal => cx.notify(),
        }
    }

    /// A key/value table. `described` adds the description column.
    pub fn render_table(
        &self,
        table: &KvTable,
        which: TableRef,
        described: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = pal(cx);
        let owner = table.owner;
        let multipart = matches!(which, TableRef::Tab(_, TableKind::Multipart));
        let bulk = table.bulk.is_some();
        let head_cell = |name: &'static str| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(8.0))
                .text_size(px(text::XS))
                .text_color(p.text_muted.h())
                .child(name)
        };
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(26.0))
            .border_b_1()
            .border_color(p.border_subtle.h())
            .bg(p.bg_secondary.h())
            .child(div().flex_none().w(px(46.0)))
            .child(head_cell(table.key_label))
            .child(div().flex_none().w(px(1.0)))
            .child(head_cell(table.value_label).flex_grow(1.0))
            .when(described && !bulk, |d| {
                d.child(head_cell(if multipart { "Content type" } else { "Description" }))
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(if multipart { 88.0 } else { 62.0 }))
                    .justify_end()
                    .pr(px(4.0))
                    .child(
                        div()
                            .id(eid("bulk", which, 0))
                            .px(px(6.0))
                            .h(px(18.0))
                            .flex()
                            .items_center()
                            .rounded(px(radius::SM))
                            .text_size(px(text::XS))
                            .text_color(if bulk { p.accent.h() } else { p.text_muted.h() })
                            .cursor_pointer()
                            .hover(|s| s.bg(p.bg_hover.h()).text_color(p.text_primary.h()))
                            .tooltip(tip(if bulk {
                                "Back to the table"
                            } else {
                                "Edit as text, one \u{201c}key: value\u{201d} per line"
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(table) = this.table_mut(which) {
                                    // Leaving the table drops per-row descriptions the text form cannot hold.
                                    table.toggle_bulk(window, cx);
                                }
                                this.input_changed(owner, window, cx);
                            }))
                            .child(if bulk { "Table" } else { "Bulk edit" }),
                    ),
            );

        let mut frame = div()
            .flex()
            .flex_col()
            .rounded(px(radius::MD))
            .border_1()
            .border_color(p.border_subtle.h())
            .overflow_hidden()
            .child(header);

        if let Some(bulk_editor) = &table.bulk {
            frame = frame.child(div().h(px(180.0)).child(code_editor(
                eid("bulk-editor", which, 0),
                &bulk_editor.state,
                cx,
            )));
            return frame.into_any_element();
        }

        let last = table.rows.len().saturating_sub(1);
        for (position, row) in table.rows.iter().enumerate() {
            let id = row.id;
            let blank = position == last;
            let enabled = row.enabled;
            let is_file = row.is_file;
            let ink = if enabled { p.text_primary.h() } else { p.text_muted.h() };
            let cell = |prefix: &str,
                        state: &gpui::Entity<gpui_base::input::InputState>,
                        mono: bool,
                        cx: &mut Context<Self>| {
                div().flex_1().min_w_0().h_full().px(px(8.0)).child(
                    bare_field(eid(prefix, which, id), state, cx)
                        .text_color(ink)
                        .when(mono, |f| f.font_family(font::MONO)),
                )
            };
            frame = frame.child(
                div()
                    .id(eid("row", which, id))
                    .group("kv-row")
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(28.0))
                    .when(position < last, |d| d.border_b_1().border_color(p.border_subtle.h()))
                    .drag_over::<Dragged>(move |style, dragged, _, _| {
                        if matches!(dragged, Dragged::Row { table, .. } if *table == which) {
                            style.bg(p.accent.a(0.14))
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                        if let Dragged::Row { table: source, id: moved } = dragged
                            && *source == which
                        {
                            if let Some(table) = this.table_mut(which) {
                                table.move_row(*moved, id);
                                table.ensure_blank(window, cx);
                            }
                            this.input_changed(owner, window, cx);
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .w(px(46.0))
                            .h_full()
                            .child(
                                div()
                                    .id(eid("grip", which, id))
                                    .flex()
                                    .flex_none()
                                    .items_center()
                                    .justify_center()
                                    .w(px(20.0))
                                    .h_full()
                                    .text_color(p.text_muted.h())
                                    .when(!blank, |d| {
                                        d.cursor_grab()
                                            .child(
                                                div()
                                                    .invisible()
                                                    .group_hover("kv-row", |s| s.visible())
                                                    .child(relay_ui::icon_sized(
                                                        IconName::GripVertical,
                                                        12.0,
                                                    )),
                                            )
                                            .on_drag(
                                                Dragged::Row { table: which, id },
                                                |_, _, _, cx| {
                                                    cx.new(|_| DragChip("Move row".into()))
                                                },
                                            )
                                    }),
                            )
                            .when(!blank, |d| {
                                d.child(checkbox(eid("enabled", which, id), enabled, cx).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        if let Some(row) = this.table_mut(which).and_then(|table| {
                                            table.rows.iter_mut().find(|row| row.id == id)
                                        }) {
                                            row.enabled = !row.enabled;
                                        }
                                        this.input_changed(owner, window, cx);
                                    }),
                                ))
                            }),
                    )
                    .child(cell("key", &row.key.state, true, cx))
                    .child(div().flex_none().w(px(1.0)).h_full().bg(p.border_subtle.h()))
                    .child(cell("value", &row.value.state, true, cx).flex_grow(1.0))
                    .when(described, |d| {
                        d.child(div().flex_none().w(px(1.0)).h_full().bg(p.border_subtle.h()))
                            .child(cell("description", &row.description.state, false, cx))
                    })
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_end()
                            .gap(px(2.0))
                            .w(px(if multipart { 88.0 } else { 62.0 }))
                            .pr(px(4.0))
                            .when(multipart && !blank, |d| {
                                d.child(
                                    div()
                                        .id(eid("file", which, id))
                                        .flex()
                                        .items_center()
                                        .h(px(18.0))
                                        .px(px(5.0))
                                        .rounded(px(radius::SM))
                                        .text_size(px(text::XS))
                                        .cursor_pointer()
                                        .text_color(if is_file {
                                            p.accent.h()
                                        } else {
                                            p.text_muted.h()
                                        })
                                        .hover(|s| s.bg(p.bg_hover.h()))
                                        .tooltip(tip(if is_file {
                                            "Sent as a file. Click to choose another"
                                        } else {
                                            "Send a file instead of text"
                                        }))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let TableRef::Tab(key, _) = which {
                                                this.choose_file(
                                                    FileTarget::Multipart(key, id),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }))
                                        .child(if is_file { "File" } else { "Text" }),
                                )
                            })
                            .when(!blank, |d| {
                                d.child(
                                    icon_button(eid("remove", which, id), IconName::X, cx)
                                        .size(px(20.0))
                                        .invisible()
                                        .group_hover("kv-row", |s| s.visible())
                                        .tooltip(tip("Remove row"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if let Some(table) = this.table_mut(which) {
                                                table.remove(id, window, cx);
                                            }
                                            this.input_changed(owner, window, cx);
                                        })),
                                )
                            }),
                    ),
            );
        }
        frame.into_any_element()
    }

    pub fn choose_file(&mut self, target: FileTarget, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let path = path.display().to_string();
            let _ = this.update_in(cx, |this, window, cx| match target {
                FileTarget::Binary(key) => {
                    if let Some(tab) = this.tab_by_key(key) {
                        tab.binary.set(&path, window, cx);
                    }
                    this.input_changed(crate::tab::Owner::Request(key), window, cx);
                }
                FileTarget::Multipart(key, row) => {
                    if let Some(row) = this
                        .tab_by_key(key)
                        .and_then(|tab| tab.multipart.rows.iter_mut().find(|r| r.id == row))
                    {
                        row.is_file = true;
                        row.value.set(&path, window, cx);
                    }
                    this.input_changed(crate::tab::Owner::Request(key), window, cx);
                }
            });
        })
        .detach();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileTarget {
    Binary(u64),
    Multipart(u64, u64),
}
