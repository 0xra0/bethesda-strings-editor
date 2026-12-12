//! Port of `gui/claude_client.py` + `gui/claude_code_client.py` — the two
//! Claude backends behind the same public surface:
//!
//! * [`ClaudeApiClient`] — Anthropic Messages API (API key, prompt caching,
//!   exponential-backoff retry on 429/5xx).
//! * [`ClaudeCodeClient`] — subscription-backed `claude` CLI wrapper; strips
//!   `ANTHROPIC_API_KEY`/`ANTHROPIC_AUTH_TOKEN` from the child env so the CLI
//!   always uses OAuth and never silently bills the API.
//!
//! Both share the prompt system (`prompts::TranslationRequest`) so every
//! backend receives identical instructions.

use serde_json::Value;
use std::sync::Mutex;
use std::sync::OnceLock;

use crate::poison;

use crate::prompts::TranslationRequest;
use wait_timeout::ChildExt;

// ── Model registry ─────────────────────────────────────────────────────────────

pub const CLAUDE_MODELS: &[(&str, &str)] = &[
    (
        "claude-haiku-4-5",
        "Claude Haiku 4.5 — fast, great for batch translation",
    ),
    (
        "claude-sonnet-4-6",
        "Claude Sonnet 4.6 — balanced quality & speed",
    ),
    (
        "claude-opus-4-8",
        "Claude Opus 4.8 — highest quality, slower",
    ),
];

pub const DEFAULT_MODEL: &str = "claude-haiku-4-5";

/// USD per million tokens.
pub struct Pricing {
    pub input: f64,
    pub output: f64,
    pub cache_write: f64,
    pub cache_read: f64,
}

pub fn pricing_for(model: &str) -> Pricing {
    match model {
        "claude-sonnet-4-6" => Pricing {
            input: 3.0,
            output: 15.0,
            cache_write: 3.75,
            cache_read: 0.30,
        },
        "claude-opus-4-8" => Pricing {
            input: 15.0,
            output: 75.0,
            cache_write: 18.75,
            cache_read: 1.50,
        },
        _ => Pricing {
            input: 0.80,
            output: 4.00,
            cache_write: 1.00,
            cache_read: 0.08,
        },
    }
}

const CHARS_PER_TOKEN: f64 = 3.5; // conservative ratio for mixed EN/CYR text
const SYS_PROMPT_TOKENS: f64 = 1220.0; // measured ≈ 4250 chars

/// Offline batch-cost estimate mirroring `estimate_batch_cost` (models Anthropic
/// prompt caching: system prompt written once, read on the remaining calls).
pub fn estimate_batch_cost(model: &str, requests: &[TranslationRequest]) -> Value {
    let price = pricing_for(model);
    let n = requests.len();
    if n == 0 {
        return serde_json::json!({
            "input_tokens": 0, "output_tokens": 0,
            "cache_write_tokens": 0, "cache_read_tokens": 0,
            "cost_with_cache": 0.0, "cost_without_cache": 0.0,
            "cache_savings_pct": 0.0,
        });
    }

    let total_user_input: f64 = requests
        .iter()
        .map(|r| r.original_text.chars().count() as f64 / CHARS_PER_TOKEN)
        .sum();
    let total_output: f64 = requests
        .iter()
        .map(|r| r.original_text.chars().count() as f64 / 3.0)
        .sum();

    let normal_input = SYS_PROMPT_TOKENS + total_user_input;
    let cache_write = SYS_PROMPT_TOKENS;
    let cache_read = SYS_PROMPT_TOKENS * (n.saturating_sub(1)) as f64;

    let cost_with_cache = normal_input / 1e6 * price.input
        + cache_write / 1e6 * price.cache_write
        + cache_read / 1e6 * price.cache_read
        + total_output / 1e6 * price.output;

    let cost_no_cache = (SYS_PROMPT_TOKENS * n as f64 + total_user_input) / 1e6 * price.input
        + total_output / 1e6 * price.output;

    let savings_pct = if cost_no_cache > 0.0 {
        (1.0 - cost_with_cache / cost_no_cache) * 100.0
    } else {
        0.0
    };

    serde_json::json!({
        "input_tokens": (normal_input + cache_read) as i64,
        "output_tokens": total_output as i64,
        "cache_write_tokens": cache_write as i64,
        "cache_read_tokens": cache_read as i64,
        "cost_with_cache": cost_with_cache,
        "cost_without_cache": cost_no_cache,
        "cache_savings_pct": savings_pct,
    })
}

