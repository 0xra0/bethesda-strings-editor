//! Port of `gui/app_settings.py` (persistence subset) — JSON-backed settings.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Supported languages: (display name, Starfield locale code).
pub const SUPPORTED_LANGUAGES: &[(&str, &str)] = &[
    ("English", "en"),
    ("Ukrainian", "uk"),
    ("Russian", "ru"),
    ("German", "de"),
    ("French", "fr"),
    ("Spanish", "es"),
    ("Italian", "it"),
    ("Polish", "pl"),
    ("Czech", "cs"),
    ("Portuguese (Brazil)", "ptbr"),
    ("Japanese", "ja"),
    ("Korean", "ko"),
    ("Chinese (Simplified)", "zhhans"),
];

pub fn language_name_to_code(name: &str) -> Option<&'static str> {
    SUPPORTED_LANGUAGES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, c)| *c)
}

pub fn language_code_to_name(code: &str) -> Option<&'static str> {
    SUPPORTED_LANGUAGES
        .iter()
        .find(|(_, c)| *c == code)
        .map(|(n, _)| *n)
}

/// The locale a Bethesda data file's name declares, e.g.
/// `kinggathcreations_spaceship_ru.ILSTRINGS` → `"ru"`.
///
/// Bethesda names every localized file `<plugin>_<locale>.<ext>`, and the app's
/// source-language setting is global. Without this, opening a `_ru` file with the
/// default `en` source translates Russian text as if it were English — the first
/// GUI run did exactly that. Only a **known** locale code counts, and only in the
/// final `_xx` position before the extension, so `my_mod_2024.STRINGS` is left
/// alone.
pub fn locale_from_file_name(path: &std::path::Path) -> Option<&'static str> {
    let stem = path.file_stem()?.to_str()?;
    let (_, suffix) = stem.rsplit_once('_')?;
    SUPPORTED_LANGUAGES
        .iter()
        .map(|(_, code)| *code)
        .find(|code| code.eq_ignore_ascii_case(suffix))
}

/// Backend generation. v2 moved the local backend from Ollama to Strata, so an
/// older config's URL/model point at a server that is no longer used and are
/// replaced rather than honoured.
pub const CONFIG_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub config_version: u32,
    /// Strata server base URL (`run-strata-qwen4.sh` serves 8087 by default).
    #[serde(alias = "ollama_url")]
    pub strata_url: String,
    /// Model name sent to Strata. One model serves translation and QA.
    #[serde(alias = "ollama_model")]
    pub strata_model: String,
    /// Translation target language (Starfield locale code, e.g. "uk").
    pub default_target_lang: String,
    /// Translation source language.
    pub default_source_lang: String,
    /// API target encoding, e.g. "windows-1251" for Ukrainian plugins.
    pub target_encoding: String,
    pub theme: String,
    /// BCP-47-ish locale for the UI; `en` uses the source strings.
    pub ui_language: String,
    pub ui_font_size: f32,
    /// Player gender for gendered targets: "" / "male" / "female" / "neutral".
    pub player_gender: String,
    pub warn_player_gender_unset: bool,
    /// In-flight requests against Strata. The server runs one sequence behind a
    /// FIFO, so this primes its queue rather than adding throughput.
    #[serde(alias = "ollama_workers")]
    pub strata_workers: usize,
    /// Answer budget per string (`max_tokens`).
    #[serde(alias = "ollama_num_predict")]
    pub strata_max_tokens: u32,
    #[serde(alias = "ollama_temperature")]
    pub strata_temperature: f32,
    /// Send `enable_thinking: false` so the reasoning pass never lands in the
    /// translation. QA keeps thinking on (the verdict follows the reasoning).
    pub strata_disable_thinking: bool,
    /// Per-request timeout, in seconds.
    pub strata_timeout_secs: u64,
    /// Claude API (or claude-code CLI when the model id starts with "claude-code:").
    pub claude_api_key_set: bool,
    pub protect_english_text: bool,
    /// Model used for the AI quality check (same Strata server).
    pub ai_qc_model: String,
    /// Piper executable used for neural TTS. Empty means "look for `piper` on
    /// PATH". Piper is only attempted when both this and `piper_model` are set
    /// and the binary actually runs; otherwise eSpeak-NG is used.
    pub piper_binary: String,
    /// Path to the Piper `.onnx` voice model. Required for Piper — the binary
    /// alone cannot synthesize without a voice.
    pub piper_model: String,
    /// Per-target-language Rule 1 overrides (the Prompt Editor's style layer).
    pub custom_style_rules: std::collections::HashMap<String, String>,
    /// Free-text addendum appended to every system prompt.
    pub custom_prompt_addendum: String,
    /// Tuning-dial choices (single selects + multi-select expression).
    pub custom_prompt_dials: crate::prompts::Dials,
    /// Last directory used by the file-open dialog.
    pub last_open_dir: String,
    /// Recently opened files.
    pub recent_files: Vec<String>,
    /// Remote MCP servers for the Claude chat panel (Messages-API connector).
    #[serde(default)]
    pub mcp_servers: Vec<crate::claude::McpServer>,
    /// Whether the Claude chat panel is allowed to use them.
    #[serde(default)]
    pub enable_mcp: bool,
    /// NexusMods API key issued through SSO (obfuscated in the file, plaintext
    /// in memory). Per the API Acceptable Use Policy there is no manual
    /// personal-key entry anywhere.
    #[serde(default)]
    pub nexusmods_api_key: String,
    /// Reusable SSO connection token: a later sign-in skips the browser step
    /// while the grant is still valid.
    #[serde(default)]
    pub nexusmods_sso_token: String,
    /// SSO application slug override (empty = the registered default).
    #[serde(default)]
    pub nexusmods_sso_slug: String,

    // ── Behaviour carried over from the Python editor ──────────────────────
    // Kept as explicit settings (rather than hardcoded constants) so a config
    // written by the old app imports into the same behaviour on this side.
    #[serde(default)]
    pub background_enabled: bool,
    #[serde(default)]
    pub background_path: String,
    #[serde(default = "default_background_opacity")]
    pub background_opacity: f32,
    #[serde(default = "default_background_fit")]
    pub background_fit_mode: String,
    #[serde(default)]
    pub custom_shortcuts: std::collections::HashMap<String, String>,
    #[serde(default = "default_true")]
    pub auto_save: bool,
    #[serde(default)]
    pub auto_self_review: bool,
    #[serde(default = "default_quality_level")]
    pub quality_level: String,
    #[serde(default = "default_long_string_threshold")]
    pub long_string_threshold: usize,
    #[serde(default = "default_long_string_action")]
    pub long_string_action: String,
    #[serde(default)]
    pub skip_string_types: Vec<String>,
    #[serde(default = "default_true")]
    pub enable_ai_qc: bool,
    #[serde(default = "default_true")]
    pub enable_glossary: bool,
    #[serde(default = "default_true")]
    pub enable_term_protection: bool,
    #[serde(default = "default_true")]
    pub enable_cache: bool,
    #[serde(default = "default_true")]
    pub enable_pre_translation_estimate: bool,
    #[serde(default)]
    pub enable_lore_rag: bool,
    #[serde(default = "default_tm_fuzzy_max_score")]
    pub tm_fuzzy_max_score: f32,
    #[serde(default = "default_lore_snippet_chars")]
    pub lore_rag_max_snippet_chars: usize,
    #[serde(default)]
    pub protected_terms_file: String,
    #[serde(default)]
    pub protect_named_entities: bool,
    #[serde(default = "default_espeak_binary")]
    pub espeak_binary: String,
    #[serde(default = "default_espeak_speed")]
    pub espeak_speed: u32,
    #[serde(default = "default_espeak_voice")]
    pub espeak_voice: String,
    #[serde(default = "default_tts_engine")]
    pub tts_engine_type: String,
    #[serde(default)]
    pub tts_auto_preview: bool,
    #[serde(default)]
    pub audio_dir: String,
    #[serde(default)]
    pub voice_data_dir: String,
    #[serde(default)]
    pub voice_language: String,
    #[serde(default = "default_vgmstream_binary")]
    pub vgmstream_binary: String,
    #[serde(default)]
    pub encrypt_cache: bool,
    #[serde(default)]
    pub audit_logging: bool,
    #[serde(default)]
    pub color_blind_mode: bool,
    #[serde(default = "default_true")]
    pub check_updates_on_startup: bool,
    #[serde(default)]
    pub last_known_update: String,
    #[serde(default)]
    pub tips_shown: Vec<String>,
    #[serde(default)]
    pub nexusmods_cookies_file: String,
    #[serde(default)]
    pub nexusmods_file_group_id: String,
}

