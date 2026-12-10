//! Port of `bethesda_strings/font_checker.py` — glyph coverage + horizontal
//! metrics from Bethesda font sources (Scaleform SWF DefineFont2/3 tags,
//! TTF/OTF, fontconfig.txt), plus a built-in conservative safe set.

use crate::swf::{decompress_swf, iter_tags, TAG_DEFINE_FONT2, TAG_DEFINE_FONT3};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

// ── Always-problematic characters ─────────────────────────────────────────────
const ALWAYS_BAD: &[u32] = &[
    0x00AD, // SOFT HYPHEN — causes layout bugs in Scaleform
    0x00A0, // NO-BREAK SPACE — often renders as tofu
    0x200B, // ZERO WIDTH SPACE
    0x200C, // ZERO WIDTH NON-JOINER
    0x200D, // ZERO WIDTH JOINER
    0x2060, // WORD JOINER
    0xFEFF, // ZERO WIDTH NO-BREAK SPACE / BOM
    0x202F, // NARROW NO-BREAK SPACE
    0x2028, // LINE SEPARATOR
    0x2029, // PARAGRAPH SEPARATOR
];

/// Maps codepoint → suggested replacement string ("" = delete).
pub fn suggested_fix_for(cp: u32) -> Option<&'static str> {
    Some(match cp {
        0x2014 => "-",
        0x2013 => "-",
        0x2012 => "-",
        0x2026 => "...",
        0x00A0 => " ",
        0x202F => " ",
        0x00AD => "",
        0x2060 => "",
        0xFEFF => "",
        0x200B => "",
        0x200C => "",
        0x200D => "",
        0x201C => "\"",
        0x201D => "\"",
        0x2018 => "'",
        0x2019 => "'",
        0x02BC => "'",
        0x02B9 => "'",
        0x00AB => "\"",
        0x00BB => "\"",
        0x2039 => "'",
        0x203A => "'",
        0x2011 => "-",
        0x2010 => "-",
        0x2015 => "-",
        0x00B4 => "'",
        0x0060 => "'",
        _ => return None,
    })
}

pub use suggested_fix_for as SUGGESTED_FIXES_LOOKUP;

/// Conservative set of codepoints safe in most Bethesda Starfield fonts.
fn builtin_safe_set() -> HashSet<u32> {
    let mut codes: HashSet<u32> = HashSet::new();
    codes.extend(0x0020..0x007F); // ASCII printable
    codes.extend(0x00A1..0x0100); // Latin-1 Supplement (minus NBSP)
    codes.extend(0x0100..0x0180); // Latin Extended-A
    for &b in ALWAYS_BAD {
        codes.remove(&b);
    }
    codes.extend(0x0400..0x0500); // full Cyrillic block
    codes.extend(0x0500..0x0530); // Cyrillic Supplement
    codes.extend(0x2000..0x2070); // General Punctuation
    codes.extend(0x20A0..0x20D0); // Currency symbols
    codes.extend(0x0370..0x0400); // Greek
    for &cp in &[
        0x2190, 0x2192, 0x2194, 0x2193, 0x2191, // arrows
        0x00D7, 0x00F7, // × ÷
        0x00B0, 0x00B1, 0x00B2, 0x00B3, // ° ± ² ³
        0x00B5, 0x00B6, // µ ¶
        0x00BD, 0x00BC, 0x00BE, // fractions
    ] {
        codes.insert(cp);
    }
    codes
}

/// A single loaded font with its glyph coverage and horizontal metrics.
///
/// `advances` maps codepoint → horizontal advance as a **fraction of the EM
/// square**, normalised at parse time so callers never see raw font units.
#[derive(Debug, Clone)]
pub struct FontSource {
    pub name: String,
    pub path: PathBuf,
    pub codepoints: HashSet<u32>,
    /// "swf", "ttf" or "builtin"
    pub source_type: String,
    pub advances: HashMap<u32, f32>,
}

impl FontSource {
    pub fn glyph_count(&self) -> usize {
        self.codepoints.len()
    }

    /// True when this font carries usable horizontal advance widths.
    pub fn has_metrics(&self) -> bool {
        !self.advances.is_empty()
    }
}