// ── Model-id routing ───────────────────────────────────────────────────────────

/// True when *model_name* identifies a Claude model (API or CLI backend).
pub fn is_claude_model(model_name: &str) -> bool {
    model_name.starts_with("claude-")
}

/// True when *model_name* selects the Claude Code CLI backend.
pub fn is_claude_code_model(model_name: &str) -> bool {
    model_name.starts_with("claude-code")
}

const CLI_ALIAS: &[(&str, &str)] = &[
    ("claude-code", "sonnet"), // bare id → default tier
    ("claude-code:haiku", "haiku"),
    ("claude-code:sonnet", "sonnet"),
    ("claude-code:opus", "opus"),
];

/// Map a `claude-code[:tier]` id to the CLI `--model` alias.
pub fn cli_alias_for(model_name: &str) -> &'static str {
    CLI_ALIAS
        .iter()
        .find(|(id, _)| *id == model_name)
        .map(|(_, alias)| *alias)
        .unwrap_or("sonnet")
}

// ── Retry/backoff (Messages API) ───────────────────────────────────────────────

const RETRY_STATUSES: &[u16] = &[408, 409, 429, 500, 502, 503, 504, 529];
const MAX_RETRIES: u32 = 5;
const BASE_DELAY: f64 = 1.0;
const MAX_DELAY: f64 = 30.0;

fn is_retriable_status(status: u16) -> bool {
    RETRY_STATUSES.contains(&status)
}

/// Extract a Retry-After header value (seconds), if present.
fn retry_after_seconds(headers: &[String]) -> Option<f64> {
    headers
        .iter()
        .find(|h| h.eq_ignore_ascii_case("retry-after"))
        .and_then(|v| v.parse::<f64>().ok())
}

/// Cheap jitter without a rand dependency: nanosecond fraction of the clock.
fn jitter() -> f64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as f64 / 1e9)
        .unwrap_or(0.0);
    now * 0.5 // 0..0.5 s
}

// ── Claude API client ──────────────────────────────────────────────────────────

pub struct ClaudeApiClient {
    pub api_key: String,
    pub model: String,
    /// Anthropic API version header.
    pub version: String,
    pub timeout_secs: u64,
}

#[derive(Debug)]
pub struct ClaudeApiError {
    pub status: Option<u16>,
    pub message: String,
}

impl std::fmt::Display for ClaudeApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(s) = self.status {
            write!(f, "HTTP {}: {}", s, self.message)
        } else {
            write!(f, "{}", self.message)
        }
    }
}

impl std::error::Error for ClaudeApiError {}

impl ClaudeApiClient {
    pub fn new(api_key: &str, model: &str) -> Self {
        Self {
            api_key: api_key.to_string(),
            model: if model.is_empty() {
                DEFAULT_MODEL.into()
            } else {
                model.into()
            },
            version: "2023-06-01".into(),
            timeout_secs: 300,
        }
    }

    fn endpoint(&self) -> &str {
        "https://api.anthropic.com/v1/messages"
    }

