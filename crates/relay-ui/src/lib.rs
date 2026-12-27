//! Relay's design system on GPUI: the active theme, icons and the controls
//! every screen is built from. Colors and sizes come from `relay-theme`
//! tokens; nothing here hard-codes either.

mod controls;
mod icons;
mod theme;

pub use controls::*;
pub use icons::{IconName, icon, icon_sized};
pub use theme::{ActiveTheme, ColorExt, active_theme, pal, set_theme};

pub use relay_theme::{Color, Palette, Theme, duration, font, layout, radius, space, text};