// EM square of the glyph/advance coordinate space, per font tag. DefineFont3
// multiplies DefineFont2's coordinates by 20 to buy sub-unit precision.
const SWF_UPEM_DEFINEFONT2: f32 = 1024.0;
const SWF_UPEM_DEFINEFONT3: f32 = 20480.0;

/// Extract (font_name, codepoint_set, advances) from a DefineFont2/3 tag body.
///
/// `advances` is empty unless the tag sets `FontFlagsHasLayout` (0x80) — the
/// flag that makes the FontAdvanceTable present.
pub fn parse_definefont2(body: &[u8], units_per_em: f32) -> (String, HashSet<u32>, HashMap<u32, f32>) {
    if body.len() < 6 {
        return (String::new(), HashSet::new(), HashMap::new());
    }
    let mut pos = 0usize;
    pos += 2; // FontID UI16
    let flags = body[pos];
    pos += 1;
    let has_layout = flags & 0x80 != 0;
    let wide_offsets = flags & 0x08 != 0;
    let wide_codes = flags & 0x04 != 0;
    pos += 1; // LanguageCode UI8

    if pos >= body.len() {
        return (String::new(), HashSet::new(), HashMap::new());
    }
    let name_len = body[pos] as usize;
    pos += 1;
    if pos + name_len > body.len() {
        return (String::new(), HashSet::new(), HashMap::new());
    }
    let font_name = String::from_utf8_lossy(&body[pos..pos + name_len])
        .trim_end_matches('\0')
        .to_string();
    pos += name_len;

    if pos + 2 > body.len() {
        return (font_name, HashSet::new(), HashMap::new());
    }
    let num_glyphs = u16::from_le_bytes([body[pos], body[pos + 1]]) as usize;
    pos += 2;
    if num_glyphs == 0 {
        return (font_name, HashSet::new(), HashMap::new());
    }

    let offset_table_start = pos;
    let offset_size = if wide_offsets { 4 } else { 2 };
    pos += num_glyphs * offset_size;

    if pos + offset_size > body.len() {
        return (font_name, HashSet::new(), HashMap::new());
    }
    let code_table_offset = if wide_offsets {
        u32::from_le_bytes([body[pos], body[pos + 1], body[pos + 2], body[pos + 3]]) as usize
    } else {
        u16::from_le_bytes([body[pos], body[pos + 1]]) as usize
    };

    let code_table_pos = offset_table_start + code_table_offset;
    let code_size = if wide_codes { 2 } else { 1 };
    if code_table_pos + num_glyphs * code_size > body.len() {
        return (font_name, HashSet::new(), HashMap::new());
    }

    // Keep glyph order — the FontAdvanceTable is indexed by glyph, not codepoint.
    let mut glyph_codes: Vec<u32> = Vec::with_capacity(num_glyphs);
    for i in 0..num_glyphs {
        let p = code_table_pos + i * code_size;
        let code = if wide_codes {
            u16::from_le_bytes([body[p], body[p + 1]]) as u32
        } else {
            body[p] as u32
        };
        glyph_codes.push(code);
    }
    let codes: HashSet<u32> = glyph_codes.iter().copied().collect();

    let mut advances: HashMap<u32, f32> = HashMap::new();
    if has_layout && units_per_em > 0.0 {
        // Layout section directly follows the CodeTable:
        //   FontAscent SI16 | FontDescent SI16 | FontLeading SI16
        //   FontAdvanceTable SI16[NumGlyphs]
        let layout_pos = code_table_pos + num_glyphs * code_size + 6;
        if layout_pos + num_glyphs * 2 <= body.len() {
            for (i, code) in glyph_codes.iter().enumerate() {
                let raw = i16::from_le_bytes([
                    body[layout_pos + i * 2],
                    body[layout_pos + i * 2 + 1],
                ]);
                if raw < 0 {
                    continue;
                }
                // A codepoint can be listed twice; first glyph wins.
                advances.entry(*code).or_insert(raw as f32 / units_per_em);
            }
        }
    }

    (font_name, codes, advances)
}

