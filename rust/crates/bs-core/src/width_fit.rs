//! Port of `bethesda_strings/width_fit.py` — UI width-fit simulator.
//!
//! `font_checker` answers "can the game *draw* this character?". This module
//! answers the next question: "does the drawn string *fit the box*?".
//!
//! The measurement is exact (sum of per-glyph EM advances × font size, the same
//! summation the renderer performs minus kerning). The *budget* it is compared
//! against is a model, and the two are kept distinct via `Confidence`:
//! MEASURED (bounds AND font size from the game's SWF), DERIVED (bounds from
//! the SWF, size inferred from height) or ESTIMATED (neither).

use crate::font_checker::{parse_swf_glyphs, parse_ttf_glyphs, FontSource};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ── Font roles ────────────────────────────────────────────────────────────────
// Starfield renders Latin locales in NB Architekt and Cyrillic locales in the
// RF_* faces (NB Architekt has no Cyrillic coverage at all). Weight matters for
// width: RF_55_SB is ~19 % wider per glyph than RF_35_M.

pub const ROLE_BODY: &str = "body";
pub const ROLE_BOLD: &str = "bold";
pub const ROLE_LATIN: &str = "latin";

/// Bundled font directory (relative to the crate root: `data/fonts`).
pub fn fonts_dir() -> PathBuf {
    // The shipped faces live in the repository's data/fonts, two levels above
    // the crate. Fall back to a `data/fonts` next to the executable.
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.parent())
        .map(|p| p.join("data").join("fonts"));
    match repo {
        Some(p) if p.is_dir() => p,
        _ => PathBuf::from("data/fonts"),
    }
}

/// Ordered by preference; the first file that parses wins.
fn role_files(role: &str) -> &'static [&'static str] {
    match role {
        ROLE_BODY => &["RF_35_M.ttf", "NB_Architekt_Light.ttf"],
        ROLE_BOLD => &["RF_55_SB.ttf", "RF_55_M.ttf", "NB_Architekt.ttf"],
        ROLE_LATIN => &["NB_Architekt_Light.ttf", "RF_35_M.ttf"],
        _ => &["RF_35_M.ttf"],
    }
}

/// Fallback advance for a codepoint the font has no metric for. Deliberately
/// mid-range rather than 0 — a missing metric must never make a string look
/// *narrower* than it is, which would hide an overflow.
pub const FALLBACK_ADVANCE: f32 = 0.55;

// ── Placeholder handling ──────────────────────────────────────────────────────
// formatting tags (<font>, <br>) render as nothing — 0 px. value placeholders
// (<Alias=X>, %s, <mag>) render as *runtime text* of unknown length, so each is
// replaced by a representative sample of what the engine actually substitutes.

const ALIAS_SAMPLE: &str = "Vasco"; // a mid-length NPC/alias name
const NUMBER_SAMPLE: &str = "25"; // <mag>, <dur>, numeric format specifiers
const TEXT_SAMPLE: &str = "Item"; // generic %s-style string substitution