fn default_true() -> bool { true }
fn default_background_opacity() -> f32 { 0.35 }
fn default_background_fit() -> String { "fit".into() }
fn default_quality_level() -> String { "standard".into() }
fn default_long_string_threshold() -> usize { 500 }
fn default_long_string_action() -> String { "warn".into() }
fn default_tm_fuzzy_max_score() -> f32 { 0.85 }
fn default_lore_snippet_chars() -> usize { 600 }
fn default_espeak_binary() -> String { "espeak-ng".into() }
fn default_espeak_speed() -> u32 { crate::tts_engine::DEFAULT_ESPEAK_SPEED }
fn default_espeak_voice() -> String { "uk".into() }
fn default_tts_engine() -> String { "auto".into() }
fn default_vgmstream_binary() -> String { "vgmstream-cli".into() }

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            strata_url: crate::strata::DEFAULT_URL.into(),
            strata_model: crate::strata::DEFAULT_MODEL.into(),
            default_target_lang: "uk".into(),
            default_source_lang: "en".into(),
            target_encoding: "windows-1251".into(),
            theme: "Slate".into(),
            ui_language: "en".into(),
            ui_font_size: 13.0,
            player_gender: String::new(),
            warn_player_gender_unset: true,
            strata_workers: 2,
            strata_max_tokens: 1024,
            strata_temperature: 0.3,
            strata_disable_thinking: true,
            strata_timeout_secs: 300,
            claude_api_key_set: false,
            protect_english_text: false,
            ai_qc_model: crate::strata::DEFAULT_MODEL.into(),
            piper_binary: "piper".into(),
            piper_model: String::new(),
            custom_style_rules: std::collections::HashMap::new(),
            custom_prompt_addendum: String::new(),
            custom_prompt_dials: crate::prompts::Dials::default(),
            last_open_dir: String::new(),
            recent_files: Vec::new(),
            mcp_servers: Vec::new(),
            enable_mcp: false,
            nexusmods_api_key: String::new(),
            nexusmods_sso_token: String::new(),
            nexusmods_sso_slug: String::new(),
            background_enabled: false,
            background_path: String::new(),
            background_opacity: default_background_opacity(),
            background_fit_mode: default_background_fit(),
            custom_shortcuts: std::collections::HashMap::new(),
            auto_save: true,
            auto_self_review: false,
            quality_level: default_quality_level(),
            long_string_threshold: default_long_string_threshold(),
            long_string_action: default_long_string_action(),
            skip_string_types: Vec::new(),
            enable_ai_qc: true,
            enable_glossary: true,
            enable_term_protection: true,
            enable_cache: true,
            enable_pre_translation_estimate: true,
            enable_lore_rag: false,
            tm_fuzzy_max_score: default_tm_fuzzy_max_score(),
            lore_rag_max_snippet_chars: default_lore_snippet_chars(),
            protected_terms_file: String::new(),
            protect_named_entities: false,
            espeak_binary: default_espeak_binary(),
            espeak_speed: default_espeak_speed(),
            espeak_voice: default_espeak_voice(),
            tts_engine_type: default_tts_engine(),
            tts_auto_preview: false,
            audio_dir: String::new(),
            voice_data_dir: String::new(),
            voice_language: String::new(),
            vgmstream_binary: default_vgmstream_binary(),
            encrypt_cache: false,
            audit_logging: false,
            color_blind_mode: false,
            check_updates_on_startup: true,
            last_known_update: String::new(),
            tips_shown: Vec::new(),
            nexusmods_cookies_file: String::new(),
            nexusmods_file_group_id: String::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("bethesda-strings-editor-rs");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("bethesda-strings-editor-rs");
    }
    PathBuf::from(".")
}

pub fn get_config_path() -> PathBuf {
    config_dir().join("settings.json")
}

fn py_setdefault(obj: &mut serde_json::Map<String, serde_json::Value>, key: &str, value: serde_json::Value) {
    obj.entry(key.to_string()).or_insert(value);
}

