//! Port of `bethesda_strings/swf_widgets.py` — real UI widget bounds, read out
//! of the game's own Scaleform SWFs.
//!
//! Ground truth: bounds + margins are exact; clip behaviour is exact (it is
//! what makes a field length-critical); font face is exact given a fontconfig.
//! Font size usually is NOT stated — Starfield sets it from ActionScript, so
//! only ~4 % of clipping fields declare one (in their HTML initial text).
//! `FontSizeSource` carries DECLARED vs DERIVED on every record because width
//! scales linearly with font size.

use crate::font_checker::parse_fontconfig;
use crate::swf::{
    decompress_swf, iter_tags, read_cstring, read_rect, skip_matrix, TAG_DEFINE_EDIT_TEXT,
    TAG_DEFINE_SPRITE, TAG_PLACE_OBJECT2, TAG_PLACE_OBJECT3, TAG_SYMBOL_CLASS, TWIPS,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Single-line field height ÷ font size, calibrated on the 24 shipped
/// Starfield fields that declare both (median 1.22, range 1.15–1.44).
pub const HEIGHT_TO_FONT_PX: f32 = 1.22;

/// Starfield ships a large-font accessibility variant of most menus
/// (`missionmenu_lrg.swf`). It is NOT universally tighter — the worst case is
/// decided per widget on capacity.
pub const LARGE_FONT_SUFFIX: &str = "_lrg";

/// Where a field's font size came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSizeSource {
    /// stated in the SWF (HTML `<font size=…>` or FontHeight)
    Declared,
    /// inferred from the field's height; approximate
    Derived,
}

/// What the large-font check actually found for one widget.
///
/// Four outcomes, and they are NOT interchangeable — three leave the chosen
/// widget unchanged, and a caller that reports them all as silence tells the
/// user nothing about whether the accessibility build was checked at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariantOutcome {
    /// the other build has less room, so it is the one measured
    Tighter,
    /// the twin exists and gives no less room; this already is the worst case
    NoTighter,
    /// a twin exists but cannot be identified, so it was NOT checked
    Ambiguous,
    /// this menu ships no other build of the widget
    NoVariant,
}

impl VariantOutcome {
    pub fn value(&self) -> &'static str {
        match self {
            VariantOutcome::Tighter => "tighter",
            VariantOutcome::NoTighter => "no_tighter",
            VariantOutcome::Ambiguous => "ambiguous",
            VariantOutcome::NoVariant => "no_variant",
        }
    }
}

/// One `DefineEditText` field: a real place the game draws a string.
#[derive(Debug, Clone, Default)]
pub struct TextField {
    /// source file stem, e.g. "buttonclips"
    pub swf: String,
    /// "BasicButton_Label.Label_tf", or "" if unnamed
    pub name: String,
    pub char_id: u16,

    /// authored bounds
    pub width_px: f32,
    pub height_px: f32,
    pub left_margin_px: f32,
    pub right_margin_px: f32,

    /// "$MAIN_Font_Bold" — resolve via fontconfig
    pub font_class: String,
    pub font_px: f32,
    pub font_size_source: Option<FontSizeSource>,

    pub multiline: bool,
    pub word_wrap: bool,
    pub auto_size: bool,
}

impl TextField {
    /// Width actually available to text, once margins are taken out.
    pub fn usable_width_px(&self) -> f32 {
        (self.width_px - self.left_margin_px - self.right_margin_px).max(0.0)
    }

    /// False for zero-width boxes, which the game sizes at runtime.
    pub fn is_measurable(&self) -> bool {
        self.usable_width_px() > 0.0 && self.font_px > 0.0
    }

    /// True for Starfield's `*_lrg` large-font accessibility menu variants.
    pub fn is_large_font(&self) -> bool {
        self.swf.ends_with(LARGE_FONT_SUFFIX)
    }

