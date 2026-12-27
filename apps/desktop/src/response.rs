//! The response viewer: what a response is turned into for display, and the
//! panel that displays it.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ImageFormat, MouseButton, SharedString, Window, div, img, px, uniform_list,
};
use relay_core::domain::{
    ExecutionErrorKind, ExecutionMetrics, ExecutionState, HistoryEntry, ResolvedBody,
    ResolvedRequest, Response, ResponseBody,
};
use relay_ui::{
    ButtonKind, ColorExt, IconName, MenuEntry, badge, button, empty_state, font, icon, icon_button,
    kbd, layout, pal, scroll_thumb, segment, spinner, strip_tab, text, tip,
};

use crate::app::{RelayApp, ToastKind, act};
use crate::highlight::Token;
use crate::tab::{BodyView, ResponseTab};

/// Text shown in the viewer is cut here; the full body stays downloadable.
pub const MAX_VIEW_BYTES: usize = 4 * 1024 * 1024;
/// Children of one JSON container listed before a "more" row.
const MAX_TREE_CHILDREN: usize = 2000;

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

pub fn format_duration(ms: f64) -> String {
    if ms < 1.0 {
        format!("{ms:.2} ms")
    } else if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else if ms < 60_000.0 {
        format!("{:.2} s", ms / 1000.0)
    } else {
        format!("{:.0} m {:.0} s", (ms / 60_000.0).floor(), (ms % 60_000.0) / 1000.0)
    }
}

/// `HH:MM:SS` in the system time zone for a Unix time in seconds.
pub fn clock_time(seconds: i64) -> String {
    match jiff::Timestamp::from_second(seconds) {
        Ok(timestamp) => timestamp
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .strftime("%H:%M:%S")
            .to_string(),
        Err(_) => String::new(),
    }
}

/// `Mon 12 14:03` for history rows.
pub fn short_date(ms: i64) -> String {
    match jiff::Timestamp::from_millisecond(ms) {
        Ok(timestamp) => timestamp
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .strftime("%b %d %H:%M")
            .to_string(),
        Err(_) => String::new(),
    }
}

/// The request as it went out, secrets masked.
pub fn sent_text(request: &ResolvedRequest) -> String {
    let mut out = format!("{} {}\n", request.method, request.url);
    for (name, value) in &request.headers {
        out.push_str(&format!("{name}: {value}\n"));
    }
    match &request.body {
        ResolvedBody::None => {}
        ResolvedBody::Bytes(bytes) => match std::str::from_utf8(bytes) {
            Ok(body) if body.len() <= 64 * 1024 => out.push_str(&format!("\n{body}\n")),
            Ok(body) => out.push_str(&format!("\n[{} of text]\n", format_bytes(body.len() as u64))),
            Err(_) => {
                out.push_str(&format!("\n[{} of binary data]\n", format_bytes(bytes.len() as u64)))
            }
        },
        ResolvedBody::Form(fields) => {
            let body: Vec<String> =
                fields.iter().map(|(key, value)| format!("{key}={value}")).collect();
            out.push_str(&format!("\n{}\n", body.join("&")));
        }
        ResolvedBody::Multipart(parts) => {
            out.push_str(&format!("\n[multipart form with {} parts]\n", parts.len()));
        }
        ResolvedBody::File(path) => out.push_str(&format!("\n[file {}]\n", path.display())),
    }
    request.redact(&out)
}

/// A response rebuilt from what the history kept of it.
pub fn response_from_history(entry: &HistoryEntry) -> Option<Response> {
    let status = entry.status?;
    let body = entry.response_preview.clone().unwrap_or_default();
    Some(Response {
        status,
        status_text: String::new(),
        http_version: String::new(),
        headers: entry.response_headers.clone(),
        body: if body.is_empty() {
            ResponseBody::Empty
        } else {
            ResponseBody::InMemory(bytes::Bytes::from(body))
        },
        cookies: Vec::new(),
        final_url: entry.url.clone(),
        remote_addr: None,
        redirects: Vec::new(),
        metrics: entry.metrics.clone(),
        timeline: Vec::new(),
    })
}

/// A response prepared for display. Built off the UI thread.
pub struct ViewData {
    /// The body as text, cut at [`MAX_VIEW_BYTES`]; `None` when it is binary.
    pub text: Option<String>,
    pub pretty: Option<String>,
    pub json: Option<serde_json::Value>,
    pub language: &'static str,
    pub clipped: bool,
    pub image: Option<Arc<gpui::Image>>,
    /// Status line, headers and body, for the Raw tab.
    pub raw: String,
}

fn clip(text: String) -> (String, bool) {
    if text.len() <= MAX_VIEW_BYTES {
        return (text, false);
    }
    let mut end = MAX_VIEW_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_string(), true)
}