fn py_version(obj: &serde_json::Map<String, serde_json::Value>) -> u64 {
    obj.get("config_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
}

/// Apply the Python `app_settings._migrate_config` chain to a raw config map.
///
/// Defaults for new fields are already supplied by serde; this function is
/// about the *transformations*: display names → locale codes, the old fuzzy
/// distance scale → similarity, boolean tips → a list, and the v43 repair of
/// language fields the old Settings dialog could write as `null`.
fn migrate_python_config(obj: &mut serde_json::Map<String, serde_json::Value>) {
    use serde_json::Value;
    let v = py_version(obj);
    if v < 2 {
        py_setdefault(obj, "protect_english_text", Value::Bool(false));
        py_setdefault(obj, "auto_save", Value::Bool(false));
    }
    if v < 3 {
        py_setdefault(obj, "enable_cache", Value::Bool(true));
        py_setdefault(obj, "max_workers", Value::from(10));
    }
    if v < 4 {
        py_setdefault(obj, "long_string_threshold", Value::from(1000));
        py_setdefault(obj, "long_string_action", Value::from("Translate"));
    }
    if v < 5 {
        py_setdefault(obj, "ui_language", Value::from("Ukrainian"));
    }
    if v < 10 {
        py_setdefault(obj, "enable_pre_translation_estimate", Value::Bool(true));
    }
    if v < 11 {
        py_setdefault(obj, "enable_glossary", Value::Bool(true));
    }
    if v < 12 {
        py_setdefault(obj, "custom_shortcuts", Value::Object(Default::default()));
    }
    if v < 13 {
        obj.remove("qa_fix_model");
    }
    if v < 14 {
        py_setdefault(obj, "tips_shown", Value::Bool(false));
    }
    if v < 15 {
        py_setdefault(obj, "tm_fuzzy_max_score", Value::from(3.0));
    }
    if v < 16 {
        py_setdefault(obj, "recent_files", Value::Array(Vec::new()));
    }
    if v < 17 {
        let old = obj
            .get("ui_language")
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_string();
        let mapped = match old.as_str() {
            "Ukrainian" => "uk_UA",
            "English" => "en",
            "Spanish" => "es_ES",
            "French" => "fr_FR",
            "German" => "de_DE",
            "Polish" => "pl_PL",
            "Czech" => "cs_CZ",
            other => other,
        };
        obj.insert("ui_language".into(), Value::from(mapped));
    }
    if v < 18 {
        py_setdefault(obj, "font_size", Value::from(0));
        py_setdefault(obj, "color_blind_mode", Value::Bool(false));
    }
    if v < 19 {
        py_setdefault(obj, "encrypt_cache", Value::Bool(false));
        py_setdefault(obj, "audit_logging", Value::Bool(false));
    }
    if v < 20 {
        for key in ["default_source_lang", "default_target_lang"] {
            let old = obj.get(key).and_then(|x| x.as_str()).unwrap_or_default();
            if let Some(code) = language_name_to_code(old) {
                obj.insert(key.into(), Value::from(code));
            }
        }
    }
    if v < 21 {
        py_setdefault(obj, "nexusmods_api_key", Value::from(""));
        py_setdefault(obj, "nexusmods_file_group_id", Value::from(""));
    }
    if v < 22 {
        py_setdefault(obj, "enable_ai_qc", Value::Bool(false));
        py_setdefault(obj, "ai_qc_model", Value::from("qcgemma4-st"));
    }
    if v < 23 {
        py_setdefault(obj, "protect_named_entities", Value::Bool(false));
    }
    if v < 32 {
        py_setdefault(obj, "auto_self_review", Value::Bool(true));
    }
    // v34/v35 add Ollama restart controls, deliberately absent on this side.
    if v < 36 {
        py_setdefault(obj, "nexusmods_sso_token", Value::from(""));
    }
    if v < 37 {
        py_setdefault(obj, "nexusmods_sso_slug", Value::from(""));
    }
    if v < 38 {
        py_setdefault(obj, "enable_mcp", Value::Bool(false));
        py_setdefault(obj, "mcp_servers", Value::Array(Vec::new()));
    }
    if v < 39 {
        py_setdefault(obj, "custom_style_rules", Value::Object(Default::default()));
        py_setdefault(obj, "custom_prompt_addendum", Value::from(""));
    }
    if v < 40 {
        py_setdefault(obj, "custom_prompt_dials", Value::Object(Default::default()));
    }
    if v < 41 {
        py_setdefault(obj, "player_gender", Value::from(""));
    }
    if v < 42 {
        py_setdefault(obj, "warn_player_gender_unset", Value::Bool(true));
    }
    if v < 43 {
        // Repair codes corrupted by the old Settings dialog.
        for (key, fallback) in [("default_source_lang", "ru"), ("default_target_lang", "uk")] {
            let val = obj.get(key).and_then(|x| x.as_str()).map(str::to_string);
            let fixed = match val {
                Some(ref s) if language_name_to_code(s).is_some() => language_name_to_code(s).unwrap(),
                Some(ref s) if SUPPORTED_LANGUAGES.iter().any(|(_, c)| c == s) => s.as_str(),
                _ => fallback,
            };
            obj.insert(key.into(), Value::from(fixed));
        }
    }

    // Value-shape conversions that must happen regardless of which step
    // introduced the field.
    match obj.get("tips_shown") {
        Some(Value::Bool(false)) => {
            obj.insert("tips_shown".into(), Value::Array(Vec::new()));
        }
        Some(Value::Bool(true)) => {
            obj.insert(
                "tips_shown".into(),
                Value::Array(vec![Value::from("welcome-v1")]),
            );
        }
        _ => {}
    }
    if let Some(score) = obj.get("tm_fuzzy_max_score").and_then(|x| x.as_f64()) {
        if score > 1.0 {
            // Python stores a 0..∞ edit-distance ceiling; 3.0 was its default.
            let similarity = (1.0 - score / 10.0).clamp(0.5, 1.0);
            obj.insert("tm_fuzzy_max_score".into(), Value::from(similarity));
        }
    }
    if obj.get("long_string_action").and_then(|x| x.as_str()) == Some("Translate") {
        obj.insert("long_string_action".into(), Value::from("warn"));
    }
    if obj.get("ai_qc_model").and_then(|x| x.as_str()) == Some("qcgemma4-st") {
        obj.insert("ai_qc_model".into(), Value::from(crate::strata::DEFAULT_MODEL));
    }
}

/// Import a config written by the Python/PySide6 app. Field names are stable;
/// the backend-specific ones (Ollama URL/workers/model) are deliberately not
/// copied — Strata replaces Ollama. Only a Claude-prefixed model name carries
/// over, because that still selects the same backend on this side.
pub fn import_python_config(path: &std::path::Path) -> Result<AppSettings, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| crate::trf!("not a JSON config: {e}", e = e))?;
    let mut obj = value
        .as_object()
        .ok_or_else(|| "config is not a JSON object".to_string())?
        .clone();
    migrate_python_config(&mut obj);
    let get_str = |key: &str| -> String {
        obj.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let get_bool = |key: &str, default: bool| -> bool {
        obj.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    };
    if !obj.contains_key("config_version") && !obj.contains_key("ollama_model") {
        return Err("not a Python app settings file".into());
    }
    let mut settings = AppSettings {
        config_version: CONFIG_VERSION,
        ..Default::default()
    };
    let source = get_str("default_source_lang");
    if !source.is_empty() {
        settings.default_source_lang = source;
    }
    let target = get_str("default_target_lang");
    if !target.is_empty() {
        settings.default_target_lang = target;
    }
    let theme = get_str("theme");
    if crate::theme::BUILTIN_THEME_NAMES.contains(&theme.as_str()) {
        settings.theme = theme;
    }
    let ui_language = get_str("ui_language");
    if !ui_language.is_empty() {
        settings.ui_language = ui_language;
    }
    if let Some(size) = obj.get("font_size").and_then(|v| v.as_f64()) {
        if size > 0.0 {
            settings.ui_font_size = size as f32;
        }
    }
    settings.player_gender = get_str("player_gender");
    settings.warn_player_gender_unset = get_bool("warn_player_gender_unset", true);
    settings.protect_english_text = get_bool("protect_english_text", false);
    let model = get_str("ollama_model");
    if model.starts_with("claude-") {
        settings.strata_model = model;
    }
    // Legacy numeric settings keep their meaning even though the local engine
    // changed: worker count and answer budget are backend-independent.
    if !obj.contains_key("strata_workers") {
        if let Some(workers) = obj.get("max_workers").and_then(|v| v.as_u64()) {
            settings.strata_workers = workers.clamp(1, 8) as usize;
        }
    }
    if !obj.contains_key("strata_max_tokens") {
        if let Some(tokens) = obj.get("ollama_num_predict").and_then(|v| v.as_u64()) {
            settings.strata_max_tokens = tokens.max(1) as u32;
        }
    }
    let qc_model = get_str("ai_qc_model");
    if !qc_model.is_empty() {
        settings.ai_qc_model = qc_model;
    }
    if let Some(map) = obj
        .get("custom_style_rules")
        .and_then(|v| v.as_object())
    {
        for (k, v) in map {
            if let Some(text) = v.as_str() {
                settings.custom_style_rules.insert(k.clone(), text.to_string());
            }
        }
    }
    settings.custom_prompt_addendum = get_str("custom_prompt_addendum");
    if let Some(dials) = obj
        .get("custom_prompt_dials")
        .and_then(|v| v.as_object())
    {
        for (k, v) in dials {
            if let Some(list) = v.as_array() {
                let values: Vec<String> = list
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect();
                if !values.is_empty() {
                    settings.custom_prompt_dials.multi.insert(k.clone(), values);
                }
            } else if let Some(value) = v.as_str() {
                settings.custom_prompt_dials.single.insert(k.clone(), value.to_string());
            }
        }
    }
    settings.recent_files = obj
        .get("recent_files")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    settings.last_open_dir = get_str("last_open_dir");
    settings.enable_mcp = get_bool("enable_mcp", false);
    settings.mcp_servers = obj
        .get("mcp_servers")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    for field in [
        "nexusmods_api_key",
        "nexusmods_sso_token",
        "nexusmods_sso_slug",
    ] {
        let raw = get_str(field);
        let plain = raw.strip_prefix("enc:").unwrap_or(&raw);
        let value = if raw.starts_with("enc:") {
            deobfuscate(plain).unwrap_or_else(|| plain.to_string())
        } else {
            plain.to_string()
        };
        match field {
            "nexusmods_api_key" => settings.nexusmods_api_key = value,
            "nexusmods_sso_token" => settings.nexusmods_sso_token = value,
            _ => settings.nexusmods_sso_slug = value,
        }
    }
    let get_f32 = |key: &str, default: f32| -> f32 {
        obj.get(key)
            .and_then(|v| v.as_f64())
            .map(|v| v as f32)
            .unwrap_or(default)
    };
    let get_usize = |key: &str, default: usize| -> usize {
        obj.get(key)
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(default)
    };
    let get_string_list = |key: &str| -> Vec<String> {
        obj.get(key)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    };
    settings.background_enabled = get_bool("background_enabled", false);
    settings.background_path = get_str("background_path");
    settings.background_opacity = get_f32("background_opacity", settings.background_opacity);
    settings.background_fit_mode = get_str("background_fit_mode").or_default_if_empty(settings.background_fit_mode.clone());
    settings.custom_shortcuts = obj
        .get("custom_shortcuts")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    settings.auto_save = get_bool("auto_save", true);
    settings.auto_self_review = get_bool("auto_self_review", false);
    settings.quality_level = get_str("quality_level").or_default_if_empty(settings.quality_level.clone());
    settings.long_string_threshold = get_usize("long_string_threshold", settings.long_string_threshold);
    settings.long_string_action = get_str("long_string_action").or_default_if_empty(settings.long_string_action.clone());
    settings.skip_string_types = get_string_list("skip_string_types");
    settings.enable_ai_qc = get_bool("enable_ai_qc", true);
    settings.enable_glossary = get_bool("enable_glossary", true);
    settings.enable_term_protection = get_bool("enable_term_protection", true);
    settings.enable_cache = get_bool("enable_cache", true);
    settings.enable_pre_translation_estimate = get_bool("enable_pre_translation_estimate", true);
    settings.enable_lore_rag = get_bool("enable_lore_rag", false);
    settings.tm_fuzzy_max_score = get_f32("tm_fuzzy_max_score", settings.tm_fuzzy_max_score);
    settings.lore_rag_max_snippet_chars = get_usize(
        "lore_rag_max_snippet_chars",
        settings.lore_rag_max_snippet_chars,
    );
    settings.protected_terms_file = get_str("protected_terms_file");
    settings.protect_named_entities = get_bool("protect_named_entities", false);
    settings.espeak_binary = get_str("espeak_binary").or_default_if_empty(settings.espeak_binary.clone());
    settings.espeak_speed = get_usize("espeak_speed", settings.espeak_speed as usize) as u32;
    settings.espeak_voice = get_str("espeak_voice").or_default_if_empty(settings.espeak_voice.clone());
    settings.tts_engine_type = get_str("tts_engine_type").or_default_if_empty(settings.tts_engine_type.clone());
    settings.tts_auto_preview = get_bool("tts_auto_preview", false);
    settings.audio_dir = get_str("audio_dir");
    settings.voice_data_dir = get_str("voice_data_dir");
    settings.voice_language = get_str("voice_language");
    settings.vgmstream_binary = get_str("vgmstream_binary")
        .or_default_if_empty(settings.vgmstream_binary.clone());
    settings.encrypt_cache = get_bool("encrypt_cache", false);
    settings.audit_logging = get_bool("audit_logging", false);
    settings.color_blind_mode = get_bool("color_blind_mode", false);
    settings.check_updates_on_startup = get_bool("check_updates_on_startup", true);
    settings.last_known_update = get_str("last_known_update");
    settings.tips_shown = get_string_list("tips_shown");
    settings.nexusmods_cookies_file = get_str("nexusmods_cookies_file");
    settings.nexusmods_file_group_id = get_str("nexusmods_file_group_id");
    Ok(settings)
}

