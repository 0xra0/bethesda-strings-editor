//! Ports of the remaining import/export paths from `gui/main_window.py` and
//! `gui/quality_dialog.py`:
//!
//! * xTranslator **SST XML** import/export (`bs_core::xml_handler`);
//! * **TMX** export/import of the translation memory;
//! * **ShareGPT JSONL** training-data export;
//! * **quality report** JSON export/import (row positions remapped by string id);
//! * **settings** export/import.
//!
//! Everything here is pure and UI-free, so it is unit-tested without a window.

use crate::quality::QualityReport;
use crate::settings::AppSettings;
use bs_core::xml_handler::{SstWriteRow, XmlHandler};
use std::path::Path;

/// Locale code → xTranslator `List` index (0=.strings, 1=.dlstrings,
/// 2=.ilstrings). Kept as a parameter because the export covers one file type.
pub fn sst_list_index(ext: &str) -> u8 {
    match ext.to_ascii_lowercase().trim_start_matches('.') {
        "dlstrings" => 1,
        "ilstrings" => 2,
        _ => 0,
    }
}

/// Write a row set as xTranslator SST XML. Returns the number of entries
/// written (untranslated rows are omitted on purpose — an empty `<Dest>` would
/// tell the game to render the string as nothing).
pub fn export_sst(
    rows: &[(String, String, String)], // (id hex, source, translation)
    path: &Path,
    list_idx: u8,
    source_lang: &str,
    dest_lang: &str,
) -> Result<usize, String> {
    let data: Vec<SstWriteRow> = rows
        .iter()
        .map(|(id, source, translation)| SstWriteRow {
            id: u32::from_str_radix(id.trim(), 16).ok(),
            original: source.clone(),
            translated: translation.clone(),
            list_idx,
        })
        .collect();
    XmlHandler::write_sst_xml(path, &data, source_lang, dest_lang).map_err(|e| e.to_string())
}

/// Result of importing an SST XML file: `(string_id, translation)` pairs.
pub fn import_sst(path: &Path) -> Result<Vec<(u32, String)>, String> {
    let parsed = XmlHandler::parse_sst_xml(path).map_err(|e| e.to_string())?;
    let mut out: Vec<(u32, String)> = parsed.by_id.into_iter().collect();
    out.sort_by_key(|(id, _)| *id);
    Ok(out)
}

// ── TMX ──────────────────────────────────────────────────────────────────────

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Write source→target pairs as a TMX 1.4b file compatible with OmegaT, SDL
/// Trados and Memsource. Returns the number of translation units written.
pub fn export_tmx(
    entries: &[(String, String)],
    path: &Path,
    source_lang: &str,
    target_lang: &str,
) -> Result<usize, String> {
    let mut out =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tmx version=\"1.4\">\n");
    out.push_str(&format!(
        "  <header creationtool=\"Bethesda Strings Editor\" creationtoolversion=\"1.0\" \
         datatype=\"plaintext\" segtype=\"sentence\" o-tmf=\"BSE\" \
         adminlang=\"en\" srclang=\"{}\"/>\n  <body>\n",
        xml_escape(source_lang)
    ));
    let mut written = 0usize;
    for (source, target) in entries {
        if source.trim().is_empty() || target.trim().is_empty() {
            continue;
        }
        out.push_str("    <tu>\n");
        out.push_str(&format!(
            "      <tuv xml:lang=\"{}\"><seg>{}</seg></tuv>\n",
            xml_escape(source_lang),
            xml_escape(source)
        ));
        out.push_str(&format!(
            "      <tuv xml:lang=\"{}\"><seg>{}</seg></tuv>\n",
            xml_escape(target_lang),
            xml_escape(target)
        ));
        out.push_str("    </tu>\n");
        written += 1;
    }
    out.push_str("  </body>\n</tmx>\n");
    std::fs::write(path, out).map_err(|e| e.to_string())?;
    Ok(written)
}

