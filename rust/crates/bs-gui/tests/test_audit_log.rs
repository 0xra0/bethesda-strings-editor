//! Tests for the audit log: JSON-lines shape, rotation, and the promise that no
//! translated text is ever written.

use bs_gui::audit_log::AuditLog;
use std::path::Path;

fn read_lines(path: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("each line is valid JSON"))
        .collect()
}

#[test]
fn writes_one_json_object_per_event() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let log = AuditLog::new();
    log.configure(Some(path.clone()), true);

    log.app_start("1.0.0");
    log.file_opened(Path::new("/games/starfield_en.strings"), ".strings", 420);
    log.app_close();

    let lines = read_lines(&path);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["event"], "APP_START");
    assert_eq!(lines[0]["version"], "1.0.0");
    assert_eq!(lines[1]["event"], "FILE_OPEN");
    assert_eq!(lines[1]["strings"], 420);
    assert_eq!(lines[2]["event"], "APP_CLOSE");
    // Every record carries a timestamp and a pid.
    for line in &lines {
        assert!(line["ts"].as_str().unwrap().contains('T'));
        assert!(line["pid"].as_u64().unwrap() > 0);
    }
}

#[test]
fn disabled_log_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let log = AuditLog::new();
    log.configure(Some(path.clone()), false);
    log.app_start("1.0.0");
    assert!(!path.exists());
}

#[test]
fn unconfigured_log_writes_nothing() {
    let log = AuditLog::new();
    // No configure() call — must be a no-op, not a panic.
    log.app_start("1.0.0");
    log.translation_complete(10, 9, 1);
}

#[test]
fn translation_events_record_counts_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let log = AuditLog::new();
    log.configure(Some(path.clone()), true);

    log.translation_start("translategemma3-st", 420, "en", "uk");
    log.translation_complete(420, 281, 8);

    let lines = read_lines(&path);
    let start = &lines[0];
    assert_eq!(start["event"], "TRANSLATION_START");
    assert_eq!(start["model"], "translategemma3-st");
    assert_eq!(start["count"], 420);
    assert_eq!(start["source"], "en");
    assert_eq!(start["target"], "uk");

    let done = &lines[1];
    assert_eq!(done["total"], 420);
    assert_eq!(done["translated"], 281);
    assert_eq!(done["errors"], 8);
}

#[test]
fn settings_change_lists_keys_not_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let log = AuditLog::new();
    log.configure(Some(path.clone()), true);
    log.settings_changed(&["theme".to_string(), "strata_model".to_string()]);

    let lines = read_lines(&path);
    let keys = lines[0]["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0], "theme");
    // No value field exists at all — that is the guarantee.
    assert!(lines[0].get("value").is_none());
}

#[test]
fn rotates_when_the_file_grows_past_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let log = AuditLog::new();
    log.configure(Some(path.clone()), true);

    // Create an oversized file directly, then log once more.
    std::fs::write(&path, "x".repeat(5 * 1024 * 1024 + 10)).unwrap();
    log.app_close();

    let rotated = path.with_extension("1.jsonl");
    assert!(rotated.exists(), "the old file must be rotated aside");
    let lines = read_lines(&path);
    assert_eq!(lines.len(), 1, "the new file starts fresh");
    assert_eq!(lines[0]["event"], "APP_CLOSE");
}

#[test]
fn created_parent_directories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/deeper/audit.jsonl");
    let log = AuditLog::new();
    log.configure(Some(path.clone()), true);
    log.app_close();
    assert!(path.exists());
}