trait OrDefaultIfEmpty {
    fn or_default_if_empty(self, fallback: String) -> String;
}

impl OrDefaultIfEmpty for String {
    fn or_default_if_empty(self, fallback: String) -> String {
        if self.is_empty() { fallback } else { self }
    }
}

impl AppSettings {
    pub fn load_settings() -> Self {
        let path = get_config_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<AppSettings>(&text) {
                Ok(mut s) => {
                    // deobfuscate secrets on the way in
                    for server in &mut s.mcp_servers {
                        if let Some(encoded) = server.authorization_token.strip_prefix("enc:") {
                            if let Some(plain) = deobfuscate(encoded) {
                                server.authorization_token = plain;
                            }
                        }
                    }
                    for field in [&mut s.nexusmods_api_key, &mut s.nexusmods_sso_token] {
                        if let Some(encoded) = field.strip_prefix("enc:") {
                            if let Some(plain) = deobfuscate(encoded) {
                                *field = plain;
                            }
                        }
                    }
                    s.migrate();
                    s
                }
                Err(_) => Self::default(),
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save_settings(&self) -> std::io::Result<()> {
        let dir = config_dir();
        std::fs::create_dir_all(&dir)?;
        let path = get_config_path();
        // MCP authorization tokens ride the same XOR+base64 obfuscation as the
        // Nexus key: obfuscation, not encryption, so a plaintext token never
        // lands in the settings file.
        let mut copy = self.clone();
        for server in &mut copy.mcp_servers {
            if !server.authorization_token.is_empty()
                && !server.authorization_token.starts_with("enc:")
            {
                server.authorization_token =
                    format!("enc:{}", obfuscate(&server.authorization_token));
            }
        }
        for (value, setter_ok) in [
            (&mut copy.nexusmods_api_key, true),
            (&mut copy.nexusmods_sso_token, true),
        ] {
            let _ = setter_ok;
            if !value.is_empty() && !value.starts_with("enc:") {
                *value = format!("enc:{}", obfuscate(value));
            }
        }
        let json = serde_json::to_string_pretty(&copy).unwrap_or_default();
        std::fs::write(path, json)
    }

    /// Public entry point for [`AppSettings::migrate`] (used by tests and by the
    /// loader).
    pub fn migrate_public(&mut self) {
        self.migrate();
    }

    /// Bring an older config up to the current backend generation.
    ///
    /// The `serde` aliases let an old `ollama_url`/`ollama_model` load without an
    /// error, but honouring them would leave the app pointing at a server that no
    /// longer exists — so the pre-Strata values are replaced with the Strata
    /// defaults and the migration is recorded.
    fn migrate(&mut self) {
        if self.config_version < 2 {
            self.strata_url = crate::strata::DEFAULT_URL.to_string();
            self.strata_model = crate::strata::DEFAULT_MODEL.to_string();
            self.ai_qc_model = crate::strata::DEFAULT_MODEL.to_string();
            self.strata_workers = 2;
            self.strata_max_tokens = 1024;
            self.strata_temperature = 0.3;
            self.strata_disable_thinking = true;
            self.strata_timeout_secs = 300;
        }
        if self.config_version < 3 {
            // v3 adds the Python-behaviour settings block. Serde defaults fill
            // every new field, so only the version marker needs advancing.
            self.config_version = 3;
        }
        // An empty URL/model can only come from a hand-edited config; refusing to
        // fall back would leave the app unable to translate at all.
        if self.strata_url.trim().is_empty() {
            self.strata_url = crate::strata::DEFAULT_URL.to_string();
        }
        if self.strata_model.trim().is_empty() {
            self.strata_model = crate::strata::DEFAULT_MODEL.to_string();
        }
        if self.ai_qc_model.trim().is_empty() {
            self.ai_qc_model = crate::strata::DEFAULT_MODEL.to_string();
        }
        if self.strata_workers == 0 {
            self.strata_workers = 2;
        }
        if self.config_version < CONFIG_VERSION {
            self.config_version = CONFIG_VERSION;
        }
    }

    pub fn add_recent_file(&mut self, path: &str) {
        self.recent_files.retain(|p| p != path);
        self.recent_files.insert(0, path.to_string());
        self.recent_files.truncate(10);
    }
}

// ── Claude API key storage ────────────────────────────────────────────────────
//
// The key is never written to the JSON config in plaintext: it goes to its own
// file XOR-obfuscated with a fixed salt (the same scheme the Python app uses for
// the NexusMods key). This is obfuscation, not encryption — it keeps the secret
// out of casual `grep`s and out of the config file a user may paste into a bug
// report, and the honest limitation is documented here rather than implied.

const KEY_SALT: &[u8] = b"bethesda-strings-editor-key-salt";
/// Current on-disk format: AES-256-GCM, `magic ‖ nonce ‖ ciphertext ‖ tag`.
const SECRET_MAGIC_V2: &[u8; 4] = b"BSE2";
/// Superseded format (hand-rolled SHA-256 counter mode + HMAC tag). Kept so a
/// key written by an older build still loads; never written again.
const SECRET_MAGIC_V1: &[u8; 4] = b"BSE1";
const GCM_NONCE_LEN: usize = 12;
/// Additional authenticated data binding the ciphertext to this format and to
/// this application, so a blob from another format or app cannot be replayed
/// here even if it shares the key.
const GCM_AAD: &[u8] = b"bethesda-strings-editor-claude-api-key-v2";

/// A machine-derived 32-byte key (SHA-256 over the stable identifiers we can
/// read without a keyring). This is at-rest protection for a single file, not
/// a substitute for the OS credential store.
fn machine_key() -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut material = String::new();
    if let Ok(id) = std::fs::read_to_string("/etc/machine-id") {
        material.push_str(id.trim());
    }
    for var in [
        "COMPUTERNAME",
        "HOSTNAME",
        "USERNAME",
        "USER",
        "HOME",
    ] {
        if let Ok(v) = std::env::var(var) {
            material.push('|');
            material.push_str(&v);
        }
    }
    Sha256::digest(format!("bse-claude-key-v1:{material}").as_bytes()).to_vec()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut k = if key.len() > 64 {
        Sha256::digest(key).to_vec()
    } else {
        key.to_vec()
    };
    k.resize(64, 0);
    let inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut ih = Sha256::new();
    ih.update(&inner);
    ih.update(data);
    let inner_hash = ih.finalize();
    let mut oh = Sha256::new();
    oh.update(&outer);
    oh.update(inner_hash);
    oh.finalize().into()
}

/// Encrypt with AES-256-GCM. The machine key becomes the AES key directly
/// (`machine_key` is already a SHA-256 digest, so it is 32 uniform bytes); the
/// 12-byte nonce is random per call, so the same secret never encrypts to the
/// same file twice. GCM supplies its own authentication tag, which is what
/// replaced the separate HMAC in the old construction.
pub(crate) fn encrypt_at_rest(value: &str) -> String {
    encrypt_secret(value)
}

pub(crate) fn decrypt_at_rest(encoded: &str) -> Option<String> {
    decrypt_secret(encoded)
}

fn encrypt_secret(value: &str) -> String {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes256Gcm, Nonce};
    let key_bytes = machine_key();
    let cipher = match Aes256Gcm::new_from_slice(&key_bytes) {
        Ok(c) => c,
        // Unreachable: machine_key() always yields 32 bytes.
        Err(_) => return String::new(),
    };
    let nonce_bytes: [u8; GCM_NONCE_LEN] = rand::random();
    // `from_slice` is deprecated in favour of `TryFrom`, but the replacement
    // needs the U12 typenum spelled out, which the `aead` crate stopped
    // re-exporting. The call is identical in behaviour and the slice length is
    // fixed by GCM_NONCE_LEN, so the scoped allow is the smaller edit.
    #[allow(deprecated)]
    let nonce = Nonce::from_slice(&nonce_bytes);
    let Ok(ciphertext) = cipher.encrypt(
        nonce,
        Payload {
            msg: value.as_bytes(),
            aad: GCM_AAD,
        },
    ) else {
        return String::new();
    };
    let mut body = Vec::with_capacity(4 + GCM_NONCE_LEN + ciphertext.len());
    body.extend_from_slice(SECRET_MAGIC_V2);
    body.extend_from_slice(&nonce_bytes);
    // aes-gcm appends its 16-byte tag to the ciphertext, so the tail of `body`
    // is the authenticated tag by construction.
    body.extend_from_slice(&ciphertext);
    base64_encode(&body)
}