impl ViewData {
    pub fn build(response: &Response) -> Self {
        let content_type = response.content_type().unwrap_or_default().to_ascii_lowercase();
        let image_format = match content_type.as_str() {
            "image/png" => Some(ImageFormat::Png),
            "image/jpeg" | "image/jpg" => Some(ImageFormat::Jpeg),
            "image/gif" => Some(ImageFormat::Gif),
            "image/webp" => Some(ImageFormat::Webp),
            "image/bmp" => Some(ImageFormat::Bmp),
            _ => None,
        };
        let image = image_format
            .filter(|_| !response.body.is_partial() && !response.body.bytes().is_empty())
            .map(|format| {
                Arc::new(gpui::Image::from_bytes(format, response.body.bytes().to_vec()))
            });
        let full = if image.is_some() { None } else { response.text() };
        let json: Option<serde_json::Value> = full
            .as_deref()
            .filter(|text| {
                let looks = text.trim_start().starts_with(['{', '[']);
                !response.body.is_partial() && (response.is_json() || looks)
            })
            .and_then(|text| serde_json::from_str(text).ok());
        let pretty = json.as_ref().and_then(|value| serde_json::to_string_pretty(value).ok());
        let language = if json.is_some() {
            "json"
        } else if content_type.contains("html") {
            "html"
        } else if content_type.contains("xml") {
            "xml"
        } else if content_type.contains("javascript") {
            "javascript"
        } else {
            "text"
        };
        let (text, text_clipped) = match full {
            Some(text) => {
                let (text, clipped) = clip(text);
                (Some(text), clipped)
            }
            None => (None, false),
        };
        let (pretty, pretty_clipped) = match pretty {
            Some(pretty) => {
                let (pretty, clipped) = clip(pretty);
                (Some(pretty), clipped)
            }
            None => (None, false),
        };
        let mut raw =
            format!("{} {} {}\n", response.http_version, response.status, response.status_text);
        for (name, value) in &response.headers {
            raw.push_str(&format!("{name}: {value}\n"));
        }
        raw.push('\n');
        match &text {
            Some(text) => raw.push_str(
                &text[..text.len().min(512 * 1024).min(floor_boundary(text, 512 * 1024))],
            ),
            None => {
                raw.push_str(&format!("[{} of binary data]", format_bytes(response.body.size())))
            }
        }
        Self {
            text,
            pretty,
            json,
            language,
            clipped: text_clipped || pretty_clipped || response.body.is_partial(),
            image,
            raw,
        }
    }
}

