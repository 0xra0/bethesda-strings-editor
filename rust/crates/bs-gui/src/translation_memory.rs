//! Port of `gui/translation_memory.py` — pre-loaded map of string ID → correct
//! translation from a prior file, plus a source-keyed map (mined official TM /
//! TMX). Consulted before any model call so known strings are never
//! retranslated. Persists as a JSON snapshot so a loaded TM survives across
//! sessions.

use crate::fuzzy_match::{best_fuzzy_match, FuzzyIndex};
use bs_core::BethesdaStringFile;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SNAPSHOT_VERSION: u32 = 1;

/// A loaded TM survives across sessions without re-importing the source
/// TXT/TMX every launch.
#[derive(Default)]
pub struct TranslationMemory {
    /// string ID → translation (loaded from a prior translated file)
    by_id: HashMap<u32, String>,
    /// source text → translation (mined official TM / TMX)
    by_src: HashMap<String, String>,
    pub source_path: String,
    loaded_count: usize,
    /// lazily built candidate pre-filter, rebuilt under a lock after any write
    fuzzy_index: Mutex<Option<FuzzyIndex>>,
    snapshot_path_override: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    #[serde(default)]
    source_path: String,
    /// JSON keys must be strings — ids stored as hex
    #[serde(default)]
    by_id: HashMap<String, String>,
    #[serde(default)]
    by_src: HashMap<String, String>,
}