fn decrypt_secret(encoded: &str) -> Option<String> {
    let bytes = base64_decode(encoded)?;
    if bytes.len() < 4 {
        return deobfuscate_legacy(encoded);
    }
    match &bytes[..4] {
        m if m == SECRET_MAGIC_V2 => decrypt_secret_v2(&bytes),
        m if m == SECRET_MAGIC_V1 => decrypt_secret_v1(&bytes),
        // Pre-magic fixed-XOR files (and the `enc:` config fields) remain readable.
        _ => deobfuscate_legacy(encoded),
    }
}

fn decrypt_secret_v2(bytes: &[u8]) -> Option<String> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes256Gcm, Nonce};
    const TAG_LEN: usize = 16;
    let header = 4 + GCM_NONCE_LEN;
    // header + tag is the shortest possible body: an empty plaintext still
    // carries a tag, so anything shorter is corrupt rather than empty.
    if bytes.len() < header + TAG_LEN {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(&machine_key()).ok()?;
    // Length is proven by the `bytes.len() < header + TAG_LEN` check above.
    #[allow(deprecated)]
    let nonce = Nonce::from_slice(&bytes[4..header]);
    let plain = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &bytes[header..],
                aad: GCM_AAD,
            },
        )
        .ok()?;
    String::from_utf8(plain).ok()
}

