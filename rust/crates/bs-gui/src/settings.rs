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
pub const CONFIG_VERSION: u32 = 2;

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
}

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
                    for field in [
                        &mut s.nexusmods_api_key,
                        &mut s.nexusmods_sso_token,
                    ] {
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
                server.authorization_token = format!("enc:{}", obfuscate(&server.authorization_token));
            }
        }
        for (value, setter_ok) in [(&mut copy.nexusmods_api_key, true), (&mut copy.nexusmods_sso_token, true)] {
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
            self.config_version = 2;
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

fn obfuscate(value: &str) -> String {
    let bytes: Vec<u8> = value
        .bytes()
        .enumerate()
        .map(|(i, b)| b ^ KEY_SALT[i % KEY_SALT.len()])
        .collect();
    base64_encode(&bytes)
}

fn deobfuscate(encoded: &str) -> Option<String> {
    let bytes = base64_decode(encoded)?;
    let plain: Vec<u8> = bytes
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KEY_SALT[i % KEY_SALT.len()])
        .collect();
    String::from_utf8(plain).ok()
}

fn key_path() -> PathBuf {
    config_dir().join("claude-api-key")
}

/// Read the stored Claude API key, or `None` when unset/unreadable.
pub fn load_claude_api_key() -> Option<String> {
    let text = std::fs::read_to_string(key_path()).ok()?;
    deobfuscate(text.trim())
}

/// Persist (or clear, when `key` is empty) the Claude API key.
pub fn save_claude_api_key(key: &str) -> std::io::Result<()> {
    let path = key_path();
    if key.is_empty() {
        let _ = std::fs::remove_file(&path);
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, obfuscate(key))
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