    /// The menu this field belongs to, with any `_lrg` suffix stripped.
    pub fn base_swf(&self) -> &str {
        if self.is_large_font() {
            &self.swf[..self.swf.len() - LARGE_FONT_SUFFIX.len()]
        } else {
            &self.swf
        }
    }

    /// How much text the box holds, in em — the font-size-independent measure.
    /// Lower = tighter.
    pub fn capacity_em(&self) -> f32 {
        if self.font_px <= 0.0 {
            return 0.0;
        }
        self.usable_width_px() / self.font_px
    }

    /// True when text cannot reflow, so overflow is *clipped* — length-critical.
    pub fn clips(&self) -> bool {
        !(self.multiline || self.word_wrap || self.auto_size)
    }

    /// True when both the bounds *and* the font size are the game's own.
    pub fn is_exact(&self) -> bool {
        self.font_size_source == Some(FontSizeSource::Declared)
    }

    /// Human-readable identity.
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            format!("{} › #{}", self.swf, self.char_id)
        } else {
            format!("{} › {}", self.swf, self.name)
        }
    }
}

// DefineEditText flag bits, MSB-first in the tag's 2-byte flags field.
const F_HAS_TEXT: u16 = 0x8000;
const F_WORD_WRAP: u16 = 0x4000;
const F_MULTILINE: u16 = 0x2000;
const F_HAS_TEXT_COLOR: u16 = 0x0400;
const F_HAS_MAX_LENGTH: u16 = 0x0200;
const F_HAS_FONT: u16 = 0x0100;
const F_HAS_FONT_CLASS: u16 = 0x0080;
const F_AUTO_SIZE: u16 = 0x0040;
const F_HAS_LAYOUT: u16 = 0x0020;

