//! Tests for the session store and rolling autosave.
// Default-then-assign reads better than a full struct literal for a 40-field config.
#![allow(clippy::field_reassign_with_default)]

use bs_gui::session::{Autosave, AutosaveStore, SessionStore, WorkSession};

#[test]
fn session_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = SessionStore::new(dir.path());

    let mut s = WorkSession::new("Night shift", "/games/starfield_en.strings");
    s.filter_text = "Starborn".into();
    s.filter_untranslated_only = true;
    s.selected = Some(7);
    s.translations.insert("0000ABCD".into(), "Зоряний".into());
    store.upsert(s).unwrap();

    // A fresh store over the same directory sees it.
    let store2 = SessionStore::new(dir.path());
    let found = store2.get("Night shift").expect("session must persist");
    assert_eq!(found.filter_text, "Starborn");
    assert!(found.filter_untranslated_only);
    assert_eq!(found.selected, Some(7));
    assert_eq!(
        found.translations.get("0000ABCD").map(String::as_str),
        Some("Зоряний")
    );
}

#[test]
fn upsert_replaces_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = SessionStore::new(dir.path());
    store.upsert(WorkSession::new("A", "/f1.strings")).unwrap();
    let mut second = WorkSession::new("A", "/f2.strings");
    second.selected = Some(3);
    store.upsert(second).unwrap();
    assert_eq!(
        store.list().len(),
        1,
        "same name replaces, never duplicates"
    );
    assert_eq!(store.list()[0].file_path, "/f2.strings");
}

#[test]
fn remove_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = SessionStore::new(dir.path());
    store.upsert(WorkSession::new("A", "/f.strings")).unwrap();
    store.upsert(WorkSession::new("B", "/g.strings")).unwrap();
    store.remove("A").unwrap();
    assert_eq!(store.list().len(), 1);
    assert!(SessionStore::new(dir.path()).get("A").is_none());
}

#[test]
fn missing_file_is_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    assert!(store.list().is_empty());
}

#[test]
fn autosave_marks_unclean_runs() {
    let dir = tempfile::tempdir().unwrap();
    let store = AutosaveStore::new(dir.path());
    assert!(!store.previous_run_crashed(), "no file yet means no crash");

    let mut data = Autosave::default();
    data.file_path = "/f.strings".into();
    data.translations.insert("1".into(), "Привіт".into());
    store.write(data).unwrap();

    // Written but never marked clean → crash.
    assert!(store.previous_run_crashed());
    let loaded = store.load().unwrap();
    assert_eq!(loaded.translations.len(), 1);

    store.mark_clean_exit();
    assert!(!store.previous_run_crashed());

    store.clear();
    assert!(store.load().is_none());
}
