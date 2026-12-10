//! Port of `bethesda_strings/official_tm_miner.py` — mine an authoritative
//! Translation Memory + glossary from the base game's own official
//! localizations.
//!
//! Bethesda ships every supported language for a plugin side-by-side, aligned
//! on identical string IDs, in one archive; aligning EN against an official
//! target by `(base, ext, id)` yields Bethesda's canonical rendering of every
//! weapon/faction/UI-verb/quest term — zero AI calls.

use crate::ba2_handler::Ba2File;
use crate::strings_file::BethesdaStringFile;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Optional progress callback shared across the mining stages.
pub type Progress<'a> = Option<&'a Mutex<Box<dyn Fn(&str) + Send>>>;

use std::path::{Path, PathBuf};

pub const STRING_EXTS: [&str; 3] = ["strings", "dlstrings", "ilstrings"];

/// Language codes Bethesda / the community use as the `_<lang>` filename suffix.
pub const KNOWN_LANGS: [&str; 18] = [
    "en", "de", "es", "esmx", "fr", "it", "ja", "pl", "ptbr", "zhhans", "zhhant", "ru", "uk", "cs",
    "ko", "pt", "tr", "hu",
];

/// Extensions that mark a value as an asset/resource path rather than user text.
const ASSET_EXTS: [&str; 19] = [
    "nif", "dds", "wav", "xwm", "fuz", "swf", "psc", "pex", "hkx", "esp", "esm", "esl", "ba2",
    "wem", "lip", "tri", "bgsm", "mat", "mesh",
];

// Defaults tuned against Starfield's base game.
pub const DEFAULT_MAX_WORDS: usize = 4;
pub const DEFAULT_MAX_LEN: usize = 42;
pub const DEFAULT_MIN_CONSISTENCY: f32 = 0.5;

/// A text index maps a plugin/file to its decoded strings:
/// `{(base, ext): {id: text}}`.
pub type TextIndex = HashMap<(String, String), HashMap<u32, String>>;

/// One source→target string aligned within a single `(base, ext)` id space.
#[derive(Debug, Clone)]
pub struct AlignedPair {
    pub base: String,
    pub ext: String,
    pub id: u32,
    pub source: String,
    pub target: String,
}

/// A term-like source→target pair mined for the glossary.
#[derive(Debug, Clone, Default)]
pub struct GlossaryCandidate {
    pub source: String,
    pub target: String,
    /// how many aligned strings carried this source
    pub count: usize,
    /// dominant-target share (1.0 == unambiguous)
    pub consistency: f32,
    /// extra reference langs: {lang: text}
    pub refs: HashMap<String, String>,
}

/// Result of a full mining run.
#[derive(Debug, Clone, Default)]
pub struct MineResult {
    pub source_lang: String,
    pub target_lang: String,
    /// (source, target) pairs
    pub tm_pairs: Vec<(String, String)>,
    pub glossary: Vec<GlossaryCandidate>,
    /// plugins (base names) that had both languages
    pub plugin_count: usize,
    /// total aligned source/target strings
    pub aligned_pairs: usize,
}

impl MineResult {
    pub fn is_empty(&self) -> bool {
        self.tm_pairs.is_empty() && self.glossary.is_empty()
    }
}

/// `'starfield_de.STRINGS', 'de'` → `('starfield', 'strings')` or None.
pub fn split_key(filename: &str, lang: &str) -> Option<(String, String)> {
    let normalized = filename.replace('\\', "/");
    let name = Path::new(&normalized)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(filename)
        .to_string();
    let dot = name.rfind('.')?;
    let ext = name[dot + 1..].to_lowercase();
    if !STRING_EXTS.contains(&ext.as_str()) {
        return None;
    }
    let stem = name[..dot].to_lowercase();
    let suffix = format!("_{}", lang.to_lowercase());
    if !stem.ends_with(&suffix) {
        return None;
    }
    Some((stem[..stem.len() - suffix.len()].to_string(), ext))
}