fn floor_boundary(text: &str, at: usize) -> usize {
    let mut end = at.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

#[derive(Clone, Debug, PartialEq)]
pub enum TreeValue {
    /// An expanded container: its opening bracket and child count.
    Open(char, usize),
    /// A collapsed container, summarized.
    Closed(String),
    Scalar(String, Token),
    /// Children left out of a very large container.
    More(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeRow {
    pub depth: usize,
    /// JSONPath of the node.
    pub path: String,
    pub key: Option<String>,
    pub value: TreeValue,
    pub expandable: bool,
}

fn child_path(parent: &str, key: &str) -> String {
    let plain = !key.is_empty()
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !key.starts_with(|c: char| c.is_ascii_digit());
    if plain {
        format!("{parent}.{key}")
    } else {
        format!("{parent}[{}]", serde_json::Value::from(key))
    }
}

fn push_rows(
    value: &serde_json::Value,
    key: Option<String>,
    path: String,
    depth: usize,
    expanded: &HashSet<String>,
    rows: &mut Vec<TreeRow>,
) {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let open = expanded.contains(&path) && !map.is_empty();
            if !open {
                let summary = if map.is_empty() {
                    "{}".to_string()
                } else {
                    format!("{{ {} }}", count_label(map.len(), "key"))
                };
                rows.push(TreeRow {
                    depth,
                    path,
                    key,
                    value: TreeValue::Closed(summary),
                    expandable: !map.is_empty(),
                });
                return;
            }
            rows.push(TreeRow {
                depth,
                path: path.clone(),
                key,
                value: TreeValue::Open('{', map.len()),
                expandable: true,
            });
            for (index, (name, child)) in map.iter().enumerate() {
                if index == MAX_TREE_CHILDREN {
                    rows.push(TreeRow {
                        depth: depth + 1,
                        path: path.clone(),
                        key: None,
                        value: TreeValue::More(map.len() - index),
                        expandable: false,
                    });
                    break;
                }
                push_rows(
                    child,
                    Some(name.clone()),
                    child_path(&path, name),
                    depth + 1,
                    expanded,
                    rows,
                );
            }
        }
        Value::Array(items) => {
            let open = expanded.contains(&path) && !items.is_empty();
            if !open {
                let summary = if items.is_empty() {
                    "[]".to_string()
                } else {
                    format!("[ {} ]", count_label(items.len(), "item"))
                };
                rows.push(TreeRow {
                    depth,
                    path,
                    key,
                    value: TreeValue::Closed(summary),
                    expandable: !items.is_empty(),
                });
                return;
            }
            rows.push(TreeRow {
                depth,
                path: path.clone(),
                key,
                value: TreeValue::Open('[', items.len()),
                expandable: true,
            });
            for (index, child) in items.iter().enumerate() {
                if index == MAX_TREE_CHILDREN {
                    rows.push(TreeRow {
                        depth: depth + 1,
                        path: path.clone(),
                        key: None,
                        value: TreeValue::More(items.len() - index),
                        expandable: false,
                    });
                    break;
                }
                push_rows(
                    child,
                    Some(index.to_string()),
                    format!("{path}[{index}]"),
                    depth + 1,
                    expanded,
                    rows,
                );
            }
        }
        Value::String(text) => {
            let shown: String = text.chars().take(400).collect();
            let quoted = serde_json::Value::from(shown).to_string();
            rows.push(TreeRow {
                depth,
                path,
                key,
                value: TreeValue::Scalar(quoted, Token::String),
                expandable: false,
            });
        }
        Value::Number(number) => rows.push(TreeRow {
            depth,
            path,
            key,
            value: TreeValue::Scalar(number.to_string(), Token::Number),
            expandable: false,
        }),
        Value::Bool(flag) => rows.push(TreeRow {
            depth,
            path,
            key,
            value: TreeValue::Scalar(flag.to_string(), Token::Keyword),
            expandable: false,
        }),
        Value::Null => rows.push(TreeRow {
            depth,
            path,
            key,
            value: TreeValue::Scalar("null".into(), Token::Keyword),
            expandable: false,
        }),
    }
}

fn count_label(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// The visible rows of a JSON document given which paths are expanded.
pub fn tree_rows(value: &serde_json::Value, expanded: &HashSet<String>) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    push_rows(value, None, "$".to_string(), 0, expanded, &mut rows);
    rows
}

/// The value at a path produced by [`tree_rows`].
pub fn value_at<'a>(root: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    let mut current = root;
    let mut rest = path.strip_prefix('$')?;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            current = current.get(&after[..end])?;
            rest = &after[end..];
        } else if let Some(after) = rest.strip_prefix('[') {
            if after.starts_with('"') {
                // A quoted key: find the closing quote, honoring escapes.
                let mut end = 1;
                let bytes = after.as_bytes();
                while end < bytes.len() && bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                let key: String = serde_json::from_str(after.get(..=end)?).ok()?;
                current = current.get(&key)?;
                rest = after.get(end + 1..)?.strip_prefix(']')?;
            } else {
                let end = after.find(']')?;
                current = current.get(after[..end].parse::<usize>().ok()?)?;
                rest = &after[end + 1..];
            }
        } else {
            return None;
        }
    }
    Some(current)
}

fn error_title(kind: ExecutionErrorKind) -> &'static str {
    match kind {
        ExecutionErrorKind::InvalidRequest => "The request is not valid",
        ExecutionErrorKind::UnresolvedVariable => "A variable has no value",
        ExecutionErrorKind::Dns => "The host name did not resolve",
        ExecutionErrorKind::Connect => "Could not connect",
        ExecutionErrorKind::Tls => "The secure connection failed",
        ExecutionErrorKind::Timeout => "The request timed out",
        ExecutionErrorKind::Cancelled => "Request cancelled",
        ExecutionErrorKind::TooManyRedirects => "Too many redirects",
        ExecutionErrorKind::Body => "The response body could not be read",
        ExecutionErrorKind::Io => "A file could not be read or written",
        ExecutionErrorKind::Other => "The request failed",
    }
}

