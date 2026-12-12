//! Port of `gui/visual_context_preview.py` — renders the selected string inside
//! a recreation of the in-game UI widget it will appear in, with line counts
//! and an overflow verdict.
//!
//! The Python version painted a QPixmap from the presets' colours and wrapped
//! text with QFontMetrics; here egui's painter does the same job on the fly:
//! the same preset table (dimensions, colours, line caps), the same tag
//! stripping, and the same word-wrap-with-newlines semantics. Rendering is
//! immediate-mode, so there is no pixmap cache to invalidate.

use egui::Color32;

/// Virtual pixel dimensions matching Starfield's native UI canvas.
const STAGE_W: f32 = 1920.0;
const STAGE_H: f32 = 1080.0;
/// Subtitle panel geometry, measured from `dialoguemenu.swf`.
const BOX_H_RATIO: f32 = 147.0 / STAGE_H;
const MARGIN_RATIO: f32 = 0.045;
const BOTTOM_RATIO: f32 = 0.074;
const NATIVE_FONT_PT: f32 = 26.0;

#[derive(Debug, Clone)]
pub struct Preset {
    pub label: &'static str,
    pub font_size: f32,
    pub bold: bool,
    pub mono: bool,
    pub max_lines: usize,
    pub bg: Color32,
    pub fg: Color32,
    pub frame_bg: Color32,
    pub border: Color32,
    pub corner_r: f32,
    pub pad: f32,
    pub hint: &'static str,
}

fn hex(rgb: (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

/// The UI context presets, values from the Python table.
pub fn presets() -> Vec<(&'static str, Preset)> {
    vec![
        (
            "dialogue",
            Preset {
                label: "Dialogue / Subtitle",
                font_size: 26.0,
                bold: false,
                mono: false,
                max_lines: 4,
                bg: hex((0x0d, 0x11, 0x1a)),
                fg: hex((0xff, 0xff, 0xff)),
                frame_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 0x80),
                border: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x33),
                corner_r: 0.0,
                pad: 10.0,
                hint: "~4 lines at 1920×1080",
            },
        ),
        (
            "quest",
            Preset {
                label: "Quest Objective",
                font_size: 15.0,
                bold: false,
                mono: false,
                max_lines: 2,
                bg: hex((0x0d, 0x0d, 0x1a)),
                fg: hex((0xc8, 0xc8, 0xd8)),
                frame_bg: hex((0x16, 0x16, 0x2a)),
                border: hex((0x3a, 0x3a, 0x6a)),
                corner_r: 3.0,
                pad: 10.0,
                hint: "2 lines",
            },
        ),
        (
            "book",
            Preset {
                label: "Book / Document",
                font_size: 13.0,
                bold: false,
                mono: false,
                max_lines: 22,
                bg: hex((0x1a, 0x15, 0x10)),
                fg: hex((0xd8, 0xc8, 0x98)),
                frame_bg: hex((0x22, 0x1e, 0x14)),
                border: hex((0x6a, 0x58, 0x30)),
                corner_r: 2.0,
                pad: 14.0,
                hint: "~22 lines",
            },
        ),
        (
            "note",
            Preset {
                label: "Note / Letter",
                font_size: 13.0,
                bold: false,
                mono: false,
                max_lines: 16,
                bg: hex((0x1a, 0x15, 0x10)),
                fg: hex((0xd8, 0xc8, 0x98)),
                frame_bg: hex((0x22, 0x1e, 0x14)),
                border: hex((0x6a, 0x58, 0x30)),
                corner_r: 2.0,
                pad: 14.0,
                hint: "~16 lines",
            },
        ),
        (
            "terminal",
            Preset {
                label: "Terminal Screen",
                font_size: 12.0,
                bold: false,
                mono: true,
                max_lines: 20,
                bg: hex((0x03, 0x0e, 0x03)),
                fg: hex((0x00, 0xcc, 0x00)),
                frame_bg: hex((0x03, 0x0e, 0x03)),
                border: hex((0x00, 0x99, 0x00)),
                corner_r: 0.0,
                pad: 12.0,
                hint: "~20 lines (monospace)",
            },
        ),
        (
            "ui",
            Preset {
                label: "UI Label / Menu",
                font_size: 15.0,
                bold: true,
                mono: false,
                max_lines: 2,
                bg: hex((0x0a, 0x0a, 0x18)),
                fg: hex((0xff, 0xff, 0xff)),
                frame_bg: hex((0x18, 0x18, 0x3a)),
                border: hex((0x44, 0x44, 0xaa)),
                corner_r: 2.0,
                pad: 10.0,
                hint: "1–2 lines",
            },
        ),
        (
            "general",
            Preset {
                label: "General",
                font_size: 15.0,
                bold: false,
                mono: false,
                max_lines: 7,
                bg: hex((0x0d, 0x0d, 0x1a)),
                fg: hex((0xd8, 0xd8, 0xe8)),
                frame_bg: hex((0x16, 0x16, 0x2a)),
                border: hex((0x3a, 0x3a, 0x6a)),
                corner_r: 4.0,
                pad: 12.0,
                hint: "~7 lines",
            },
        ),
    ]
}

/// Map a `string_type` kind name to a preset key, as the Python table does.
pub fn preset_for_kind(kind: &str) -> &'static str {
    match kind {
        "DIALOGUE" => "dialogue",
        "QUEST" => "quest",
        "BOOK" => "book",
        "NOTE" => "note",
        "TERMINAL" => "terminal",
        "UI" | "SYSTEM" => "ui",
        _ => "general",
    }
}

