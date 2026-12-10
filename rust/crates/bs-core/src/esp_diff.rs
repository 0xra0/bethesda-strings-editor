//! Port of `bethesda_strings/esp_diff.py` — version-to-version diff and
//! translation migration for ESP/ESM plugin files.
//!
//! The stable key is `(form_id, record_sig, field_sig, occurrence)` — FormIDs
//! are preserved by mod authors across releases.

use crate::esp_handler::EspStringEntry;
use crate::version_diff::{DiffStatus, REPORT_CSS};
use std::collections::HashMap;

/// (form_id, record_sig, field_sig, occurrence)
pub type EspKey = (u32, String, String, usize);

/// One translatable ESP/ESM string, classified against the other version.
#[derive(Debug, Clone, Default)]
pub struct EspDiffEntry {
    pub form_id: u32,
    pub edid: String,
    pub record_sig: String,
    pub field_sig: String,
    pub occurrence: usize,
    pub status: Option<DiffStatus>,
    /// source text in the old plugin ("" if added)
    pub old_text: String,
    /// source text in the new plugin ("" if removed)
    pub new_text: String,
    /// translated text from the prior plugin, if any
    pub existing_translation: String,
}

impl EspDiffEntry {
    pub fn status(&self) -> DiffStatus {
        self.status.unwrap_or(DiffStatus::Unchanged)
    }

    pub fn key(&self) -> EspKey {
        (
            self.form_id,
            self.record_sig.clone(),
            self.field_sig.clone(),
            self.occurrence,
        )
    }

    /// A string the translator still has to handle in the new version.
    pub fn needs_translation(&self) -> bool {
        matches!(self.status(), DiffStatus::Added | DiffStatus::Modified)
    }

    /// True when the prior translation carries forward verbatim.
    pub fn can_migrate(&self) -> bool {
        self.status() == DiffStatus::Unchanged && !self.existing_translation.is_empty()
    }
}

/// Map each entry to its stable `(form_id, record, field, occurrence)` key.
pub fn index_by_key(entries: &[EspStringEntry]) -> HashMap<EspKey, &EspStringEntry> {
    let mut occ: HashMap<(u32, &str, &str), usize> = HashMap::new();
    let mut out: HashMap<EspKey, &EspStringEntry> = HashMap::new();
    for e in entries {
        let base = (e.form_id, e.record_sig.as_str(), e.field_sig.as_str());
        let n = occ.entry(base).or_insert(0);
        let key = (e.form_id, e.record_sig.clone(), e.field_sig.clone(), *n);
        *n += 1;
        out.insert(key, e);
    }
    out
}

/// Diff two versions of a plugin and annotate with prior translations.
///
/// Returns entries sorted by `(form_id, record, field, occ)`.
pub fn compute_esp_diff(
    old_entries: &[EspStringEntry],
    new_entries: &[EspStringEntry],
    translated_entries: Option<&[EspStringEntry]>,
) -> Vec<EspDiffEntry> {
    let old_map = index_by_key(old_entries);
    let new_map = index_by_key(new_entries);
    let trans_map: HashMap<EspKey, &EspStringEntry> = translated_entries
        .map(index_by_key)
        .unwrap_or_default();

    let mut keys: Vec<&EspKey> = old_map.keys().chain(new_map.keys()).collect();
    keys.sort();
    keys.dedup();

    let mut entries: Vec<EspDiffEntry> = Vec::new();
    for key in keys {
        let (form_id, rec, fld, occ) = (key.0, key.1.clone(), key.2.clone(), key.3);
        let o = old_map.get(key);
        let n = new_map.get(key);
        let t = trans_map.get(key);

        let old_text = o.map(|e| e.original.clone()).unwrap_or_default();
        let new_text = n.map(|e| e.original.clone()).unwrap_or_default();
        let existing = t.map(|e| e.original.clone()).unwrap_or_default();
        let edid = n
            .map(|e| e.edid.clone())
            .or_else(|| o.map(|e| e.edid.clone()))
            .or_else(|| t.map(|e| e.edid.clone()))
            .unwrap_or_default();

        let status = if n.is_some() && o.is_none() {
            DiffStatus::Added
        } else if o.is_some() && n.is_none() {
            DiffStatus::Removed
        } else if old_text == new_text {
            DiffStatus::Unchanged
        } else {
            DiffStatus::Modified
        };

        entries.push(EspDiffEntry {
            form_id,
            edid,
            record_sig: rec,
            field_sig: fld,
            occurrence: occ,
            status: Some(status),
            old_text,
            new_text,
            existing_translation: existing,
        });
    }
    entries
}

