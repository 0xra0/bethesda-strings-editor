//! Theme management (port of `gui/theme_manager.py` + `gui/theme_dialog.py`).
//!
//! Python custom themes are QSS stylesheets; egui has no QSS, so the Rust
//! equivalent stores the fields that actually change an eframe window — the
//! panel/window fills, selection and hover colors, and the text color — in
//! `<config>/custom_themes.json`. The editor exposes the same manage/create/
//! save/delete/import/export workflow, minus the stylesheet text box.

use egui::{Color32, Visuals};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// One user-defined theme. Colors are `#rrggbb` strings so they survive a
/// config round-trip without egui-specific serialization and are easy to edit
/// in a plain text field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomTheme {
    pub name: String,
    pub description: String,
    pub panel_fill: String,
    pub window_fill: String,
    pub selection: String,
    pub hover: String,
    pub text: String,
}

impl Default for CustomTheme {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            panel_fill: "#2b2f36".into(),
            window_fill: "#32373f".into(),
            selection: "#3d6ba0".into(),
            hover: "#3d444f".into(),
            text: "#f1f5f9".into(),
        }
    }
}

/// Parse a `#rrggbb` / `rrggbb` color. Malformed input is `None` rather than a
/// guessed color: a bad custom theme must not silently repaint the app.
pub fn parse_hex_color(s: &str) -> Option<Color32> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Color32::from_rgb(
        u8::from_str_radix(&hex[0..2], 16).ok()?,
        u8::from_str_radix(&hex[2..4], 16).ok()?,
        u8::from_str_radix(&hex[4..6], 16).ok()?,
    ))
}

pub fn color_to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

impl CustomTheme {
    /// Resolve the edited fields to egui visuals. Returns `None` if any field
    /// is not a valid hex color, so the caller can explain the failure.
    pub fn visuals(&self) -> Option<Visuals> {
        let panel = parse_hex_color(&self.panel_fill)?;
        let window = parse_hex_color(&self.window_fill)?;
        let selection = parse_hex_color(&self.selection)?;
        let hover = parse_hex_color(&self.hover)?;
        let text = parse_hex_color(&self.text)?;
        let mut v = Visuals::dark();
        v.panel_fill = panel;
        v.window_fill = window;
        v.selection.bg_fill = selection;
        v.widgets.hovered.bg_fill = hover;
        v.widgets.inactive.bg_fill = window;
        v.widgets.noninteractive.bg_fill = panel;
        v.override_text_color = Some(text);
        Some(v)
    }
}

/// Resolve built-in or custom visuals by name. The theme editor uses this to
/// seed a new custom theme from the currently selected built-in.
pub fn visuals_for(name: &str, custom: &[CustomTheme]) -> Option<Visuals> {
    let v = match name {
        "Dark" => Visuals::dark(),
        "Light" => Visuals::light(),
        "Slate" => {
            let mut v = Visuals::dark();
            v.panel_fill = Color32::from_rgb(0x2b, 0x2f, 0x36);
            v.window_fill = Color32::from_rgb(0x32, 0x37, 0x3f);
            v.selection.bg_fill = Color32::from_rgb(0x3d, 0x6b, 0xa0);
            v.widgets.noninteractive.bg_fill = Color32::from_rgb(0x27, 0x2b, 0x32);
            v.widgets.inactive.bg_fill = Color32::from_rgb(0x33, 0x38, 0x41);
            v.widgets.hovered.bg_fill = Color32::from_rgb(0x3d, 0x44, 0x4f);
            return Some(v);
        }
        "Nord" => {
            let mut v = Visuals::dark();
            v.panel_fill = Color32::from_rgb(0x2e, 0x34, 0x40);
            v.window_fill = Color32::from_rgb(0x3b, 0x42, 0x52);
            v.selection.bg_fill = Color32::from_rgb(0x5e, 0x81, 0xac);
            v.widgets.noninteractive.bg_fill = Color32::from_rgb(0x2e, 0x34, 0x40);
            v.widgets.inactive.bg_fill = Color32::from_rgb(0x3b, 0x42, 0x52);
            v.widgets.hovered.bg_fill = Color32::from_rgb(0x43, 0x4c, 0x5e);
            v.override_text_color = Some(Color32::from_rgb(0xec, 0xef, 0xf4));
            return Some(v);
        }
        _ => {
            return custom
                .iter()
                .find(|t| t.name == name)
                .and_then(|t| t.visuals());
        }
    };
    Some(v)
}

/// Apply a built-in or custom theme by name. Returns false if unknown, or if
/// a custom theme has a malformed color (nothing is painted in that case).
pub fn apply_theme(ctx: &egui::Context, name: &str, custom: &[CustomTheme]) -> bool {
    let visuals = visuals_for(name, custom);
    match visuals {
        Some(v) => {
            ctx.set_visuals(v);
            true
        }
        None => false,
    }
}

fn themes_path(config_dir: &Path) -> std::path::PathBuf {
    config_dir.join("custom_themes.json")
}

pub fn load_custom_themes(config_dir: &Path) -> Vec<CustomTheme> {
    let Ok(text) = std::fs::read_to_string(themes_path(config_dir)) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<CustomTheme>>(&text).unwrap_or_default()
}

pub fn save_custom_themes(
    config_dir: &Path,
    themes: &[CustomTheme],
) -> std::io::Result<()> {
    std::fs::create_dir_all(config_dir)?;
    let text = serde_json::to_string_pretty(themes)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    std::fs::write(themes_path(config_dir), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_are_strict() {
        assert_eq!(parse_hex_color("#2b2f36").unwrap(), Color32::from_rgb(0x2b, 0x2f, 0x36));
        assert_eq!(parse_hex_color("f1f5f9").unwrap(), Color32::from_rgb(0xf1, 0xf5, 0xf9));
        assert!(parse_hex_color("#fff").is_none());
        assert!(parse_hex_color("#gg0000").is_none());
        assert_eq!(color_to_hex(Color32::from_rgb(1, 2, 3)), "#010203");
    }

    #[test]
    fn custom_theme_visuals_are_complete_or_none() {
        let mut t = CustomTheme::default();
        let v = t.visuals().unwrap();
        assert_eq!(v.panel_fill, Color32::from_rgb(0x2b, 0x2f, 0x36));
        assert_eq!(v.override_text_color, Some(Color32::from_rgb(0xf1, 0xf5, 0xf9)));
        t.hover = "nope".into();
        assert!(t.visuals().is_none());
    }

    #[test]
    fn custom_themes_round_trip() {
        let dir = std::env::temp_dir().join(format!("bse-theme-test-{}", std::process::id()));
        let t = CustomTheme {
            name: "Graphite".into(),
            description: "test theme".into(),
            ..Default::default()
        };
        save_custom_themes(&dir, std::slice::from_ref(&t)).unwrap();
        assert_eq!(load_custom_themes(&dir), vec![t]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
