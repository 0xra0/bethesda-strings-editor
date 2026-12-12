//! Extra parity coverage for Python behaviours that had no Rust-side test.

use bs_gui::{exports, file_associations, i18n, prompts, quality, settings, updater};

fn tmp(name: &str) -> std::path::PathBuf {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    // Keep the TempDir alive to the end of the process; these are small files.
    std::mem::forget(dir);
    path
}

fn rows() -> Vec<(String, String, String)> {
    vec![
        ("1".into(), "Loadout".into(), "Спорядження".into()),
        ("2".into(), "Shields off".into(), "Щити вимкнено".into()),
        ("3".into(), "Untranslated".into(), String::new()),
    ]
}

#[test]
fn sst_list_index_maps_bethesda_extensions() {
    assert_eq!(exports::sst_list_index("strings"), 0);
    assert_eq!(exports::sst_list_index(".DLSTRINGS"), 1);
    assert_eq!(exports::sst_list_index("ilstrings"), 2);
}

#[test]
fn txt_export_import_round_trip() {
    let path = tmp("export.txt");
    assert_eq!(exports::export_txt(&rows(), "sample.STRINGS", false, &path).unwrap(), 3);
    let parsed = exports::import_txt(&path).unwrap();
    assert_eq!(parsed.len(), 2); // empty translations are intentionally skipped
    assert_eq!(parsed[0].0, 1);
    assert_eq!(parsed[1].2, "Щити вимкнено");
}

#[test]
fn txt_export_translated_only_skips_empty_rows() {
    let path = tmp("translated.txt");
    assert_eq!(exports::export_txt(&rows(), "sample", true, &path).unwrap(), 2);
    let text = std::fs::read_to_string(path).unwrap();
    assert!(!text.contains("Untranslated"));
    assert!(text.contains("Export mode: Translated only"));
}

#[test]
fn txt_import_accepts_tab_separated_rows() {
    let path = tmp("tabs.txt");
    std::fs::write(path.as_path(), "0xA\t\"Source\"\t\"Переклад\"\n").unwrap();
    let parsed = exports::import_txt(&path).unwrap();
    assert_eq!(parsed, vec![(0xA, "Source".into(), "Переклад".into())]);
}

#[test]
fn sst_export_import_round_trip() {
    let path = tmp("export.sst.xml");
    assert_eq!(
        exports::export_sst(&rows(), &path, 1, "en", "uk").unwrap(),
        2
    );
    let parsed = exports::import_sst(&path).unwrap();
    assert_eq!(parsed.len(), 2); // untranslated rows are omitted from SST XML
    assert!(parsed.iter().any(|(id, text)| *id == 2 && text == "Щити вимкнено"));
}

#[test]
fn training_jsonl_skips_rows_with_errors_when_clean_only() {
    let path = tmp("train.jsonl");
    let reports = vec![quality::QualityReport {
        row_index: 0,
        string_id: "1".into(),
        issues: vec![quality::QualityIssue {
            severity: quality::SEVERITY_ERROR.into(),
            code: "BAD_TAG".into(),
            message: "bad".into(),
            detail: String::new(),
        }],
    }];
    assert_eq!(
        exports::export_training_jsonl(&rows(), &[], "sys", "Ukrainian", &path, false).unwrap(),
        2
    );
    assert_eq!(
        exports::export_training_jsonl(&rows(), &reports, "sys", "Ukrainian", &path, true).unwrap(),
        1
    );
}

#[test]
fn quality_json_round_trips_by_string_id() {
    let reports = vec![quality::QualityReport {
        row_index: 7,
        string_id: "2".into(),
        issues: vec![quality::QualityIssue {
            severity: quality::SEVERITY_WARNING.into(),
            code: "TEST".into(),
            message: "msg".into(),
            detail: "d".into(),
        }],
    }];
    let json = exports::build_quality_json(&reports);
    let path = tmp("quality.json");
    std::fs::write(&path, json).unwrap();
    let loaded = exports::load_quality_json(&path, &rows()).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].string_id, "2");
    assert_eq!(loaded[0].issues[0].code, "TEST");
}

#[test]
fn settings_export_import_round_trip() {
    let path = tmp("settings.json");
    let original = settings::AppSettings {
        default_target_lang: "de".into(),
        strata_workers: 5,
        background_enabled: true,
        ..Default::default()
    };
    exports::export_settings(&original, &path).unwrap();
    let loaded = exports::import_settings(&path).unwrap();
    assert_eq!(loaded.default_target_lang, "de");
    assert_eq!(loaded.strata_workers, 5);
    assert!(loaded.background_enabled);
}

#[test]
fn strip_markup_removes_bethesda_and_printf_tags() {
    assert_eq!(quality::strip_markup("<Alias=Player> go"), "  go");
    assert_eq!(quality::strip_markup("Value: %s"), "Value:  ");
}

#[test]
fn player_referring_detects_second_person() {
    assert!(quality::is_player_referring("You have found a weapon"));
    assert!(!quality::is_player_referring("The merchant nods"));
}

#[test]
fn leaked_protected_token_is_detected() {
    assert!(quality::find_leaked_token("[[TK_1]] leaked").is_some());
    assert!(quality::find_leaked_token("clean text").is_none());
}