fn substitute_values(out: &str) -> String {
    let mut s = out.to_string();
    // Order matters: alias-style first (longer, more specific patterns win).
    let patterns: &[(&str, &str)] = &[
        ("<alias=", ALIAS_SAMPLE),
        ("[plyr]", ALIAS_SAMPLE),
        ("<globalvalue=", NUMBER_SAMPLE),
        ("<mag>", NUMBER_SAMPLE),
        ("<dur>", NUMBER_SAMPLE),
        ("<area>", NUMBER_SAMPLE),
        ("<repetitions>", NUMBER_SAMPLE),
        ("<basename>", TEXT_SAMPLE),
        ("<relat>", TEXT_SAMPLE),
    ];
    // case-insensitive tag replacement
    for (pat, sample) in patterns {
        let mut result = String::new();
        // do a scan on the original with lowercased compare
        let mut i = 0usize;
        let bytes = s.as_bytes();
        let pat_lower = pat.to_lowercase();
        let pat_bytes = pat_lower.as_bytes();
        while i < bytes.len() {
            if i + pat_bytes.len() <= bytes.len()
                && bytes[i..i + pat_bytes.len()]
                    .iter()
                    .zip(pat_bytes)
                    .all(|(a, b)| a.to_ascii_lowercase() == *b)
            {
                // find closing '>' (or end for [plyr])
                if *pat == "[plyr]" {
                    result.push_str(sample);
                    i += 6;
                    continue;
                }
                if let Some(close) = s[i..].find('>') {
                    result.push_str(sample);
                    i += close + 1;
                    continue;
                }
            }
            let ch_len = s[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            result.push_str(&s[i..i + ch_len]);
            i += ch_len;
        }
        s = result;
    }
    // printf-style: %d %s with optional positional
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let mut buf = String::from("%");
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    buf.push(d);
                    chars.next();
                } else {
                    break;
                }
            }
            if let Some('$') = chars.peek() {
                buf.push('$');
                chars.next();
            }
            match chars.peek() {
                Some('d') => {
                    chars.next();
                    out.push_str(NUMBER_SAMPLE);
                }
                Some('s') => {
                    chars.next();
                    out.push_str(TEXT_SAMPLE);
                }
                Some('f') => {
                    chars.next();
                    out.push_str(NUMBER_SAMPLE);
                }
                _ => out.push_str(&buf),
            }
        } else if c == '{' {
            // {N} placeholders
            let mut inner = String::new();
            let mut closed = false;
            for c2 in chars.by_ref() {
                if c2 == '}' {
                    closed = true;
                    break;
                }
                if c2.is_ascii_digit() {
                    inner.push(c2);
                } else {
                    inner.push(c2);
                    // give up: not a {N}
                    closed = false;
                    break;
                }
            }
            if closed && !inner.is_empty() {
                out.push_str(TEXT_SAMPLE);
            } else {
                out.push('{');
                out.push_str(&inner);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn strip_format_tags(text: &str) -> String {
    // </?font[^>]*> | </?color[^>]*> | <br/?> | </?[bi]> — case-insensitive.
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &text[i..];
            // find the tag name
            let after_open = &rest[1..];
            let after_open = after_open.trim_start_matches('/');
            let name: String = after_open
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            let name_lower = name.to_lowercase();
            let is_format = matches!(name_lower.as_str(), "font" | "color" | "br" | "b" | "i")
                && !name.is_empty();
            if is_format {
                if let Some(close) = rest.find('>') {
                    // <br/> and <br> both end at '>'
                    out.push_str("");
                    i += close + 1;
                    continue;
                }
            }
        }
        let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&text[i..i + ch_len]);
        i += ch_len;
    }
    out
}

fn contains_value_placeholder(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("<alias=")
        || lower.contains("[plyr]")
        || lower.contains("<globalvalue=")
        || ["<mag>", "<dur>", "<area>", "<repetitions>", "<basename>", "<relat>"]
            .iter()
            .any(|t| lower.contains(t))
        || has_printf_placeholder(text)
        || lower
            .split(|c: char| !c.is_ascii_digit())
            .any(|_| false)
        || text.matches('{').count() > 0 && has_numeric_placeholder(text)
}

/// `%d`, `%s`, `%2$s` — printf-style value placeholders.
fn has_printf_placeholder(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'$' {
                j += 1;
            }
            if j < bytes.len() && matches!(bytes[j], b's' | b'd' | b'f') {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn has_numeric_placeholder(text: &str) -> bool {
    // {N}
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(close) = text[i..].find('}') {
                let inner = &text[i + 1..i + close];
                if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
                    return true;
                }
                i += close;
            }
        }
        i += 1;
    }
    false
}

