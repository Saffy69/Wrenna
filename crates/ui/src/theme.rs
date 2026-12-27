use gpui::{Hsla, Rgba};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeAppearance {
    Dark,
    Light,
}

/// Serializable TOML theme definition for built-in and user-authored FORGE themes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDefinition {
    pub id: String,
    pub name: String,
    pub appearance: ThemeAppearance,
    pub bg_canvas: String,
    pub bg_surface: String,
    pub bg_elevated: String,
    pub bg_rail: String,
    pub border_subtle: String,
    pub border_focus: String,
    pub text_primary: String,
    pub text_secondary: String,
    pub text_muted: String,
    pub accent_primary: String,
    pub accent_secondary: String,
    pub status_success: String,
    pub status_warning: String,
    pub status_error: String,
}

/// Resolved GPU-ready color palette with optional Glass Mode translucency.
#[derive(Debug, Clone)]
pub struct ForgeTheme {
    pub id: String,
    pub name: String,
    pub appearance: ThemeAppearance,
    pub glass_mode: bool,
    pub bg_canvas: Hsla,
    pub bg_surface: Hsla,
    pub bg_elevated: Hsla,
    pub bg_rail: Hsla,
    pub border_subtle: Hsla,
    pub border_focus: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent_primary: Hsla,
    pub accent_secondary: Hsla,
    pub status_success: Hsla,
    pub status_warning: Hsla,
    pub status_error: Hsla,
}

impl ForgeTheme {
    /// Retain the old IDs so saved preferences and custom themes keep working.
    pub fn obsidian_dark() -> Self {
        Self::from_definition(&ThemeDefinition {
            // Keep the persisted id stable so existing installations upgrade
            // without losing their selected appearance.
            id: "forge-obsidian".into(),
            name: "Charcoal".into(),
            appearance: ThemeAppearance::Dark,
            bg_canvas: "#1e1f22".into(),
            bg_surface: "#26272a".into(),
            bg_elevated: "#303136".into(),
            bg_rail: "#292a2e".into(),
            border_subtle: "#3c3d42".into(),
            border_focus: "#8bc0fa".into(),
            text_primary: "#f1f1f3".into(),
            text_secondary: "#c4c5ca".into(),
            text_muted: "#a1a2a9".into(),
            accent_primary: "#8bc0fa".into(),
            accent_secondary: "#8ec5ae".into(),
            status_success: "#84c4a2".into(),
            status_warning: "#e1b363".into(),
            status_error: "#ed9b8a".into(),
        })
    }

    pub fn daylight_light() -> Self {
        Self::from_definition(&ThemeDefinition {
            id: "forge-daylight".into(),
            name: "Ivory".into(),
            appearance: ThemeAppearance::Light,
            bg_canvas: "#fffefa".into(),
            bg_surface: "#f8f7f3".into(),
            bg_elevated: "#ffffff".into(),
            bg_rail: "#eeece6".into(),
            border_subtle: "#dcdad5".into(),
            border_focus: "#1c63ae".into(),
            text_primary: "#222326".into(),
            text_secondary: "#595b60".into(),
            text_muted: "#707177".into(),
            accent_primary: "#1c63ae".into(),
            accent_secondary: "#2f6b5a".into(),
            status_success: "#247857".into(),
            status_warning: "#97640a".into(),
            status_error: "#ba4639".into(),
        })
    }

    pub fn from_definition(def: &ThemeDefinition) -> Self {
        Self {
            id: def.id.clone(),
            name: def.name.clone(),
            appearance: def.appearance,
            glass_mode: false,
            bg_canvas: parse_hex_color(&def.bg_canvas, 0x0b0b14, 1.0),
            bg_surface: parse_hex_color(&def.bg_surface, 0x121222, 1.0),
            bg_elevated: parse_hex_color(&def.bg_elevated, 0x1b1a30, 1.0),
            bg_rail: parse_hex_color(&def.bg_rail, 0x090912, 1.0),
            border_subtle: parse_hex_color(&def.border_subtle, 0x282746, 1.0),
            border_focus: parse_hex_color(&def.border_focus, 0x7c5cff, 1.0),
            text_primary: parse_hex_color(&def.text_primary, 0xf1f3fa, 1.0),
            text_secondary: parse_hex_color(&def.text_secondary, 0xa7adc8, 1.0),
            text_muted: parse_hex_color(&def.text_muted, 0x6e7494, 1.0),
            accent_primary: parse_hex_color(&def.accent_primary, 0x7c5cff, 1.0),
            accent_secondary: parse_hex_color(&def.accent_secondary, 0x38bdf8, 1.0),
            status_success: parse_hex_color(&def.status_success, 0x22c55e, 1.0),
            status_warning: parse_hex_color(&def.status_warning, 0xeab308, 1.0),
            status_error: parse_hex_color(&def.status_error, 0xef4444, 1.0),
        }
    }