/// Parse a Scaleform SWF file and return one FontSource per embedded font.
pub fn parse_swf_glyphs(path: &Path) -> Vec<FontSource> {
    let Ok(raw) = std::fs::read(path) else { return Vec::new() };
    let Some(data) = decompress_swf(&raw) else { return Vec::new() };

    let mut sources: Vec<FontSource> = Vec::new();
    for tag in iter_tags(&data, 0) {
        if tag.tag_type != TAG_DEFINE_FONT2 && tag.tag_type != TAG_DEFINE_FONT3 {
            continue;
        }
        // DefineFont3 stores glyph + advance coordinates 20× larger than
        // DefineFont2, so its EM square is 20480 rather than 1024 units.
        let units_per_em = if tag.tag_type == TAG_DEFINE_FONT3 {
            SWF_UPEM_DEFINEFONT3
        } else {
            SWF_UPEM_DEFINEFONT2
        };
        let (font_name, codes, advances) = parse_definefont2(&tag.body, units_per_em);
        if !codes.is_empty() {
            sources.push(FontSource {
                name: if font_name.is_empty() {
                    format!("Font_{}", sources.len())
                } else {
                    font_name
                },
                path: path.to_path_buf(),
                codepoints: codes,
                source_type: "swf".into(),
                advances,
            });
        }
    }
    sources
}

// ── TTF / OTF parser ──────────────────────────────────────────────────────────