impl RelayApp {
    /// Fills the read-only viewer with what the active tab should show, when
    /// that changed since it was last filled.
    pub fn sync_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let wanted = (tab.run.generation, tab.response_tab, tab.body_view);
        if tab.viewer_shows == Some(wanted) {
            return;
        }
        let Some(data) = tab.run.view_data.clone() else { return };
        let (language, content): (&str, String) = match (tab.response_tab, tab.body_view) {
            (ResponseTab::Raw, _) => {
                let sent = tab.run.sent.clone().unwrap_or_default();
                let separator = if sent.is_empty() { "" } else { "\n" };
                ("http", format!("{sent}{separator}{}", data.raw))
            }
            (ResponseTab::Body, BodyView::Pretty) => match (&data.pretty, &data.text) {
                (Some(pretty), _) => ("json", pretty.clone()),
                (None, Some(text)) => (data.language, text.clone()),
                (None, None) => ("text", String::new()),
            },
            (ResponseTab::Body, BodyView::Raw) => ("text", data.text.clone().unwrap_or_default()),
            _ => return,
        };
        tab.viewer.set_language(language, cx);
        tab.viewer.set(&content, window, cx);
        tab.viewer_shows = Some(wanted);
    }

    pub fn download_response(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(response) = self.tab().and_then(|tab| tab.run.response.clone()) else { return };
        let extension = match response.content_type().unwrap_or_default().as_str() {
            "application/json" => "json",
            "text/html" => "html",
            "application/xml" | "text/xml" => "xml",
            "text/plain" => "txt",
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "application/pdf" => "pdf",
            _ => "bin",
        };
        let directory = dirs_downloads();
        let target = cx.prompt_for_new_path(&directory, Some(&format!("response.{extension}")));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else { return };
            let destination = path.clone();
            let written = cx
                .background_executor()
                .spawn(async move {
                    match &response.body {
                        ResponseBody::Spilled { path: spilled, .. } => {
                            std::fs::copy(spilled, &destination).map(|_| ())
                        }
                        body => std::fs::write(&destination, body.bytes()),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| match written {
                Ok(()) => {
                    this.toast(ToastKind::Success, format!("Saved to {}", path.display()), cx)
                }
                Err(error) => {
                    this.toast(ToastKind::Error, format!("The response was not saved: {error}"), cx)
                }
            });
        })
        .detach();
    }

    pub fn copy_response(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.tab() else { return };
        let Some(data) = &tab.run.view_data else { return };
        let text = match tab.body_view {
            BodyView::Raw => data.text.clone(),
            _ => data.pretty.clone().or_else(|| data.text.clone()),
        };
        match text {
            Some(text) => self.copy(text, "Response body", cx),
            None => self.toast(ToastKind::Info, "The body is binary; use Download instead", cx),
        }
    }

    pub fn render_response(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let Some(tab) = self.tabs.get(self.active) else { return div().into_any_element() };
        let key = tab.key;
        let state = tab.run.state;

        if state.is_active() {
            let elapsed =
                tab.run.started.map(|s| s.elapsed().as_secs_f64() * 1000.0).unwrap_or_default();
            let progress = match (tab.run.received, tab.run.total) {
                (0, _) => "Waiting for the response".to_string(),
                (received, Some(total)) if total > 0 => {
                    format!("{} of {}", format_bytes(received), format_bytes(total))
                }
                (received, _) => format!("{} received", format_bytes(received)),
            };
            // The clock runs while the request does.
            window.request_animation_frame();
            return div()
                .flex()
                .flex_col()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(spinner("run-spinner", p.accent.h()))
                        .child(div().text_size(px(text::MD)).text_color(p.text_primary.h()).child(
                            if state == ExecutionState::Preparing {
                                "Preparing"
                            } else {
                                "Sending"
                            },
                        ))
                        .child(
                            div()
                                .font_family(font::MONO)
                                .text_size(px(text::SM))
                                .text_color(p.text_secondary.h())
                                .child(format_duration(elapsed)),
                        ),
                )
                .child(div().text_size(px(text::SM)).text_color(p.text_muted.h()).child(progress))
                .child(
                    button("cancel-run", ButtonKind::Secondary, cx)
                        .child(icon(IconName::Square))
                        .child("Cancel")
                        .child(kbd("Esc", cx))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_run(cx))),
                )
                .into_any_element();
        }

        if let Some(error) = &tab.run.error {
            let cancelled = error.kind == ExecutionErrorKind::Cancelled;
            let ink = if cancelled { p.text_secondary } else { p.error };
            return div()
                .flex()
                .flex_col()
                .size_full()
                .p(px(16.0))
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_color(ink.h())
                        .child(icon(if cancelled {
                            IconName::Square
                        } else {
                            IconName::CircleAlert
                        }))
                        .child(div().text_size(px(text::LG)).child(error_title(error.kind))),
                )
                .child(
                    div()
                        .text_size(px(text::MD))
                        .text_color(p.text_primary.h())
                        .child(error.message.clone()),
                )
                .when_some(
                    error.detail.clone().filter(|detail| !error.message.contains(detail.as_str())),
                    |d, detail| {
                        d.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(relay_ui::radius::MD))
                                .bg(p.bg_secondary.h())
                                .border_1()
                                .border_color(p.border_subtle.h())
                                .font_family(font::MONO)
                                .text_size(px(text::SM))
                                .text_color(p.text_secondary.h())
                                .child(detail),
                        )
                    },
                )
                .child(
                    div().flex().mt(px(4.0)).child(
                        button("retry-run", ButtonKind::Secondary, cx)
                            .child(icon(IconName::RefreshCw))
                            .child("Send again")
                            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                    ),
                )
                .into_any_element();
        }

        let (Some(response), Some(data)) = (tab.run.response.clone(), tab.run.view_data.clone())
        else {
            return div()
                .size_full()
                .child(
                    empty_state(
                        IconName::Send,
                        "No response yet",
                        "Send the request to see the status, headers and body here.",
                        cx,
                    )
                    .child(div().mt(px(6.0)).child(kbd("Ctrl+Enter", cx))),
                )
                .into_any_element();
        };

        let theme = relay_ui::active_theme(cx);
        let status_color = relay_theme::status_color(theme, response.status);
        let response_tab = tab.response_tab;
        let body_view = tab.body_view;
        let has_tree = data.json.is_some();
        let has_preview = data.image.is_some();
        // Fall back when the chosen view does not apply to this body.
        let body_view = match body_view {
            BodyView::Tree if !has_tree => BodyView::Pretty,
            BodyView::Preview if !has_preview => BodyView::Pretty,
            BodyView::Pretty if has_preview => BodyView::Preview,
            other => other,
        };
        let side_by_side = self.layout.side_by_side;

        let fact = |label: String| {
            div()
                .font_family(font::MONO)
                .text_size(px(text::SM))
                .text_color(p.text_secondary.h())
                .child(label)
        };
        let summary = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .h(px(32.0))
            .px(px(10.0))
            .border_b_1()
            .border_color(p.border_subtle.h())
            .child(badge(
                format!("{} {}", response.status, response.status_text).trim().to_string(),
                status_color,
            ))
            .child(
                fact(format_duration(response.metrics.total_ms))
                    .id("fact-time")
                    .tooltip(tip("Total time")),
            )
            .child(
                fact(format_bytes(response.metrics.body_bytes))
                    .id("fact-size")
                    .tooltip(tip("Body size")),
            )
            .when_some(response.content_type(), |d, content_type| {
                d.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(text::SM))
                        .text_color(p.text_muted.h())
                        .child(content_type),
                )
            })
            .child(div().flex_1())
            .child(
                icon_button("response-copy", IconName::Copy, cx)
                    .tooltip(tip("Copy body"))
                    .on_click(cx.listener(|this, _, _, cx| this.copy_response(cx))),
            )
            .child(
                icon_button("response-download", IconName::Download, cx)
                    .tooltip(tip("Save body to a file"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.download_response(window, cx)),
                    ),
            )
            .child(
                icon_button(
                    "response-layout",
                    if side_by_side { IconName::Rows2 } else { IconName::Columns2 },
                    cx,
                )
                .tooltip(tip(if side_by_side {
                    "Show response below"
                } else {
                    "Show response beside"
                }))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.layout.side_by_side = !this.layout.side_by_side;
                    this.persist_layout();
                    cx.notify();
                })),
            );

        let mut strip = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(30.0))
            .px(px(4.0))
            .border_b_1()
            .border_color(p.border_subtle.h());
        for candidate in ResponseTab::ALL {
            let count = match candidate {
                ResponseTab::Headers => Some(response.headers.len()),
                ResponseTab::Cookies => Some(response.cookies.len()),
                _ => None,
            };
            strip = strip.child(
                strip_tab(
                    ("response-tab", candidate as usize),
                    candidate.label(),
                    count,
                    candidate == response_tab,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(tab) = this.tab_by_key(key) {
                        tab.response_tab = candidate;
                    }
                    cx.notify();
                })),
            );
        }
        strip = strip.child(div().flex_1());
        if response_tab == ResponseTab::Body {
            let mut views = vec![(BodyView::Pretty, "Pretty"), (BodyView::Raw, "Raw")];
            if has_tree {
                views.push((BodyView::Tree, "Tree"));
            }
            if has_preview {
                views = vec![(BodyView::Preview, "Preview")];
            }
            for (view, label) in views {
                strip = strip.child(
                    segment(("body-view", view as usize), label, view == body_view, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Some(tab) = this.tab_by_key(key) {
                                tab.body_view = view;
                            }
                            cx.notify();
                        }),
                    ),
                );
            }
        }

        let content: AnyElement = match response_tab {
            ResponseTab::Body => match body_view {
                BodyView::Preview => match &data.image {
                    Some(image) => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(12.0))
                        .child(img(image.clone()).max_w_full().max_h_full())
                        .into_any_element(),
                    None => div().into_any_element(),
                },
                BodyView::Tree => self.render_json_tree(key, &data, cx),
                _ if data.text.is_none() => empty_state(
                    IconName::File,
                    "Binary response",
                    format!(
                        "{} of data that is not text. Save it to a file to open it.",
                        format_bytes(response.body.size())
                    ),
                    cx,
                )
                .child(
                    div().mt(px(8.0)).child(
                        button("download-binary", ButtonKind::Secondary, cx)
                            .child(icon(IconName::Download))
                            .child("Save to file")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.download_response(window, cx)
                            })),
                    ),
                )
                .into_any_element(),
                _ if response.body.bytes().is_empty() => empty_state(
                    IconName::File,
                    "Empty body",
                    "The server answered without a body.",
                    cx,
                )
                .into_any_element(),
                _ => self.render_viewer(cx),
            },
            ResponseTab::Raw => self.render_viewer(cx),
            ResponseTab::Headers => self.render_pairs(
                "response-headers",
                response
                    .headers
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect(),
                "The response has no headers.",
                cx,
            ),
            ResponseTab::Cookies => self.render_cookies(&response, cx),
            ResponseTab::Timeline => self.render_timeline(&response, cx),
        };

        let clipped = data.clipped && matches!(response_tab, ResponseTab::Body | ResponseTab::Raw);
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(summary)
            .child(strip)
            .when(clipped, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.0))
                        .h(px(24.0))
                        .px(px(10.0))
                        .bg(p.warning.a(0.1))
                        .text_size(px(text::SM))
                        .text_color(p.warning.h())
                        .child(icon(IconName::TriangleAlert))
                        .child(format!(
                            "Showing the first {} of {}. Save the body to a file to get all of it.",
                            format_bytes(MAX_VIEW_BYTES.min(response.body.bytes().len()) as u64),
                            format_bytes(response.body.size())
                        )),
                )
            })
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn render_viewer(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.tab() else { return div().into_any_element() };
        div()
            .size_full()
            .child(relay_ui::code_editor("response-viewer", &tab.viewer.state, cx))
            .into_any_element()
    }

    /// A two-column name/value list; clicking a row copies its value.
    pub fn render_pairs(
        &self,
        id: &'static str,
        pairs: Vec<(String, String)>,
        empty: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = pal(cx);
        if pairs.is_empty() {
            return empty_state(IconName::List, empty, "", cx).into_any_element();
        }
        let mut list = div()
            .id(id)
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.response_scroll);
        for (index, (name, value)) in pairs.into_iter().enumerate() {
            let copied = value.clone();
            let label: SharedString = name.clone().into();
            list = list.child(
                div()
                    .id((id, index))
                    .flex()
                    .flex_none()
                    .items_start()
                    .gap(px(12.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .border_b_1()
                    .border_color(p.border_subtle.h())
                    .font_family(font::MONO)
                    .text_size(px(text::SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(p.bg_hover.h()))
                    .tooltip(tip("Click to copy the value"))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.copy(copied.clone(), &label, cx)),
                    )
                    .child(div().flex_none().w(px(200.0)).text_color(p.syntax_key.h()).child(name))
                    .child(div().flex_1().min_w_0().text_color(p.text_primary.h()).child(value)),
            );
        }
        div()
            .relative()
            .size_full()
            .child(list)
            .children(scroll_thumb(&self.response_scroll, cx))
            .into_any_element()
    }

    fn render_cookies(&self, response: &Response, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        if response.cookies.is_empty() {
            return empty_state(
                IconName::List,
                "No cookies",
                "The response did not set any cookie.",
                cx,
            )
            .into_any_element();
        }
        let cell = |text_value: String, width: f32| {
            div().flex_none().w(px(width)).min_w_0().truncate().child(text_value)
        };
        let mut list = div().id("cookies").flex().flex_col().size_full().overflow_y_scroll();
        list = list.child(
            div()
                .flex()
                .flex_none()
                .gap(px(10.0))
                .px(px(10.0))
                .h(px(layout::ROW))
                .items_center()
                .text_size(px(text::XS))
                .text_color(p.text_muted.h())
                .border_b_1()
                .border_color(p.border_subtle.h())
                .child(cell("Name".into(), 150.0))
                .child(div().flex_1().child("Value"))
                .child(cell("Domain".into(), 140.0))
                .child(cell("Path".into(), 70.0))
                .child(cell("Expires".into(), 150.0))
                .child(cell("Flags".into(), 120.0)),
        );
        for cookie in &response.cookies {
            let mut flags = Vec::new();
            if cookie.secure {
                flags.push("Secure".to_string());
            }
            if cookie.http_only {
                flags.push("HttpOnly".to_string());
            }
            if !cookie.same_site.is_empty() {
                flags.push(cookie.same_site.clone());
            }
            list = list.child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .h(px(layout::ROW))
                    .items_center()
                    .font_family(font::MONO)
                    .text_size(px(text::SM))
                    .border_b_1()
                    .border_color(p.border_subtle.h())
                    .child(cell(cookie.name.clone(), 150.0).text_color(p.syntax_key.h()))
                    .child(div().flex_1().min_w_0().truncate().child(cookie.value.clone()))
                    .child(cell(cookie.domain.clone(), 140.0).text_color(p.text_secondary.h()))
                    .child(cell(cookie.path.clone(), 70.0).text_color(p.text_secondary.h()))
                    .child(cell(cookie.expires.clone(), 150.0).text_color(p.text_secondary.h()))
                    .child(cell(flags.join(" "), 120.0).text_color(p.text_muted.h())),
            );
        }
        list.into_any_element()
    }

    fn render_timeline(&self, response: &Response, cx: &mut Context<Self>) -> AnyElement {
        let p = pal(cx);
        let metrics: &ExecutionMetrics = &response.metrics;
        let fact = |name: &'static str, value: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(div().text_size(px(text::XS)).text_color(p.text_muted.h()).child(name))
                .child(
                    div()
                        .font_family(font::MONO)
                        .text_size(px(text::MD))
                        .text_color(p.text_primary.h())
                        .child(value),
                )
        };
        let mut panel = div()
            .id("timeline")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .p(px(12.0))
            .gap(px(12.0));
        panel = panel.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(24.0))
                .child(fact("Time to headers", format_duration(metrics.time_to_headers_ms)))
                .child(fact("Download", format_duration(metrics.download_ms)))
                .child(fact("Total", format_duration(metrics.total_ms)))
                .child(fact("Headers", format_bytes(metrics.header_bytes)))
                .child(fact("Body", format_bytes(metrics.body_bytes)))
                .when(!response.http_version.is_empty(), |d| {
                    d.child(fact("Protocol", response.http_version.clone()))
                })
                .when_some(response.remote_addr.clone(), |d, addr| {
                    d.child(fact("Remote address", addr))
                }),
        );
        if !response.redirects.is_empty() {
            let mut hops = div().flex().flex_col().gap(px(2.0)).child(
                div()
                    .text_size(px(text::XS))
                    .text_color(p.text_muted.h())
                    .child(count_label(response.redirects.len(), "redirect")),
            );
            for hop in &response.redirects {
                hops = hops.child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .font_family(font::MONO)
                        .text_size(px(text::SM))
                        .child(
                            div().flex_none().text_color(p.info.h()).child(hop.status.to_string()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_color(p.text_secondary.h())
                                .child(format!("{} \u{2192} {}", hop.from, hop.to)),
                        ),
                );
            }
            panel = panel.child(hops);
        }
        if !response.timeline.is_empty() {
            let mut events = div().flex().flex_col();
            for event in &response.timeline {
                events = events.child(
                    div()
                        .flex()
                        .gap(px(12.0))
                        .py(px(3.0))
                        .border_b_1()
                        .border_color(p.border_subtle.h())
                        .text_size(px(text::SM))
                        .child(
                            div()
                                .flex_none()
                                .w(px(80.0))
                                .font_family(font::MONO)
                                .text_color(p.text_muted.h())
                                .child(format!("+{}", format_duration(event.at_ms))),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(170.0))
                                .text_color(p.text_primary.h())
                                .child(event.label.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(font::MONO)
                                .text_color(p.text_secondary.h())
                                .child(event.detail.clone()),
                        ),
                );
            }
            panel = panel.child(events);
        }
        panel.into_any_element()
    }

    fn render_json_tree(
        &self,
        key: u64,
        data: &Arc<ViewData>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = pal(cx);
        let Some(tab) = self.tab() else { return div().into_any_element() };
        let Some(json) = &data.json else { return div().into_any_element() };
        let rows = Rc::new(tree_rows(json, &tab.tree_expanded));
        let data = data.clone();
        let count = rows.len();
        let handle = tab.tree_scroll.clone();
        let list = uniform_list(
            "json-tree",
            count,
            cx.processor(move |_this, range: Range<usize>, _window, cx| {
                let mut items = Vec::with_capacity(range.len());
                for index in range {
                    let row = &rows[index];
                    let path = row.path.clone();
                    let toggle_path = row.path.clone();
                    let expandable = row.expandable;
                    let open = matches!(row.value, TreeValue::Open(..));
                    let (value_text, value_color) = match &row.value {
                        TreeValue::Open(brace, count) => (
                            format!(
                                "{brace}  {}",
                                count_label(*count, if *brace == '{' { "key" } else { "item" })
                            ),
                            p.text_muted,
                        ),
                        TreeValue::Closed(summary) => (summary.clone(), p.text_muted),
                        TreeValue::Scalar(text_value, token) => (
                            text_value.clone(),
                            match token {
                                Token::String => p.syntax_string,
                                Token::Number => p.syntax_number,
                                _ => p.syntax_keyword,
                            },
                        ),
                        TreeValue::More(left) => {
                            (format!("\u{2026} {left} more not listed"), p.text_muted)
                        }
                    };
                    let data = data.clone();
                    items.push(
                        div()
                            .id(("tree-row", index))
                            .flex()
                            .items_center()
                            .h(px(22.0))
                            .pl(px(8.0 + row.depth as f32 * 14.0))
                            .pr(px(8.0))
                            .gap(px(4.0))
                            .font_family(font::MONO)
                            .text_size(px(text::SM))
                            .hover(|s| s.bg(p.bg_hover.h()))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .w(px(12.0))
                                    .text_color(p.text_muted.h())
                                    .when(expandable, |d| {
                                        d.child(relay_ui::icon_sized(
                                            if open {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            },
                                            12.0,
                                        ))
                                    }),
                            )
                            .when_some(row.key.clone(), |d, name| {
                                d.child(div().flex_none().text_color(p.syntax_key.h()).child(name))
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_color(p.syntax_punctuation.h())
                                            .child(":"),
                                    )
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(value_color.h())
                                    .child(value_text),
                            )
                            .when(expandable, |d| d.cursor_pointer())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !expandable {
                                    return;
                                }
                                if let Some(tab) = this.tab_by_key(key)
                                    && !tab.tree_expanded.remove(&toggle_path)
                                {
                                    tab.tree_expanded.insert(toggle_path.clone());
                                }
                                cx.notify();
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    let value_path = path.clone();
                                    let path_for_copy = path.clone();
                                    let data = data.clone();
                                    this.open_menu(
                                        event.position,
                                        180.0,
                                        vec![
                                            (
                                                MenuEntry::new("Copy value").icon(IconName::Copy),
                                                act(move |this, _, cx| {
                                                    let value =
                                                        data.json.as_ref().and_then(|json| {
                                                            value_at(json, &value_path)
                                                        });
                                                    let text_value = match value {
                                                        Some(serde_json::Value::String(
                                                            text_value,
                                                        )) => text_value.clone(),
                                                        Some(other) => {
                                                            serde_json::to_string_pretty(other)
                                                                .unwrap_or_default()
                                                        }
                                                        None => String::new(),
                                                    };
                                                    this.copy(text_value, "Value", cx);
                                                }),
                                            ),
                                            (
                                                MenuEntry::new("Copy JSON path")
                                                    .icon(IconName::Braces),
                                                act(move |this, _, cx| {
                                                    this.copy(path_for_copy.clone(), "Path", cx)
                                                }),
                                            ),
                                        ],
                                        cx,
                                    );
                                }),
                            )
                            .into_any_element(),
                    );
                }
                items
            }),
        )
        .track_scroll(&handle)
        .size_full();
        div().size_full().py(px(4.0)).child(list).into_any_element()
    }
}

