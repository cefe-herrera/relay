use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, AnyView, App, Div, ElementId, Entity, Focusable as _,
    Hsla, MouseButton, ScrollHandle, SharedString, Stateful, Transformation, Window, div,
    percentage, px,
};
use gpui_base::input::{Editor, EditorState, Input, InputBase, InputState};
use relay_theme::{Color, font, layout, radius, text};

use crate::icons::{IconName, icon, icon_sized};
use crate::theme::{ColorExt, pal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one action a surface is for.
    Primary,
    Secondary,
    /// No frame until hovered.
    Ghost,
    Danger,
}

/// A text button. Add children and `on_click`.
pub fn button(id: impl Into<ElementId>, kind: ButtonKind, cx: &App) -> Stateful<Div> {
    let p = pal(cx);
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(layout::CONTROL))
        .px(px(10.0))
        .rounded(px(radius::MD))
        .text_size(px(text::SM))
        .cursor_pointer();
    match kind {
        ButtonKind::Primary => base
            .bg(p.accent.h())
            .text_color(p.accent_foreground.h())
            .font_weight(gpui::FontWeight::MEDIUM)
            .hover(|s| s.bg(p.accent_hover.h()))
            .active(|s| s.bg(p.accent.h())),
        ButtonKind::Secondary => base
            .border_1()
            .border_color(p.border_default.h())
            .text_color(p.text_primary.h())
            .hover(|s| s.bg(p.bg_hover.h()))
            .active(|s| s.bg(p.bg_selected.h())),
        ButtonKind::Ghost => base
            .text_color(p.text_secondary.h())
            .hover(|s| s.bg(p.bg_hover.h()).text_color(p.text_primary.h()))
            .active(|s| s.bg(p.bg_selected.h())),
        ButtonKind::Danger => base
            .border_1()
            .border_color(p.error.a(0.5))
            .text_color(p.error.h())
            .hover(|s| s.bg(p.error.a(0.12)))
            .active(|s| s.bg(p.error.a(0.2))),
    }
}

/// A square icon button, 24px. Give it a tooltip: an icon alone names nothing.
pub fn icon_button(id: impl Into<ElementId>, name: IconName, cx: &App) -> Stateful<Div> {
    let p = pal(cx);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.0))
        .rounded(px(radius::MD))
        .text_color(p.text_secondary.h())
        .cursor_pointer()
        .hover(|s| s.bg(p.bg_hover.h()).text_color(p.text_primary.h()))
        .active(|s| s.bg(p.bg_selected.h()))
        .child(icon(name))
}

/// Dims a control and marks it as not actionable. The caller leaves its
/// `on_click` out.
pub fn disabled<E: Styled>(element: E) -> E {
    element.opacity(0.45).cursor_default()
}

fn focus_input<M: gpui_base::input::InputModeKind + 'static>(
    state: &Entity<gpui_base::input::InputBaseState<M>>,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, window, cx| state.update(cx, |state, cx| state.focus(window, cx))
}

/// A framed single-line text field.
pub fn field(
    id: impl Into<ElementId>,
    state: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> InputBase {
    let p = pal(cx);
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    InputBase::new(id)
        .flex()
        .items_center()
        .h(px(layout::CONTROL))
        .px(px(8.0))
        .rounded(px(radius::MD))
        .border_1()
        .border_color(p.border_default.h())
        .bg(p.bg_primary.h())
        .text_size(px(text::SM))
        .text_color(p.text_primary.h())
        .focused(focused)
        .styles(|s| s.focused(|st| st.border_color(p.accent.h())))
        .on_mouse_down(MouseButton::Left, focus_input(state))
        .child(div().flex_1().min_w_0().child(Input::new(state)))
}

/// A single-line field with no frame of its own, for table cells and bars
/// that draw the frame themselves.
pub fn bare_field(id: impl Into<ElementId>, state: &Entity<InputState>, cx: &App) -> InputBase {
    let p = pal(cx);
    InputBase::new(id)
        .flex()
        .items_center()
        .h_full()
        .w_full()
        .min_w_0()
        .text_size(px(text::SM))
        .text_color(p.text_primary.h())
        .on_mouse_down(MouseButton::Left, focus_input(state))
        .child(div().flex_1().min_w_0().child(Input::new(state)))
}

/// A code editor that fills its container.
pub fn code_editor(id: impl Into<ElementId>, state: &Entity<EditorState>, cx: &App) -> InputBase {
    let p = pal(cx);
    InputBase::new(id)
        .flex()
        .items_start()
        .w_full()
        .h_full()
        .min_h_0()
        .font_family(font::MONO)
        .text_size(px(text::SM))
        .line_height(px(text::CODE_LINE))
        .text_color(p.text_primary.h())
        .on_mouse_down(MouseButton::Left, focus_input(state))
        .child(Editor::new(state))
}

/// A 14px checkbox. Add `on_click`.
pub fn checkbox(id: impl Into<ElementId>, checked: bool, cx: &App) -> Stateful<Div> {
    let p = pal(cx);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(14.0))
        .rounded(px(radius::SM))
        .border_1()
        .cursor_pointer()
        .map(|d| {
            if checked {
                d.bg(p.accent.h())
                    .border_color(p.accent.h())
                    .text_color(p.accent_foreground.h())
                    .child(icon_sized(IconName::Check, 10.0))
            } else {
                d.border_color(p.border_default.h()).hover(|s| s.border_color(p.text_muted.h()))
            }
        })
}

