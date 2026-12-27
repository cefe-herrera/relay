use gpui::{App, Global, Hsla};
use relay_theme::{Appearance, Color, Palette, Theme};

/// The theme the interface is drawn with.
pub struct ActiveTheme(pub Theme);

impl Global for ActiveTheme {}

pub trait ColorExt {
    fn h(self) -> Hsla;
    /// The color at `alpha` opacity.
    fn a(self, alpha: f32) -> Hsla;
}

impl ColorExt for Color {
    fn h(self) -> Hsla {
        gpui::rgb(self.0).into()
    }

    fn a(self, alpha: f32) -> Hsla {
        let mut color: Hsla = gpui::rgb(self.0).into();
        color.a = alpha;
        color
    }
}

pub fn active_theme(cx: &App) -> &Theme {
    &cx.global::<ActiveTheme>().0
}

/// The active palette.
pub fn pal(cx: &App) -> Palette {
    cx.global::<ActiveTheme>().0.palette
}

/// Makes `theme` the active one, for Relay's own controls and for the text
/// inputs underneath them, and redraws every window.
pub fn set_theme(theme: Theme, cx: &mut App) {
    let p = theme.palette;
    {
        let base = gpui_base::Theme::global_mut(cx);
        base.appearance = match theme.appearance {
            Appearance::Dark => gpui_base::ThemeAppearance::Dark,
            Appearance::Light => gpui_base::ThemeAppearance::Light,
        };
        let colors = &mut base.tokens.colors;
        colors.background = p.bg_primary.h();
        colors.foreground = p.text_primary.h();
        // Inputs sit on whatever is behind them.
        colors.surface = p.bg_primary.a(0.0);
        colors.surface_foreground = p.text_primary.h();
        colors.primary = p.accent.h();
        colors.primary_foreground = p.accent_foreground.h();
        colors.secondary = p.bg_elevated.h();
        colors.secondary_foreground = p.text_primary.h();
        colors.muted = p.bg_elevated.h();
        colors.muted_foreground = p.text_muted.h();
        colors.accent = p.bg_hover.h();
        colors.accent_foreground = p.text_primary.h();
        colors.destructive = p.error.h();
        colors.destructive_foreground = p.bg_primary.h();
        colors.border = p.border_default.h();
        colors.input = p.border_default.h();
        colors.ring = p.accent.h();
        colors.selection = p.info.a(0.28);
    }
    cx.set_global(ActiveTheme(theme));
    cx.refresh_windows();
}