    /// One Messages API call with exponential-backoff retry on 429/5xx,
    /// honouring `Retry-After` when present (mirrors `_create_message`).
    pub fn create_message(&self, body: Value) -> Result<Value, ClaudeApiError> {
        let agent: ureq::Agent = ureq::AgentBuilder::new()
            .timeout(std::time::Duration::from_secs(self.timeout_secs))
            .build();
        let mut delay = BASE_DELAY;
        for attempt in 0..MAX_RETRIES {
            let response = agent
                .post(self.endpoint())
                .set("x-api-key", &self.api_key)
                .set("anthropic-version", &self.version)
                .set("content-type", "application/json")
                .send_json(body.clone());

            match response {
                Ok(resp) => {
                    return resp.into_json::<Value>().map_err(|e| ClaudeApiError {
                        status: None,
                        message: e.to_string(),
                    });
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let headers = resp.headers_names();
                    let message = resp
                        .into_string()
                        .unwrap_or_else(|_| crate::trf!("HTTP {code}", code = code));
                    let retriable = is_retriable_status(code);
                    let last = attempt == MAX_RETRIES - 1;
                    if !retriable || last {
                        return Err(ClaudeApiError {
                            status: Some(code),
                            message,
                        });
                    }
                    // Honour Retry-After when the server sends one.
                    let wait = retry_after_seconds(&headers)
                        .map(|w| w.min(MAX_DELAY))
                        .unwrap_or_else(|| (delay + jitter()).min(MAX_DELAY));
                    delay *= 2.0;
                    eprintln!(
                        "Claude API HTTP {code} — retry {}/{} in {:.1}s",
                        attempt + 1,
                        MAX_RETRIES - 1,
                        wait
                    );
                    std::thread::sleep(std::time::Duration::from_secs_f64(wait));
                }
                Err(e) => {
                    // Transport-level errors (DNS, TLS, timeout) are retriable
                    // connection failures.
                    if attempt == MAX_RETRIES - 1 {
                        return Err(ClaudeApiError {
                            status: None,
                            message: e.to_string(),
                        });
                    }
                    let wait = (delay + jitter()).min(MAX_DELAY);
                    delay *= 2.0;
                    std::thread::sleep(std::time::Duration::from_secs_f64(wait));
                }
            }
        }
        Err(ClaudeApiError {
            status: None,
            message: "Claude request retry loop exited without a result".into(),
        })
    }

    /// Build the standard translate request body (system prompt cached).
    pub fn translate_body(&self, req: &TranslationRequest) -> Value {
        let system = req.to_system_prompt();
        let prompt = req.to_prompt();
        let max_tokens = (req.original_text.chars().count() * 3).clamp(256, 4096);
        serde_json::json!({
            "model": self.model,
            "max_tokens": max_tokens,
            "system": [{
                "type": "text",
                "text": system,
                "cache_control": {"type": "ephemeral"},
            }],
            "messages": [{"role": "user", "content": prompt}],
        })
    }

    fn extract_text(response: &Value) -> Result<String, ClaudeApiError> {
        if let Some(err) = response.get("error") {
            return Err(ClaudeApiError {
                status: None,
                message: err
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("API error")
                    .to_string(),
            });
        }
        let content = response
            .get("content")
            .and_then(|c| c.as_array())
            .ok_or_else(|| ClaudeApiError {
                status: None,
                message: "missing content block".into(),
            })?;
        let mut text = String::new();
        for block in content {
            if block.get("type").and_then(|t| t.as_str()) == Some("text") {
                if let Some(t) = block.get("text").and_then(|t| t.as_str()) {
                    text.push_str(t);
                }
            }
        }
        Ok(text.trim().to_string())
    }

    /// Translate with the API backend.
    pub fn translate(&self, req: &TranslationRequest) -> Result<String, ClaudeApiError> {
        let response = self.create_message(self.translate_body(req))?;
        Self::extract_text(&response)
    }

    /// Non-streaming chat turn (single or multi-turn).
    pub fn chat(
        &self,
        messages: &[(String, String)],
        system: &str,
    ) -> Result<String, ClaudeApiError> {
        let msgs: Vec<Value> = messages
            .iter()
            .map(|(role, text)| serde_json::json!({"role": role, "content": text}))
            .collect();
        let mut body = serde_json::json!({
            "model": self.model,
            "max_tokens": 2048,
            "messages": msgs,
        });
        if !system.is_empty() {
            body["system"] = serde_json::json!([{
                "type": "text",
                "text": system,
                "cache_control": {"type": "ephemeral"},
            }]);
        }
        let response = self.create_message(body)?;
        Self::extract_text(&response)
    }

