//! Theme management (port of `gui/theme_manager.py` + `gui/theme_dialog.py`).
//!
//! Python custom themes are QSS stylesheets; egui has no QSS, so the Rust
//! equivalent stores the fields that actually change an eframe window — the
//! panel/window fills, selection and hover colors, and the text color — in
//! `<config>/custom_themes.json`. The editor exposes the same manage/create/
//! save/delete/import/export workflow, minus the stylesheet text box.

use egui::{Color32, Visuals};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A built-in preset, transcribed from `gui/theme_manager.py`'s QSS. egui
/// cannot render QSS, so only the five colors that paint an eframe window are
/// kept; the names and palette remain identical to Python.
pub struct ThemePreset {
    pub name: &'static str,
    pub panel: &'static str,
    pub window: &'static str,
    pub selection: &'static str,
    pub hover: &'static str,
    pub text: &'static str,
}

/// `Dark` is a Rust-only compatibility preset; the other 16 mirror Python.
pub const BUILTIN_THEMES: &[ThemePreset] = &[
    ThemePreset { name: "Dark",      panel: "#1b1b1b", window: "#1b1b1b", selection: "#005c80", hover: "#464646", text: "#d4d4d4" },
    ThemePreset { name: "Slate",     panel: "#1e293b", window: "#334155", selection: "#3b82f6", hover: "#64748b", text: "#f1f5f9" },
    ThemePreset { name: "Midnight",  panel: "#0f172a", window: "#1e293b", selection: "#2563eb", hover: "#475569", text: "#e2e8f0" },
    ThemePreset { name: "Nord",      panel: "#2e3440", window: "#3b4252", selection: "#5e81ac", hover: "#5e81ac", text: "#eceff4" },
    ThemePreset { name: "Dracula",   panel: "#282a36", window: "#343746", selection: "#bd93f9", hover: "#6272a4", text: "#f8f8f2" },
    ThemePreset { name: "Catppuccin", panel: "#1e1e2e", window: "#313244", selection: "#89b4fa", hover: "#585b70", text: "#cdd6f4" },
    ThemePreset { name: "Light",     panel: "#f8fafc", window: "#ffffff", selection: "#3b82f6", hover: "#cbd5e1", text: "#1e293b" },
    ThemePreset { name: "Solarized Dark", panel: "#002b36", window: "#073642", selection: "#268bd2", hover: "#657b83", text: "#839496" },
    ThemePreset { name: "Gruvbox",   panel: "#282828", window: "#3c3836", selection: "#d79921", hover: "#665c54", text: "#ebdbb2" },
    ThemePreset { name: "Tokyo Night", panel: "#1a1b26", window: "#16161e", selection: "#7aa2f7", hover: "#3d59a1", text: "#c0caf5" },
    ThemePreset { name: "Monokai",   panel: "#272822", window: "#3e3d32", selection: "#a6e22e", hover: "#75715e", text: "#f8f8f2" },
    ThemePreset { name: "One Dark",  panel: "#282c34", window: "#21252b", selection: "#61afef", hover: "#4b5263", text: "#abb2bf" },
    ThemePreset { name: "Solarized Light", panel: "#fdf6e3", window: "#eee8d5", selection: "#268bd2", hover: "#b8b0a0", text: "#657b83" },
    ThemePreset { name: "Sepia",     panel: "#f4edd6", window: "#ede3c8", selection: "#c67c2f", hover: "#c8b89a", text: "#3b2e1e" },
    ThemePreset { name: "Starfield", panel: "#0a0e1a", window: "#111a28", selection: "#152030", hover: "#2a3a54", text: "#ececec" },
    ThemePreset { name: "Starfield Terminal", panel: "#030e03", window: "#071407", selection: "#0a2010", hover: "#0a2010", text: "#00cc00" },
    ThemePreset { name: "High Contrast", panel: "#000000", window: "#000000", selection: "#1aebff", hover: "#ffffff", text: "#ffffff" },
];

pub const BUILTIN_THEME_NAMES: &[&str] = &[
    "Dark", "Slate", "Midnight", "Nord", "Dracula", "Catppuccin", "Light",
    "Solarized Dark", "Gruvbox", "Tokyo Night", "Monokai", "One Dark",
    "Solarized Light", "Sepia", "Starfield", "Starfield Terminal",
    "High Contrast",
];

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