/// Strip game markup so the renderer sees plain text.
pub fn clean_for_preview(text: &str) -> String {
    crate::quality::strip_markup(text)
        .replace("[PLYR]", "")
        .trim()
        .to_string()
}

/// What one render produced: line count, cap and whether it overflows.
#[derive(Debug, Clone, Copy)]
pub struct RenderStats {
    pub lines: usize,
    pub max_lines: usize,
    pub overflow: bool,
}

/// Paint the preset widget onto `ui` at a given canvas width and return stats.
///
/// Dialogue gets the game-accurate subtitle panel (stage-proportional font,
/// bottom-anchored box, speaker label above); every other preset is a framed
/// box at its native size.
pub fn render(
    ui: &mut egui::Ui,
    preset: &Preset,
    text: &str,
    canvas_w: f32,
    canvas_h: f32,
    speaker: Option<&str>,
) -> RenderStats {
    let clean = clean_for_preview(text);
    let available = canvas_w - 24.0;

    // canvas
    let (rect, _) = ui.allocate_exact_size(egui::vec2(available, canvas_h), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, preset.bg);

    let font_id = egui::FontId::new(
        preset.font_size,
        match (preset.mono, preset.bold) {
            (true, _) => egui::FontFamily::Monospace,
            (false, true) => egui::FontFamily::Proportional,
            (false, false) => egui::FontFamily::Proportional,
        },
    );

    // subtitle panel: stage-proportional geometry, bottom-anchored
    let (box_w, box_h, font_size, top_y, text_x) = if preset.label == "Dialogue / Subtitle" {
        let margin_x = (canvas_w * MARGIN_RATIO).max(8.0);
        let box_w = available - margin_x * 2.0;
        let font_scale = canvas_w / STAGE_W;
        let font_size = (NATIVE_FONT_PT * font_scale).max(8.0);
        let line_height = font_size * 1.35;
        let box_h = (canvas_h * BOX_H_RATIO).max(line_height + 16.0);
        let bottom_margin = (canvas_h * BOTTOM_RATIO).max(8.0);
        let top_y = rect.bottom() - bottom_margin - box_h;
        (box_w, box_h, font_size, top_y, rect.left() + margin_x)
    } else {
        // other presets: centred box at the preset's native proportions
        let scale = (available / 597.0).clamp(0.5, 2.0);
        let box_w = (597.0 * scale * 0.8).min(available - 16.0);
        let box_h = (canvas_h * 0.7).min(340.0 * scale);
        let top_y = rect.top() + (canvas_h - box_h) / 2.0;
        let x = rect.left() + (available - box_w) / 2.0;
        (box_w, box_h, preset.font_size, top_y, x)
    };

    let box_rect = egui::Rect::from_min_size(egui::pos2(text_x, top_y), egui::vec2(box_w, box_h));
    ui.painter()
        .rect_filled(box_rect, preset.corner_r, preset.frame_bg);
    ui.painter().rect_stroke(
        box_rect,
        preset.corner_r,
        egui::Stroke::new(1.0_f32, preset.border),
        egui::StrokeKind::Inside,
    );

    // speaker label above the dialogue panel
    let mut text_top = box_rect.top() + preset.pad;
    if let Some(name) = speaker {
        if preset.label == "Dialogue / Subtitle" {
            let name_size = (font_size * 0.82).max(7.0);
            let galley = ui.painter().layout_no_wrap(
                name.to_string(),
                egui::FontId::new(name_size, egui::FontFamily::Proportional),
                preset.fg.gamma_multiply(0.7),
            );
            ui.painter().galley(
                egui::pos2(text_x, box_rect.top() - galley.size().y - 4.0),
                galley,
                preset.fg,
            );
        }
    }

    // word-wrap into the box, honouring explicit newlines, and count lines
    let wrap_width = box_rect.width() - preset.pad * 2.0;
    let lines = wrap_lines(ui.painter(), &clean, font_id.clone(), wrap_width, font_size);
    let line_height = font_size * 1.35;
    for (i, line) in lines.iter().enumerate().take(preset.max_lines) {
        let galley = ui
            .painter()
            .layout_no_wrap(line.clone(), font_id.clone(), preset.fg);
        ui.painter().galley(
            egui::pos2(
                box_rect.left() + preset.pad,
                text_top + i as f32 * line_height,
            ),
            galley,
            preset.fg,
        );
    }
    text_top += lines.len().min(preset.max_lines) as f32 * line_height;
    let _ = text_top;

    let overflow = lines.len() > preset.max_lines;
    RenderStats {
        lines: lines.len(),
        max_lines: preset.max_lines,
        overflow,
    }
}

/// Word-wrap `text` to `box_w` pixels: same semantics as the Python helper —
/// split on whitespace, honour explicit newlines, an over-long word is placed
/// on its own line and clips.
fn wrap_lines(
    painter: &egui::Painter,
    text: &str,
    font_id: egui::FontId,
    box_w: f32,
    _font_size: f32,
) -> Vec<String> {
    // measurement needs a painter; the ui painter is fine for pure metrics
    let measure = |candidate: &str, painter: &egui::Painter| -> f32 {
        painter
            .layout_no_wrap(candidate.to_owned(), font_id.clone(), Color32::WHITE)
            .size()
            .x
    };
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                crate::trf!("{current} {word}", current = current, word = word)
            };
            if measure(&candidate, painter) <= box_w {
                current = candidate;
            } else {
                if !current.is_empty() {
                    lines.push(current);
                }
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}