    /// Quality review of a translation pair (mirrors `review_translation`;
    /// the token budget scales with the text under review).
    pub fn review_translation(
        &self,
        source: &str,
        translation: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> Result<String, ClaudeApiError> {
        let longest = source.chars().count().max(translation.chars().count());
        let max_tokens = ((longest * 4) as i64).clamp(1024, 8192);
        let system = format!(
            "You are a professional localization QA reviewer for {src}→{tgt} game strings. \
             Review the translation for accuracy, terminology, grammar, and register. \
             Reply with a short assessment and, if the translation is wrong, a corrected version.",
            src = crate::prompts::lang_display(source_lang),
            tgt = crate::prompts::lang_display(target_lang),
        );
        let body = serde_json::json!({
            "model": self.model,
            "max_tokens": max_tokens,
            "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
            "messages": [{
                "role": "user",
                "content": format!("Source: {source}\n\nTranslation: {translation}"),
            }],
        });
        let response = self.create_message(body)?;
        Self::extract_text(&response)
    }
}

// ── Claude Code CLI client ─────────────────────────────────────────────────────

/// Errors surfaced by the CLI backend.
#[derive(Debug)]
pub struct ClaudeCodeError(pub String);

impl std::fmt::Display for ClaudeCodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for ClaudeCodeError {}

/// Usage totals accumulated across calls (thread-safe).
#[derive(Default, Clone, Debug)]
pub struct Usage {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub calls: i64,
}

pub struct ClaudeCodeClient {
    pub model: String,
    pub timeout: std::time::Duration,
    usage: Mutex<Usage>,
}

fn default_timeout() -> std::time::Duration {
    let secs = std::env::var("CLAUDE_CODE_TIMEOUT")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|v| v.max(15.0))
        .unwrap_or(300.0);
    std::time::Duration::from_secs_f64(secs)
}

static CLI_PATH: OnceLock<Option<String>> = OnceLock::new();

/// Locate the `claude` executable, or None if not installed.
///
/// Honours `CLAUDE_CLI_PATH` first, then `PATH`, then well-known install
/// locations. The result is cached.
pub fn find_claude_cli() -> Option<&'static str> {
    CLI_PATH
        .get_or_init(|| {
            if let Ok(over) = std::env::var("CLAUDE_CLI_PATH") {
                let over = over.trim().to_string();
                if !over.is_empty() && std::path::Path::new(&over).exists() {
                    return Some(over);
                }
            }
            if let Ok(path_env) = std::env::var("PATH") {
                for dir in std::env::split_paths(&path_env) {
                    let cand = dir.join("claude");
                    if cand.exists() {
                        return Some(cand.to_string_lossy().into_owned());
                    }
                }
            }
            let home = std::env::var("HOME").unwrap_or_default();
            let candidates = [
                crate::trf!("{home}/.local/bin/claude", home = home),
                crate::trf!("{home}/.claude/local/claude", home = home),
                crate::trf!("{home}/.npm-global/bin/claude", home = home),
                crate::trf!("{home}/bin/claude", home = home),
                "/usr/local/bin/claude".to_string(),
            ];
            candidates
                .into_iter()
                .find(|c| std::path::Path::new(c).exists())
        })
        .as_deref()
}

/// True when a `claude` CLI is available (gates the backend in the UI).
pub fn claude_code_available() -> bool {
    find_claude_cli().is_some()
}

impl ClaudeCodeClient {
    pub fn new(model: &str) -> Self {
        Self {
            model: if model.is_empty() {
                DEFAULT_MODEL.into()
            } else {
                model.into()
            },
            timeout: default_timeout(),
            usage: Mutex::new(Usage::default()),
        }
    }