/// A small colored label: an HTTP method, a status, a scope.
pub fn badge(label: impl Into<SharedString>, color: Color) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(16.0))
        .px(px(5.0))
        .rounded(px(radius::SM))
        .bg(color.a(0.14))
        .text_color(color.h())
        .text_size(px(text::XS))
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(label.into())
}

/// An HTTP method as fixed-width colored text, for lists.
pub fn method_label(method: &str, cx: &App) -> Div {
    let theme = crate::theme::active_theme(cx);
    let color = relay_theme::method_color(theme, method);
    let short = match method {
        "DELETE" => "DEL",
        "OPTIONS" => "OPT",
        "PATCH" => "PATCH",
        other => other,
    };
    let shown: String = short.chars().take(5).collect();
    div()
        .flex_none()
        .w(px(36.0))
        .font_family(font::MONO)
        .text_size(px(10.0))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color.h())
        .child(shown)
}

/// A keyboard shortcut hint such as `Ctrl+Enter`.
pub fn kbd(keys: impl Into<SharedString>, cx: &App) -> Div {
    let p = pal(cx);
    div()
        .flex_none()
        .font_family(font::MONO)
        .text_size(px(10.0))
        .text_color(p.text_muted.h())
        .child(keys.into())
}

/// One tab of an in-panel tab strip (Params, Headers, ...). Add `on_click`.
pub fn strip_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    count: Option<usize>,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let p = pal(cx);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.0))
        .h_full()
        .px(px(9.0))
        .text_size(px(text::SM))
        .cursor_pointer()
        .border_b_2()
        .map(|d| {
            if selected {
                d.border_color(p.accent.h()).text_color(p.text_primary.h())
            } else {
                d.border_color(gpui::transparent_black())
                    .text_color(p.text_secondary.h())
                    .hover(|s| s.text_color(p.text_primary.h()))
            }
        })
        .child(label.into())
        .when_some(count.filter(|c| *c > 0), |d, count| {
            d.child(div().text_size(px(10.0)).text_color(p.accent.h()).child(count.to_string()))
        })
}

/// A choice in a segmented control. Add `on_click`.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let p = pal(cx);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(layout::CONTROL_SM))
        .px(px(8.0))
        .rounded(px(radius::SM))
        .text_size(px(text::SM))
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(p.bg_selected.h()).text_color(p.text_primary.h())
            } else {
                d.text_color(p.text_secondary.h())
                    .hover(|s| s.bg(p.bg_hover.h()).text_color(p.text_primary.h()))
            }
        })
        .child(label.into())
}

/// One entry of a menu.
#[derive(Clone, Default)]
pub struct MenuEntry {
    pub label: SharedString,
    pub icon: Option<IconName>,
    pub hint: Option<SharedString>,
    /// Tints the label, e.g. with a method color.
    pub color: Option<Color>,
    pub checked: Option<bool>,
    pub danger: bool,
    pub disabled: bool,
    pub separator: bool,
}