/// Return (what the player actually sees, contains_runtime_value).
///
/// Formatting tags are dropped; value placeholders become a representative
/// sample. The bool marks the result as an *estimate*.
pub fn render_text(text: &str) -> (String, bool) {
    let has_value = contains_value_placeholder(text);
    let out = strip_format_tags(text);
    let out = substitute_values(&out);
    (out, has_value)
}

// ── Font metrics ──────────────────────────────────────────────────────────────

/// Horizontal metrics for one font face, keyed by codepoint.
#[derive(Debug, Clone, Default)]
pub struct FontMetrics {
    pub name: String,
    /// codepoint → advance in EM fractions
    pub advances: HashMap<u32, f32>,
    pub role: String,
}

impl FontMetrics {
    pub fn new(name: &str, advances: HashMap<u32, f32>, role: &str) -> Self {
        Self {
            name: name.to_string(),
            advances,
            role: role.to_string(),
        }
    }

    pub fn advance(&self, ch: char) -> f32 {
        self.advances.get(&(ch as u32)).copied().unwrap_or(FALLBACK_ADVANCE)
    }

    /// Rendered width of `text` in pixels at `font_px` pixel size.
    pub fn measure(&self, text: &str, font_px: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let em: f32 = text.chars().map(|ch| self.advance(ch)).sum();
        em * font_px
    }

    /// Fraction of `text`'s characters that have a real (non-fallback) metric.
    pub fn coverage(&self, text: &str) -> f32 {
        if text.is_empty() {
            return 1.0;
        }
        let known = text.chars().filter(|ch| self.advances.contains_key(&(*ch as u32))).count();
        known as f32 / text.chars().count() as f32
    }
}

/// Load metrics for every font role from the bundled Starfield TTFs.
///
/// Returns `{role: FontMetrics}`, omitting roles whose files are missing or
/// unparseable. Empty when `data/fonts/` is absent entirely.
pub fn load_bundled_metrics() -> HashMap<String, FontMetrics> {
    let mut out: HashMap<String, FontMetrics> = HashMap::new();
    let dir = fonts_dir();
    for role in [ROLE_BODY, ROLE_BOLD, ROLE_LATIN] {
        for filename in role_files(role) {
            let path = dir.join(filename);
            if !path.is_file() {
                continue;
            }
            let sources = parse_ttf_glyphs(&path);
            if let Some(src) = sources.iter().find(|s| s.has_metrics()) {
                out.insert(role.to_string(), FontMetrics::new(&src.name, src.advances.clone(), role));
                break;
            }
        }
    }
    out
}

// ── fontconfig family → bundled face ──────────────────────────────────────────

fn family_files(family: &str) -> Option<&'static str> {
    match family {
        "RF_35_M" => Some("RF_35_M.ttf"),
        "RF_55_M" => Some("RF_55_M.ttf"),
        "RF_55_SB" => Some("RF_55_SB.ttf"),
        "NB Architekt" => Some("NB_Architekt.ttf"),
        "NB Architekt Light" => Some("NB_Architekt_Light.ttf"),
        _ => None,
    }
}

/// Which of our three roles a family stands in for.
pub fn role_for_family(family: &str) -> &'static str {
    match family {
        "RF_35_M" => ROLE_BODY,
        "RF_55_M" | "RF_55_SB" | "NB Architekt" => ROLE_BOLD,
        "NB Architekt Light" => ROLE_LATIN,
        _ => ROLE_BODY,
    }
}

/// Metrics for a fontconfig font family, or None if we do not ship that face.
///
/// Starfield also maps icon fonts (`Genesis Controller Buttons`) and faces we
/// do not bundle; those return None so the caller can say "cannot measure this
/// widget" rather than silently measuring with the wrong font.
pub fn load_metrics_for_family(family: &str) -> Option<FontMetrics> {
    let filename = family_files(family)?;
    let path = fonts_dir().join(filename);
    if !path.is_file() {
        return None;
    }
    let sources = parse_ttf_glyphs(&path);
    let src = sources.iter().find(|s| s.has_metrics())?;
    Some(FontMetrics::new(&src.name, src.advances.clone(), role_for_family(family)))
}

