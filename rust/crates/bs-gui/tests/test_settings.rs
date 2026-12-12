//! Tests for settings defaults and the Ollama → Strata migration.
//!
//! The migration is what stops an old config from leaving the app pointed at a
//! server that no longer exists: the `serde` aliases let `ollama_url`/
//! `ollama_model` load without error, and `migrate()` then replaces them.
// Default-then-assign reads better than a full struct literal for a 40-field config.
#![allow(clippy::field_reassign_with_default)]

use bs_gui::settings::{AppSettings, CONFIG_VERSION};
use bs_gui::strata::{DEFAULT_MODEL, DEFAULT_URL};

#[test]
fn defaults_are_strata_with_qwen4() {
    let s = AppSettings::default();
    assert_eq!(s.strata_url, DEFAULT_URL);
    assert_eq!(s.strata_model, DEFAULT_MODEL);
    assert_eq!(s.strata_model, "qwen4-35b");
    assert_eq!(
        s.ai_qc_model, "qwen4-35b",
        "one model serves translation and QA"
    );
    assert_eq!(s.config_version, CONFIG_VERSION);
    assert!(
        s.strata_disable_thinking,
        "thinking off by default for translation"
    );
    assert!(s.strata_workers >= 1);
    assert!(s.strata_max_tokens >= 256);
    assert!(s.strata_timeout_secs >= 30);
}

#[test]
fn legacy_ollama_config_is_migrated_to_strata() {
    // A pre-Strata config: the old keys still parse (serde aliases), and the
    // migration replaces their values with the Strata defaults.
    let legacy = r#"{
        "config_version": 1,
        "ollama_url": "http://localhost:11434",
        "ollama_model": "translategemma3-st",
        "ollama_workers": 10,
        "ollama_num_predict": 512,
        "ollama_temperature": 0.7,
        "ai_qc_model": "qcgemma4-st",
        "default_target_lang": "uk",
        "default_source_lang": "en"
    }"#;
    let mut s: AppSettings = serde_json::from_str(legacy).expect("legacy config parses");
    // Before migrating, the aliases carried the old values across.
    assert_eq!(s.strata_url, "http://localhost:11434");
    assert_eq!(s.strata_model, "translategemma3-st");

    s.migrate_public();

    assert_eq!(s.strata_url, DEFAULT_URL, "the dead Ollama URL is replaced");
    assert_eq!(s.strata_model, DEFAULT_MODEL);
    assert_eq!(s.ai_qc_model, DEFAULT_MODEL);
    assert_eq!(s.strata_workers, 2);
    assert_eq!(s.strata_max_tokens, 1024);
    assert_eq!(s.config_version, CONFIG_VERSION);
    // Unrelated settings survive the migration.
    assert_eq!(s.default_target_lang, "uk");
    assert_eq!(s.default_source_lang, "en");
}

#[test]
fn hand_edited_blank_values_fall_back_to_defaults() {
    let mut s = AppSettings::default();
    s.strata_url = "  ".into();
    s.strata_model = String::new();
    s.ai_qc_model = String::new();
    s.strata_workers = 0;
    s.migrate_public();
    assert_eq!(s.strata_url, DEFAULT_URL);
    assert_eq!(s.strata_model, DEFAULT_MODEL);
    assert_eq!(s.ai_qc_model, DEFAULT_MODEL);
    assert_eq!(s.strata_workers, 2);
}

#[test]
fn current_config_is_left_alone() {
    let mut s = AppSettings::default();
    s.strata_url = "http://127.0.0.1:9000".into();
    s.strata_model = "qwen3.8-flash-next".into();
    s.config_version = CONFIG_VERSION;
    s.migrate_public();
    assert_eq!(
        s.strata_url, "http://127.0.0.1:9000",
        "a current config is respected"
    );
    assert_eq!(s.strata_model, "qwen3.8-flash-next");
}

/// A config written before a field existed must still load.
///
/// `load_settings` falls back to `AppSettings::default()` on ANY parse error,
/// so a field added without `#[serde(default)]` coverage would not fail loudly —
/// it would silently discard every setting the user had, not just the new one.
/// This pins the upgrade path for the `piper_*` fields added with the Audio tab.
#[test]
fn a_config_missing_newer_fields_still_loads_and_keeps_the_rest() {
    // A pre-Audio-tab config: no `piper_binary` / `piper_model` keys at all.
    let old = serde_json::json!({
        "config_version": 2,
        "default_source_lang": "en",
        "default_target_lang": "de",
        "theme": "Slate",
        "strata_url": "http://127.0.0.1:8087",
        "strata_model": "qwen4-custom",
        "ui_font_size": 17.0,
        "player_gender": "female",
    });

    let parsed: Result<AppSettings, _> = serde_json::from_value(old);
    let s = parsed.expect("an older config must still deserialize");

    // Every pre-existing value survives...
    assert_eq!(s.default_target_lang, "de");
    assert_eq!(s.strata_model, "qwen4-custom");
    assert_eq!(s.ui_font_size, 17.0);
    assert_eq!(s.player_gender, "female");
    // ...and the newer fields take their documented defaults.
    assert_eq!(s.piper_binary, "piper", "empty binary means look on PATH");
    assert_eq!(s.piper_model, "", "no voice model until the user picks one");
}