/// Return the trailing `_<lang>` code of a strings filename, if it is a known
/// language code, else None.
pub fn lang_suffix(filename: &str) -> Option<String> {
    let normalized = filename.replace('\\', "/");
    let name = Path::new(&normalized)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(filename);
    let dot = name.rfind('.')?;
    let ext = name[dot + 1..].to_lowercase();
    if !STRING_EXTS.contains(&ext.as_str()) {
        return None;
    }
    let stem = &name[..dot];
    let us = stem.rfind('_')?;
    let cand = stem[us + 1..].to_lowercase();
    if KNOWN_LANGS.contains(&cand.as_str()) {
        Some(cand)
    } else {
        None
    }
}

fn iter_ba2s(data_dir: &Path) -> Vec<PathBuf> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(data_dir) {
        let mut paths: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("ba2"))
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();
        for p in paths {
            let rp = p
                .canonicalize()
                .unwrap_or_else(|_| p.clone());
            if seen.insert(rp) {
                out.push(p);
            }
        }
    }
    out
}

/// List the language codes present as `.strings` files under `data_dir`
/// (loose `Strings/` files and inside `.ba2` archives).
pub fn available_languages(data_dir: &Path) -> HashSet<String> {
    let mut langs: HashSet<String> = HashSet::new();
    if !data_dir.is_dir() {
        return langs;
    }

    for sub in [data_dir.to_path_buf(), data_dir.join("Strings"), data_dir.join("strings")] {
        if let Ok(rd) = std::fs::read_dir(&sub) {
            for p in rd.flatten() {
                if p.path().is_file() {
                    if let Some(name) = p.file_name().to_str() {
                        if let Some(lc) = lang_suffix(name) {
                            langs.insert(lc);
                        }
                    }
                }
            }
        }
    }

    for ba2 in iter_ba2s(data_dir) {
        if let Ok(ba) = Ba2File::open(&ba2) {
            for name in ba.list_strings_files() {
                if let Some(lc) = lang_suffix(&name) {
                    langs.insert(lc);
                }
            }
        }
    }
    langs
}

fn decode(raw: &[u8], ext: &str) -> Option<(String, HashMap<u32, String>)> {
    let sf = BethesdaStringFile::from_buffer(raw.to_vec(), Some(ext)).ok()?;
    let enc = sf.encoding.clone();
    let map: HashMap<u32, String> = sf
        .strings
        .iter()
        .map(|s| (s.id, s.get_string(&enc)))
        .collect();
    Some((enc, map))
}

/// Decode every `<plugin>_<lang>.<ext>` string file under `data_dir`.
///
/// Packed archives are read first (that is where the base game's official
/// languages live); loose `Strings/` files only fill keys an archive did not
/// already provide. When `plugins` is given, only those base names
/// (lowercase) are kept.
pub fn scan_language(
    data_dir: &Path,
    lang: &str,
    plugins: Option<&HashSet<String>>,
    progress: Progress<'_>,
) -> TextIndex {
    let mut index: TextIndex = HashMap::new();
    if !data_dir.is_dir() {
        return index;
    }
    let keep = |key: &(String, String)| -> bool {
        plugins.map(|p| p.contains(&key.0)).unwrap_or(true)
    };
    let report = |msg: &str| {
        if let Some(p) = progress {
            if let Ok(g) = p.lock() {
                g(msg);
            }
        }
    };

    // 1) BA2 archives — official packed content.
    for ba2 in iter_ba2s(data_dir) {
        report(&format!("Scanning {}", ba2.display()));
        let Ok(mut ba) = Ba2File::open(&ba2) else { continue };
        for name in ba.list_strings_files() {
            let Some(key) = split_key(&name, lang) else { continue };
            if !keep(&key) || index.contains_key(&key) {
                continue;
            }
            let Ok(raw) = ba.extract(&name) else { continue };
            if let Some((_enc, decoded)) = decode(&raw, &key.1) {
                if !decoded.is_empty() {
                    index.insert(key, decoded);
                }
            }
        }
    }

    // 2) Loose files — fill only missing keys.
    for sub in [data_dir.to_path_buf(), data_dir.join("Strings"), data_dir.join("strings")] {
        if !sub.is_dir() {
            continue;
        }
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&sub)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        entries.sort();
        for p in entries {
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
            let Some(key) = split_key(name, lang) else { continue };
            if !keep(&key) || index.contains_key(&key) {
                continue;
            }
            if let Ok(sf) = BethesdaStringFile::load(&p) {
                let enc = sf.encoding.clone();
                let map: HashMap<u32, String> = sf
                    .strings
                    .iter()
                    .map(|s| (s.id, s.get_string(&enc)))
                    .collect();
                if !map.is_empty() {
                    index.insert(key, map);
                }
            }
        }
    }
    index
}