/// Merge user-supplied `FontSource`s (a game SWF/TTF) into one FontMetrics.
///
/// Earlier sources win on conflict. Returns None when none of them carried
/// advance widths — a SWF font tag without the `HasLayout` flag has glyphs but
/// no metrics, and guessing widths for it would defeat the point of the tool.
pub fn metrics_from_sources(sources: &[FontSource], role: &str, name: &str) -> Option<FontMetrics> {
    let mut merged: HashMap<u32, f32> = HashMap::new();
    let mut picked: Vec<String> = Vec::new();
    for src in sources {
        if src.advances.is_empty() {
            continue;
        }
        picked.push(src.name.clone());
        for (&cp, &adv) in &src.advances {
            merged.entry(cp).or_insert(adv);
        }
    }
    if merged.is_empty() {
        return None;
    }
    Some(FontMetrics {
        name: if name.is_empty() {
            picked.join(", ")
        } else {
            name.to_string()
        },
        advances: merged,
        role: role.to_string(),
    })
}

/// Parse a .swf/.ttf/.otf into FontSources (dispatching on extension).
pub fn load_font_file(path: &Path) -> Vec<FontSource> {
    let is_swf = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("swf"))
        .unwrap_or(false);
    if is_swf {
        parse_swf_glyphs(path)
    } else {
        parse_ttf_glyphs(path)
    }
}

// ── Widget specs ──────────────────────────────────────────────────────────────

/// How much of a widget's geometry is the game's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// bounds AND font size read from the game's SWF
    Measured,
    /// bounds from the SWF; font size inferred from height
    Derived,
    /// neither — a plausible default, user should verify
    Estimated,
}

impl Confidence {
    pub fn value(&self) -> &'static str {
        match self {
            Confidence::Measured => "measured",
            Confidence::Derived => "derived",
            Confidence::Estimated => "estimated",
        }
    }
}

/// A length-critical UI widget and the space its text has to fit in.
///
/// Budgets are in pixels on Starfield's 1920×1080 reference stage; they scale
/// with resolution, so the fit verdict is resolution-independent.
#[derive(Debug, Clone)]
pub struct WidgetSpec {
    pub key: String,
    pub label: String,
    /// usable text width, i.e. box width minus padding
    pub budget_px: f32,
    /// rendered font size in stage pixels
    pub font_px: f32,
    pub role: String,
    /// widget applies a CAPS transform before drawing
    pub uppercase: bool,
    pub confidence: Confidence,
    pub note: String,
    /// fontconfig-resolved face, when known ("RF_55_M")
    pub family: String,
}

impl WidgetSpec {
    /// Return a copy with a corrected budget (the dialog's budget editor).
    pub fn with_budget(&self, budget_px: f32) -> WidgetSpec {
        let mut copy = self.clone();
        copy.budget_px = budget_px;
        copy
    }

    /// Build a spec from a real `swf_widgets.TextField` read out of the game.
    ///
    /// The budget stops being a guess: `budget_px` becomes the field's authored
    /// width minus its margins, `font_px` the size the field actually renders
    /// at — MEASURED when the SWF declares one, DERIVED otherwise.
    pub fn from_text_field(field: &crate::swf_widgets::TextField, family: &str) -> WidgetSpec {
        let exact = field.font_size_source == Some(crate::swf_widgets::FontSizeSource::Declared);
        let mut note = field.font_class.clone();
        if !family.is_empty() {
            note = if note.is_empty() {
                family.to_string()
            } else {
                format!("{note} → {family}")
            };
        }
        if !exact {
            note.push_str("  (font size inferred from box height)");
        }
        WidgetSpec {
            key: format!("swf:{}:{}", field.swf, field.char_id),
            label: field.label(),
            budget_px: field.usable_width_px(),
            font_px: field.font_px,
            role: role_for_family(family).to_string(),
            uppercase: false, // the CAPS transform lives in ActionScript, not the SWF
            confidence: if exact {
                Confidence::Measured
            } else {
                Confidence::Derived
            },
            note: note.trim().to_string(),
            family: family.to_string(),
        }
    }
}