/// Convert a Qt stylesheet into the five colors egui can actually apply.
///
/// QSS has far more selectors than eframe has paint slots, so this keeps the
/// ones that map cleanly: `QMainWindow`/`QTableView` fill → panel, menus and
/// toolbars → window fill, selection background → selection, hovered buttons
/// → hover, and window text → text. Unknown declarations are ignored rather
/// than guessed. A theme with none of the core selectors is rejected.
pub fn theme_from_qss(qss: &str, name: &str) -> Option<CustomTheme> {
    let rule = Regex::new(r"(?s)([^\{\}]+)\{([^\{\}]*)\}").ok()?;
    let mut theme = CustomTheme {
        name: name.trim().to_string(),
        ..Default::default()
    };
    let mut found_panel = false;
    let mut found_window = false;
    let mut found_hover = false;
    for caps in rule.captures_iter(qss) {
        let selector = caps.get(1).map(|m| m.as_str().trim()).unwrap_or_default();
        let body = caps.get(2).map(|m| m.as_str()).unwrap_or_default();
        let decl = |key: &str| -> Option<String> {
            body.split(';')
                .filter_map(|part| part.split_once(':'))
                .find_map(|(k, v)| {
                    if k.trim() == key && parse_hex_color(v.trim()).is_some() {
                        Some(v.trim().to_string())
                    } else {
                        None
                    }
                })
        };
        if let Some(selection) = decl("selection-background-color") {
            theme.selection = selection;
        }
        if selector.contains("QMainWindow") {
            if let Some(bg) = decl("background-color") {
                theme.panel_fill = bg;
                found_panel = true;
            }
            if let Some(fg) = decl("color") {
                theme.text = fg;
            }
        } else if selector.contains("QTableView") || selector.contains("QTableWidget") {
            if !found_panel {
                if let Some(bg) = decl("background-color") {
                    theme.panel_fill = bg;
                    found_panel = true;
                }
            }
        } else if selector.contains("QMenuBar")
            || selector.contains("QToolBar")
            || selector.contains("QMenu")
            || selector.contains("QDialog")
        {
            if let Some(bg) = decl("background-color") {
                theme.window_fill = bg;
                found_window = true;
            }
        }
        if (selector.contains("QPushButton:hover")
            || selector.contains("QMenu::item:selected")
            || selector.contains("QToolButton:hover"))
            && !found_hover
        {
            if let Some(bg) = decl("background-color") {
                theme.hover = bg;
                found_hover = true;
            }
        }
    }
    if theme.name.is_empty() || (!found_panel && !found_window) {
        return None;
    }
    Some(theme)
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
    if let Some(p) = BUILTIN_THEMES.iter().find(|p| p.name == name) {
        let theme = CustomTheme {
            name: p.name.into(),
            description: String::new(),
            panel_fill: p.panel.into(),
            window_fill: p.window.into(),
            selection: p.selection.into(),
            hover: p.hover.into(),
            text: p.text.into(),
        };
        return theme.visuals();
    }
    custom
        .iter()
        .find(|t| t.name == name)
        .and_then(|t| t.visuals())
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
    fn every_builtin_theme_applies() {
        for name in BUILTIN_THEME_NAMES {
            let v = visuals_for(name, &[]).unwrap_or_else(|| panic!("theme {name} failed"));
            assert!(v.override_text_color.is_some());
        }
        assert_eq!(BUILTIN_THEME_NAMES.len(), 17);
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

    #[test]
    fn qss_import_maps_the_paintable_colors() {
        let qss = r#"
            QMainWindow { background-color: #101820; color: #ddeeff; }
            QMenuBar { background-color: #223344; }
            QTableView { selection-background-color: #336699; }
            QPushButton:hover { background-color: #445566; }
        "#;
        let t = theme_from_qss(qss, "Imported").unwrap();
        assert_eq!(t.name, "Imported");
        assert_eq!(t.panel_fill, "#101820");
        assert_eq!(t.window_fill, "#223344");
        assert_eq!(t.selection, "#336699");
        assert_eq!(t.hover, "#445566");
        assert_eq!(t.text, "#ddeeff");
        assert!(t.visuals().is_some());
    }

    #[test]
    fn qss_import_rejects_stylesheets_without_core_colors() {
        assert!(theme_from_qss("QLabel { font-size: 12px; }", "x").is_none());
    }
}