/// Align two language text indexes by `(base, ext, id)`.
///
/// Only IDs present in **both** languages with non-empty text on both sides
/// are returned, so partially-localized plugins contribute only their shared
/// rows.
pub fn align_indexes(source_index: &TextIndex, target_index: &TextIndex) -> Vec<AlignedPair> {
    let mut aligned: Vec<AlignedPair> = Vec::new();
    for (key, src_texts) in source_index {
        let Some(tgt_texts) = target_index.get(key) else { continue };
        let (base, ext) = key;
        // Deterministic order: sort by id.
        let mut ids: Vec<&u32> = src_texts.keys().collect();
        ids.sort_unstable();
        for sid in ids {
            let src = &src_texts[sid];
            let Some(tgt) = tgt_texts.get(sid) else { continue };
            if !src.trim().is_empty() && !tgt.trim().is_empty() {
                aligned.push(AlignedPair {
                    base: base.clone(),
                    ext: ext.clone(),
                    id: *sid,
                    source: src.clone(),
                    target: tgt.clone(),
                });
            }
        }
    }
    aligned
}

/// Deduplicate aligned pairs into TM `(source, target)` entries.
///
/// When one source has several official targets (context differences), the
/// majority rendering wins. `include_identity=false` drops pairs whose winning
/// target equals the source: as a TM lookup they'd "translate" English→English
/// and pre-fill a row as *translated* while still English.
pub fn build_tm_pairs(aligned: &[AlignedPair], include_identity: bool) -> Vec<(String, String)> {
    let mut by_source: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    for ap in aligned {
        let entry = by_source.entry(ap.source.as_str()).or_default();
        *entry.entry(ap.target.as_str()).or_insert(0) += 1;
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (src, targets) in by_source {
        let (tgt, _cnt) = targets
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
            .unwrap();
        if !include_identity && *tgt == src {
            continue;
        }
        pairs.push((src.to_string(), tgt.to_string()));
    }
    pairs.sort();
    pairs
}

/// True for editor-IDs / resource names that are not user-facing terms.
pub fn looks_like_identifier(s: &str) -> bool {
    if s.contains('\\') || s.contains('/') {
        return true;
    }
    if !s.contains(' ') && s.contains('_') {
        // Human_Male_Hair_Cropped_Bang
        return true;
    }
    if let Some(dot) = s.rfind('.') {
        let tail = s[dot + 1..].to_lowercase();
        if ASSET_EXTS.contains(&tail.as_str()) {
            return true;
        }
    }
    false
}

pub fn is_glossary_source(s: &str, max_words: usize, max_len: usize) -> bool {
    let s = s.trim();
    if s.is_empty() || s.contains('\n') {
        return false;
    }
    if !s.chars().any(char::is_alphabetic) {
        return false;
    }
    if s.chars().count() > max_len || s.split_whitespace().count() > max_words {
        return false;
    }
    if let Some(last) = s.chars().last() {
        if matches!(last, '.' | '!' | '?' | ':' | ';') {
            // sentence / label → belongs in TM only
            return false;
        }
    }
    if looks_like_identifier(s) {
        return false;
    }
    true
}

/// Select the short, term-like subset of `aligned` as glossary candidates.
///
/// Full sentences, editor-IDs and resource paths are dropped; a source with
/// several official targets is kept only if its dominant rendering covers at
/// least `min_consistency` of occurrences. When `reference_indexes`
/// (`{lang: text_index}`) is given, each candidate is annotated with the same
/// string in those languages.
pub fn mine_glossary(
    aligned: &[AlignedPair],
    max_words: usize,
    max_len: usize,
    min_consistency: f32,
    include_identity: bool,
    reference_indexes: Option<&HashMap<String, TextIndex>>,
) -> Vec<GlossaryCandidate> {
    struct Group {
        targets: HashMap<String, usize>,
        #[allow(dead_code)]
        ref_key: (String, String, u32),
    }

    let mut groups: HashMap<String, Group> = HashMap::new();
    for ap in aligned {
        if !is_glossary_source(&ap.source, max_words, max_len) {
            continue;
        }
        let tgt = ap.target.trim().to_string();
        if tgt.is_empty() {
            continue;
        }
        let g = groups.entry(ap.source.clone()).or_insert_with(|| Group {
            targets: HashMap::new(),
            ref_key: (ap.base.clone(), ap.ext.clone(), ap.id),
        });
        *g.targets.entry(tgt).or_insert(0) += 1;
    }

    let mut out: Vec<GlossaryCandidate> = Vec::new();
    for (src, g) in groups {
        let total: usize = g.targets.values().sum();
        let (tgt, cnt) = g
            .targets
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(t, c)| (t.clone(), *c))
            .unwrap_or_default();
        let share = if total > 0 { cnt as f32 / total as f32 } else { 0.0 };
        if total >= 2 && share < min_consistency {
            continue;
        }
        if !include_identity && tgt == src {
            continue;
        }
        let mut refs: HashMap<String, String> = HashMap::new();
        if let Some(idx_map) = reference_indexes {
            for (lang, idx) in idx_map {
                if let Some(txt) = idx.get(&(g.ref_key.0.clone(), g.ref_key.1.clone())).and_then(|m| m.get(&g.ref_key.2)) {
                    if !txt.trim().is_empty() {
                        refs.insert(lang.clone(), txt.trim().to_string());
                    }
                }
            }
        }
        out.push(GlossaryCandidate {
            source: src,
            target: tgt,
            count: total,
            consistency: (share * 1000.0).round() / 1000.0,
            refs,
        });
    }

    out.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.source.to_lowercase().cmp(&b.source.to_lowercase()))
    });
    out
}