/// Length-critical widgets: single-line, fixed-width, clip on overflow.
/// Wrapping widgets (dialogue, books) are deliberately absent — they grow
/// downward instead of clipping.
pub fn widget_list() -> Vec<WidgetSpec> {
    vec![
        WidgetSpec {
            key: "button".into(),
            label: "Button".into(),
            budget_px: 300.0,
            font_px: 24.0,
            role: ROLE_BOLD.into(),
            uppercase: true,
            confidence: Confidence::Estimated,
            note: "Menu/dialog action buttons — drawn in caps.".into(),
            family: String::new(),
        },
        WidgetSpec {
            key: "menu_item".into(),
            label: "Menu label".into(),
            budget_px: 380.0,
            font_px: 26.0,
            role: ROLE_BODY.into(),
            uppercase: false,
            confidence: Confidence::Estimated,
            note: "Main/pause menu entries.".into(),
            family: String::new(),
        },
        WidgetSpec {
            key: "tab".into(),
            label: "Tab label".into(),
            budget_px: 220.0,
            font_px: 22.0,
            role: ROLE_BOLD.into(),
            uppercase: true,
            confidence: Confidence::Estimated,
            note: "Inventory/ship tab headers — the tightest widget.".into(),
            family: String::new(),
        },
        WidgetSpec {
            key: "item_name".into(),
            label: "Item name (list cell)".into(),
            budget_px: 420.0,
            font_px: 22.0,
            role: ROLE_BODY.into(),
            uppercase: false,
            confidence: Confidence::Estimated,
            note: "Inventory rows; long names truncate with an ellipsis.".into(),
            family: String::new(),
        },
        // These two are the real thing: bounds *and* font size read straight
        // out of the shipped SWFs — MEASURED while their neighbours are not.
        WidgetSpec {
            key: "hud_objective".into(),
            label: "HUD objective".into(),
            budget_px: 335.0,
            font_px: 18.0,
            role: ROLE_BOLD.into(),
            uppercase: false,
            confidence: Confidence::Measured,
            note: "hudmessagesmenu › QuestObjectiveText_tf ($MAIN_Font_Bold → RF_55_M).".into(),
            family: String::new(),
        },
        WidgetSpec {
            key: "notification".into(),
            label: "HUD notification".into(),
            budget_px: 317.0,
            font_px: 19.0,
            role: ROLE_BOLD.into(),
            uppercase: false,
            confidence: Confidence::Measured,
            note: "hudmenu › PromptMessageWidget.textField ($MAIN_Font_Bold → RF_55_M).".into(),
            family: String::new(),
        },
        WidgetSpec {
            key: "tooltip_title".into(),
            label: "Tooltip title".into(),
            budget_px: 340.0,
            font_px: 24.0,
            role: ROLE_BOLD.into(),
            uppercase: false,
            confidence: Confidence::Estimated,
            note: "Header line of an item tooltip.".into(),
            family: String::new(),
        },
    ]
}

pub fn widgets() -> HashMap<String, WidgetSpec> {
    widget_list().into_iter().map(|w| (w.key.clone(), w)).collect()
}

pub const DEFAULT_WIDGET: &str = "menu_item";

pub fn widget_keys() -> Vec<String> {
    widget_list().into_iter().map(|w| w.key).collect()
}

// ── Length-critical classification ────────────────────────────────────────────

const MAX_LABEL_CHARS: usize = 48;

fn has_sentence_punctuation(stripped: &str) -> bool {
    let chars: Vec<char> = stripped.chars().collect();
    for i in 0..chars.len() {
        if matches!(chars[i], '.' | '?' | '!') {
            if i + 1 == chars.len() {
                return true;
            }
            if chars[i + 1].is_whitespace() {
                return true;
            }
        }
    }
    false
}