/// Read a key written by the superseded hand-rolled format. This exists only so
/// an upgrade does not silently log the user out of Claude; the next save
/// rewrites the file in the AES-GCM format.
fn decrypt_secret_v1(bytes: &[u8]) -> Option<String> {
    use sha2::{Digest, Sha256};
    if bytes.len() < 4 + 16 + 32 {
        return None;
    }
    let key = machine_key();
    let body_len = bytes.len() - 32;
    let expected = hmac_sha256(&key, &bytes[..body_len]);
    if expected.as_slice() != &bytes[body_len..] {
        return None;
    }
    let nonce = &bytes[4..20];
    let cipher = &bytes[20..body_len];
    let mut plain = Vec::with_capacity(cipher.len());
    for (i, byte) in cipher.iter().enumerate() {
        let mut input = key.clone();
        input.extend_from_slice(nonce);
        input.extend_from_slice(&((i / 32) as u32).to_be_bytes());
        let block = Sha256::digest(&input);
        plain.push(byte ^ block[i % 32]);
    }
    String::from_utf8(plain).ok()
}

fn deobfuscate_legacy(encoded: &str) -> Option<String> {
    let bytes = base64_decode(encoded)?;
    String::from_utf8(
        bytes
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ KEY_SALT[i % KEY_SALT.len()])
            .collect(),
    )
    .ok()
}

/// Config-file fields (MCP tokens, NexusMods keys) keep the Python XOR scheme:
/// they must stay readable by the Python app and the `enc:` prefix is part of
/// that format. Only the standalone Claude key file uses authenticated crypto.
fn obfuscate(value: &str) -> String {
    let bytes: Vec<u8> = value
        .bytes()
        .enumerate()
        .map(|(i, b)| b ^ KEY_SALT[i % KEY_SALT.len()])
        .collect();
    base64_encode(&bytes)
}