fn html_attr(text: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// Decoded DefineEditText tag body.
#[derive(Debug, Clone, Default)]
pub struct RawEditText {
    pub char_id: u16,
    pub width_px: f32,
    pub height_px: f32,
    pub left_margin_px: f32,
    pub right_margin_px: f32,
    pub font_class: String,
    pub font_px: Option<f32>,
    pub multiline: bool,
    pub word_wrap: bool,
    pub auto_size: bool,
}

/// Decode a DefineEditText tag body, or None if it is malformed.
///
/// The tag is a chain of optional fields whose presence is driven by the flags
/// word, so every one has to be consumed in order — skipping a present field
/// misaligns everything after it.
pub fn parse_edit_text(body: &[u8]) -> Option<RawEditText> {
    if body.len() < 4 {
        return None;
    }
    let char_id = u16::from_le_bytes([body[0], body[1]]);
    let ((xmin, xmax, ymin, ymax), mut pos) = read_rect(body, 2);
    if pos + 2 > body.len() {
        return None;
    }
    let flags = u16::from_be_bytes([body[pos], body[pos + 1]]);
    pos += 2;

    let has_font = flags & F_HAS_FONT != 0;
    let mut font_class = String::new();
    let mut font_height_twips: Option<u16> = None;

    if has_font {
        pos += 2; // FontID — the glyph source, not needed for geometry
    }
    if flags & F_HAS_FONT_CLASS != 0 {
        let (fc, p) = read_cstring(body, pos);
        font_class = fc;
        pos = p;
    }
    if has_font {
        if pos + 2 > body.len() {
            return None;
        }
        font_height_twips = Some(u16::from_le_bytes([body[pos], body[pos + 1]]));
        pos += 2;
    }
    if flags & F_HAS_TEXT_COLOR != 0 {
        pos += 4; // RGBA
    }
    if flags & F_HAS_MAX_LENGTH != 0 {
        pos += 2;
    }

    let mut left_margin = 0u16;
    let mut right_margin = 0u16;
    if flags & F_HAS_LAYOUT != 0 {
        if pos + 9 > body.len() {
            return None;
        }
        pos += 1; // Align
        left_margin = u16::from_le_bytes([body[pos], body[pos + 1]]);
        pos += 2;
        right_margin = u16::from_le_bytes([body[pos], body[pos + 1]]);
        pos += 2;
        pos += 4; // Indent SI16 + Leading SI16
    }

    let (_variable_name, pos) = read_cstring(body, pos);

    let mut initial_text = String::new();
    if flags & F_HAS_TEXT != 0 {
        let (t, _p) = read_cstring(body, pos);
        initial_text = t;
    }

    // Starfield leaves HasFont clear and states the size in the HTML initial
    // text instead ("<p align=…><font size=\"18\" …>"). Prefer a real
    // FontHeight when one exists; fall back to the HTML attribute.
    let font_px = match font_height_twips {
        Some(h) if h > 0 => Some(h as f32 / TWIPS),
        _ => html_attr(&initial_text, "size").and_then(|s| s.parse::<f32>().ok()),
    };

    if font_class.is_empty() {
        if let Some(face) = html_attr(&initial_text, "face") {
            font_class = face;
        }
    }

    Some(RawEditText {
        char_id,
        width_px: (xmax - xmin) as f32 / TWIPS,
        height_px: (ymax - ymin) as f32 / TWIPS,
        left_margin_px: left_margin as f32 / TWIPS,
        right_margin_px: right_margin as f32 / TWIPS,
        font_class,
        font_px,
        multiline: flags & F_MULTILINE != 0,
        word_wrap: flags & F_WORD_WRAP != 0,
        auto_size: flags & F_AUTO_SIZE != 0,
    })
}

// ── Naming: SymbolClass + sprite placements ───────────────────────────────────

fn parse_symbol_class(body: &[u8]) -> HashMap<u16, String> {
    let mut out = HashMap::new();
    if body.len() < 2 {
        return out;
    }
    let count = u16::from_le_bytes([body[0], body[1]]) as usize;
    let mut pos = 2usize;
    for _ in 0..count {
        if pos + 2 > body.len() {
            break;
        }
        let char_id = u16::from_le_bytes([body[pos], body[pos + 1]]);
        pos += 2;
        let (name, p) = read_cstring(body, pos);
        pos = p;
        out.insert(char_id, name);
    }
    out
}

/// Return `(placed_char_id, instance_name)` for a named placement, else None.
fn parse_place_object(body: &[u8], tag_type: u16) -> Option<(u16, String)> {
    if body.is_empty() {
        return None;
    }
    let flags = body[0];
    let mut pos = 1usize;
    if tag_type == TAG_PLACE_OBJECT3 {
        pos += 1; // second flags byte
    }
    pos += 2; // Depth

    let has_char = flags & 0x02 != 0;
    let has_matrix = flags & 0x04 != 0;
    let has_cxform = flags & 0x08 != 0;
    let has_ratio = flags & 0x10 != 0;
    let has_name = flags & 0x20 != 0;

    if !(has_char && has_name) {
        return None;
    }
    if pos + 2 > body.len() {
        return None;
    }
    let char_id = u16::from_le_bytes([body[pos], body[pos + 1]]);
    pos += 2;
    if has_matrix {
        pos = skip_matrix(body, pos);
    }
    if has_cxform {
        // Variable-width colour transform; rather than risk a misaligned read
        // of the name that follows, decline to name this placement.
        return None;
    }
    if has_ratio {
        pos += 2;
    }
    let (name, _) = read_cstring(body, pos);
    if name.is_empty() {
        None
    } else {
        Some((char_id, name))
    }
}

/// Map each placed character id → "SpriteClass.instance_name".
fn collect_names(data: &[u8]) -> HashMap<u16, String> {
    let mut symbols: HashMap<u16, String> = HashMap::new();
    let mut placements: HashMap<u16, (u16, String)> = HashMap::new();

    for tag in iter_tags(data, 0) {
        match tag.tag_type {
            TAG_SYMBOL_CLASS => symbols.extend(parse_symbol_class(&tag.body)),
            TAG_DEFINE_SPRITE => {
                if tag.body.len() < 4 {
                    continue;
                }
                let sprite_id = u16::from_le_bytes([tag.body[0], tag.body[1]]);
                // A sprite body is itself a tag stream, starting after
                // SpriteID UI16 + FrameCount UI16.
                for sub in iter_tags(&tag.body, 4) {
                    if sub.tag_type != TAG_PLACE_OBJECT2 && sub.tag_type != TAG_PLACE_OBJECT3 {
                        continue;
                    }
                    if let Some((placed_id, name)) = parse_place_object(&sub.body, sub.tag_type) {
                        placements.entry(placed_id).or_insert((sprite_id, name));
                    }
                }
            }
            _ => {}
        }
    }

    let mut names: HashMap<u16, String> = HashMap::new();
    for (char_id, (sprite_id, instance)) in placements {
        match symbols.get(&sprite_id) {
            Some(owner) => names.insert(char_id, format!("{owner}.{instance}")),
            None => names.insert(char_id, instance),
        };
    }
    names
}

// ── Scanning ──────────────────────────────────────────────────────────────────

/// Extract every text field from one already-decompressed SWF.
pub fn parse_swf_text_fields(data: &[u8], swf_name: &str) -> Vec<TextField> {
    let names = collect_names(data);
    let mut fields: Vec<TextField> = Vec::new();

    for tag in iter_tags(data, 0) {
        if tag.tag_type != TAG_DEFINE_EDIT_TEXT {
            continue;
        }
        let Some(raw) = parse_edit_text(&tag.body) else { continue };

        let (font_px, size_source) = match raw.font_px {
            Some(px) if px > 0.0 => (px, FontSizeSource::Declared),
            _ => {
                // Not stated — infer from the box height. Approximate by
                // construction, and flagged as such.
                let derived = (raw.height_px / HEIGHT_TO_FONT_PX * 10.0).round() / 10.0;
                (derived, FontSizeSource::Derived)
            }
        };
        if font_px <= 0.0 {
            continue;
        }

        fields.push(TextField {
            swf: swf_name.to_string(),
            name: names.get(&raw.char_id).cloned().unwrap_or_default(),
            char_id: raw.char_id,
            width_px: raw.width_px,
            height_px: raw.height_px,
            left_margin_px: raw.left_margin_px,
            right_margin_px: raw.right_margin_px,
            font_class: raw.font_class,
            font_px,
            font_size_source: Some(size_source),
            multiline: raw.multiline,
            word_wrap: raw.word_wrap,
            auto_size: raw.auto_size,
        });
    }
    fields
}

/// Extract every text field from a SWF on disk.
pub fn parse_swf_file(path: &Path) -> Vec<TextField> {
    let Ok(raw) = std::fs::read(path) else { return Vec::new() };
    let Some(data) = decompress_swf(&raw) else { return Vec::new() };
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    parse_swf_text_fields(&data, &stem)
}

/// Identity of a widget across the standard and large-font builds of a menu.
///
/// Deliberately NOT keyed on character id: the two menus are compiled
/// separately, so ids drift and pairing on them produces nonsense. Keyed on
/// the box the widget occupies — same menu, same field name, same usable width.
fn variant_key(field: &TextField) -> (String, String, u32) {
    (
        field.base_swf().to_string(),
        field.name.clone(),
        (field.usable_width_px() * 10.0).round() as u32,
    )
}

/// Every text field found in a game's UI, plus its font-class → family map.
/// (base_swf, field_name, usable_width) → candidate variant indices.
pub type VariantCache = std::cell::RefCell<Option<HashMap<(String, String, u32), Vec<usize>>>>;

pub struct WidgetCatalogue {
    pub fields: Vec<TextField>,
    /// "$MAIN_Font_Bold" → "RF_55_M"
    pub font_map: HashMap<String, String>,
    pub swf_count: usize,
    /// (base_swf, field_name, usable_width) → candidate variant indices.
    variant_cache: VariantCache,
}

impl Default for WidgetCatalogue {
    fn default() -> Self {
        Self {
            fields: Vec::new(),
            font_map: HashMap::new(),
            swf_count: 0,
            variant_cache: std::cell::RefCell::new(None),
        }
    }
}

impl WidgetCatalogue {
    pub fn new(fields: Vec<TextField>, font_map: HashMap<String, String>, swf_count: usize) -> Self {
        Self {
            fields,
            font_map,
            swf_count,
            variant_cache: std::cell::RefCell::new(None),
        }
    }

    /// The fields where width is a real failure mode: they clip, and they measure.
    pub fn clipping(&self) -> Vec<&TextField> {
        self.fields.iter().filter(|f| f.clips() && f.is_measurable()).collect()
    }

    /// Font family this field renders in, per fontconfig ("" if unmapped).
    pub fn resolve_family(&self, field: &TextField) -> String {
        self.font_map.get(&field.font_class).cloned().unwrap_or_default()
    }

    fn variant_index(&self) -> std::cell::Ref<'_, HashMap<(String, String, u32), Vec<usize>>> {
        if self.variant_cache.borrow().is_none() {
            let mut index: HashMap<(String, String, u32), Vec<usize>> = HashMap::new();
            for (i, candidate) in self.fields.iter().enumerate() {
                if candidate.is_measurable() {
                    index.entry(variant_key(candidate)).or_default().push(i);
                }
            }
            *self.variant_cache.borrow_mut() = Some(index);
        }
        std::cell::Ref::map(self.variant_cache.borrow(), |c| c.as_ref().unwrap())
    }

    fn key_group_indices(&self, field: &TextField) -> Vec<usize> {
        self.variant_index()
            .get(&variant_key(field))
            .cloned()
            .unwrap_or_default()
    }

    /// `field` together with its counterpart in the other font-size build.
    ///
    /// Only an **unambiguous 1:1** pairing counts. A single menu often reuses
    /// one field name for several boxes of the same width (`text_tf` alone
    /// appears 146 times across the shipped UI) — the pair is refused rather
    /// than guessed.
    pub fn variants(&self, field: &TextField) -> Vec<TextField> {
        let group: Vec<TextField> = self
            .key_group_indices(field)
            .into_iter()
            .map(|i| self.fields[i].clone())
            .collect();
        let standard = group.iter().filter(|f| !f.is_large_font()).count();
        let large = group.iter().filter(|f| f.is_large_font()).count();
        if standard > 1 || large > 1 {
            return vec![field.clone()]; // ambiguous — refuse to pair
        }
        if group.is_empty() {
            vec![field.clone()]
        } else {
            group
        }
    }

    /// The tightest build of `field` — its large-font twin where that is
    /// tighter. Returns `field` itself when the menu has no large-font
    /// variant, or when the variant is no tighter.
    pub fn worst_case(&self, field: &TextField) -> TextField {
        self.worst_case_with_reason(field).0
    }

    /// `worst_case`, plus *why* — so a UI can say whether the check applied.
    pub fn worst_case_with_reason(&self, field: &TextField) -> (TextField, VariantOutcome) {
        let variants = self.variants(field);
        let tightest = variants
            .iter()
            .min_by(|a, b| {
                a.capacity_em()
                    .partial_cmp(&b.capacity_em())
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.swf.cmp(&b.swf))
            })
            .cloned()
            .unwrap_or_else(|| field.clone());
        if tightest.capacity_em() < field.capacity_em() {
            return (tightest, VariantOutcome::Tighter);
        }
        if variants.len() > 1 {
            return (field.clone(), VariantOutcome::NoTighter);
        }
        // Nothing to compare against — but say *why*: a twin the key cannot
        // resolve is a check that did not happen, not a menu without one.
        if self
            .key_group_indices(field)
            .into_iter()
            .any(|i| self.fields[i].is_large_font() != field.is_large_font())
        {
            return (field.clone(), VariantOutcome::Ambiguous);
        }
        (field.clone(), VariantOutcome::NoVariant)
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }
}