impl TranslationMemory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse a TXT export (`<index> 0x<ID> "<source>" "<translation>"` per
    /// line) and populate the memory. Fills both maps for the same logical
    /// entry. Merges with any previously loaded data.
    ///
    /// Returns the number of entries loaded.
    pub fn load(&mut self, path: &Path) -> usize {
        let Ok(text) = std::fs::read_to_string(path) else {
            return 0;
        };
        self.source_path = path.to_string_lossy().into_owned();
        let mut count = 0usize;
        for line in text.lines() {
            let line = line.trim_start();
            let Some(parsed) = parse_export_line(line) else {
                continue;
            };
            let (sid, orig, trans) = parsed;
            if !trans.is_empty() {
                self.by_id.insert(sid, trans.clone());
                self.by_src.entry(orig).or_insert(trans);
                count += 1;
            }
        }
        self.invalidate_fuzzy_index();
        self.loaded_count = self.len();
        count
    }

    /// Load a `.strings`/`.dlstrings`/`.ilstrings` file as a TM.
    ///
    /// String IDs map directly to translated text. Skips empty entries.
    /// Returns the number of entries loaded.
    pub fn load_strings_file(&mut self, path: &Path) -> usize {
        let Ok(sf) = BethesdaStringFile::load(path) else {
            return 0;
        };
        let enc = sf.encoding.clone();
        let mut count = 0usize;
        for s in &sf.strings {
            let text = s.get_string(&enc);
            if text.trim().is_empty() {
                continue;
            }
            self.by_id.insert(s.id, text);
            count += 1;
        }
        self.loaded_count = self.len();
        self.source_path = path.to_string_lossy().into_owned();
        count
    }

    /// Merge `(source, translation)` pairs into the source-keyed memory.
    ///
    /// Used by the Official-TM miner to fold Bethesda's canonical
    /// source→target renderings straight into the memory (no string IDs —
    /// matched by source text). Empty sides are skipped.
    ///
    /// When `prefer_existing` is true an already-loaded source keeps its
    /// current translation. Returns the number of new sources added.
    pub fn add_pairs(
        &mut self,
        pairs: impl IntoIterator<Item = (String, String)>,
        prefer_existing: bool,
    ) -> usize {
        let mut added = 0usize;
        for (src, tgt) in pairs {
            if src.is_empty() || tgt.is_empty() {
                continue;
            }
            use std::collections::hash_map::Entry;
            match self.by_src.entry(src) {
                Entry::Vacant(slot) => {
                    added += 1;
                    slot.insert(tgt);
                }
                Entry::Occupied(mut slot) => {
                    if !prefer_existing {
                        slot.insert(tgt);
                    }
                }
            }
        }
        self.invalidate_fuzzy_index();
        self.loaded_count = self.len();
        added
    }

    pub fn clear(&mut self) {
        self.by_id.clear();
        self.by_src.clear();
        self.invalidate_fuzzy_index();
        self.loaded_count = 0;
    }

    pub fn get_by_id(&self, string_id: u32) -> Option<&str> {
        self.by_id.get(&string_id).map(String::as_str)
    }

    pub fn get_by_source(&self, original: &str) -> Option<&str> {
        self.by_src.get(original).map(String::as_str)
    }

    /// Return the best fuzzy match for `original` from the memory source
    /// texts. Only called after `get_by_id` and `get_by_source` both return
    /// None. An `FuzzyIndex` narrows the candidate pool first; the pre-filter
    /// is sound, so the result is identical to scanning the whole memory.
    pub fn get_fuzzy(&self, original: &str, max_score: f32) -> Option<String> {
        if self.by_src.is_empty() {
            return None;
        }
        let mut guard = self.fuzzy_index.lock().ok()?;
        let index = guard.get_or_insert_with(|| {
            let mut idx = FuzzyIndex::new();
            for src in self.by_src.keys() {
                idx.add(src);
            }
            idx
        });
        let candidates: Vec<(&str, &str)> = index
            .candidates(original)
            .into_iter()
            .filter_map(|src| self.by_src.get(src).map(|t| (src, t.as_str())))
            .collect();
        if candidates.is_empty() {
            return None;
        }
        best_fuzzy_match(original, candidates, max_score).map(|(t, _)| t.to_string())
    }

    /// All entries for the browser dialog: (id_hex_or_empty, source, translation).
    pub fn entries(&self) -> Vec<(String, String, String)> {
        let mut out: Vec<(String, String, String)> = Vec::new();
        let mut id_entries: Vec<(u32, &String)> = self.by_id.iter().map(|(k, v)| (*k, v)).collect();
        id_entries.sort_unstable();
        for (id, tr) in id_entries {
            // find the source for this id if known
            let source = self
                .by_id
                .get(&id)
                .and_then(|tr| {
                    self.by_src
                        .iter()
                        .find(|(_, v)| *v == tr)
                        .map(|(k, _)| k.clone())
                })
                .unwrap_or_default();
            out.push((format!("{id:x}"), source, tr.clone()));
        }
        let mut src_entries: Vec<(&String, &String)> = self.by_src.iter().collect();
        src_entries.sort();
        for (src, tr) in src_entries {
            out.push((String::new(), src.clone(), tr.clone()));
        }
        out
    }

    // ── JSON snapshot persistence ────────────────────────────────────────────

    fn default_snapshot_path() -> PathBuf {
        crate::settings::config_dir().join("translation_memory.json")
    }

    /// Persist the memory as a compact JSON snapshot (id + source maps).
    pub fn save_snapshot(&self, path: Option<&Path>) -> std::io::Result<()> {
        let path = path
            .map(Path::to_path_buf)
            .or_else(|| self.snapshot_path_override.clone())
            .unwrap_or_else(Self::default_snapshot_path);
        let data = Snapshot {
            version: SNAPSHOT_VERSION,
            source_path: self.source_path.clone(),
            by_id: self
                .by_id
                .iter()
                .map(|(k, v)| (format!("{k:x}"), v.clone()))
                .collect(),
            by_src: self.by_src.clone(),
        };
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string(&data).unwrap_or_default())?;
        std::fs::rename(&tmp, &path)
    }

    /// Load a JSON snapshot written by `save_snapshot`. Merges.
    ///
    /// Returns the number of ID-keyed entries after loading. Returns 0 (never
    /// fails) if the file is missing or malformed.
    pub fn load_snapshot(&mut self, path: Option<&Path>) -> usize {
        let path = path
            .map(Path::to_path_buf)
            .unwrap_or_else(Self::default_snapshot_path);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return 0;
        };
        let Ok(data) = serde_json::from_str::<Snapshot>(&text) else {
            return 0;
        };
        for (k, v) in data.by_id {
            if let Ok(id) = u32::from_str_radix(&k, 16) {
                self.by_id.insert(id, v);
            }
        }
        for (k, v) in data.by_src {
            self.by_src.insert(k, v);
        }
        if !data.source_path.is_empty() {
            self.source_path = data.source_path;
        }
        self.invalidate_fuzzy_index();
        self.loaded_count = self.len();
        self.by_id.len()
    }

    /// Number of entries the memory can resolve. Both indexes count — a
    /// source-keyed memory (TMX or mined) would otherwise report 0 and
    /// silently disable every feature gated on the TM's size. `load()` fills
    /// both maps for one logical entry, so the maximum — not the sum — is the
    /// entry count.
    pub fn len(&self) -> usize {
        self.by_id.len().max(self.by_src.len())
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty() && self.by_src.is_empty()
    }

    fn invalidate_fuzzy_index(&mut self) {
        if let Ok(mut guard) = self.fuzzy_index.lock() {
            *guard = None;
        }
    }
}

/// Parse one `<index> 0x<ID> "<source>" "<translation>"` export line.
fn parse_export_line(line: &str) -> Option<(u32, String, String)> {
    // `<index> 0x<ID> "<source>" "<translation>"`
    let mut parts = line.splitn(2, char::is_whitespace);
    let _index = parts.next()?;
    let rest = parts.next()?.trim_start();
    let rest = rest.strip_prefix("0x")?;
    let hex_end = rest.find(|c: char| !c.is_ascii_hexdigit())?;
    let sid = u32::from_str_radix(&rest[..hex_end], 16).ok()?;
    let rest = rest[hex_end..].trim_start();
    let (a, rest) = read_quoted(rest)?;
    let rest = rest.trim_start();
    let (b, _rest) = read_quoted(rest)?;
    Some((sid, unescape(&a), unescape(&b)))
}

fn read_quoted(s: &str) -> Option<(String, &str)> {
    let s = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some((out, chars.as_str())),
            '\\' => {
                let e = chars.next()?;
                out.push(match e {
                    'n' => '\n',
                    't' => '\t',
                    other => other,
                });
            }
            other => out.push(other),
        }
    }
    None
}

fn unescape(s: &str) -> String {
    // read_quoted already handled escapes; kept for symmetry with the Python
    // _unescape used on regex captures.
    s.to_string()
}