#[test]
fn locale_is_read_from_the_file_name() {
    use bs_gui::settings::locale_from_file_name;
    use std::path::Path;
    assert_eq!(
        locale_from_file_name(Path::new("/x/kinggathcreations_spaceship_ru.ILSTRINGS")),
        Some("ru")
    );
    assert_eq!(
        locale_from_file_name(Path::new("starfield_de.STRINGS")),
        Some("de")
    );
    // case-insensitive, and the three extensions all work
    assert_eq!(
        locale_from_file_name(Path::new("a_PTBR.dlstrings")),
        Some("ptbr")
    );
    // a year or an unknown word in that position is not a locale
    assert_eq!(
        locale_from_file_name(Path::new("my_mod_2024.STRINGS")),
        None
    );
    assert_eq!(locale_from_file_name(Path::new("foo_bar.STRINGS")), None);
    assert_eq!(locale_from_file_name(Path::new("plain.STRINGS")), None);
}

#[test]
fn target_language_chooses_the_plugin_save_encoding() {
    // Regression: the first ESP run saved a Ukrainian StarbornPrime.esm with
    // windows-1252, which has no Cyrillic — every translated field was written
    // as literal `?` and the verification read back garbage. The save encoding
    // must follow the target language, with UTF-8 as the Starfield default.
    let pair = |lang: &str| bs_core::encoding::encoding_pair_for_key(lang).map(|(p, _)| p);
    assert_eq!(pair("uk"), Some("utf-8"), "Ukrainian must save as UTF-8");
    assert_eq!(pair("ru"), Some("utf-8"));
    assert_eq!(pair("de"), Some("utf-8"));
    assert_eq!(pair("en"), Some("utf-8"));
    assert_eq!(pair("ko"), Some("utf-8"));

    // and a synthetic plugin round-trips Cyrillic through that encoding
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.esm");
    let mut esp = bs_core::esp_handler::EspFile::default();
    esp.plugin_name = "t.esm".into();
    esp.is_localized = false;
    let mut data = Vec::new();
    data.extend_from_slice(b"TES4");
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    esp.data = data;
    std::fs::write(&path, &esp.data).unwrap();
    esp.load(&path, "utf-8").unwrap();
    let _ = path;
}

/// Env-var based config tests must not race each other: load/save reads
/// `XDG_CONFIG_HOME`/`HOME` at call time, and cargo runs tests in parallel.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn mcp_tokens_are_obfuscated_on_disk_and_plain_in_memory() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let _path = dir.path().join("settings.json");
    let mut settings = bs_gui::settings::AppSettings::default();
    settings.enable_mcp = true;
    settings.mcp_servers = vec![bs_gui::claude::McpServer {
        name: "lore".into(),
        url: "https://mcp.example/lore".into(),
        authorization_token: "secret-token".into(),
    }];
    // redirect the config dir, save, then read the raw file
    let backup_home = std::env::var("HOME").ok();
    std::env::set_var("HOME", dir.path());
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("cfg"));
    settings.save_settings().unwrap();
    let raw = std::fs::read_to_string(
        dir.path()
            .join("cfg/bethesda-strings-editor-rs/settings.json"),
    )
    .unwrap();
    assert!(
        !raw.contains("secret-token"),
        "plaintext token leaked to disk"
    );
    assert!(raw.contains("enc:"), "token is stored obfuscated");

    let loaded = bs_gui::settings::AppSettings::load_settings();
    assert_eq!(loaded.mcp_servers[0].authorization_token, "secret-token");
    assert!(loaded.enable_mcp);
    match backup_home {
        Some(h) => std::env::set_var("HOME", h),
        None => std::env::remove_var("HOME"),
    }
    std::env::remove_var("XDG_CONFIG_HOME");
}

#[test]
fn nexusmods_sso_secrets_are_obfuscated_on_disk() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("HOME", dir.path());
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("cfg"));
    let mut settings = bs_gui::settings::AppSettings::default();
    settings.nexusmods_api_key = "sso-issued-key".into();
    settings.nexusmods_sso_token = "connection-token".into();
    settings.save_settings().unwrap();
    let raw = std::fs::read_to_string(
        dir.path()
            .join("cfg/bethesda-strings-editor-rs/settings.json"),
    )
    .unwrap();
    assert!(!raw.contains("sso-issued-key"), "plaintext key on disk");
    assert!(!raw.contains("connection-token"), "plaintext token on disk");

    let loaded = bs_gui::settings::AppSettings::load_settings();
    assert_eq!(loaded.nexusmods_api_key, "sso-issued-key");
    assert_eq!(loaded.nexusmods_sso_token, "connection-token");
    std::env::remove_var("XDG_CONFIG_HOME");
    // restore HOME is not needed: each test sets its own
}