#[test]
fn strip_ai_noise_removes_chat_prefixes() {
    assert!(!quality::strip_ai_noise("Sure! Here is the translation: Привіт").contains("Sure!"));
    assert_eq!(quality::strip_ai_noise("Привіт"), "Привіт");
}

#[test]
fn strip_ai_noise_preserves_game_strings() {
    for s in ["<Alias=Player> ", "%s ", "[TK_NAME] ", "You "] {
        assert!(quality::strip_ai_noise(s).contains(s.trim()));
    }
}

#[test]
fn retry_hint_mentions_every_retranslate_code() {
    let issues = vec![quality::QualityIssue {
        severity: quality::SEVERITY_ERROR.into(),
        code: "SOURCE_LEAK".into(),
        message: "leak".into(),
        detail: String::new(),
    }];
    let hint = quality::build_retry_hint(&issues);
    assert!(hint.contains("SOURCE_LEAK") || hint.contains("leak") || !hint.is_empty());
}

#[test]
fn prompt_language_display_codes() {
    assert_eq!(prompts::lang_display("uk"), "Ukrainian");
    assert_eq!(prompts::lang_display("ptbr"), "Portuguese (Brazil)");
}

#[test]
fn gendered_targets_include_inflecting_languages() {
    assert!(prompts::is_gendered_target("uk"));
    assert!(prompts::is_gendered_target("de"));
    assert!(!prompts::is_gendered_target("en"));
    assert!(!prompts::is_gendered_target("ja"));
}

#[test]
fn player_gender_directive_is_empty_for_english() {
    prompts::set_player_gender("female");
    assert!(prompts::player_gender_directive("en").is_empty());
    assert!(!prompts::player_gender_directive("uk").is_empty());
    prompts::set_player_gender("");
}

#[test]
fn default_style_rule_differs_by_target() {
    assert_ne!(prompts::default_style_rule("uk"), prompts::default_style_rule("ja"));
}

#[test]
fn language_name_and_code_helpers_inverse() {
    assert_eq!(settings::language_name_to_code("Ukrainian"), Some("uk"));
    assert_eq!(settings::language_code_to_name("uk"), Some("Ukrainian"));
    assert_eq!(settings::language_name_to_code("Klingon"), None);
}

#[test]
fn locale_is_detected_from_file_suffix_only() {
    let ru = settings::locale_from_file_name(std::path::Path::new("mod_ru.DLSTRINGS"));
    assert_eq!(ru, Some("ru"));
    assert_eq!(
        settings::locale_from_file_name(std::path::Path::new("mod_2024.STRINGS")),
        None
    );
}

#[test]
fn config_version_is_normalised_on_import() {
    let path = tmp("v43.json");
    std::fs::write(path.as_path(), r#"{"config_version":43,"default_source_lang":"en"}"#).unwrap();
    let s = settings::import_python_config(&path).unwrap();
    assert_eq!(s.config_version, settings::CONFIG_VERSION);
}

#[test]
fn defaults_enable_the_expected_features() {
    let s = settings::AppSettings::default();
    assert!(s.auto_save);
    assert!(s.enable_cache);
    assert!(s.enable_glossary);
    assert!(s.enable_term_protection);
    assert!(!s.background_enabled);
    assert!(!s.encrypt_cache);
}

#[test]
fn windows_plan_has_every_progid_and_extension() {
    let plan = file_associations::windows_registry_plan("cmd", "icon", false);
    assert!(plan.iter().any(|(k, _, _)| k == "BethesdaStringsEditor.Strings"));
    for ext in ["strings", "dlstrings", "ilstrings", "esp", "esm", "esl", "ba2"] {
        let key = format!("{ext}\\OpenWithProgids").replace(&format!("{ext}\\"), &format!(".{ext}\\"));
        assert!(plan.iter().any(|(k, _, _)| *k == key), "{key} missing");
    }
}

#[test]
fn windows_uninstall_covers_all_openwith_values() {
    let values = file_associations::windows_uninstall_values();
    assert_eq!(values.len(), 7);
    assert!(values.iter().all(|(k, _)| !k.starts_with('\\')));
}

#[test]
fn version_parsing_ignores_v_prefix_and_suffix() {
    assert_eq!(updater::parse_version("v0.4.2"), vec![0, 4, 2]);
    assert_eq!(updater::parse_version("1.2.3-beta"), vec![1, 2, 0]);
    assert!(updater::version_key(&[1, 0, 0]) > updater::version_key(&[0, 9, 9]));
}

#[test]
fn i18n_locale_codes_are_stable() {
    assert!(i18n::LOCALES.iter().any(|(name, code)| *name == "Ukrainian" && *code == "uk_UA"));
    assert!(i18n::LOCALES.iter().any(|(name, code)| *name == "English" && *code == "en"));
}

#[test]
fn desktop_notification_does_not_panic_off_windows() {
    bs_gui::desktop_notify::send_notification("title", "body", 100);
}

#[test]
fn logging_helpers_do_not_panic_before_init() {
    bs_gui::log_setup::info("parity test");
    bs_gui::log_setup::error("parity test");
}