/// Return `{status_value: count}` for all statuses.
pub fn esp_diff_summary(entries: &[EspDiffEntry]) -> HashMap<&'static str, usize> {
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for s in [
        DiffStatus::Added,
        DiffStatus::Removed,
        DiffStatus::Modified,
        DiffStatus::Unchanged,
    ] {
        counts.insert(s.value(), 0);
    }
    for e in entries {
        *counts.entry(e.status().value()).or_insert(0) += 1;
    }
    counts
}

/// Return `(form_id, record_sig, field_sig, occurrence, translation)` tuples
/// for every entry whose prior translation can be carried forward unchanged.
pub fn build_migration_items(entries: &[EspDiffEntry]) -> Vec<(u32, String, String, usize, String)> {
    entries
        .iter()
        .filter(|e| e.can_migrate())
        .map(|e| {
            (
                e.form_id,
                e.record_sig.clone(),
                e.field_sig.clone(),
                e.occurrence,
                e.existing_translation.clone(),
            )
        })
        .collect()
}

/// Parse an ESP/ESM/ESL plugin and return its translatable string entries.
pub fn load_esp_entries(path: &std::path::Path, encoding: &str) -> crate::error::Result<Vec<EspStringEntry>> {
    let mut esp = crate::esp_handler::EspFile::default();
    esp.load(path, encoding)?;
    Ok(esp.strings)
}

fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Render entries as CSV text.
pub fn esp_to_csv(entries: &[EspDiffEntry]) -> String {
    let mut out = String::from(
        "FormID,EditorID,Record,Field,Status,Old Source,New Source,Existing Translation\r\n",
    );
    for e in entries {
        out.push_str(&format!(
            "0x{:08X},{},{},{},{},{},{},{}\r\n",
            e.form_id,
            csv_field(&e.edid),
            csv_field(&e.record_sig),
            csv_field(&e.field_sig),
            e.status().value(),
            csv_field(&e.old_text),
            csv_field(&e.new_text),
            csv_field(&e.existing_translation)
        ));
    }
    out
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Render entries as a self-contained HTML report (reuses the shared CSS).
pub fn esp_to_html(
    entries: &[EspDiffEntry],
    old_label: &str,
    new_label: &str,
    changed_only: bool,
    title: &str,
) -> String {
    let now = {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let days = secs / 86400;
        let (y, mo, d) = crate::version_diff::civil_from_days_pub(days as i64);
        let rem = secs % 86400;
        format!("{y:04}-{mo:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
    };
    let summary = esp_diff_summary(entries);

    let mut stat_html = String::new();
    for k in ["added", "removed", "modified", "unchanged"] {
        let v = summary.get(k).copied().unwrap_or(0);
        stat_html.push_str(&format!(
            "<div class=\"stat {k}\"><div class=\"stat-n\">{v}</div><div class=\"stat-label\">{k}</div></div>"
        ));
    }

    let mut rows_html: Vec<String> = Vec::new();
    for e in entries {
        if changed_only && e.status() == DiffStatus::Unchanged {
            continue;
        }
        let status = e.status().value();
        rows_html.push(format!(
            "<tr class=\"{status}\"><td>0x{:08X}</td><td>{}</td><td>{} {}</td><td><span class=\"badge badge-{status}\">{status}</span></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            e.form_id,
            html_escape(&e.edid),
            html_escape(&e.record_sig),
            html_escape(&e.field_sig),
            html_escape(&e.old_text),
            html_escape(&e.new_text),
            html_escape(&e.existing_translation),
        ));
    }

    format!(
        "<!DOCTYPE html><html><head><meta charset='utf-8'><title>{}</title><style>{}</style></head><body><h1>{}</h1><div class=\"meta\">Generated: {} &nbsp;·&nbsp; {} → {}</div><div class=\"summary\">{}</div><table><tr><th>FormID</th><th>EditorID</th><th>Record·Field</th><th>Status</th><th>{}</th><th>{}</th><th>Existing Translation</th></tr>{}</table></body></html>",
        html_escape(title),
        REPORT_CSS,
        html_escape(title),
        now,
        html_escape(old_label),
        html_escape(new_label),
        stat_html,
        html_escape(old_label),
        html_escape(new_label),
        rows_html.join("\n"),
    )
}