/// Catalogue ordering: exact-size fields first, then widest, then by name.
pub fn sort_key(field: &TextField) -> (u8, std::cmp::Ordering, String) {
    (
        if field.is_exact() { 0 } else { 1 },
        field
            .usable_width_px()
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal),
        field.label(),
    )
}

/// Collapse fields that are identical in every dimension a translator cares
/// about. The same component is compiled into many menu SWFs, so the raw
/// catalogue is mostly repeats of a handful of real widgets.
pub fn dedupe(fields: &[TextField]) -> Vec<TextField> {
    let mut seen: HashMap<(String, u32, u32, String), TextField> = HashMap::new();
    for f in fields {
        let key = (
            f.name.clone(),
            (f.usable_width_px() * 10.0).round() as u32,
            (f.font_px * 10.0).round() as u32,
            f.font_class.clone(),
        );
        seen.entry(key).or_insert_with(|| f.clone());
    }
    let mut out: Vec<TextField> = seen.into_values().collect();
    out.sort_by(|a, b| {
        a.is_exact()
            .cmp(&b.is_exact())
            .then_with(|| b.usable_width_px().partial_cmp(&a.usable_width_px()).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.label().cmp(&b.label()))
    });
    out
}

/// Load the font-class → family map from any fontconfig*.txt in Interface/.
///
/// Starfield ships one per language (`fontconfig_uk.txt`), and they agree on
/// the class names, so the first readable one is enough.
fn find_fontconfig(data_dir: &Path) -> HashMap<String, String> {
    let interface = data_dir.join("Interface");
    if !interface.is_dir() {
        return HashMap::new();
    }
    let mut configs: Vec<PathBuf> = std::fs::read_dir(&interface)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("fontconfig") && n.ends_with(".txt"))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    configs.sort();
    for path in configs {
        let (mappings, _libs) = parse_fontconfig(&path);
        if !mappings.is_empty() {
            return mappings;
        }
    }
    HashMap::new()
}