    /// Apply translucent Glass Mode surface alphas and luminous hairline borders.
    pub fn with_glass_mode(mut self, enabled: bool) -> Self {
        self.glass_mode = enabled;
        if enabled {
            self.bg_canvas.a = 0.86;
            self.bg_surface.a = 0.72;
            self.bg_elevated.a = 0.80;
            self.bg_rail.a = 0.78;
            self.border_subtle = Hsla {
                h: self.accent_primary.h,
                s: 0.45,
                l: if self.appearance == ThemeAppearance::Dark {
                    0.58
                } else {
                    0.45
                },
                a: 0.28,
            };
        }
        self
    }

    /// Subtle glowing pill fill for active tabs and badges.
    pub fn accent_pill_bg(&self) -> Hsla {
        Hsla {
            a: if self.glass_mode { 0.24 } else { 0.18 },
            ..self.accent_primary
        }
    }
}

/// Manages built-in and user-installed TOML themes.
#[derive(Debug, Clone)]
pub struct ThemeRegistry {
    themes: HashMap<String, ForgeTheme>,
}

impl ThemeRegistry {
    pub fn load(custom_themes_dir: &Path) -> Self {
        let mut themes = HashMap::new();
        let dark = ForgeTheme::obsidian_dark();
        let light = ForgeTheme::daylight_light();
        themes.insert(dark.id.clone(), dark);
        themes.insert(light.id.clone(), light);

        if let Ok(entries) = std::fs::read_dir(custom_themes_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("toml")
                    && let Ok(raw) = std::fs::read_to_string(&path)
                    && let Ok(def) = toml::from_str::<ThemeDefinition>(&raw)
                {
                    let theme = ForgeTheme::from_definition(&def);
                    themes.insert(theme.id.clone(), theme);
                }
            }
        }

        Self { themes }
    }

    pub fn resolve(&self, id: &str, glass_mode: bool) -> ForgeTheme {
        self.themes
            .get(id)
            .cloned()
            .unwrap_or_else(ForgeTheme::obsidian_dark)
            .with_glass_mode(glass_mode)
    }

    pub fn available_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.themes.keys().cloned().collect();
        ids.sort();
        ids
    }
}

fn parse_hex_color(input: &str, fallback_rgb: u32, alpha: f32) -> Hsla {
    let hex = input.trim().trim_start_matches('#');
    let rgb = u32::from_str_radix(hex, 16).unwrap_or(fallback_rgb);
    let r = ((rgb >> 16) & 0xff) as f32 / 255.0;
    let g = ((rgb >> 8) & 0xff) as f32 / 255.0;
    let b = (rgb & 0xff) as f32 / 255.0;
    Rgba { r, g, b, a: alpha }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_custom_toml_theme_and_applies_glass_mode() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let custom = ThemeDefinition {
            id: "custom-ember".into(),
            name: "Custom Ember".into(),
            appearance: ThemeAppearance::Dark,
            bg_canvas: "#101018".into(),
            bg_surface: "#181826".into(),
            bg_elevated: "#202034".into(),
            bg_rail: "#080810".into(),
            border_subtle: "#303048".into(),
            border_focus: "#7c5cff".into(),
            text_primary: "#ffffff".into(),
            text_secondary: "#cccccc".into(),
            text_muted: "#888888".into(),
            accent_primary: "#7c5cff".into(),
            accent_secondary: "#00ccff".into(),
            status_success: "#00ff00".into(),
            status_warning: "#ffff00".into(),
            status_error: "#ff0000".into(),
        };
        let encoded = toml::to_string_pretty(&custom).expect("toml");
        std::fs::write(tmp.path().join("custom-ember.toml"), encoded).expect("write");

        let reg = ThemeRegistry::load(tmp.path());
        assert!(reg.available_ids().contains(&"custom-ember".to_string()));
        let solid = reg.resolve("custom-ember", false);
        let glass = reg.resolve("custom-ember", true);
        assert!(!solid.glass_mode);
        assert!(glass.glass_mode);
        assert!(glass.bg_surface.a < solid.bg_surface.a);
    }
}
