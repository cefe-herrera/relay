//! Sizes, spacing, radii, type and motion. Pixel values are logical pixels.

/// Spacing scale: multiples of 4 px (2 px is the single half step).
pub mod space {
    pub const HALF: f32 = 2.0;
    pub const X1: f32 = 4.0;
    pub const X2: f32 = 8.0;
    pub const X3: f32 = 12.0;
    pub const X4: f32 = 16.0;
    pub const X5: f32 = 20.0;
    pub const X6: f32 = 24.0;
    pub const X8: f32 = 32.0;
}

/// Corner radii, 3 to 6 px.
pub mod radius {
    pub const SM: f32 = 3.0;
    pub const MD: f32 = 4.0;
    pub const LG: f32 = 6.0;
}

/// Text sizes, 11 to 14 px.
pub mod text {
    pub const XS: f32 = 11.0;
    pub const SM: f32 = 12.0;
    pub const MD: f32 = 13.0;
    pub const LG: f32 = 14.0;
    /// Line height used for code and response bodies.
    pub const CODE_LINE: f32 = 19.0;
}

/// Font families. Both ship inside the binary.
pub mod font {
    /// Interface font (Geist: the bundled Inter equivalent).
    pub const UI: &str = "Geist";
    /// Code, URLs and response bodies.
    pub const MONO: &str = "JetBrains Mono";
}

/// Fixed chrome sizes.
pub mod layout {
    pub const TITLE_BAR: f32 = 36.0;
    pub const ACTIVITY_BAR: f32 = 44.0;
    pub const SIDEBAR: f32 = 260.0;
    pub const SIDEBAR_MIN: f32 = 180.0;
    pub const SIDEBAR_MAX: f32 = 520.0;
    pub const TAB_BAR: f32 = 34.0;
    pub const REQUEST_BAR: f32 = 44.0;
    pub const STATUS_BAR: f32 = 22.0;
    pub const ROW: f32 = 26.0;
    pub const CONTROL: f32 = 28.0;
    pub const CONTROL_SM: f32 = 22.0;
    pub const ICON: f32 = 14.0;
    pub const ICON_LG: f32 = 16.0;
    pub const WINDOW_BUTTON: f32 = 46.0;
    pub const BOTTOM_PANEL: f32 = 180.0;
}

/// Motion, 80 to 150 ms.
pub mod duration {
    pub const FAST_MS: u64 = 80;
    pub const BASE_MS: u64 = 120;
    pub const SLOW_MS: u64 = 150;
}
