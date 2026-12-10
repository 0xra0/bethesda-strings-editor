//! Port of `bethesda_strings/version_diff.py` — version-to-version diff for
//! Bethesda string files.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiffStatus {
    /// present in new, absent in old
    Added,
    /// present in old, absent in new
    Removed,
    /// same ID, source text changed
    Modified,
    /// same ID, source text identical
    Unchanged,
}

impl DiffStatus {
    pub fn value(&self) -> &'static str {
        match self {
            DiffStatus::Added => "added",
            DiffStatus::Removed => "removed",
            DiffStatus::Modified => "modified",
            DiffStatus::Unchanged => "unchanged",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VersionDiffEntry {
    pub string_id: u32,
    pub status: Option<DiffStatus>,
    /// source text from old build ("" if added)
    pub old_text: String,
    /// source text from new build ("" if removed)
    pub new_text: String,
    /// from old translation file, if provided
    pub existing_translation: String,
}

impl VersionDiffEntry {
    pub fn status(&self) -> DiffStatus {
        self.status.unwrap_or(DiffStatus::Unchanged)
    }

    pub fn needs_translation(&self) -> bool {
        matches!(self.status(), DiffStatus::Added | DiffStatus::Modified)
    }

    /// True when the existing translation can be carried forward as-is.
    pub fn can_migrate(&self) -> bool {
        self.status() == DiffStatus::Unchanged && !self.existing_translation.is_empty()
    }
}

/// Compare two source-language string dicts and return a diff list sorted by
/// string_id.
pub fn compute_version_diff(
    old_strings: &HashMap<u32, String>,
    new_strings: &HashMap<u32, String>,
    old_translation: Option<&HashMap<u32, String>>,
) -> Vec<VersionDiffEntry> {
    let old_trans = old_translation.cloned().unwrap_or_default();
    let mut ids: Vec<u32> = old_strings
        .keys()
        .chain(new_strings.keys())
        .copied()
        .collect();
    ids.sort_unstable();
    ids.dedup();

    let mut entries = Vec::with_capacity(ids.len());
    for sid in ids {
        let in_old = old_strings.contains_key(&sid);
        let in_new = new_strings.contains_key(&sid);
        let old_text = old_strings.get(&sid).cloned().unwrap_or_default();
        let new_text = new_strings.get(&sid).cloned().unwrap_or_default();
        let existing = old_trans.get(&sid).cloned().unwrap_or_default();

        let status = if in_new && !in_old {
            DiffStatus::Added
        } else if in_old && !in_new {
            DiffStatus::Removed
        } else if old_text == new_text {
            DiffStatus::Unchanged
        } else {
            DiffStatus::Modified
        };

        entries.push(VersionDiffEntry {
            string_id: sid,
            status: Some(status),
            old_text,
            new_text,
            existing_translation: existing,
        });
    }
    entries
}

/// Return `{status_value: count}` for all statuses.
pub fn diff_summary(entries: &[VersionDiffEntry]) -> HashMap<&'static str, usize> {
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

fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Render entries as CSV text.
pub fn to_csv(
    entries: &[VersionDiffEntry],
    old_label: &str,
    new_label: &str,
    translation_label: &str,
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "ID,Status,{},{},{}\r\n",
        csv_field(old_label),
        csv_field(new_label),
        csv_field(translation_label)
    ));
    for e in entries {
        out.push_str(&format!(
            "0x{:08X},{},{},{},{}\r\n",
            e.string_id,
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

pub const REPORT_CSS: &str = r#"
body{font-family:'Segoe UI',sans-serif;background:#f8fafc;color:#1e293b;margin:0}
h1{background:#1e293b;color:#f1f5f9;padding:16px 24px;margin:0;font-size:18px}
.meta{background:#e2e8f0;padding:8px 24px;font-size:12px;color:#64748b;
      border-bottom:1px solid #cbd5e1}
.summary{display:flex;gap:32px;padding:16px 24px;background:#fff;
         border-bottom:1px solid #e2e8f0}
.stat{text-align:center}
.stat-n{font-size:28px;font-weight:700;line-height:1}
.stat-label{font-size:11px;color:#64748b;margin-top:4px;text-transform:uppercase;
            letter-spacing:.04em}
.added    .stat-n{color:#16a34a}
.removed  .stat-n{color:#dc2626}
.modified .stat-n{color:#d97706}
.unchanged .stat-n{color:#94a3b8}
table{width:calc(100% - 48px);border-collapse:collapse;margin:16px 24px;
      font-size:12px}
th{background:#334155;color:#f1f5f9;padding:8px 12px;text-align:left;
   font-size:11px;text-transform:uppercase;letter-spacing:.04em}
td{padding:6px 10px;vertical-align:top;border-bottom:1px solid #e2e8f0;
   font-family:'DejaVu Sans Mono',monospace;white-space:pre-wrap;
   word-break:break-word;max-width:300px}
.badge{display:inline-block;padding:2px 7px;border-radius:4px;font-size:10px;
       font-weight:600;font-family:sans-serif;text-transform:uppercase}
.badge-added    {background:#dcfce7;color:#16a34a}
.badge-removed  {background:#fee2e2;color:#dc2626}
.badge-modified {background:#fef9c3;color:#b45309}
.badge-unchanged{background:#f1f5f9;color:#64748b}
tr.added    td{background:#f0fdf4}
tr.removed  td{background:#fef2f2}
tr.modified td{background:#fffbeb}
"#;

/// Render entries as a self-contained HTML report.
pub fn to_html(
    entries: &[VersionDiffEntry],
    old_label: &str,
    new_label: &str,
    translation_label: &str,
    changed_only: bool,
    title: &str,
) -> String {
    let now = {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // Simple UTC timestamp formatting.
        let days = secs / 86400;
        let (y, mo, d) = civil_from_days(days as i64);
        let rem = secs % 86400;
        format!("{y:04}-{mo:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
    };
    let summary = diff_summary(entries);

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
            "<tr class=\"{status}\"><td>0x{:08X}</td><td><span class=\"badge badge-{status}\">{status}</span></td><td>{}</td><td>{}</td><td>{}</td></tr>",
            e.string_id,
            html_escape(&e.old_text),
            html_escape(&e.new_text),
            html_escape(&e.existing_translation),
        ));
    }

    format!(
        "<!DOCTYPE html><html><head><meta charset='utf-8'><title>{}</title><style>{}</style></head><body><h1>{}</h1><div class=\"meta\">Generated: {}</div><div class=\"summary\">{}</div><table><tr><th>ID</th><th>Status</th><th>{}</th><th>{}</th><th>{}</th></tr>{}</table></body></html>",
        html_escape(title),
        REPORT_CSS,
        html_escape(title),
        now,
        stat_html,
        html_escape(old_label),
        html_escape(new_label),
        html_escape(translation_label),
        rows_html.join("\n"),
    )
}

/// Days-since-epoch → (year, month, day). Howard Hinnant's algorithm.
pub fn civil_from_days_pub(z: i64) -> (i64, u32, u32) {
    civil_from_days(z)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Load a .strings/.dlstrings/.ilstrings file into an id→text dict.
pub fn load_strings_file(path: &std::path::Path, encoding: &str) -> crate::error::Result<HashMap<u32, String>> {
    let bf = BethesdaStringFile::load(path)?;
    let mut result = HashMap::new();
    for s in &bf.strings {
        result.insert(s.id, s.get_string(encoding));
    }
    Ok(result)
}

use crate::strings_file::BethesdaStringFile;
