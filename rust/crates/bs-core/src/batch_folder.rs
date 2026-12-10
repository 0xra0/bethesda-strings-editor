//! Port of the batch-translate machinery from `gui/batch_translate_dialog.py`
//! (pure halves): folder scanning, source/target module matching, row
//! classification and write-back. The AI loop itself is the ordinary batch
//! pipeline; this module decides *which* rows need it and puts the answers back.
//!
//! A batch pass works on a folder of translated files (e.g. `*_ru` produced by
//! DeepL) with an optional folder of source-language files to pair against:
//!
//! * **untranslated** rows (empty target) get a translation;
//! * **leak** rows (a translation exists but it is really source text — Russian
//!   characters where Ukrainian belongs, or English left in place) get
//!   retranslated when `retranslate_leaks` is on;
//! * everything else is kept untouched.
//!
//! Files are matched on `(base_module, extension)` so `foo_ru.strings` pairs
//! with `foo_uk.strings`; a file with no source pair can still be auto-fixed,
//! but not translated.

use crate::strings_file::BethesdaStringFile;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const BINARY_EXTS: &[&str] = &[".strings", ".dlstrings", ".ilstrings"];

/// Suffixes a translated (target-language) file may carry.
pub const TARGET_SUFFIXES: &[&str] = &["_uk_translated", "_uk"];
/// Suffixes a source-language file may carry.
pub const SOURCE_SUFFIXES: &[&str] = &["_ru"];

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleKey {
    pub base: String,
    pub ext: String,
}

/// `(base_module, extension)` for a binary string file path, with a known
/// language suffix stripped from the base. Case-insensitive on the extension.
pub fn module_key(path: &Path) -> Option<ModuleKey> {
    let name = path.file_name()?.to_str()?.to_lowercase();
    let (base, ext) = name.rsplit_once('.')?;
    if !BINARY_EXTS.contains(&format!(".{ext}").as_str()) {
        return None;
    }
    let mut base = base.to_string();
    for suffix in TARGET_SUFFIXES.iter().chain(SOURCE_SUFFIXES.iter()) {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.to_string();
            break;
        }
    }
    Some(ModuleKey { base, ext: ext.to_string() })
}

/// Recursively find all binary string files in `folder`, sorted.
pub fn find_binary_files(folder: &Path) -> Vec<PathBuf> {
    let mut result = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if module_key(&path).is_some() {
                result.push(path);
            }
        }
    }
    // deterministic order: walk order (parents before children, as the stack
    // pops them) then file name within each directory
    result.sort_by_key(|path| {
        let parent = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        (parent, path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
    });
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowClass {
    /// empty target — needs a translation
    Untranslated,
    /// translation exists but reads as source text — retranslate if asked
    Leak,
    /// keep as-is
    Keep,
}

/// Decide what a row needs. `qc_codes` are the codes the mechanical quality
/// check produced for this row (empty when the translation is good).
pub fn classify_row(
    source: &str,
    translation: &str,
    qc_codes: &[&str],
    retranslate_leaks: bool,
) -> RowClass {
    if translation.trim().is_empty() {
        return RowClass::Untranslated;
    }
    if retranslate_leaks
        && qc_codes
            .iter()
            .any(|code| matches!(*code, "SOURCE_LANGUAGE_LEAK" | "ENGLISH_LEAK" | "UNTRANSLATED" | "LOW_UKRAINIAN_COVERAGE" | "LOW_TARGET_COVERAGE"))
    {
        return RowClass::Leak;
    }
    let _ = source;
    RowClass::Keep
}

/// What one target file plans to do.
pub struct FilePlan {
    pub path: PathBuf,
    pub encoding: String,
    /// row index → (source text, current translation)
    pub rows: Vec<(String, String)>,
    pub untranslated: Vec<usize>,
    pub leaks: Vec<usize>,
}

/// Build a plan for one target file. `source_lookup` maps string id → source
/// text from the paired source-language file, when one exists.
pub fn plan_file(
    path: &Path,
    source_lookup: Option<&HashMap<u32, String>>,
    retranslate_leaks: bool,
    source_lang: &str,
    target_lang: &str,
) -> Result<FilePlan, String> {
    let mut file = BethesdaStringFile::load(path).map_err(|e| e.to_string())?;
    let encoding = file.encoding.clone();
    let mut rows = Vec::new();
    let mut untranslated = Vec::new();
    let mut leaks = Vec::new();
    for (i, entry) in file.strings.iter().enumerate() {
        let target = entry.get_string(&encoding);
        let source = source_lookup
            .and_then(|map| map.get(&entry.id))
            .cloned()
            .unwrap_or_else(|| target.clone());
        // a mechanical check just for leak detection on this one row
        let codes = leak_codes(&source, &target, source_lang, target_lang);
        match classify_row(&source, &target, &codes, retranslate_leaks) {
            RowClass::Untranslated => {
                untranslated.push(i);
                rows.push((source, target));
            }
            RowClass::Leak => {
                leaks.push(i);
                rows.push((source, target));
            }
            RowClass::Keep => {}
        }
    }
    let _ = &mut file;
    Ok(FilePlan {
        path: path.to_path_buf(),
        encoding,
        rows,
        untranslated,
        leaks,
    })
}

/// The quality-check codes that mean "this translation is still source text".
fn leak_codes(_source: &str, translation: &str, source_lang: &str, target_lang: &str) -> Vec<&'static str> {
    let mut codes = Vec::new();
    if translation.trim().is_empty() {
        return codes;
    }
    if source_lang == "ru" && target_lang == "uk" {
        // Russian-only letters surviving in the target
        if translation.chars().any(|c| "ыэъёЫЭЪЁ".contains(c)) {
            codes.push("SOURCE_LANGUAGE_LEAK");
        }
    }
    if source_lang == "en" && target_lang != "en" {
        let ascii_words = translation
            .split_whitespace()
            .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
            .count();
        let total_words = translation.split_whitespace().count();
        if total_words > 0 && ascii_words * 2 > total_words {
            codes.push("ENGLISH_LEAK");
        }
    }
    codes
}

/// Load a source-language file into an id → text lookup.
pub fn load_source_lookup(path: &Path) -> Result<HashMap<u32, String>, String> {
    let file = BethesdaStringFile::load(path).map_err(|e| e.to_string())?;
    let encoding = file.encoding.clone();
    Ok(file
        .strings
        .iter()
        .map(|entry| (entry.id, entry.get_string(&encoding)))
        .collect())
}

/// Apply translations to a target file and save it in place.
///
/// `translations` maps row index (as produced by `plan_file`) → new text. Only
/// rows that actually differ are written, and the file's own encoding is kept.
pub fn apply_and_save(
    path: &Path,
    encoding: &str,
    translations: &HashMap<usize, String>,
) -> Result<usize, String> {
    let mut file = BethesdaStringFile::load(path).map_err(|e| e.to_string())?;
    let file_encoding = file.encoding.clone();
    let encoding = if file_encoding.is_empty() {
        encoding
    } else {
        &file_encoding
    };
    let mut written = 0usize;
    for (i, text) in translations {
        if let Some(entry) = file.strings.get_mut(*i) {
            let current = entry.get_string(encoding);
            if &current != text && !text.is_empty() {
                entry.set_string(text, encoding);
                written += 1;
            }
        }
    }
    if written > 0 {
        file.save(path).map_err(|e| e.to_string())?;
    }
    Ok(written)
}