/// Parse a TMX file into source→target pairs.
///
/// Deliberately tolerant: it reads `<tu>` blocks and takes the first two
/// `<tuv>` segments as the pair. A malformed file yields no pairs rather than
/// a panic (game-adjacent data gets hand-edited).
pub fn import_tmx(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let tu_re = regex::Regex::new(r"(?s)<tu[^>]*>(.*?)</tu>").map_err(|e| e.to_string())?;
    let seg_re = regex::Regex::new(r"(?s)<seg[^>]*>(.*?)</seg>").map_err(|e| e.to_string())?;
    let cdata_re = regex::Regex::new(r"(?s)^\s*<!\[CDATA\[(.*)\]\]>\s*$").ok();
    let mut out = Vec::new();
    for tu in tu_re.captures_iter(&text) {
        let mut segs: Vec<String> = Vec::new();
        for seg in seg_re.captures_iter(&tu[1]) {
            let raw = &seg[1];
            let value = match &cdata_re {
                Some(re) => re
                    .captures(raw)
                    .map(|c| c[1].to_string())
                    .unwrap_or_else(|| raw.to_string()),
                None => raw.to_string(),
            };
            segs.push(xml_unescape(value.trim()));
        }
        if segs.len() >= 2 && !segs[0].is_empty() && !segs[1].is_empty() {
            out.push((segs[0].clone(), segs[1].clone()));
        }
    }
    Ok(out)
}

// ── TXT translation interchange ─────────────────────────────────────────────