/// Yield (name, raw_bytes) for every UI SWF: loose `Interface/*.swf` first,
/// then `*Interface*.ba2` archives (loose shadows archived — exactly how the
/// game itself resolves them).
fn iter_swf_sources(data_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let interface = data_dir.join("Interface");
    if interface.is_dir() {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&interface)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("swf"))
                            .unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default();
        paths.sort();
        for path in paths {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                seen.insert(name.to_lowercase());
            }
            if let Ok(raw) = std::fs::read(&path) {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                out.push((stem, raw));
            }
        }
    }

    let mut archives: Vec<PathBuf> = std::fs::read_dir(data_dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.to_lowercase().contains("interface") && n.to_lowercase().ends_with(".ba2"))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    archives.sort();
    for archive in archives {
        let Ok(mut ba2) = crate::ba2_handler::Ba2File::open(&archive) else { continue };
        for entry in ba2.list_files() {
            if !entry.to_lowercase().ends_with(".swf") {
                continue;
            }
            let base = Path::new(&entry.replace('\\', "/"))
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            if seen.contains(&base.to_lowercase()) {
                continue;
            }
            seen.insert(base.to_lowercase());
            if let Ok(raw) = ba2.extract(&entry) {
                let stem = Path::new(&base)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_string();
                out.push((stem, raw));
            }
        }
    }
    out
}

/// Build the widget catalogue for a game Data directory.
///
/// Reads loose `Interface/*.swf` and any `*Interface*.ba2`, so it works on a
/// vanilla install (everything archived) and on a modded/unpacked one alike.
pub fn scan_game_ui(data_dir: &Path) -> WidgetCatalogue {
    let mut fields: Vec<TextField> = Vec::new();
    let mut count = 0usize;
    for (name, raw) in iter_swf_sources(data_dir) {
        count += 1;
        if let Some(data) = decompress_swf(&raw) {
            fields.extend(parse_swf_text_fields(&data, &name));
        }
    }
    WidgetCatalogue::new(fields, find_fontconfig(data_dir), count)
}
