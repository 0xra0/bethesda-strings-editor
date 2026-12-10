//! Port of `bethesda_strings/strings_validator.py` — validate a folder of
//! translated Bethesda string files against their sources.
//!
//! Pure (no I/O of its own): the caller builds an *index* of which IDs each
//! source and translated file contains — from loose files and/or BA2 archives.
//!
//! An *index* is a mapping `{(base, ext): Option<HashSet<u32>>}` where:
//! * `base` — lowercase plugin base name **without** the `_<lang>` suffix
//! * `ext` — `"strings"` / `"dlstrings"` / `"ilstrings"`
//! * ids — the string IDs the file contains, `None` if the file exists but
//!   failed to parse, or the key is **absent** entirely if there is no such
//!   file on disk.

use std::collections::{BTreeMap, HashMap, HashSet};

/// Ordered worst-first so callers can sort by (severity_rank, base, ext).
pub fn severity_rank(status: &str) -> u8 {
    match status {
        "missing" => 0,
        "parse_error" => 1,
        "empty" => 2,
        "incomplete" => 3,
        "orphan" => 4,
        "ok" => 5,
        _ => 99,
    }
}

/// Validation result for a single `(base, ext)` file.
#[derive(Debug, Clone, Default)]
pub struct FileReport {
    pub base: String,
    pub ext: String,
    /// key of `severity_rank`
    pub status: String,
    pub source_count: usize,
    pub translated_count: usize,
    /// in source, not in translation
    pub missing_ids: Vec<u32>,
    /// in translation, not in source
    pub extra_ids: Vec<u32>,
    pub detail: String,
}

impl FileReport {
    pub fn severity(&self) -> u8 {
        severity_rank(&self.status)
    }

    /// True if this file causes at least one in-game 'Unknown lstring ID'.
    pub fn will_error_in_game(&self) -> bool {
        matches!(self.status.as_str(), "missing" | "parse_error" | "empty" | "incomplete")
    }

    pub fn filename(&self) -> String {
        format!("{}.{}", self.base, self.ext)
    }
}

pub type IdIndex = HashMap<(String, String), Option<HashSet<u32>>>;

fn cap(items: &[u32], cap_limit: usize) -> Vec<u32> {
    if cap_limit > 0 && items.len() > cap_limit {
        items[..cap_limit].to_vec()
    } else {
        items.to_vec()
    }
}

/// Classify every source/translated file pair.
///
/// Returns one `FileReport` per `(base, ext)` seen in either index, sorted
/// worst-first. `missing_id_cap` limits how many IDs are recorded in
/// `missing_ids` / `extra_ids` (0 = unlimited).
pub fn validate_translation(
    source_index: &IdIndex,
    translated_index: &IdIndex,
    missing_id_cap: usize,
) -> Vec<FileReport> {
    let mut reports: Vec<FileReport> = Vec::new();

    let mut keys: Vec<(String, String)> = source_index
        .keys()
        .chain(translated_index.keys())
        .cloned()
        .collect();
    keys.sort();
    keys.dedup();

    for key in keys {
        let (base, ext) = (key.0.clone(), key.1.clone());
        let src = source_index.get(&key);
        let src_ids: HashSet<u32> = src.cloned().flatten().unwrap_or_default();
        let has_src = src.is_some() && !src_ids.is_empty();
        let src_count = src_ids.len();

        let tgt_present = translated_index.contains_key(&key);
        let tgt = translated_index.get(&key);
        let tgt_ids: HashSet<u32> = tgt.cloned().flatten().unwrap_or_default();
        let tgt_count = tgt_ids.len();

        // No meaningful source → any translated file here is an orphan (harmless).
        if !has_src {
            if tgt_present {
                reports.push(FileReport {
                    base,
                    ext,
                    status: "orphan".into(),
                    source_count: src_count,
                    translated_count: tgt_count,
                    detail: "No source file with these IDs — translation not needed.".into(),
                    ..Default::default()
                });
            }
            continue;
        }

        if !tgt_present {
            reports.push(FileReport {
                base,
                ext,
                status: "missing".into(),
                source_count: src_count,
                detail: format!(
                    "No translated file — all {src_count} strings show 'Unknown lstring ID'."
                ),
                ..Default::default()
            });
            continue;
        }

        if tgt.unwrap().is_none() {
            reports.push(FileReport {
                base,
                ext,
                status: "parse_error".into(),
                source_count: src_count,
                detail: "Translated file could not be parsed (corrupt).".into(),
                ..Default::default()
            });
            continue;
        }

        if tgt_count == 0 {
            reports.push(FileReport {
                base,
                ext,
                status: "empty".into(),
                source_count: src_count,
                translated_count: 0,
                detail: format!("Translated file is empty — all {src_count} strings will error."),
                ..Default::default()
            });
            continue;
        }

        let mut missing: Vec<u32> = src_ids.difference(&tgt_ids).copied().collect();
        missing.sort_unstable();
        let mut extra: Vec<u32> = tgt_ids.difference(&src_ids).copied().collect();
        extra.sort_unstable();
        if !missing.is_empty() {
            reports.push(FileReport {
                base,
                ext,
                status: "incomplete".into(),
                source_count: src_count,
                translated_count: tgt_count,
                missing_ids: cap(&missing, missing_id_cap),
                extra_ids: cap(&extra, missing_id_cap),
                detail: format!(
                    "{missing_count} of {src_count} strings missing — those show 'Unknown lstring ID'.",
                    missing_count = missing.len()
                ),
            });
        } else {
            let mut detail = "All source IDs present.".to_string();
            if !extra.is_empty() {
                detail.push_str(&format!(
                    "  Note: {} ID(s) not in the source (possible cross-file-type contamination).",
                    extra.len()
                ));
            }
            reports.push(FileReport {
                base,
                ext,
                status: "ok".into(),
                source_count: src_count,
                translated_count: tgt_count,
                extra_ids: cap(&extra, missing_id_cap),
                detail,
                ..Default::default()
            });
        }
    }

    reports.sort_by(|a, b| {
        a.severity()
            .cmp(&b.severity())
            .then_with(|| a.base.cmp(&b.base))
            .then_with(|| a.ext.cmp(&b.ext))
    });
    reports
}

/// Count reports by status (handy for a one-line summary).
pub fn summarize(reports: &[FileReport]) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for r in reports {
        *out.entry(r.status.clone()).or_insert(0) += 1;
    }
    out
}

/// `'starfield_uk' , 'uk'` → `'starfield'` (case-insensitive suffix).
pub fn strip_lang_suffix(base_with_lang: &str, lang: &str) -> String {
    let suffix = format!("_{lang}").to_lowercase();
    if base_with_lang.to_lowercase().ends_with(&suffix) {
        base_with_lang[..base_with_lang.len() - suffix.len()].to_string()
    } else {
        base_with_lang.to_string()
    }
}
