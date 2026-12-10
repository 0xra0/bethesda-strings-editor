//! Batch-folder machinery: module keys, folder scanning, row classification,
//! source pairing, and the in-place write-back.

use bs_core::batch_folder::*;
use bs_core::strings_file::BethesdaStringFile;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn write_strings(path: &Path, entries: &[(u32, &str)]) {
    use bs_core::strings_file::BethesdaStringFile;
    let mut file = BethesdaStringFile::default();
    file.file_extension = "ilstrings".into();
    file.strings.clear();
    for (id, text) in entries {
        let mut obj = bs_core::strings_file::StringDataObject {
            id: *id,
            address: 0,
            relative_offset: 0,
            absolute_offset: 0,
            null_point: 0,
            length: 0,
            string_array: Vec::new(),
            has_length_prefix: true,
        };
        obj.set_string(text, "utf-8");
        file.strings.push(obj);
    }
    // a synthesized file has no raw_buffer, so save() would write nothing;
    // serialize explicitly instead
    std::fs::write(path, file.get_bytes()).unwrap();
}

fn tmp_strings(dir: &Path, name: &str, entries: &[(u32, &str)]) -> PathBuf {
    let path = dir.join(name);
    write_strings(&path, entries);
    path
}

#[test]
fn module_keys_strip_known_suffixes_and_match_pairs() {
    assert_eq!(
        module_key(Path::new("/x/quest_ru.ILSTRINGS")),
        Some(ModuleKey { base: "quest".into(), ext: "ilstrings".into() })
    );
    assert_eq!(
        module_key(Path::new("/x/quest_uk_translated.strings")),
        Some(ModuleKey { base: "quest".into(), ext: "strings".into() })
    );
    assert_eq!(
        module_key(Path::new("/x/quest_uk.DLSTRINGS")),
        Some(ModuleKey { base: "quest".into(), ext: "dlstrings".into() })
    );
    // not a strings file
    assert_eq!(module_key(Path::new("/x/quest_ru.txt")), None);
    // extension case does not matter
    assert_eq!(
        module_key(Path::new("/x/a_ru.Strings")),
        Some(ModuleKey { base: "a".into(), ext: "strings".into() })
    );
}

#[test]
fn folder_scan_finds_files_recursively_and_sorted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    tmp_strings(dir.path(), "b_ru.strings", &[(1, "x")]);
    tmp_strings(&dir.path().join("sub"), "a_ru.ilstrings", &[(1, "x")]);
    std::fs::write(dir.path().join("readme.txt"), "nope").unwrap();
    let found = find_binary_files(dir.path());
    assert_eq!(found.len(), 2);
    // parents are visited before their children, so the root file is first
    assert!(found[0].ends_with("b_ru.strings"), "{:?}", found);
    assert!(found[1].ends_with("a_ru.ilstrings"), "{:?}", found);
}

#[test]
fn plan_classifies_untranslated_and_leaks() {
    let dir = tempfile::tempdir().unwrap();
    let target = tmp_strings(dir.path(), "mod_uk.ilstrings", &[
        (1, ""),                    // untranslated
        (2, "Щиты отключены."),     // Russian leak
        (3, "Щити вимкнено."),      // good
    ]);
    let plan = plan_file(&target, None, true, "ru", "uk").unwrap();
    assert_eq!(plan.untranslated, vec![0]);
    assert_eq!(plan.leaks, vec![1]);
    assert_eq!(plan.rows.len(), 2, "the good row is not planned");
}

#[test]
fn leak_retranslation_can_be_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let target = tmp_strings(dir.path(), "mod_uk.ilstrings", &[
        (1, "Щиты отключены."),
        (2, "Готово."),
    ]);
    let plan = plan_file(&target, None, false, "ru", "uk").unwrap();
    assert!(plan.leaks.is_empty(), "leak work is opt-in");
    assert!(plan.untranslated.is_empty());
}

#[test]
fn source_lookup_supplies_the_source_text() {
    let dir = tempfile::tempdir().unwrap();
    let source = tmp_strings(dir.path(), "mod_ru.ilstrings", &[
        (7, "Экипаж готов."),
        (8, "Отступаем."),
    ]);
    let target = tmp_strings(dir.path(), "mod_uk.ilstrings", &[(7, ""), (8, "")]);
    let lookup = load_source_lookup(&source).unwrap();
    let plan = plan_file(&target, Some(&lookup), true, "ru", "uk").unwrap();
    assert_eq!(plan.rows[0].0, "Экипаж готов.");
    assert_eq!(plan.rows[1].0, "Отступаем.");
}

#[test]
fn apply_and_save_writes_only_changed_rows_and_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let target = tmp_strings(dir.path(), "mod_uk.ilstrings", &[
        (1, ""),
        (2, "Щиты отключены."),
        (3, "Щити вимкнено."),
    ]);
    let mut translations = HashMap::new();
    translations.insert(0usize, "Щити вимкнено.".to_string());
    translations.insert(1usize, "Щити вимкнено.".to_string());
    translations.insert(2usize, "Щити вимкнено.".to_string()); // unchanged → skipped
    let written = apply_and_save(&target, "utf-8", &translations).unwrap();
    assert_eq!(written, 2, "empty row and the leak row change; the good row does not");

    // reload and verify every entry
    let file = BethesdaStringFile::load(&target).unwrap();
    let enc = file.encoding.clone();
    let texts: Vec<String> = file.strings.iter().map(|s| s.get_string(&enc)).collect();
    assert_eq!(texts, vec!["Щити вимкнено.", "Щити вимкнено.", "Щити вимкнено."]);
}

#[test]
fn a_file_with_nothing_to_do_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let target = tmp_strings(dir.path(), "mod_uk.ilstrings", &[(1, "Готово.")]);
    let before = std::fs::read(&target).unwrap();
    let written = apply_and_save(&target, "utf-8", &HashMap::new()).unwrap();
    assert_eq!(written, 0);
    assert_eq!(std::fs::read(&target).unwrap(), before, "file untouched");
}