impl MenuEntry {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), ..Default::default() }
    }

    pub fn separator() -> Self {
        Self { separator: true, ..Default::default() }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The frame every floating surface shares: menus, popovers, palettes.
pub fn popup_frame(cx: &App) -> Div {
    let p = pal(cx);
    div()
        .bg(p.bg_elevated.h())
        .border_1()
        .border_color(p.border_default.h())
        .rounded(px(radius::LG))
        .text_size(px(text::SM))
        .text_color(p.text_primary.h())
        .occlude()
}

/// A menu. `on_pick` receives the index of the chosen entry.
pub fn menu_panel(
    id: impl Into<SharedString>,
    entries: &[MenuEntry],
    min_width: f32,
    on_pick: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let p = pal(cx);
    let id: SharedString = id.into();
    let has_marks = entries.iter().any(|e| e.checked.is_some() || e.icon.is_some());
    let mut panel =
        popup_frame(cx).flex().flex_col().min_w(px(min_width)).max_w(px(420.0)).py(px(4.0));
    for (index, entry) in entries.iter().enumerate() {
        if entry.separator {
            panel = panel.child(div().h(px(1.0)).my(px(4.0)).bg(p.border_subtle.h()));
            continue;
        }
        let ink = if entry.danger { p.error } else { entry.color.unwrap_or(p.text_primary) };
        let on_pick = on_pick.clone();
        let row = div()
            .id((id.clone(), index))
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(layout::ROW))
            .mx(px(4.0))
            .px(px(8.0))
            .rounded(px(radius::SM))
            .text_color(ink.h())
            .when(has_marks, |d| {
                d.child(div().flex().flex_none().items_center().justify_center().w(px(14.0)).map(
                    |slot| {
                        match (entry.checked, entry.icon) {
                            (Some(true), _) => {
                                slot.text_color(p.accent.h()).child(icon(IconName::Check))
                            }
                            (Some(false), _) => slot,
                            (None, Some(name)) => slot
                                .text_color(if entry.danger {
                                    p.error.h()
                                } else {
                                    p.text_secondary.h()
                                })
                                .child(icon(name)),
                            (None, None) => slot,
                        }
                    },
                ))
            })
            .child(div().flex_1().min_w_0().truncate().child(entry.label.clone()))
            .when_some(entry.hint.clone(), |d, hint| d.child(kbd(hint, cx)))
            .map(|d| {
                if entry.disabled {
                    d.opacity(0.45)
                } else {
                    d.cursor_pointer()
                        .hover(|s| s.bg(p.bg_hover.h()))
                        .on_click(move |_, window, cx| on_pick(index, window, cx))
                }
            });
        panel = panel.child(row);
    }
    panel
}

struct Tip {
    label: SharedString,
    keys: Option<SharedString>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = pal(cx);
        div().pt(px(6.0)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(7.0))
                .h(px(22.0))
                .rounded(px(radius::MD))
                .bg(p.bg_elevated.h())
                .border_1()
                .border_color(p.border_default.h())
                .font_family(font::UI)
                .text_size(px(text::XS))
                .text_color(p.text_primary.h())
                .child(self.label.clone())
                .when_some(self.keys.clone(), |d, keys| d.child(kbd(keys, cx))),
        )
    }
}

/// A tooltip builder for `.tooltip(...)`.
pub fn tip(label: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label: SharedString = label.into();
    move |_, cx| cx.new(|_| Tip { label: label.clone(), keys: None }).into()
}

/// A tooltip that also shows the shortcut.
pub fn tip_keys(
    label: impl Into<SharedString>,
    keys: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label: SharedString = label.into();
    let keys: SharedString = keys.into();
    move |_, cx| cx.new(|_| Tip { label: label.clone(), keys: Some(keys.clone()) }).into()
}

/// A spinning progress mark.
pub fn spinner(id: impl Into<ElementId>, color: Hsla) -> impl IntoElement {
    icon(IconName::Loader).text_color(color).with_animation(
        id,
        Animation::new(Duration::from_millis(900)).repeat(),
        |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
    )
}

/// What a surface shows when it has nothing to show: what belongs here and
/// how to get it.
pub fn empty_state(
    icon_name: IconName,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let p = pal(cx);
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .size_full()
        .gap(px(6.0))
        .p(px(16.0))
        .child(div().text_color(p.text_muted.h()).child(icon_sized(icon_name, 20.0)))
        .child(
            div()
                .mt(px(4.0))
                .text_size(px(text::MD))
                .text_color(p.text_secondary.h())
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(320.0))
                .text_size(px(text::SM))
                .text_color(p.text_muted.h())
                .text_center()
                .child(hint.into()),
        )
}

/// A thin position indicator for a scrolled container. Place it inside a
/// `relative()` parent of the scroll area.
pub fn scroll_thumb(handle: &ScrollHandle, cx: &App) -> Option<AnyElement> {
    let p = pal(cx);
    let viewport = f32::from(handle.bounds().size.height);
    let hidden = f32::from(handle.max_offset().y);
    if viewport <= 0.0 || hidden <= 1.0 {
        return None;
    }
    let content = viewport + hidden;
    let thumb = (viewport * viewport / content).max(24.0);
    let scrolled = (-f32::from(handle.offset().y)).clamp(0.0, hidden);
    let top = (viewport - thumb) * (scrolled / hidden);
    Some(
        div()
            .absolute()
            .top(px(top))
            .right(px(2.0))
            .w(px(4.0))
            .h(px(thumb))
            .rounded(px(2.0))
            .bg(p.text_muted.a(0.35))
            .into_any_element(),
    )
}

/// A 1px rule.
pub fn rule_h(cx: &App) -> Div {
    div().flex_none().h(px(1.0)).w_full().bg(pal(cx).border_subtle.h())
}

pub fn rule_v(cx: &App) -> Div {
    div().flex_none().w(px(1.0)).h_full().bg(pal(cx).border_subtle.h())
}

/// A field label.
pub fn label(text_value: impl Into<SharedString>, cx: &App) -> Div {
    div().text_size(px(text::SM)).text_color(pal(cx).text_secondary.h()).child(text_value.into())
}
