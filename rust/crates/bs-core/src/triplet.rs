//! Port of `bethesda_strings/triplet.py` — read-only companion reference for
//! a Bethesda string-file *triplet*.
//!
//! **Each file has its own, INDEPENDENT string-ID space.** The same numeric ID
//! is a *different* string in each file — the Creation Engine picks which file
//! to read from the *field type* that references the ID, not from the ID
//! itself. The three files must therefore **never** be merged into one
//! [`BethesdaStringFile`](bs_core::BethesdaStringFile).

use crate::strings_file::BethesdaStringFile;
use std::collections::HashMap;
use std::path::Path;

/// One companion string held for reference.
#[derive(Debug, Clone)]
pub struct CompanionEntry {
    /// 'strings' | 'dlstrings' | 'ilstrings'
    pub ext: String,
    pub string_id: u32,
    pub text: String,
    /// file the entry came from (name or path)
    pub source: String,
}

/// Companion strings from the sibling files of a triplet, kept read-only.
///
/// IDs are stored per file *extension* so the three independent ID spaces
/// never collide. Look-ups are therefore always qualified by extension.
#[derive(Default)]
pub struct TripletReference {
    /// ext -> {string_id -> text}; independent ID spaces kept separate.
    by_ext: HashMap<String, HashMap<u32, String>>,
    pub entries: Vec<CompanionEntry>,
}

impl TripletReference {
    pub fn new() -> Self {
        Self::default()
    }

    /// Copy every string out of `string_file` into the reference.
    ///
    /// The objects themselves are **not** retained — only their decoded text —
    /// so nothing here can ever affect a later save of those files.
    ///
    /// Returns the number of entries added.
    pub fn add_file(
        &mut self,
        path: &Path,
        string_file: &BethesdaStringFile,
        encoding: Option<&str>,
    ) -> usize {
        let ext = {
            let from_obj = string_file.file_extension.clone();
            let from_path = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .trim_start_matches('.')
                .to_lowercase();
            (if from_obj.is_empty() { from_path } else { from_obj }).to_lowercase()
        };
        let enc = encoding
            .map(str::to_string)
            .unwrap_or_else(|| string_file.encoding.clone());
        let table = self.by_ext.entry(ext.clone()).or_default();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let mut added = 0usize;
        for s in &string_file.strings {
            let text = s.get_string(&enc);
            table.insert(s.id, text.clone());
            self.entries.push(CompanionEntry {
                ext: ext.clone(),
                string_id: s.id,
                text,
                source: name.clone(),
            });
            added += 1;
        }
        added
    }

    /// Return the companion text for `string_id` within `ext`'s ID space.
    pub fn lookup(&self, ext: &str, string_id: u32) -> Option<&str> {
        self.by_ext
            .get(&(ext.trim_start_matches('.').to_lowercase()))
            .and_then(|m| m.get(&string_id))
            .map(String::as_str)
    }

    /// Return the companion file extensions present, sorted.
    pub fn extensions(&self) -> Vec<String> {
        let mut exts: Vec<String> = self.by_ext.keys().cloned().collect();
        exts.sort();
        exts
    }

    /// Number of distinct companion files loaded.
    pub fn file_count(&self) -> usize {
        let mut sources: Vec<&str> = self.entries.iter().map(|e| e.source.as_str()).collect();
        sources.sort_unstable();
        sources.dedup();
        sources.len()
    }

    pub fn iter_entries(&self) -> impl Iterator<Item = &CompanionEntry> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