/// True when `text` looks like a fixed-width label rather than prose.
pub fn is_length_critical(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let (rendered, _) = render_text(text);
    let stripped = rendered.trim();
    if stripped.is_empty() || stripped.contains('\n') {
        return false;
    }
    if stripped.chars().count() > MAX_LABEL_CHARS {
        return false;
    }
    !has_sentence_punctuation(stripped)
}

/// True when `text` has letters and none of them are lowercase.
fn is_all_caps(text: &str) -> bool {
    text.chars().any(char::is_alphabetic) && !text.chars().any(char::is_lowercase)
}

/// Best-guess widget class for `text`, or None when it is not length-critical.
///
/// A guess, and only a guess: a `.strings` entry carries no link to the SWF
/// text field that will draw it.
pub fn infer_widget_key(text: &str) -> Option<String> {
    if !is_length_critical(text) {
        return None;
    }
    let (rendered, _) = render_text(text);
    let stripped = rendered.trim();

    // ALL-CAPS short labels are almost always buttons/tabs in Bethesda UIs.
    if stripped.chars().count() <= 20 && is_all_caps(stripped) {
        return Some("button".to_string());
    }
    if stripped.chars().count() <= 14 {
        return Some("tab".to_string());
    }
    Some(DEFAULT_WIDGET.to_string())
}

// ── Fit checking ──────────────────────────────────────────────────────────────

/// The width verdict for one string in one widget.
#[derive(Debug, Clone)]
pub struct FitResult {
    pub row_index: usize,
    pub string_id: String,
    pub widget_key: String,
    pub source: String,
    pub translated: String,
    /// what is actually measured (tags resolved)
    pub rendered: String,
    pub width_px: f32,
    pub budget_px: f32,
    /// English source width in the same widget
    pub source_width_px: f32,
    pub fits: bool,
    /// 1.0 = every glyph had a real metric
    pub coverage: f32,
    /// contains <Alias=…>/%s — width is an estimate
    pub has_runtime_value: bool,
}

impl FitResult {
    pub fn overflow_px(&self) -> f32 {
        (self.width_px - self.budget_px).max(0.0)
    }

    /// Width as a fraction of the budget. >1.0 overflows.
    pub fn fill_ratio(&self) -> f32 {
        if self.budget_px <= 0.0 {
            return 0.0;
        }
        self.width_px / self.budget_px
    }

    /// Translated width ÷ English source width — the layout-independent signal.
    pub fn source_ratio(&self) -> f32 {
        if self.source_width_px <= 0.0 {
            return 0.0;
        }
        self.width_px / self.source_width_px
    }

    pub fn is_approximate(&self) -> bool {
        self.has_runtime_value || self.coverage < 1.0
    }
}

/// Measure `translated` against `widget`'s budget using real font metrics.
pub fn check_fit(
    translated: &str,
    widget: &WidgetSpec,
    metrics: &FontMetrics,
    source: &str,
    row_index: usize,
    string_id: &str,
) -> FitResult {
    let (rendered, has_value) = render_text(translated);
    let text = if widget.uppercase {
        rendered.to_uppercase()
    } else {
        rendered.clone()
    };

    let width = metrics.measure(&text, widget.font_px);

    let (src_rendered, _) = render_text(source);
    let src_text = if widget.uppercase {
        src_rendered.to_uppercase()
    } else {
        src_rendered
    };
    let src_width = metrics.measure(&src_text, widget.font_px);

    FitResult {
        row_index,
        string_id: string_id.to_string(),
        widget_key: widget.key.clone(),
        source: source.to_string(),
        translated: translated.to_string(),
        rendered,
        width_px: width,
        budget_px: widget.budget_px,
        source_width_px: src_width,
        fits: width <= widget.budget_px,
        coverage: metrics.coverage(&text),
        has_runtime_value: has_value,
    }
}