fn deobfuscate(encoded: &str) -> Option<String> {
    deobfuscate_legacy(encoded)
}

fn key_path() -> PathBuf {
    config_dir().join("claude-api-key")
}

const KEYRING_SERVICE: &str = "bethesda-strings-editor";
const KEYRING_USER: &str = "anthropic-api-key";
const PY_SECRET_MAGIC: &[u8; 4] = b"BSS\x01";
const PY_PBKDF2_SALT: &[u8] = b"bse-secret-store-v1-machine-salt";
const PY_PBKDF2_ROUNDS: u32 = 480_000;

fn keyring_entry() -> Result<keyring::Entry, keyring::Error> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
}

/// Machine identifier compatible with the Python `secret_store.py` fallback.
fn python_machine_id() -> String {
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(text) = std::fs::read_to_string(path) {
            if !text.trim().is_empty() {
                return text.trim().to_string();
            }
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(out) = std::process::Command::new("reg")
        .args(["query", r"HKLM\SOFTWARE\Microsoft\Cryptography", "/v", "MachineGuid"])
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = text.lines().find(|l| l.contains("MachineGuid")) {
            if let Some(guid) = line.split_whitespace().last() {
                return guid.to_string();
            }
        }
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default()
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    type HmacSha256 = Hmac<sha2::Sha256>;
    // U1 = HMAC(password, salt || INT(1)); only U1 includes the salt.
    let mut first = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
    first.update(salt);
    first.update(&[0, 0, 0, 1]);
    let mut u: [u8; 32] = first.finalize().into_bytes().into();
    let mut out = u;
    for _ in 1..rounds {
        let mut m = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
        m.update(&u);
        u = m.finalize().into_bytes().into();
        for (dst, src) in out.iter_mut().zip(u.iter()) {
            *dst ^= *src;
        }
    }
    out
}

fn python_secret_store_key() -> [u8; 32] {
    pbkdf2_sha256(
        python_machine_id().as_bytes(),
        PY_PBKDF2_SALT,
        PY_PBKDF2_ROUNDS,
    )
}

/// Read a value from the Python app's `secrets.bss` fallback store, if present.
fn python_secret(name: &str) -> Option<String> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    use aes_gcm::{Aes256Gcm, Nonce};
    let home = std::env::var("HOME").ok()?;
    let path = std::path::Path::new(&home)
        .join(".config")
        .join("BethesdaModTools")
        .join("secrets.bss");
    let raw = std::fs::read(path).ok()?;
    if !raw.starts_with(PY_SECRET_MAGIC) || raw.len() < 16 {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(&python_secret_store_key()).ok()?;
    #[allow(deprecated)]
    let nonce = Nonce::from_slice(&raw[4..16]);
    let plain = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &raw[16..],
                aad: PY_SECRET_MAGIC,
            },
        )
        .ok()?;
    let map: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&plain).ok()?;
    map.get(name)?.as_str().map(str::to_string)
}

/// Read the stored Claude API key, or `None` when unset/unreadable.
///
/// Lookup order matches the Python app: OS keyring, its encrypted file store,
/// then the older Rust-specific file. This lets an existing Python key carry
/// over without asking the user to paste it again.
pub fn load_claude_api_key() -> Option<String> {
    if let Ok(entry) = keyring_entry() {
        if let Ok(key) = entry.get_password() {
            if !key.is_empty() {
                return Some(key);
            }
        }
    }
    if let Some(key) = python_secret(KEYRING_USER) {
        return Some(key);
    }
    let text = std::fs::read_to_string(key_path()).ok()?;
    decrypt_secret(text.trim())
}