    /// Assemble the `claude -p` argv for one non-interactive call.
    ///
    /// `--system-prompt` *replaces* Claude Code's coding-agent prompt so the
    /// model behaves as a clean translator; `--strict-mcp-config` with no
    /// `--mcp-config` disables any globally configured MCP servers so calls
    /// stay hermetic.
    pub fn build_argv(&self, cli: &str, system: &str) -> Vec<String> {
        let mut argv = vec![
            cli.to_string(),
            "-p".into(),
            "--output-format".into(),
            "json".into(),
            "--model".into(),
            cli_alias_for(&self.model).into(),
            "--strict-mcp-config".into(),
        ];
        if !system.is_empty() {
            argv.push("--system-prompt".into());
            argv.push(system.into());
        }
        argv
    }

    fn invoke(
        &self,
        argv: &[String],
        prompt: &str,
    ) -> Result<std::process::Output, ClaudeCodeError> {
        let mut cmd = std::process::Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        // Force subscription (OAuth) auth — never silently bill the API.
        for var in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"] {
            cmd.env_remove(var);
        }
        // Empty scratch dir so no project CLAUDE.md is auto-discovered.
        let cwd = std::env::temp_dir().join("bse_claude_code_cwd");
        let _ = std::fs::create_dir_all(&cwd);
        cmd.current_dir(&cwd);