/// Scan `data_dir`, align `source_lang`→`target_lang`, and mine TM + glossary.
#[allow(clippy::too_many_arguments)]
pub fn mine_official(
    data_dir: &Path,
    source_lang: &str,
    target_lang: &str,
    reference_langs: &[String],
    plugins: Option<&HashSet<String>>,
    build_tm: bool,
    build_glossary: bool,
    max_words: usize,
    max_len: usize,
    min_consistency: f32,
    include_identity: bool,
    progress: Progress<'_>,
) -> MineResult {
    if let Some(p) = progress {
        if let Ok(g) = p.lock() {
            g(&format!("Reading {source_lang} strings…"));
        }
    }
    let src_index = scan_language(data_dir, source_lang, plugins, progress);
    if let Some(p) = progress {
        if let Ok(g) = p.lock() {
            g(&format!("Reading {target_lang} strings…"));
        }
    }
    let tgt_index = scan_language(data_dir, target_lang, plugins, progress);

    let mut ref_indexes: HashMap<String, TextIndex> = HashMap::new();
    for lang in reference_langs {
        if !lang.is_empty() && lang != source_lang && lang != target_lang {
            if let Some(p) = progress {
                if let Ok(g) = p.lock() {
                    g(&format!("Reading {lang} reference strings…"));
                }
            }
            ref_indexes.insert(lang.clone(), scan_language(data_dir, lang, plugins, progress));
        }
    }

    if let Some(p) = progress {
        if let Ok(g) = p.lock() {
            g("Aligning by string ID…");
        }
    }
    let aligned = align_indexes(&src_index, &tgt_index);
    let plugin_bases: HashSet<&str> = aligned.iter().map(|ap| ap.base.as_str()).collect();

    let tm_pairs = if build_tm {
        build_tm_pairs(&aligned, include_identity)
    } else {
        Vec::new()
    };
    let glossary = if build_glossary {
        mine_glossary(
            &aligned,
            max_words,
            max_len,
            min_consistency,
            include_identity,
            if ref_indexes.is_empty() { None } else { Some(&ref_indexes) },
        )
    } else {
        Vec::new()
    };

    MineResult {
        source_lang: source_lang.to_string(),
        target_lang: target_lang.to_string(),
        tm_pairs,
        glossary,
        plugin_count: plugin_bases.len(),
        aligned_pairs: aligned.len(),
    }
}