fn dirs_downloads() -> std::path::PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .map(|home| {
            let downloads = home.join("Downloads");
            if downloads.is_dir() { downloads } else { home }
        })
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_durations_read_naturally() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_duration(0.42), "0.42 ms");
        assert_eq!(format_duration(87.4), "87 ms");
        assert_eq!(format_duration(1234.0), "1.23 s");
    }

    #[test]
    fn tree_rows_follow_expansion_and_paths_resolve() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{"user":{"name":"Ana","tags":["a","b"],"odd key":1},"n":1.50,"none":null}"#,
        )
        .expect("json");
        let mut expanded = HashSet::new();
        let rows = tree_rows(&json, &expanded);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].value, TreeValue::Closed("{ 3 keys }".into()));

        expanded.insert("$".to_string());
        expanded.insert("$.user".to_string());
        let rows = tree_rows(&json, &expanded);
        let paths: Vec<&str> = rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "$",
                "$.user",
                "$.user.name",
                "$.user.tags",
                "$.user[\"odd key\"]",
                "$.n",
                "$.none"
            ]
        );
        assert_eq!(rows[5].value, TreeValue::Scalar("1.50".into(), Token::Number));

        for row in &rows {
            assert!(value_at(&json, &row.path).is_some(), "{}", row.path);
        }
        assert_eq!(value_at(&json, "$.user.tags[1]"), Some(&serde_json::Value::from("b")));
        assert_eq!(value_at(&json, "$.user[\"odd key\"]"), Some(&serde_json::Value::from(1)));
        assert_eq!(value_at(&json, "$.missing"), None);
    }

    #[test]
    fn sent_text_masks_secrets() {
        let request = ResolvedRequest {
            method: relay_core::domain::Method::post(),
            url: "https://a.test/x?key=s3cret".into(),
            headers: vec![("Authorization".into(), "Bearer s3cret".into())],
            body: ResolvedBody::Bytes(bytes::Bytes::from_static(b"{\"k\":\"s3cret\"}")),
            limits: Default::default(),
            secret_values: vec!["s3cret".into()],
        };
        let text = sent_text(&request);
        assert!(!text.contains("s3cret"), "{text}");
        assert!(text.starts_with("POST https://a.test/x?key="));
    }
}
