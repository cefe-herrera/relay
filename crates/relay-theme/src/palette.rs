use serde::{Deserialize, Serialize};

/// An sRGB color as `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
    pub const fn hex(self) -> u32 {
        self.0
    }

    /// Parses `#RRGGBB` or `RRGGBB`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.trim().trim_start_matches('#');
        if digits.len() != 6 {
            return None;
        }
        u32::from_str_radix(digits, 16).ok().map(Self)
    }
}

impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("#{:06X}", self.0))
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Color::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("`{text}` is not a #RRGGBB color")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Dark,
    Light,
}

/// Every color the interface uses.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    pub bg_primary: Color,
    pub bg_secondary: Color,
    pub bg_elevated: Color,
    pub bg_hover: Color,
    pub bg_selected: Color,

    pub border_subtle: Color,
    pub border_default: Color,

    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,

    pub accent: Color,
    pub accent_hover: Color,
    pub accent_foreground: Color,

    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,

    pub method_get: Color,
    pub method_post: Color,
    pub method_put: Color,
    pub method_patch: Color,
    pub method_delete: Color,
    pub method_head: Color,
    pub method_options: Color,

    pub syntax_key: Color,
    pub syntax_string: Color,
    pub syntax_number: Color,
    pub syntax_keyword: Color,
    pub syntax_punctuation: Color,
    pub syntax_comment: Color,
    pub syntax_variable: Color,

    /// Close button hover on the window controls.
    pub window_close: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub appearance: Appearance,
    pub palette: Palette,
}

/// A custom theme file (`*.toml`). Colors left out fall back to the built-in
/// theme of the same appearance, so a theme may override only what it needs.
#[derive(Clone, Debug, Deserialize)]
pub struct ThemeFile {
    pub name: String,
    pub appearance: Appearance,
    #[serde(default)]
    pub colors: toml::Table,
}