fn be_u16(raw: &[u8], pos: usize) -> Option<u16> {
    raw.get(pos..pos + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}
fn be_i16(raw: &[u8], pos: usize) -> Option<i16> {
    raw.get(pos..pos + 2).map(|b| i16::from_be_bytes([b[0], b[1]]))
}
fn be_u32(raw: &[u8], pos: usize) -> Option<u32> {
    raw.get(pos..pos + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Parse a cmap format-4 subtable (BMP Unicode) → {codepoint: glyph_id}.
fn read_cmap4(raw: &[u8], sub: usize) -> HashMap<u32, u16> {
    let mut gids = HashMap::new();
    if sub + 14 > raw.len() {
        return gids;
    }
    let seg_count_x2 = match be_u16(raw, sub + 6) {
        Some(v) => v as usize,
        None => return gids,
    };
    let seg_count = seg_count_x2 / 2;
    let end_off = sub + 14;
    if end_off + seg_count_x2 + 2 + seg_count_x2 * 3 > raw.len() {
        return gids;
    }
    let end_codes: Vec<u16> = (0..seg_count)
        .map(|i| be_u16(raw, end_off + i * 2).unwrap_or(0))
        .collect();
    let start_off = end_off + seg_count_x2 + 2;
    let start_codes: Vec<u16> = (0..seg_count)
        .map(|i| be_u16(raw, start_off + i * 2).unwrap_or(0))
        .collect();
    let delta_off = start_off + seg_count_x2;
    let deltas: Vec<i16> = (0..seg_count)
        .map(|i| be_i16(raw, delta_off + i * 2).unwrap_or(0))
        .collect();
    let range_off = delta_off + seg_count_x2;
    let ranges: Vec<u16> = (0..seg_count)
        .map(|i| be_u16(raw, range_off + i * 2).unwrap_or(0))
        .collect();

    for i in 0..seg_count {
        let (s, e, d, ro) = (start_codes[i], end_codes[i], deltas[i], ranges[i]);
        if s == 0xFFFF {
            break;
        }
        for c in s..=e {
            let gid = if ro == 0 {
                (c as i32 + d as i32) as u16
            } else {
                let idx = range_off + i * 2 + ro as usize + (c - s) as usize * 2;
                if idx + 2 > raw.len() {
                    continue;
                }
                let g = be_u16(raw, idx).unwrap_or(0);
                if g != 0 {
                    (g as i32 + d as i32) as u16
                } else {
                    0
                }
            };
            if gid != 0 {
                gids.insert(c as u32, gid);
            }
        }
    }
    gids
}

/// Parse a cmap format-12 subtable (full Unicode) → {codepoint: glyph_id}.
fn read_cmap12(raw: &[u8], sub: usize) -> HashMap<u32, u16> {
    let mut gids = HashMap::new();
    if sub + 16 > raw.len() {
        return gids;
    }
    let n_groups = match be_u32(raw, sub + 12) {
        Some(v) => v as usize,
        None => return gids,
    };
    let base = sub + 16;
    if base + n_groups * 12 > raw.len() {
        return gids;
    }
    for i in 0..n_groups {
        let o = base + i * 12;
        let start = be_u32(raw, o).unwrap_or(0);
        let end = be_u32(raw, o + 4).unwrap_or(0);
        let start_gid = be_u32(raw, o + 8).unwrap_or(0);
        for c in start..=end {
            gids.insert(c, (start_gid + (c - start)) as u16);
        }
    }
    gids
}

/// Return {codepoint: advance as a fraction of the EM square} from a TTF.
///
/// Reads `head` for unitsPerEm, `hhea` for numberOfHMetrics and `hmtx` for the
/// advances themselves. Glyphs beyond numberOfHMetrics are monospaced tail
/// glyphs that all share the final advance.
fn read_hmtx(raw: &[u8], tables: &HashMap<String, usize>, cmap: &HashMap<u32, u16>) -> HashMap<u32, f32> {
    let mut out = HashMap::new();
    let (Some(&head), Some(&hhea), Some(&hmtx)) = (
        tables.get("head"),
        tables.get("hhea"),
        tables.get("hmtx"),
    ) else {
        return out;
    };
    if head + 20 > raw.len() || hhea + 36 > raw.len() {
        return out;
    }
    let units_per_em = be_u16(raw, head + 18).unwrap_or(0) as f32;
    let num_h_metrics = be_u16(raw, hhea + 34).unwrap_or(0) as usize;
    if units_per_em <= 0.0 || num_h_metrics == 0 {
        return out;
    }
    if hmtx + num_h_metrics * 4 > raw.len() {
        return out;
    }

    let raw_advances: Vec<u16> = (0..num_h_metrics)
        .map(|i| be_u16(raw, hmtx + i * 4).unwrap_or(0))
        .collect();
    let last = *raw_advances.last().unwrap_or(&0);

    for (&cp, &gid) in cmap {
        let adv = if (gid as usize) < num_h_metrics {
            raw_advances[gid as usize]
        } else {
            last
        };
        out.insert(cp, adv as f32 / units_per_em);
    }
    out
}

/// Return the font family name (nameID=1) from a TTF name table.
fn read_ttf_name(raw: &[u8], name_off: usize) -> String {
    if name_off + 6 > raw.len() {
        return String::new();
    }
    let count = be_u16(raw, name_off + 2).unwrap_or(0) as usize;
    let str_off = name_off + be_u16(raw, name_off + 4).unwrap_or(0) as usize;
    for i in 0..count {
        let b = name_off + 6 + i * 12;
        if b + 12 > raw.len() {
            break;
        }
        let plat = be_u16(raw, b).unwrap_or(0);
        let name_id = be_u16(raw, b + 6).unwrap_or(0);
        let length = be_u16(raw, b + 8).unwrap_or(0) as usize;
        let offset = be_u16(raw, b + 10).unwrap_or(0) as usize;
        if name_id != 1 {
            continue;
        }
        let s = str_off + offset;
        if s + length > raw.len() {
            continue;
        }
        return match plat {
            3 => {
                let (cow, _, _) = encoding_rs::UTF_16BE.decode(&raw[s..s + length]);
                cow.into_owned()
            }
            _ => String::from_utf8_lossy(&raw[s..s + length]).into_owned(),
        };
    }
    String::new()
}

/// Parse a TTF/OTF file and return a single FontSource.
pub fn parse_ttf_glyphs(path: &Path) -> Vec<FontSource> {
    let Ok(raw) = std::fs::read(path) else { return Vec::new() };
    if raw.len() < 12 {
        return Vec::new();
    }

    let num_tables = be_u16(&raw, 4).unwrap_or(0) as usize;
    let mut tables: HashMap<String, usize> = HashMap::new();
    for i in 0..num_tables {
        let b = 12 + i * 16;
        if b + 16 > raw.len() {
            break;
        }
        let tag = String::from_utf8_lossy(&raw[b..b + 4]).into_owned();
        let offset = be_u32(&raw, b + 8).unwrap_or(0) as usize;
        tables.insert(tag, offset);
    }

    let Some(&cmap) = tables.get("cmap") else { return Vec::new() };
    if cmap + 4 > raw.len() {
        return Vec::new();
    }

    let num_enc = be_u16(&raw, cmap + 2).unwrap_or(0) as usize;
    let mut best_sub: Option<usize> = None;
    let mut best_fmt: i32 = -1;
    for i in 0..num_enc {
        let b = cmap + 4 + i * 8;
        if b + 8 > raw.len() {
            break;
        }
        let plat = be_u16(&raw, b).unwrap_or(0);
        let enc = be_u16(&raw, b + 2).unwrap_or(0);
        let sub = cmap + be_u32(&raw, b + 4).unwrap_or(0) as usize;
        if sub + 2 > raw.len() {
            continue;
        }
        let fmt = be_u16(&raw, sub).unwrap_or(0) as i32;
        if plat == 3 && enc == 10 && fmt == 12 {
            best_sub = Some(sub);
            best_fmt = 12;
            break;
        }
        if plat == 3 && enc == 1 && fmt == 4 && best_fmt < 4 {
            best_sub = Some(sub);
            best_fmt = 4;
        }
    }

    let Some(best_sub) = best_sub else { return Vec::new() };
    let cmap_gids = if best_fmt == 12 {
        read_cmap12(&raw, best_sub)
    } else {
        read_cmap4(&raw, best_sub)
    };
    if cmap_gids.is_empty() {
        return Vec::new();
    }

    let advances = read_hmtx(&raw, &tables, &cmap_gids);

    let font_name = match tables.get("name") {
        Some(&name_off) => {
            let n = read_ttf_name(&raw, name_off);
            if n.is_empty() {
                path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string()
            } else {
                n
            }
        }
        None => path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string(),
    };

    vec![FontSource {
        name: font_name,
        path: path.to_path_buf(),
        codepoints: cmap_gids.keys().copied().collect(),
        source_type: "ttf".into(),
        advances,
    }]
}

// ── fontconfig.txt parser ─────────────────────────────────────────────────────

/// Parse a Bethesda fontconfig.txt.
///
/// Returns `(mappings, libs)` where `mappings` is
/// `{"font_alias": "font_family_name"}` and `libs` is the list of referenced
/// SWF paths (relative to the game's Data directory).
///
/// Starfield writes `map "$MAIN_Font" = "RF_35_M" Normal`. The `=` is optional
/// in the wild (older Bethesda titles omit it), so it is matched leniently.
pub fn parse_fontconfig(path: &Path) -> (HashMap<String, String>, Vec<String>) {
    let mut mappings: HashMap<String, String> = HashMap::new();
    let mut libs: Vec<String> = Vec::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return (mappings, libs);
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("fontlib") {
            let rest = rest.trim();
            if let Some(inner) = rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
                libs.push(inner.0.to_string());
                continue;
            }
        }
        if let Some(rest) = line
            .strip_prefix("map")
            .map(str::trim)
            .filter(|r| r.starts_with('"'))
        {
            // map "ALIAS" = "FAMILY"   (the '=' is optional)
            let rest = &rest[1..];
            let Some((alias, after)) = rest.split_once('"') else { continue };
            let after = after.trim_start();
            let after = after.strip_prefix('=').map(str::trim_start).unwrap_or(after);
            let after = after.trim_start();
            if let Some((family, _)) = after.strip_prefix('"').and_then(|r| r.split_once('"')) {
                mappings.insert(alias.to_string(), family.to_string());
            }
        }
    }
    (mappings, libs)
}

// ── Main checker ──────────────────────────────────────────────────────────────

/// A character that appears in translations but is not in any loaded font.
#[derive(Debug, Clone)]
pub struct MissingGlyph {
    pub ch: char,
    pub codepoint: u32,
    pub string_count: usize,
    pub row_indices: Vec<usize>,
    pub suggested_fix: Option<String>,
    pub fix_is_safe: bool,
}

/// A single string that contains one or more unsupported characters.
#[derive(Debug, Clone)]
pub struct GlyphIssue {
    pub row_index: usize,
    pub string_id: String,
    pub original: String,
    pub translated: String,
    pub missing_chars: Vec<char>,
    /// pre-computed safe replacement, or None
    pub fixed_text: Option<String>,
}

/// Loads font sources and checks translated strings for missing glyphs.
#[derive(Default)]
pub struct FontChecker {
    pub sources: Vec<FontSource>,
    combined: Option<HashSet<u32>>,
    pub use_builtin_fallback: bool,
}

impl FontChecker {
    pub fn new() -> Self {
        Self {
            sources: Vec::new(),
            combined: None,
            use_builtin_fallback: true,
        }
    }

    pub fn clear(&mut self) {
        self.sources.clear();
        self.combined = None;
    }

    /// Load fonts from a SWF file. Returns the number of fonts added.
    pub fn load_swf(&mut self, path: &Path) -> usize {
        let added = parse_swf_glyphs(path);
        let n = added.len();
        self.sources.extend(added);
        self.combined = None;
        n
    }

    /// Load a TTF/OTF font. Returns 1 on success, 0 on failure.
    pub fn load_ttf(&mut self, path: &Path) -> usize {
        let added = parse_ttf_glyphs(path);
        let n = added.len();
        self.sources.extend(added);
        self.combined = None;
        n
    }

    /// Auto-detect and load fonts from a Bethesda game Data directory.
    pub fn load_game_directory(&mut self, game_data_dir: &Path) -> usize {
        let mut total = 0usize;
        let fontconfig = game_data_dir.join("Interface").join("fontconfig.txt");
        if fontconfig.is_file() {
            let (mappings, libs) = parse_fontconfig(&fontconfig);
            for lib in &libs {
                // lib is relative to game root, e.g. "Interface/Fonts.swf"
                let swf_path = game_data_dir.join(lib.replace('\\', "/"));
                if swf_path.is_file() {
                    total += self.load_swf(&swf_path);
                }
            }
            let _ = mappings;
        }
        // Fallback: scan Interface directory for SWF files directly
        if total == 0 {
            if let Ok(entries) = std::fs::read_dir(game_data_dir.join("Interface")) {
                let mut swfs: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("swf")).unwrap_or(false))
                    .collect();
                swfs.sort();
                for swf in swfs {
                    total += self.load_swf(&swf);
                }
            }
        }
        if let Ok(entries) = std::fs::read_dir(game_data_dir.join("Fonts")) {
            let mut ttfs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf")).unwrap_or(false))
                .collect();
            ttfs.sort();
            for ttf in ttfs {
                total += self.load_ttf(&ttf);
            }
        }
        total
    }

    /// Union of all loaded font codepoints, plus the built-in safe set.
    pub fn combined_codepoints(&self) -> HashSet<u32> {
        if let Some(c) = &self.combined {
            return c.clone();
        }
        let mut combined: HashSet<u32> = HashSet::new();
        for src in &self.sources {
            combined.extend(src.codepoints.iter().copied());
        }
        if self.use_builtin_fallback || self.sources.is_empty() {
            combined.extend(builtin_safe_set());
        }
        for &b in ALWAYS_BAD {
            combined.remove(&b);
        }
        combined
    }

    /// Merged {codepoint: advance-in-EM-fractions} across every loaded font.
    ///
    /// Earlier sources win on conflict, matching the order the user loaded
    /// them in. Empty when no loaded font carried layout metrics.
    pub fn combined_advances(&self) -> HashMap<u32, f32> {
        let mut merged: HashMap<u32, f32> = HashMap::new();
        for src in &self.sources {
            for (&cp, &adv) in &src.advances {
                merged.entry(cp).or_insert(adv);
            }
        }
        merged
    }

    /// True when at least one loaded font supplied advance widths.
    pub fn has_metrics(&self) -> bool {
        self.sources.iter().any(|s| s.has_metrics())
    }

    /// Return list of characters in `text` that are not in any loaded font.
    pub fn missing_chars(&self, text: &str) -> Vec<char> {
        let safe = self.combined_codepoints();
        let mut seen: HashSet<u32> = HashSet::new();
        let mut result: Vec<char> = Vec::new();
        for ch in text.chars() {
            let cp = ch as u32;
            if !seen.insert(cp) {
                continue;
            }
            if cp < 0x20 && !matches!(cp, 0x09 | 0x0A | 0x0D) {
                continue;
            }
            if ALWAYS_BAD.contains(&cp) || !safe.contains(&cp) {
                result.push(ch);
            }
        }
        result
    }

    /// Return the suggested replacement for `ch`, or None.
    pub fn suggest_fix(&self, ch: char) -> Option<String> {
        if let Some(fix) = suggested_fix_for(ch as u32) {
            return Some(fix.to_string());
        }
        // NFKD-style fallback: try stripping combining marks is not available
        // without unicode-normalization; suggest None otherwise.
        None
    }

    /// True if the suggested fix for `ch` uses only supported chars.
    pub fn fix_is_safe(&self, ch: char) -> bool {
        match self.suggest_fix(ch) {
            Some(fix) => fix.chars().all(|c| self.combined_codepoints().contains(&(c as u32))),
            None => false,
        }
    }

    /// Replace all unsupported characters in `text` with their safe alternatives.
    pub fn apply_fixes(&self, text: &str) -> String {
        let missing: HashSet<char> = self.missing_chars(text).into_iter().collect();
        if missing.is_empty() {
            return text.to_string();
        }
        text.chars()
            .map(|ch| {
                if missing.contains(&ch) {
                    self.suggest_fix(ch).unwrap_or_else(|| ch.to_string())
                } else {
                    ch.to_string()
                }
            })
            .collect()
    }

    /// Scan translated strings for missing glyphs.
    ///
    /// Each row is `(string_id, original, translated)`; the position in the
    /// list is the row index.
    pub fn check_rows(&self, rows: &[(String, String, String)]) -> FontCheckResult {
        let mut cp_rows: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut issues: Vec<GlyphIssue> = Vec::new();
        let mut total_scanned = 0usize;

        for (row_idx, (id, original, translated)) in rows.iter().enumerate() {
            if translated.trim().is_empty() {
                continue;
            }
            total_scanned += 1;
            let missing = self.missing_chars(translated);
            if missing.is_empty() {
                continue;
            }
            for ch in &missing {
                cp_rows.entry(*ch as u32).or_default().push(row_idx);
            }
            let fixed = self.make_fixed(translated, &missing);
            issues.push(GlyphIssue {
                row_index: row_idx,
                string_id: id.clone(),
                original: original.clone(),
                translated: translated.clone(),
                missing_chars: missing,
                fixed_text: fixed,
            });
        }

        let mut missing_glyphs: Vec<MissingGlyph> = cp_rows
            .into_iter()
            .map(|(cp, row_list)| {
                let ch = char::from_u32(cp).unwrap_or('\u{FFFD}');
                let mut unique = row_list.clone();
                unique.sort_unstable();
                unique.dedup();
                MissingGlyph {
                    ch,
                    codepoint: cp,
                    string_count: unique.len(),
                    row_indices: unique,
                    suggested_fix: self.suggest_fix(ch),
                    fix_is_safe: self.fix_is_safe(ch),
                }
            })
            .collect();
        missing_glyphs.sort_by_key(|g| std::cmp::Reverse(g.string_count));

        let strings_with_issues = issues.iter().map(|i| i.row_index).collect::<HashSet<_>>().len();
        FontCheckResult {
            sources: self.sources.clone(),
            missing_glyphs,
            issues,
            total_strings_scanned: total_scanned,
            strings_with_issues,
        }
    }

    /// Return a fixed version of `text` if ALL missing chars have safe fixes.
    fn make_fixed(&self, text: &str, missing: &[char]) -> Option<String> {
        let missing_set: HashSet<char> = missing.iter().copied().collect();
        let mut parts: Vec<String> = Vec::new();
        let mut any_unfixable = false;
        for ch in text.chars() {
            if missing_set.contains(&ch) {
                match self.suggest_fix(ch) {
                    Some(fix) => parts.push(fix),
                    None => {
                        any_unfixable = true;
                        parts.push(ch.to_string());
                    }
                }
            } else {
                parts.push(ch.to_string());
            }
        }
        if any_unfixable {
            None
        } else {
            Some(parts.concat())
        }
    }
}

/// Result of scanning translated strings for missing glyphs.
#[derive(Debug, Clone, Default)]
pub struct FontCheckResult {
    pub sources: Vec<FontSource>,
    /// sorted by string_count desc
    pub missing_glyphs: Vec<MissingGlyph>,
    pub issues: Vec<GlyphIssue>,
    pub total_strings_scanned: usize,
    pub strings_with_issues: usize,
}