fn escape_txt(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn unescape_txt(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\"') => out.push('\"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Export the current table as the Python app's line-numbered TXT format.
/// `translated_only` mirrors the Export Mode dialog's second choice. Returns
/// the number of exported rows.
pub fn export_txt(
    rows: &[(String, String, String)], // (id hex, source, translation)
    source_name: &str,
    translated_only: bool,
    path: &Path,
) -> Result<usize, String> {
    let mut out = String::from("# Bethesda Strings Export\n");
    out.push_str(&format!("# Source: {source_name}\n"));
    out.push_str(&format!("# Total strings: {}\n", rows.len()));
    out.push_str(&format!(
        "# Export mode: {}\n",
        if translated_only { "Translated only" } else { "All" }
    ));
    out.push_str("# Format: 0xID \"Original\" \"Translated\"\n");
    out.push_str(&format!("#{}\n", "=".repeat(80)));
    let mut written = 0usize;
    for (i, (id, source, translation)) in rows.iter().enumerate() {
        if translated_only && translation.trim().is_empty() {
            continue;
        }
        let clean_id = id.trim().trim_start_matches("0x").trim_start_matches("0X");
        let target = if translation.trim().is_empty() {
            String::new()
        } else {
            escape_txt(translation)
        };
        out.push_str(&format!(
            "{} 0x{} \"{}\" \"{}\"\n",
            i + 1,
            clean_id,
            escape_txt(source),
            target
        ));
        written += 1;
    }
    std::fs::write(path, out).map_err(|e| e.to_string())?;
    Ok(written)
}

/// Import translations from any of the three formats Python accepts:
/// `1 0xID "source" "target"`, `0xID\t"source"\t"target"`, or the
/// multiline `[0xID]\nsource\ntarget` block. Returns `(id, source, target)`.
pub fn import_txt(path: &Path) -> Result<Vec<(u32, String, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let parse_id = |s: &str| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();

    let line_re = regex::Regex::new(r#"(?m)^\d+\s+0x([0-9A-Fa-f]+)\s+"(.*?)"\s+"(.*?)"$"#)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for cap in line_re.captures_iter(&text) {
        if let (Some(id), Some(src), Some(tgt)) =
            (parse_id(&cap[1]), cap.get(2), cap.get(3))
        {
            let target = unescape_txt(tgt.as_str());
            if !target.is_empty() {
                out.push((id, unescape_txt(src.as_str()), target));
            }
        }
    }
    if !out.is_empty() {
        return Ok(out);
    }

    let tab_re = regex::Regex::new(r#"0x([0-9A-Fa-f]+)\t"(.+?)"\t"(.+?)""#)
        .map_err(|e| e.to_string())?;
    for cap in tab_re.captures_iter(&text) {
        if let (Some(id), Some(src), Some(tgt)) =
            (parse_id(&cap[1]), cap.get(2), cap.get(3))
        {
            let target = unescape_txt(tgt.as_str());
            if !target.is_empty() {
                out.push((id, unescape_txt(src.as_str()), target));
            }
        }
    }
    if !out.is_empty() {
        return Ok(out);
    }

    let multi_re = regex::Regex::new(r#"(?m)^\[0x([0-9A-Fa-f]+)\]\r?\n(.+?)\r?\n(.+?)(?:\r?\n\r?\n|$)"#)
        .map_err(|e| e.to_string())?;
    for cap in multi_re.captures_iter(&text) {
        if let (Some(id), Some(src), Some(tgt)) =
            (parse_id(&cap[1]), cap.get(2), cap.get(3))
        {
            let target = tgt.as_str().to_string();
            if !target.is_empty() {
                out.push((id, src.as_str().to_string(), target));
            }
        }
    }
    Ok(out)
}

// ── Training data (ShareGPT JSONL) ───────────────────────────────────────────

/// Write approved/translated rows as a ShareGPT JSONL fine-tuning dataset.
///
/// `clean_only` drops rows that carry a quality **error** (Python offers the
/// same choice). Returns the number of examples written.
pub fn export_training_jsonl(
    rows: &[(String, String, String)], // (id hex, source, translation)
    reports: &[QualityReport],
    system_prompt: &str,
    target_lang: &str,
    path: &Path,
    clean_only: bool,
) -> Result<usize, String> {
    let error_ids: std::collections::HashSet<String> = reports
        .iter()
        .filter(|r| r.issues.iter().any(|i| i.severity == "error"))
        .map(|r| r.string_id.clone())
        .collect();
    let mut out = String::new();
    let mut written = 0usize;
    for (id, source, translation) in rows {
        if source.trim().is_empty() || translation.trim().is_empty() {
            continue;
        }
        if clean_only && error_ids.contains(id) {
            continue;
        }
        let record = serde_json::json!({
            "conversations": [
                {"from": "system", "value": system_prompt},
                {"from": "human", "value": format!("To {target_lang}:\n{source}")},
                {"from": "gpt", "value": translation},
            ]
        });
        out.push_str(&serde_json::to_string(&record).map_err(|e| e.to_string())?);
        out.push('\n');
        written += 1;
    }
    if written == 0 {
        return Err("No translated strings to export".into());
    }
    std::fs::write(path, out).map_err(|e| e.to_string())?;
    Ok(written)
}

// ── Quality report JSON ──────────────────────────────────────────────────────

/// Reimportable JSON quality report. Row positions are **not** stored; the
/// string ID is, so a report survives a reload/reorder of the same file.
pub fn build_quality_json(reports: &[QualityReport]) -> String {
    let rows: Vec<serde_json::Value> = reports
        .iter()
        .map(|r| {
            serde_json::json!({
                "string_id": r.string_id,
                "issues": r.issues.iter().map(|i| serde_json::json!({
                    "code": i.code,
                    "severity": i.severity,
                    "message": i.message,
                    "detail": i.detail,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "version": 1,
        "reports": rows,
    }))
    .unwrap_or_default()
}

/// Parse a quality report written by [`build_quality_json`] and remap its rows
/// onto the currently loaded table by string id.
pub fn load_quality_json(
    path: &Path,
    rows: &[(String, String, String)],
) -> Result<Vec<QualityReport>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let index_by_id: std::collections::HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, (id, _, _))| (id.as_str(), i))
        .collect();
    let mut out = Vec::new();
    let list = value
        .get("reports")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for item in list {
        let string_id = item
            .get("string_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let Some(index) = index_by_id.get(string_id.as_str()).copied() else {
            continue;
        };
        let mut issues = Vec::new();
        for issue in item
            .get("issues")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
        {
            issues.push(crate::quality::QualityIssue {
                code: issue
                    .get("code")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                severity: issue
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                message: issue
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                detail: issue
                    .get("detail")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        if !issues.is_empty() {
            out.push(QualityReport {
                row_index: index,
                string_id,
                issues,
            });
        }
    }
    Ok(out)
}

// ── Settings export / import ─────────────────────────────────────────────────

pub fn export_settings(settings: &AppSettings, path: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

pub fn import_settings(path: &Path) -> Result<AppSettings, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut settings: AppSettings = match serde_json::from_str::<AppSettings>(&text) {
        Ok(s) => s,
        // A v43 Python config has a different schema. Import the fields that
        // still mean the same thing rather than failing the dialog.
        Err(_) => return crate::settings::import_python_config(path),
    };
    settings.migrate_public();
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quality::{QualityIssue, QualityReport};

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("bse-exports-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn sst_round_trip_keeps_translated_rows_only() {
        let path = tmp("out.sst");
        let rows = vec![
            (
                "0001".to_string(),
                "Hello".to_string(),
                "Привіт".to_string(),
            ),
            (
                "0002".to_string(),
                "Untranslated".to_string(),
                String::new(),
            ),
        ];
        let written = export_sst(&rows, &path, 0, "EN", "UK").unwrap();
        assert_eq!(written, 1);
        let pairs = import_sst(&path).unwrap();
        assert_eq!(pairs, vec![(1, "Привіт".to_string())]);
    }

    #[test]
    fn txt_round_trip_preserves_escapes() {
        let path = tmp("out.txt");
        let rows = vec![
            ("1".to_string(), "Hello".to_string(), "Привіт".to_string()),
            ("2".to_string(), "Two \"quoted\" lines\nnext".to_string(), String::new()),
        ];
        assert_eq!(export_txt(&rows, "sample.STRINGS", false, &path).unwrap(), 2);
        let pairs = import_txt(&path).unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].0, 1);
        assert_eq!(pairs[0].2, "Привіт");
    }

    #[test]
    fn txt_import_accepts_tab_and_multiline_formats() {
        let path = tmp("formats.txt");
        std::fs::write(
            &path,
            "0x2\t\"Source\"\t\"Переклад\"\n\n[0x3]\nAnother\nІнший\n\n",
        )
        .unwrap();
        let pairs = import_txt(&path).unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0], (2, "Source".into(), "Переклад".into()));
        std::fs::write(&path, "[0x3]\nAnother\nІнший\n\n").unwrap();
        assert_eq!(import_txt(&path).unwrap(), vec![(3, "Another".into(), "Інший".into())]);
    }

    #[test]
    fn tmx_round_trip() {
        let path = tmp("tm.tmx");
        let pairs = vec![
            ("Hello".to_string(), "Привіт".to_string()),
            ("Ship".to_string(), "Корабель".to_string()),
        ];
        assert_eq!(export_tmx(&pairs, &path, "en", "uk").unwrap(), 2);
        let back = import_tmx(&path).unwrap();
        assert_eq!(back, pairs);
    }

    #[test]
    fn quality_report_remaps_by_id() {
        let path = tmp("quality.json");
        let reports = vec![QualityReport {
            row_index: 0,
            string_id: "0000ABCD".into(),
            issues: vec![QualityIssue {
                code: "MISSING_TAG".into(),
                severity: "error".into(),
                message: "tag".into(),
                detail: "<Alias=Player>".into(),
            }],
        }];
        std::fs::write(&path, build_quality_json(&reports)).unwrap();
        // The row moved: same id, different index.
        let rows = vec![
            ("00000001".to_string(), "a".into(), "b".into()),
            ("0000ABCD".to_string(), "c".into(), "d".into()),
        ];
        let loaded = load_quality_json(&path, &rows).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].row_index, 1);
        assert_eq!(loaded[0].issues[0].code, "MISSING_TAG");
    }

    #[test]
    fn training_jsonl_uses_sharegpt_shape_and_skips_errors() {
        let path = tmp("train.jsonl");
        let rows = vec![
            (
                "0001".to_string(),
                "Hello".to_string(),
                "Привіт".to_string(),
            ),
            ("0002".to_string(), "Bad".to_string(), "Погано".to_string()),
        ];
        let reports = vec![QualityReport {
            row_index: 1,
            string_id: "0002".into(),
            issues: vec![QualityIssue {
                code: "MISSING_TAG".into(),
                severity: "error".into(),
                message: "x".into(),
                detail: String::new(),
            }],
        }];
        let written =
            export_training_jsonl(&rows, &reports, "SYS", "Ukrainian", &path, true).unwrap();
        assert_eq!(written, 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"from\":\"human\""));
        // serde_json escapes the newline (JSONL is line-oriented), so the
        // human turn is `To Ukrainian:\nHello` with a literal backslash-n.
        assert!(text.contains(r"To Ukrainian:\nHello"));
        assert!(!text.contains("Погано"));
    }

    #[test]
    fn settings_round_trip() {
        let path = tmp("settings.json");
        let settings = AppSettings {
            default_target_lang: "pl".into(),
            ..AppSettings::default()
        };
        export_settings(&settings, &path).unwrap();
        let back = import_settings(&path).unwrap();
        assert_eq!(back.default_target_lang, "pl");
    }
}
