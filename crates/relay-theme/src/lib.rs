//! Relay's design tokens.
//!
//! Every color, size and spacing used by the interface comes from here. The
//! crate is plain data with no GPUI dependency, so the CLI and tests can read a
//! theme too; `relay-ui` converts tokens into GPUI values.

mod palette;
mod scale;

pub use palette::{Appearance, Color, Palette, Theme, ThemeError, ThemeFile};
pub use scale::{duration, font, layout, radius, space, text};

/// Color of an HTTP method label. Unknown methods use the muted text color.
pub fn method_color(theme: &Theme, method: &str) -> Color {
    let p = &theme.palette;
    match method.to_ascii_uppercase().as_str() {
        "GET" => p.method_get,
        "POST" => p.method_post,
        "PUT" => p.method_put,
        "PATCH" => p.method_patch,
        "DELETE" => p.method_delete,
        "HEAD" => p.method_head,
        "OPTIONS" => p.method_options,
        _ => p.text_muted,
    }
}

/// Color for an HTTP status code.
pub fn status_color(theme: &Theme, status: u16) -> Color {
    let p = &theme.palette;
    match status {
        100..=199 => p.info,
        200..=299 => p.success,
        300..=399 => p.info,
        400..=499 => p.warning,
        _ => p.error,
    }
}
