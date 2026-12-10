//! Theme management (port of `gui/theme_manager.py` — built-in themes).

use egui::{Color32, Visuals};

/// Apply a built-in theme by name. Returns false if unknown.
pub fn apply_theme(ctx: &egui::Context, name: &str) -> bool {
    match name {
        "Dark" => {
            ctx.set_visuals(Visuals::dark());
            true
        }
        "Light" => {
            ctx.set_visuals(Visuals::light());
            true
        }
        "Slate" => {
            let mut v = Visuals::dark();
            v.panel_fill = Color32::from_rgb(0x2b, 0x2f, 0x36);
            v.window_fill = Color32::from_rgb(0x32, 0x37, 0x3f);
            v.selection.bg_fill = Color32::from_rgb(0x3d, 0x6b, 0xa0);
            v.widgets.noninteractive.bg_fill = Color32::from_rgb(0x27, 0x2b, 0x32);
            v.widgets.inactive.bg_fill = Color32::from_rgb(0x33, 0x38, 0x41);
            v.widgets.hovered.bg_fill = Color32::from_rgb(0x3d, 0x44, 0x4f);
            ctx.set_visuals(v);
            true
        }
        "Nord" => {
            let mut v = Visuals::dark();
            // Nord polar night palette
            v.panel_fill = Color32::from_rgb(0x2e, 0x34, 0x40); // nord1
            v.window_fill = Color32::from_rgb(0x3b, 0x42, 0x52); // nord2
            v.selection.bg_fill = Color32::from_rgb(0x5e, 0x81, 0xac); // nord10
            v.widgets.noninteractive.bg_fill = Color32::from_rgb(0x2e, 0x34, 0x40);
            v.widgets.inactive.bg_fill = Color32::from_rgb(0x3b, 0x42, 0x52);
            v.widgets.hovered.bg_fill = Color32::from_rgb(0x43, 0x4c, 0x5e); // nord3
            v.override_text_color = Some(Color32::from_rgb(0xec, 0xef, 0xf4)); // nord6
            ctx.set_visuals(v);
            true
        }
        _ => false,
    }
}