#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    #[error("the theme file is not valid TOML: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("the theme sets `{key}`, which is not a color Relay knows")]
    UnknownColor { key: String },
    #[error("the theme color `{key}` must be a \"#RRGGBB\" string")]
    InvalidColor { key: String },
    #[error("the theme could not be assembled: {0}")]
    Build(String),
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            id: "relay-dark".into(),
            name: "Relay Dark".into(),
            appearance: Appearance::Dark,
            palette: Palette {
                bg_primary: Color(0x101113),
                bg_secondary: Color(0x15171A),
                bg_elevated: Color(0x1B1D21),
                bg_hover: Color(0x22252A),
                bg_selected: Color(0x292E35),
                border_subtle: Color(0x25282D),
                border_default: Color(0x30343A),
                text_primary: Color(0xE6E8EB),
                text_secondary: Color(0xA0A6B0),
                text_muted: Color(0x818894),
                accent: Color(0x55D6A0),
                accent_hover: Color(0x70E5B3),
                accent_foreground: Color(0x0B1711),
                success: Color(0x4EC9A0),
                warning: Color(0xE6B450),
                error: Color(0xE06C75),
                info: Color(0x61AFEF),
                method_get: Color(0x4EC9A0),
                method_post: Color(0xE6B450),
                method_put: Color(0x61AFEF),
                method_patch: Color(0xC678DD),
                method_delete: Color(0xE06C75),
                method_head: Color(0x56B6C2),
                method_options: Color(0xA7A7A7),
                syntax_key: Color(0x61AFEF),
                syntax_string: Color(0x98C379),
                syntax_number: Color(0xD19A66),
                syntax_keyword: Color(0xC678DD),
                syntax_punctuation: Color(0x818894),
                syntax_comment: Color(0x6B727D),
                syntax_variable: Color(0xE6B450),
                window_close: Color(0xC42B1C),
            },
        }
    }

    pub fn light() -> Self {
        Self {
            id: "relay-light".into(),
            name: "Relay Light".into(),
            appearance: Appearance::Light,
            palette: Palette {
                bg_primary: Color(0xFFFFFF),
                bg_secondary: Color(0xF6F7F8),
                bg_elevated: Color(0xFFFFFF),
                bg_hover: Color(0xECEEF1),
                bg_selected: Color(0xE1E5EA),
                border_subtle: Color(0xE6E8EB),
                border_default: Color(0xD3D7DD),
                text_primary: Color(0x16181B),
                text_secondary: Color(0x4D545E),
                text_muted: Color(0x6B727D),
                accent: Color(0x12845A),
                accent_hover: Color(0x0E6E4B),
                accent_foreground: Color(0xFFFFFF),
                success: Color(0x12845A),
                warning: Color(0x9A6700),
                error: Color(0xC4303D),
                info: Color(0x1F6FC4),
                method_get: Color(0x12845A),
                method_post: Color(0x9A6700),
                method_put: Color(0x1F6FC4),
                method_patch: Color(0x8E3FB5),
                method_delete: Color(0xC4303D),
                method_head: Color(0x1A7F8C),
                method_options: Color(0x6B727D),
                syntax_key: Color(0x1F6FC4),
                syntax_string: Color(0x2F7D32),
                syntax_number: Color(0xA5510B),
                syntax_keyword: Color(0x8E3FB5),
                syntax_punctuation: Color(0x6B727D),
                syntax_comment: Color(0x858C96),
                syntax_variable: Color(0x9A6700),
                window_close: Color(0xC42B1C),
            },
        }
    }

    pub fn builtin() -> Vec<Theme> {
        vec![Self::dark(), Self::light()]
    }

    /// Builds a theme from a custom file, layered over the built-in theme of
    /// its appearance. Unknown keys are errors: a typo must not pass silently.
    pub fn from_toml(id: &str, source: &str) -> Result<Self, ThemeError> {
        let file: ThemeFile = toml::from_str(source)?;
        let base = match file.appearance {
            Appearance::Dark => Self::dark(),
            Appearance::Light => Self::light(),
        };
        let mut table = toml::Table::try_from(base.palette)
            .map_err(|error| ThemeError::Build(error.to_string()))?;
        for (key, value) in file.colors {
            if !table.contains_key(&key) {
                return Err(ThemeError::UnknownColor { key });
            }
            let valid = value.as_str().and_then(Color::parse).is_some();
            if !valid {
                return Err(ThemeError::InvalidColor { key });
            }
            table.insert(key, value);
        }
        let palette: Palette = table
            .try_into()
            .map_err(|error: toml::de::Error| ThemeError::Build(error.to_string()))?;
        Ok(Self { id: id.to_string(), name: file.name, appearance: file.appearance, palette })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_theme_uses_the_specified_tokens() {
        let theme = Theme::dark();
        assert_eq!(theme.palette.bg_primary, Color(0x101113));
        assert_eq!(theme.palette.accent, Color(0x55D6A0));
        assert_eq!(theme.palette.method_patch, Color(0xC678DD));
    }

    #[test]
    fn custom_theme_overrides_only_what_it_names() {
        let theme = Theme::from_toml(
            "mine",
            "name = \"Mine\"\nappearance = \"dark\"\n[colors]\naccent = \"#FF8800\"\n",
        )
        .expect("valid theme");
        assert_eq!(theme.palette.accent, Color(0xFF8800));
        assert_eq!(theme.palette.bg_primary, Theme::dark().palette.bg_primary);
    }

    #[test]
    fn custom_theme_rejects_unknown_and_malformed_colors() {
        let unknown =
            Theme::from_toml("x", "name=\"X\"\nappearance=\"dark\"\n[colors]\nacent=\"#fff000\"\n");
        assert!(matches!(unknown, Err(ThemeError::UnknownColor { .. })));
        let invalid =
            Theme::from_toml("x", "name=\"X\"\nappearance=\"dark\"\n[colors]\naccent=\"green\"\n");
        assert!(matches!(invalid, Err(ThemeError::InvalidColor { .. })));
    }
}