/// Persist (or clear, when `key` is empty) the Claude API key.
pub fn save_claude_api_key(key: &str) -> std::io::Result<()> {
    let path = key_path();
    if let Ok(entry) = keyring_entry() {
        let outcome = if key.is_empty() {
            entry.delete_credential()
        } else {
            entry.set_password(key)
        };
        if outcome.is_ok() {
            if key.is_empty() {
                let _ = std::fs::remove_file(&path);
            }
            return Ok(());
        }
        // No usable keyring on this machine: fall through to the encrypted file.
    }
    if key.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = encrypt_secret(key);
    // An empty body means encryption failed. Writing it would leave a file that
    // decrypts to `None` — the key would appear to have silently vanished on the
    // next start, which is far harder to diagnose than an error here. Callers
    // are expected to surface this rather than swallow it.
    if body.is_empty() {
        return Err(std::io::Error::other(
            "could not encrypt the Claude API key; it was not saved",
        ));
    }
    std::fs::write(path, body)
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    }
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    for chunk in bytes.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let mut n = 0u32;
        let mut pad = 0;
        for (i, &c) in chunk.iter().enumerate() {
            let v = if c == b'=' {
                pad += 1;
                0
            } else {
                value(c)?
            };
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bse-settings-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Build a key file in the superseded `BSE1` format, exactly as a build
    /// before the AES-GCM migration wrote it.
    fn encrypt_secret_v1_for_test(value: &str) -> String {
        use sha2::{Digest, Sha256};
        let key = machine_key();
        let nonce: [u8; 16] = rand::random();
        let mut cipher = Vec::with_capacity(value.len());
        for (i, byte) in value.as_bytes().iter().enumerate() {
            let mut input = key.clone();
            input.extend_from_slice(&nonce);
            input.extend_from_slice(&((i / 32) as u32).to_be_bytes());
            let block = Sha256::digest(&input);
            cipher.push(byte ^ block[i % 32]);
        }
        let mut body = Vec::new();
        body.extend_from_slice(SECRET_MAGIC_V1);
        body.extend_from_slice(&nonce);
        body.extend_from_slice(&cipher);
        body.extend_from_slice(&hmac_sha256(&key, &body));
        base64_encode(&body)
    }

    #[test]
    fn secret_storage_round_trip_and_detects_tampering() {
        let encoded = encrypt_secret("sk-ant-12345");
        assert_eq!(decrypt_secret(&encoded).as_deref(), Some("sk-ant-12345"));
        // A second encryption of the same key must not produce the same bytes.
        assert_ne!(encoded, encrypt_secret("sk-ant-12345"));
        let mut bytes = base64_decode(&encoded).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        assert!(decrypt_secret(&base64_encode(&bytes)).is_none());
        // Legacy XOR files still load.
        assert_eq!(
            decrypt_secret(&obfuscate("legacy")).as_deref(),
            Some("legacy")
        );
    }

    #[test]
    fn new_key_files_use_aes_gcm_and_never_the_old_format() {
        let bytes = base64_decode(&encrypt_secret("sk-ant-new")).unwrap();
        assert_eq!(
            &bytes[..4],
            SECRET_MAGIC_V2,
            "new writes must carry the BSE2 magic"
        );
        // magic + 12-byte nonce + 16-byte tag + at least some plaintext
        assert_eq!(bytes.len(), 4 + GCM_NONCE_LEN + 16 + "sk-ant-new".len());
    }

    #[test]
    fn a_key_written_in_the_old_format_still_loads() {
        // The upgrade path: a user who stored a key under the hand-rolled
        // scheme must not be logged out by the switch to AES-GCM.
        let old = encrypt_secret_v1_for_test("sk-ant-old");
        assert_eq!(decrypt_secret(&old).as_deref(), Some("sk-ant-old"));
        // And a corrupted old-format file is still rejected rather than guessed.
        let mut bytes = base64_decode(&old).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        assert!(decrypt_secret(&base64_encode(&bytes)).is_none());
    }

    #[test]
    fn aes_gcm_rejects_a_truncated_or_foreign_blob() {
        // Shorter than header + tag: must be refused, not treated as empty.
        let mut short = Vec::from(*SECRET_MAGIC_V2);
        short.extend_from_slice(&[0u8; 8]);
        assert!(decrypt_secret_v2(&short).is_none());
        // A valid body whose associated data was not ours fails authentication:
        // flipping a ciphertext byte must be detected.
        let mut bytes = base64_decode(&encrypt_secret("sk-ant-x")).unwrap();
        let body_start = 4 + GCM_NONCE_LEN;
        bytes[body_start] ^= 0x01;
        assert!(decrypt_secret_v2(&bytes).is_none());
        // A nonce change must also fail rather than decrypt to garbage.
        let mut bytes = base64_decode(&encrypt_secret("sk-ant-x")).unwrap();
        bytes[4] ^= 0x01;
        assert!(decrypt_secret_v2(&bytes).is_none());
    }

    #[test]
    fn python_config_import_maps_shared_fields_only() {
        let dir = temp_dir("pyconfig");
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "config_version": 43,
                "default_source_lang": "ru",
                "default_target_lang": "uk",
                "theme": "Dracula",
                "ollama_model": "translategemma3-st",
                "player_gender": "female",
                "custom_prompt_addendum": "Keep it terse.",
                "custom_style_rules": { "uk": "Use ти." },
                "recent_files": ["/tmp/a.STRINGS"],
            })
            .to_string(),
        )
        .unwrap();
        let s = import_python_config(&path).unwrap();
        assert_eq!(s.config_version, CONFIG_VERSION);
        assert_eq!(s.default_source_lang, "ru");
        assert_eq!(s.theme, "Dracula");
        assert_eq!(s.player_gender, "female");
        assert_eq!(s.custom_prompt_addendum, "Keep it terse.");
        assert_eq!(s.custom_style_rules.get("uk").unwrap(), "Use ти.");
        assert_eq!(s.recent_files.len(), 1);
        // Ollama does not exist on this side; only Claude models carry over.
        assert_eq!(s.strata_model, crate::strata::DEFAULT_MODEL);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pbkdf2_matches_sha256_known_vector() {
        // PBKDF2-HMAC-SHA256("password", "salt", 1, 32)
        let key = pbkdf2_sha256(b"password", b"salt", 1);
        assert_eq!(
            key,
            [
                0x12, 0x0f, 0xb6, 0xcf, 0xfc, 0xf8, 0xb3, 0x2c, 0x43, 0xe7, 0x22, 0x52,
                0x56, 0xc4, 0xf8, 0x37, 0xa8, 0x65, 0x48, 0xc9, 0x2c, 0xcc, 0x35, 0x48,
                0x08, 0x05, 0x98, 0x7c, 0xb7, 0x0b, 0xe1, 0x7b,
            ]
        );
    }

    #[test]
    fn legacy_python_config_migrations() {
        let dir = std::env::temp_dir().join(format!("bse-py-legacy-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "config_version": 1,
                "default_source_lang": "Russian",
                "default_target_lang": "Ukrainian",
                "ui_language": "Ukrainian",
                "tips_shown": false,
                "tm_fuzzy_max_score": 3.0,
                "long_string_action": "Translate",
                "max_workers": 6,
                "ollama_num_predict": 2048,
                "ai_qc_model": "qcgemma4-st",
            })
            .to_string(),
        )
        .unwrap();
        let s = import_python_config(&path).unwrap();
        assert_eq!(s.config_version, CONFIG_VERSION);
        assert_eq!(s.default_source_lang, "ru");
        assert_eq!(s.default_target_lang, "uk");
        assert_eq!(s.ui_language, "uk_UA");
        assert!(s.tips_shown.is_empty());
        assert!((s.tm_fuzzy_max_score - 0.7).abs() < 0.001);
        assert_eq!(s.long_string_action, "warn");
        assert!(!s.auto_save);
        assert_eq!(s.strata_workers, 6);
        assert_eq!(s.strata_max_tokens, 2048);
        assert_eq!(s.ai_qc_model, crate::strata::DEFAULT_MODEL);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn python_behaviour_fields_import() {
        let dir = std::env::temp_dir().join(format!("bse-py-behaviour-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "config_version": 43,
                "background_enabled": true,
                "background_path": "/tmp/wall.png",
                "background_opacity": 0.5,
                "tm_fuzzy_max_score": 0.9,
                "check_updates_on_startup": false,
                "custom_shortcuts": { "Open": "Ctrl+O" },
                "skip_string_types": ["Example"],
            })
            .to_string(),
        )
        .unwrap();
        let s = import_python_config(&path).unwrap();
        assert!(s.background_enabled);
        assert_eq!(s.background_path, "/tmp/wall.png");
        assert!((s.background_opacity - 0.5).abs() < 0.001);
        assert!((s.tm_fuzzy_max_score - 0.9).abs() < 0.001);
        assert!(!s.check_updates_on_startup);
        assert_eq!(s.custom_shortcuts.get("Open").unwrap(), "Ctrl+O");
        assert_eq!(s.skip_string_types, vec!["Example"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