/// Aggregated width-check output.
#[derive(Debug, Clone, Default)]
pub struct WidthCheckResult {
    /// overflowing rows only, worst first
    pub results: Vec<FitResult>,
    /// every length-critical row, including fits
    pub measured: Vec<FitResult>,
    /// length-critical rows measured
    pub checked: usize,
    /// rows that wrap, so width is not their bug
    pub skipped_prose: usize,
    pub untranslated: usize,
    pub font_name: String,
}

impl WidthCheckResult {
    pub fn overflow_count(&self) -> usize {
        self.results.len()
    }

    /// Rows that fit but sit within `1 - threshold` of the edge, worst first.
    pub fn tight_fits(&self, threshold: f32) -> Vec<&FitResult> {
        let mut tight: Vec<&FitResult> = self
            .measured
            .iter()
            .filter(|r| r.fits && r.fill_ratio() >= threshold)
            .collect();
        tight.sort_by(|a, b| b.fill_ratio().partial_cmp(&a.fill_ratio()).unwrap_or(std::cmp::Ordering::Equal));
        tight
    }
}

/// One table row for `scan_rows`.
#[derive(Debug, Clone, Default)]
pub struct ScanRow {
    pub id: String,
    pub original: String,
    pub translated: String,
}

/// Width-check every length-critical translated string in `rows`.
///
/// Only overflowing rows come back — sorted worst-overflow first, so the most
/// broken label is the first thing the translator sees.
///
/// `widget_override` forces every row into one widget class (the "test all my
/// labels as buttons" mode); otherwise each row's class is inferred.
pub fn scan_rows(
    rows: &[ScanRow],
    metrics_by_role: &HashMap<String, FontMetrics>,
    budgets: Option<&HashMap<String, WidgetSpec>>,
    widget_override: Option<&str>,
) -> WidthCheckResult {
    let mut specs = widgets();
    if let Some(b) = budgets {
        for (k, v) in b {
            specs.insert(k.clone(), v.clone());
        }
    }

    let fallback_metrics = metrics_by_role
        .get(ROLE_BODY)
        .or_else(|| metrics_by_role.values().next());
    let Some(fallback_metrics) = fallback_metrics else {
        return WidthCheckResult::default();
    };

    let mut measured: Vec<FitResult> = Vec::new();
    let mut checked = 0usize;
    let mut skipped = 0usize;
    let mut untranslated = 0usize;

    for (row_index, row) in rows.iter().enumerate() {
        let translated = row.translated.trim().to_string();
        let source = row.original.clone();
        if translated.is_empty() {
            untranslated += 1;
            continue;
        }

        // The override picks the widget *class*; it never drags prose into the
        // width check. A wrapping paragraph cannot "overflow a button".
        let probe = if source.is_empty() { &translated } else { &source };
        if !is_length_critical(probe) {
            skipped += 1;
            continue;
        }

        let key = widget_override
            .map(str::to_string)
            .or_else(|| infer_widget_key(probe));
        let Some(key) = key else {
            skipped += 1;
            continue;
        };
        let Some(spec) = specs.get(&key) else {
            skipped += 1;
            continue;
        };

        let metrics = metrics_by_role
            .get(&spec.role)
            .unwrap_or(fallback_metrics);
        checked += 1;

        measured.push(check_fit(
            &translated,
            spec,
            metrics,
            &source,
            row_index,
            &row.id,
        ));
    }

    let mut overflowing: Vec<FitResult> = measured
        .iter()
        .filter(|r| !r.fits)
        .cloned()
        .collect();
    overflowing.sort_by(|a, b| b.overflow_px().partial_cmp(&a.overflow_px()).unwrap_or(std::cmp::Ordering::Equal));

    WidthCheckResult {
        results: overflowing,
        measured,
        checked,
        skipped_prose: skipped,
        untranslated,
        font_name: fallback_metrics.name.clone(),
    }
}