        let mut child = cmd.spawn().map_err(|e| ClaudeCodeError(e.to_string()))?;
        use std::io::Write;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(prompt.as_bytes())
                .map_err(|e| ClaudeCodeError(e.to_string()))?;
        }
        match child.wait_timeout(self.timeout) {
            Ok(Some(_status)) => child
                .wait_with_output()
                .map_err(|e| ClaudeCodeError(e.to_string())),
            Ok(None) => {
                let _ = child.kill();
                Err(ClaudeCodeError(crate::trfp!("claude CLI timed out after {}s", self.timeout.as_secs())))
            }
            Err(e) => Err(ClaudeCodeError(e.to_string())),
        }
    }

    /// Extract the assistant text from `--output-format json` stdout.
    pub fn parse_result(stdout: &[u8]) -> Result<String, ClaudeCodeError> {
        let raw = String::from_utf8_lossy(stdout).trim().to_string();
        if raw.is_empty() {
            return Err(ClaudeCodeError("claude CLI produced no output".into()));
        }
        let data: Value = serde_json::from_str(&raw)
            .map_err(|_| ClaudeCodeError(raw.chars().take(500).collect()))?;
        if data.get("is_error").and_then(|e| e.as_bool()) == Some(true) {
            return Err(ClaudeCodeError(
                data.get("result")
                    .or_else(|| data.get("subtype"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("error")
                    .to_string(),
            ));
        }
        if let Some(result) = data.get("result").and_then(|r| r.as_str()) {
            return Ok(result.trim().to_string());
        }
        Err(ClaudeCodeError(crate::trfp!("unexpected CLI result shape: {}", &raw[..raw.len().min(300)])))
    }

    /// Fold one CLI response's real token usage into the running totals.
    /// Best-effort: parse failures never break a translation.
    fn accumulate_usage(&self, stdout: &[u8]) {
        let Ok(data) = serde_json::from_slice::<Value>(stdout) else {
            return;
        };
        let usage = data.get("usage").cloned().unwrap_or(Value::Null);
        let get_int = |key: &str| -> i64 {
            usage
                .get(key)
                .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
                .unwrap_or(0)
        };
        let input = get_int("input_tokens")
            + get_int("cache_read_input_tokens")
            + get_int("cache_creation_input_tokens");
        let output = get_int("output_tokens");
        let cost = data
            .get("total_cost_usd")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let mut u = poison::lock(&self.usage);
        u.input_tokens += input;
        u.output_tokens += output;
        u.cost_usd += cost;
        u.calls += 1;
    }

    /// Zero the accumulated usage (called at batch start).
    pub fn reset_usage(&self) {
        *poison::lock(&self.usage) = Usage::default();
    }

    /// Snapshot copy of the accumulated usage totals.
    pub fn get_usage(&self) -> Usage {
        poison::lock(&self.usage).clone()
    }

    /// Single blocking CLI round-trip: system + user prompt → reply text.
    pub fn run(&self, system: &str, prompt: &str) -> Result<String, ClaudeCodeError> {
        let Some(cli) = find_claude_cli() else {
            return Err(ClaudeCodeError(
                "The 'claude' CLI was not found. Install Claude Code and run \
                 'claude' once to log in, or set CLAUDE_CLI_PATH."
                    .into(),
            ));
        };
        let argv = self.build_argv(cli, system);
        let output = self.invoke(&argv, prompt)?;
        if !output.status.success() {
            match Self::parse_result(&output.stdout) {
                Ok(_) => {} // parsed despite nonzero exit — treat as success below
                Err(_) => {
                    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    return Err(ClaudeCodeError(if stderr.is_empty() {
                        crate::trfp!("claude CLI exited with code {}", output.status)
                    } else {
                        stderr.chars().take(500).collect()
                    }));
                }
            }
        }
        let text = Self::parse_result(&output.stdout)?;
        self.accumulate_usage(&output.stdout);
        Ok(text)
    }

    /// Translate with the same prompts as the API/Ollama backends.
    pub fn translate(&self, req: &TranslationRequest) -> Result<String, ClaudeCodeError> {
        self.run(&req.to_system_prompt(), &req.to_prompt())
    }

    /// Multi-turn chat flattened into one CLI prompt.
    pub fn chat(
        &self,
        messages: &[(String, String)],
        system: &str,
    ) -> Result<String, ClaudeCodeError> {
        self.run(system, &flatten_messages(messages))
    }

    /// Non-streaming stand-in for the API's `chat_stream` (one chunk).
    pub fn chat_stream(
        &self,
        messages: &[(String, String)],
        system: &str,
    ) -> Result<String, ClaudeCodeError> {
        self.chat(messages, system)
    }
}

/// Collapse a Messages-API history into a single CLI prompt string.
///
/// A single user turn passes its text verbatim; multi-turn history is
/// role-labelled so the CLI sees the full conversation.
pub fn flatten_messages(messages: &[(String, String)]) -> String {
    if messages.len() == 1 && messages[0].0 == "user" {
        return messages[0].1.clone();
    }
    messages
        .iter()
        .map(|(role, text)| {
            let role = if role == "user" { "User" } else { "Assistant" };
            crate::trf!("{role}: {text}", role = role, text = text)
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

// ── Batch translation through Claude ─────────────────────────────────────────

/// A row scheduled for translation.
pub struct ClaudeBatchRequest {
    pub index: usize,
    pub source: String,
    /// Character-voice addendum from a Character Profile assigned to the row.
    pub character_addendum: String,
    /// QC retry hint; non-empty means fix mode (proofreader prompt).
    pub retry_hint: String,
    /// The flawed translation being corrected in fix mode.
    pub flawed_translation: String,
}

pub struct ClaudeBatchResult {
    pub index: usize,
    pub text: String,
    pub error: Option<String>,
}

pub struct ClaudeBatch {
    pub rx: std::sync::mpsc::Receiver<ClaudeBatchResult>,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub total: usize,
}

impl ClaudeBatch {
    pub fn try_recv(&self) -> Option<ClaudeBatchResult> {
        self.rx.try_recv().ok()
    }
}

/// Run a translation batch on the Claude backend selected by the model id.
///
/// `claude-code:*` ids shell out to the CLI (one subprocess per request, so the
/// pool is kept small); anything else uses the Messages API. The per-string
/// pipeline matches the local backend: protect → call → restore → strip.
pub fn start_claude_batch(
    requests: Vec<ClaudeBatchRequest>,
    model: String,
    api_key: String,
    source_lang: String,
    target_lang: String,
    workers: usize,
    protector: Option<std::sync::Arc<std::sync::Mutex<crate::term_protector::TermProtector>>>,
) -> ClaudeBatch {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc, Mutex};

    let total = requests.len();
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<ClaudeBatchResult>();
    let queue: Arc<Mutex<Vec<ClaudeBatchRequest>>> = Arc::new(Mutex::new(requests));
    let uses_cli = is_claude_code_model(&model);
    // One subprocess per request on the CLI backend, so it gets fewer workers.
    let n_workers = if uses_cli {
        workers.clamp(1, 3)
    } else {
        workers.clamp(1, 16)
    };

    let api_client = if uses_cli {
        None
    } else {
        Some(ClaudeApiClient::new(&api_key, &model))
    };
    let cli_client = if uses_cli {
        Some(ClaudeCodeClient::new(&model))
    } else {
        None
    };
    let api_client = Arc::new(api_client);
    let cli_client = Arc::new(cli_client);

    for _ in 0..n_workers {
        let queue = queue.clone();
        let tx = tx.clone();
        let cancel = cancel.clone();
        let protector = protector.clone();
        let source_lang = source_lang.clone();
        let target_lang = target_lang.clone();
        let api_client = api_client.clone();
        let cli_client = cli_client.clone();

        std::thread::spawn(move || loop {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let next = {
                let mut q = poison::lock(&queue);
                q.pop()
            };
            let Some(req) = next else { return };

            // protect → call → restore: the model only ever sees the protected
            // text, and the placeholders are put back afterwards.
            let (protected, token_map) = match &protector {
                Some(protector) => {
                    let mut guard = poison::lock(protector);
                    guard.protect_text(&req.source, None)
                }
                None => (req.source.clone(), Default::default()),
            };

            let translation_request = TranslationRequest {
                source_lang: source_lang.clone(),
                target_lang: target_lang.clone(),
                original_text: protected.clone(),
                character_profile_addendum: req.character_addendum.clone(),
                fix_translation: !req.flawed_translation.trim().is_empty(),
                flawed_translation: req.flawed_translation.clone(),
                retry_hint: req.retry_hint.clone(),
                ..Default::default()
            };

            let answer = if let Some(client) = cli_client.as_ref() {
                client
                    .translate(&translation_request)
                    .map_err(|e| e.to_string())
            } else {
                client_result(api_client.as_ref(), &translation_request)
            };

            let result = match answer {
                Ok(text) => {
                    let restored = match &protector {
                        Some(protector) => {
                            let guard = poison::lock(protector);
                            guard.restore_text(&text, &token_map, &protected)
                        }
                        None => text,
                    };
                    ClaudeBatchResult {
                        index: req.index,
                        text: crate::quality::strip_ai_noise(&restored),
                        error: None,
                    }
                }
                Err(e) => ClaudeBatchResult {
                    index: req.index,
                    text: String::new(),
                    error: Some(e),
                },
            };
            let _ = tx.send(result);
        });
    }

    ClaudeBatch { rx, cancel, total }
}

fn client_result(
    client: &Option<ClaudeApiClient>,
    request: &TranslationRequest,
) -> Result<String, String> {
    match client {
        Some(client) => client.translate(request).map_err(|e| e.to_string()),
        None => Err("no Claude client available".into()),
    }
}

// ── MCP connector (Messages API, beta) ───────────────────────────────────────

/// The beta header that unlocks the Messages-API MCP connector.
pub const MCP_BETA: &str = "mcp-client-2025-11-20";

/// One configured remote MCP server (from the settings window's table).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct McpServer {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub authorization_token: String,
}

/// The `betas` / `mcp_servers` / `tools` trio the Messages API needs so Claude
/// can call tools on remote MCP servers — or `None` when unconfigured.
///
/// Every server must be paired with an `mcp_toolset` tool that references it by
/// name, or the API rejects the whole request, so both halves are built here
/// together. Rows missing a name or URL are skipped rather than sent (they
/// would 400).
pub fn mcp_request_kwargs(servers: &[McpServer]) -> Option<serde_json::Value> {
    let mut server_values = Vec::new();
    let mut tools = Vec::new();
    for entry in servers {
        let name = entry.name.trim();
        let url = entry.url.trim();
        if name.is_empty() || url.is_empty() {
            continue;
        }
        let mut server = serde_json::json!({ "type": "url", "url": url, "name": name });
        let token = entry.authorization_token.trim();
        if !token.is_empty() {
            server["authorization_token"] = serde_json::Value::String(token.to_string());
        }
        server_values.push(server);
        tools.push(serde_json::json!({ "type": "mcp_toolset", "mcp_server_name": name }));
    }
    if server_values.is_empty() {
        return None;
    }
    Some(serde_json::json!({
        "betas": [MCP_BETA],
        "mcp_servers": server_values,
        "tools": tools,
    }))
}

impl ClaudeApiClient {
    /// Multi-turn chat in which Claude may call tools on the configured remote
    /// MCP servers (Messages API MCP connector).
    ///
    /// Falls back to a plain [`Self::chat`] when no servers are configured, so
    /// callers can use it unconditionally. The connector runs server-side:
    /// Anthropic connects to each server and executes the tools, returning
    /// `mcp_tool_use` / `mcp_tool_result` blocks in the response. A
    /// `pause_turn` stop reason means the server-side tool loop reached its
    /// per-request iteration cap — the accumulated turn is echoed back to
    /// resume it. `on_tool(name)` fires for each MCP tool Claude calls.
    pub fn chat_mcp(
        &self,
        messages: &[(String, String)],
        system: &str,
        on_tool: Option<&dyn Fn(&str)>,
        mcp_servers: &[McpServer],
    ) -> Result<String, ClaudeApiError> {
        let Some(mcp) = mcp_request_kwargs(mcp_servers) else {
            return self.chat(messages, system).map_err(|e| ClaudeApiError {
                status: None,
                message: e.to_string(),
            });
        };

        let mut convo: Vec<Value> = messages
            .iter()
            .map(|(role, text)| serde_json::json!({"role": role, "content": text}))
            .collect();
        let mut text_parts: Vec<String> = Vec::new();

        for _ in 0..8 {
            let mut body = serde_json::json!({
                "model": self.model,
                "max_tokens": 2048,
                "messages": convo,
            });
            for (key, value) in mcp.as_object().expect("mcp kwargs are an object") {
                body[key.as_str()] = value.clone();
            }
            if !system.is_empty() {
                body["system"] = serde_json::json!([{
                    "type": "text",
                    "text": system,
                    "cache_control": {"type": "ephemeral"},
                }]);
            }
            body["betas"] = mcp["betas"].clone();

            let response = self.with_beta_header().create_message(body)?;
            if let Some(content) = response.get("content").and_then(|c| c.as_array()) {
                for block in content {
                    match block.get("type").and_then(|t| t.as_str()) {
                        Some("text") => {
                            if let Some(text) = block.get("text").and_then(|t| t.as_str()) {
                                text_parts.push(text.to_string());
                            }
                        }
                        Some("mcp_tool_use") => {
                            if let Some(on_tool) = on_tool {
                                let name = block
                                    .get("name")
                                    .and_then(|n| n.as_str())
                                    .unwrap_or_default();
                                on_tool(name);
                            }
                        }
                        _ => {}
                    }
                }
            }

            let stop_reason = response
                .get("stop_reason")
                .and_then(|s| s.as_str())
                .unwrap_or_default();
            if stop_reason == "pause_turn" {
                // Resume the server-side tool loop by echoing the paused turn.
                if let Some(content) = response.get("content") {
                    convo.push(serde_json::json!({
                        "role": "assistant",
                        "content": content.clone(),
                    }));
                    continue;
                }
            }
            break;
        }

        Ok(text_parts.join("").trim().to_string())
    }

    /// A clone of this client whose requests carry the MCP beta header.
    pub fn with_beta_header(&self) -> ClaudeApiClient {
        ClaudeApiClient {
            api_key: self.api_key.clone(),
            model: self.model.clone(),
            version: format!("{}; {}", self.version, MCP_BETA),
            timeout_secs: self.timeout_secs,
        }
    }
}
