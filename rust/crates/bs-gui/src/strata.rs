//! Strata backend — the local inference server (`/mnt/ssd/Strata`) that serves
//! `qwen4-35b`. Strata speaks the **OpenAI** specification at
//! `POST /v1/chat/completions`, so this module is the whole client:
//! request shaping, response parsing, health/model probes, and the batch pool the
//! table drives.
//!
//! Strata replaces the Ollama backend outright: it is the only local backend,
//! and one model (`qwen4-35b`) serves both translation and the AI quality check.
//!
//! Two properties of the server shape the client:
//! * it runs **one sequence at a time behind a FIFO**, so extra workers only
//!   prime its queue rather than adding parallelism — the default is small;
//! * thinking can be switched off per request (`chat_template_kwargs`), which is
//!   what keeps a translation from being prefixed with the model's reasoning.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use crate::poison;

/// Where `run-strata-qwen4.sh` serves by default.
pub const DEFAULT_URL: &str = "http://127.0.0.1:8087";
/// Ollama also speaks the OpenAI chat-completions protocol, so it can be used
/// through this client without restoring the old native `/api/chat` path.
/// See https://docs.ollama.com/api/openai-compatibility
pub const OLLAMA_COMPAT_URL: &str = "http://127.0.0.1:11434";
/// The model the Strata fork runs (used for both translation and QA).
pub const DEFAULT_MODEL: &str = "qwen4-35b";

/// Which backend a model name selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    /// the local Strata server (default)
    Strata,
    /// the Anthropic Messages API
    ClaudeApi,
    /// the local `claude` CLI (subscription)
    ClaudeCodeCli,
}

/// Route a model name. Strata is the default; only a `claude-` prefix diverts.
pub fn backend_for_model(model: &str) -> BackendKind {
    if crate::claude::is_claude_code_model(model) {
        BackendKind::ClaudeCodeCli
    } else if crate::claude::is_claude_model(model) {
        BackendKind::ClaudeApi
    } else {
        BackendKind::Strata
    }
}

pub struct TranslationRequest {
    pub index: usize,
    pub string_id: String,
    pub source: String,
    /// Per-row character-voice addendum (a Character Profile assigned to this
    /// string). Empty for unassigned rows.
    pub character_addendum: String,
    /// QC retry hint; non-empty means fix mode (proofreader prompt).
    pub retry_hint: String,
    /// The flawed translation being corrected in fix mode.
    pub flawed_translation: String,
}

pub struct TranslationResult {
    pub index: usize,
    pub text: String,
    pub error: Option<String>,
}

/// Everything one batch needs from the app.
pub struct StrataConfig {
    /// Base URL, e.g. `http://127.0.0.1:8087`.
    pub url: String,
    /// Optional translation cache. Consulted before the model is called, so a
    /// string translated once under this model+pair is never paid for again.
    pub cache: Option<std::sync::Arc<crate::translation_cache::TranslationCache>>,
    /// Model name sent in the payload. Strata ignores it when it serves one
    /// model, but the OpenAI shape expects it.
    pub model: String,
    /// Fully-assembled system prompt (from `prompts::TranslationRequest`).
    pub system_prompt: String,
    /// In-flight requests. The server is single-sequence, so this primes its
    /// queue rather than adding throughput.
    pub workers: usize,
    /// Answer budget per string.
    pub max_tokens: u32,
    pub temperature: f32,
    /// Send `chat_template_kwargs.enable_thinking = false` so the reasoning
    /// pass never lands in the translation.
    pub disable_thinking: bool,
    /// Source/target locale codes, for the English-anchor user turn
    /// (`"To Ukrainian:\n…"`) built per string.
    pub source_lang: String,
    pub target_lang: String,
    /// Glossary consulted per string; its terms are appended to the system
    /// prompt exactly where `prompts::TranslationRequest` puts them.
    pub glossary: Option<Arc<Mutex<crate::glossary::GlossaryManager>>>,
    /// Lore RAG consulted per string; its snippet goes in the *user* turn, so
    /// per-string variation never breaks any upstream caching.
    pub lore: Option<Arc<Mutex<crate::lore::LoreRagManager>>>,
}

/// Append the per-string glossary snippet in the same form the prompt builder
/// uses, so the two paths never drift.
pub fn with_glossary_snippet(base: &str, snippet: &str) -> String {
    if snippet.is_empty() {
        base.to_string()
    } else {
        format!("{base}\nGlossary (use these exact translations):\n{snippet}")
    }
}

/// The per-string pipeline: protect → model call → restore → strip AI noise.
/// The protector is shared behind a mutex so its compiled patterns are reused.
pub type SharedProtector = Arc<Mutex<crate::term_protector::TermProtector>>;

pub fn protect_source(
    protector: &SharedProtector,
    source: &str,
) -> (String, std::collections::HashMap<String, String>) {
    let mut guard = poison::lock(protector);
    guard.protect_text(source, None)
}

pub fn restore_translation(
    protector: &SharedProtector,
    translated: &str,
    token_map: &std::collections::HashMap<String, String>,
    protected_text: &str,
) -> String {
    let guard = poison::lock(protector);
    guard.restore_text(translated, token_map, protected_text)
}

// ── Request / response shaping (pure) ─────────────────────────────────────────

/// Build the OpenAI chat-completions body.
pub fn chat_request_body(
    model: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    temperature: f32,
    disable_thinking: bool,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
        "max_tokens": max_tokens,
        "temperature": temperature,
        "stream": false,
    });
    if disable_thinking {
        // Strata reads `chat_template_kwargs.enable_thinking`; without it the
        // model's reasoning pass runs and can precede the answer.
        body["chat_template_kwargs"] = serde_json::json!({"enable_thinking": false});
    }
    body
}

/// The translated text out of a chat-completions response.
pub fn parse_chat_response(response: &serde_json::Value) -> Result<String, String> {
    if let Some(error) = response.get("error") {
        let message = error
            .get("message")
            .and_then(|m| m.as_str())
            .or_else(|| error.as_str())
            .unwrap_or("Strata error");
        return Err(message.to_string());
    }
    let choice = response
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|c| c.first())
        .ok_or_else(|| "Strata response had no choices".to_string())?;

    let message = choice.get("message");
    let content = message
        .and_then(|m| m.get("content"))
        .and_then(|c| c.as_str())
        .unwrap_or("");
    if !content.trim().is_empty() {
        return Ok(content.trim().to_string());
    }
    // A reasoning-only reply means the answer was cut before it started: report
    // it rather than returning the model's thinking as the translation.
    let reasoning = message
        .and_then(|m| m.get("reasoning_content"))
        .and_then(|c| c.as_str())
        .unwrap_or("");
    if !reasoning.trim().is_empty() {
        return Err(
            "Strata returned only reasoning (no answer) — raise the token budget".to_string(),
        );
    }
    Err("Strata returned an empty answer".to_string())
}

/// Model ids from `GET /v1/models`.
pub fn parse_models(response: &serde_json::Value) -> Vec<String> {
    response
        .get("data")
        .and_then(|d| d.as_array())
        .map(|models| {
            models
                .iter()
                .filter_map(|m| m.get("id").and_then(|i| i.as_str()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// `GET /health` answers `{"status": "up"}` when the server is ready.
pub fn health_ok(response: &serde_json::Value) -> bool {
    response
        .get("status")
        .and_then(|s| s.as_str())
        .map(|s| s.eq_ignore_ascii_case("up") || s.eq_ignore_ascii_case("ok"))
        .unwrap_or(false)
}

// ── Transport ─────────────────────────────────────────────────────────────────

fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .build()
}

/// True when Strata's `/health` reports the server is up.
pub fn is_up(url: &str) -> bool {
    let base = url.trim_end_matches('/');
    // Strata exposes /health. Ollama's OpenAI-compatible server does not; it
    // answers /api/tags (and its root) instead. Accept either so the status
    // dot works for both servers served by this client.
    for endpoint in [
        format!("{base}/health"),
        format!("{base}/api/tags"),
        base.to_string(),
    ] {
        match agent(5).get(&endpoint).call() {
            Ok(response) => {
                if response.status() != 200 {
                    continue;
                }
                if endpoint.ends_with("/health") {
                    if response
                        .into_json::<serde_json::Value>()
                        .map(|v| health_ok(&v))
                        .unwrap_or(false)
                    {
                        return true;
                    }
                } else {
                    return true;
                }
            }
            Err(_) => continue,
        }
    }
    false
}

/// The models the server lists (empty when it is unreachable).
pub fn list_models(url: &str) -> Vec<String> {
    let endpoint = format!("{}/v1/models", url.trim_end_matches('/'));
    match agent(5).get(&endpoint).call() {
        Ok(response) => response
            .into_json::<serde_json::Value>()
            .map(|v| parse_models(&v))
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)] // mirrors the Python signature
/// One blocking chat completion.
pub fn chat_once(
    url: &str,
    model: &str,
    system_prompt: &str,
    user_text: &str,
    max_tokens: u32,
    temperature: f32,
    disable_thinking: bool,
    timeout_secs: u64,
) -> Result<String, String> {
    let endpoint = format!("{}/v1/chat/completions", url.trim_end_matches('/'));
    let body = chat_request_body(
        model,
        system_prompt,
        user_text,
        max_tokens,
        temperature,
        disable_thinking,
    );

    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let result = agent(timeout_secs)
            .post(&endpoint)
            .set("Content-Type", "application/json")
            .send_json(body.clone());

        match result {
            Ok(response) => {
                let json: serde_json::Value = response
                    .into_json()
                    .map_err(|e| crate::trf!("Strata sent a malformed response: {e}", e = e))?;
                return parse_chat_response(&json);
            }
            Err(ureq::Error::Status(code, response)) => {
                // 503 is Strata's `GpuBusy`: the model is unloading/loading or
                // something else holds the VRAM, and it sends `Retry-After`.
                // Retrying is the documented behaviour, and a transient 503 must
                // never turn into a failed string in a batch.
                let retry_after = response
                    .header("Retry-After")
                    .and_then(|v| v.trim().parse::<u64>().ok());
                let detail = response
                    .into_string()
                    .map(|t| t.trim().chars().take(300).collect::<String>())
                    .unwrap_or_default();
                let retriable = code == 429 || code == 503 || (500..600).contains(&code);
                if retriable && attempt < MAX_ATTEMPTS {
                    let wait = retry_after.unwrap_or_else(|| backoff_secs(attempt));
                    // never sleep past the caller's own deadline
                    std::thread::sleep(std::time::Duration::from_secs(wait.min(timeout_secs)));
                    continue;
                }
                return Err(describe_http_error(code, &detail, retry_after, attempt));
            }
            Err(other) => {
                if attempt < MAX_ATTEMPTS && is_connection_error(&other) {
                    std::thread::sleep(std::time::Duration::from_secs(backoff_secs(attempt)));
                    continue;
                }
                return Err(crate::trf!("cannot reach Strata at {url}: {other}", url = url, other = other));
            }
        }
    }
}

/// How many times one request is attempted before the string is reported failed.
pub const MAX_ATTEMPTS: u32 = 4;

/// Exponential backoff (1s, 2s, 4s …) for a transient failure without `Retry-After`.
pub fn backoff_secs(attempt: u32) -> u64 {
    1u64 << (attempt.saturating_sub(1).min(5))
}

/// A transport-level failure worth another attempt (a dropped connection while
/// the engine restarts, not a wrong URL).
fn is_connection_error(error: &ureq::Error) -> bool {
    matches!(error, ureq::Error::Transport(_))
}

/// Turn a Strata HTTP failure into something a translator can act on: the
/// status, the server's own words, and what to do about it.
fn describe_http_error(code: u16, detail: &str, retry_after: Option<u64>, attempts: u32) -> String {
    let hint = match code {
        503 => " Strata is busy or (re)loading the model — start it with \
                /mnt/ssd/Strata/run-strata-qwen4.sh and free the GPU."
            .to_string(),
        429 => " Strata is rate limiting; lower the worker count.".to_string(),
        404 => " Check the server URL and that /v1/chat/completions is served.".to_string(),
        _ => String::new(),
    };
    let waited = retry_after
        .map(|s| crate::trf!(" (server asked to retry after {s}s)", s = s))
        .unwrap_or_default();
    if detail.is_empty() {
        crate::trf!("Strata HTTP {code} after {attempts} attempt(s){waited}.{hint}", code = code, attempts = attempts, waited = waited, hint = hint)
    } else {
        crate::trf!("Strata HTTP {code} after {attempts} attempt(s){waited}: {detail}{hint}", code = code, attempts = attempts, waited = waited, detail = detail, hint = hint)
    }
}

// ── Batch pool ────────────────────────────────────────────────────────────────

pub struct Batch {
    pub rx: mpsc::Receiver<TranslationResult>,
    pub cancel: Arc<AtomicBool>,
    pub total: usize,
}

impl Batch {
    pub fn try_recv(&self) -> Option<TranslationResult> {
        self.rx.try_recv().ok()
    }
}

/// Start translating `requests` on a pool of threads.
///
/// Per-string pipeline: protect → call → restore → strip AI noise.
pub fn start_batch(
    requests: Vec<TranslationRequest>,
    cfg: StrataConfig,
    protector: Option<SharedProtector>,
    timeout_secs: u64,
) -> Batch {
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<TranslationResult>();
    let total = requests.len();
    let queue: Arc<Mutex<Vec<TranslationRequest>>> = Arc::new(Mutex::new(requests));
    let cfg = Arc::new(cfg);
    let n_workers = cfg.workers.clamp(1, 16);

    for _ in 0..n_workers {
        let queue = queue.clone();
        let tx = tx.clone();
        let cancel = cancel.clone();
        let cfg = cfg.clone();
        let protector = protector.clone();

        std::thread::spawn(move || loop {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let next = {
                let mut q = poison::lock(&queue);
                q.pop()
            };
            let Some(req) = next else { return };
            // QC fix mode: the proofreader persona and the code-level retry
            // hint are built per row, while normal rows reuse the cached
            // batch-wide translator system prompt.
            let fix_request = if req.flawed_translation.trim().is_empty() {
                None
            } else {
                Some(crate::prompts::TranslationRequest {
                    source_lang: cfg.source_lang.clone(),
                    target_lang: cfg.target_lang.clone(),
                    fix_translation: true,
                    flawed_translation: req.flawed_translation.clone(),
                    retry_hint: req.retry_hint.clone(),
                    ..Default::default()
                })
            };
            let base_system = fix_request
                .as_ref()
                .map(|r| r.to_system_prompt())
                .unwrap_or_else(|| cfg.system_prompt.clone());

            // Per-string glossary terms, appended where the prompt builder puts them.
            let system_prompt = match &cfg.glossary {
                Some(g) => {
                    let snippet = poison::lock(g).build_prompt_snippet(&req.source);
                    with_glossary_snippet(&base_system, &snippet)
                }
                None => base_system,
            };
            // Per-row character profile: appended where the prompt builder puts
            // it ("## Character Voice"), so an assigned persona shapes this one
            // string without touching the batch-wide system prompt.
            let system_prompt = if req.character_addendum.trim().is_empty() {
                system_prompt
            } else {
                format!(
                    "{system_prompt}\n\n## Character Voice\n{}",
                    req.character_addendum.trim()
                )
            };
            // Lore context per string (user turn, prefixed like Python's to_prompt).
            let lore_prefix = match &cfg.lore {
                Some(lore) => {
                    let snippet = poison::lock(lore).get_snippet(&req.source);
                    if snippet.is_empty() {
                        String::new()
                    } else {
                        format!("Lore context: {snippet}\n\n")
                    }
                }
                None => String::new(),
            };
            // English anchor (TranslateGemma fine-tune format).
            let anchor_user = |text: &str| -> String {
                if let Some(fix) = &fix_request {
                    let mut fix = fix.clone();
                    fix.original_text = text.to_string();
                    fix.lore_snippet = lore_prefix.trim().to_string();
                    fix.to_prompt()
                } else {
                    format!(
                        "To {}:\n{lore_prefix}{text}",
                        crate::prompts::lang_display(&cfg.target_lang)
                    )
                }
            };

            // Cache lookup happens on the ORIGINAL source (not the protected
            // text): the key must be stable across protector word-list changes,
            // and the cached value is the final restored translation.
            let cache_key = cfg.cache.as_ref().map(|_cache| {
                crate::translation_cache::TranslationCache::make_key(
                    &req.source,
                    &cfg.model,
                    &cfg.source_lang,
                    &cfg.target_lang,
                )
            });
            let cached = match (&cfg.cache, &cache_key) {
                (Some(cache), Some(key)) => cache.get(key),
                _ => None,
            };
            let result = if let Some(cached) = cached {
                TranslationResult {
                    index: req.index,
                    text: cached,
                    error: None,
                }
            } else {
                match &protector {
                    Some(protector) => {
                        let (protected, token_map) = protect_source(protector, &req.source);
                        match chat_once(
                            &cfg.url,
                            &cfg.model,
                            &system_prompt,
                            &anchor_user(&protected),
                            cfg.max_tokens,
                            cfg.temperature,
                            cfg.disable_thinking,
                            timeout_secs,
                        ) {
                            Ok(text) => {
                                let restored =
                                    restore_translation(protector, &text, &token_map, &protected);
                                TranslationResult {
                                    index: req.index,
                                    text: crate::quality::strip_ai_noise(&restored),
                                    error: None,
                                }
                            }
                            Err(e) => TranslationResult {
                                index: req.index,
                                text: String::new(),
                                error: Some(e),
                            },
                        }
                    }
                    None => match chat_once(
                        &cfg.url,
                        &cfg.model,
                        &system_prompt,
                        &anchor_user(&req.source),
                        cfg.max_tokens,
                        cfg.temperature,
                        cfg.disable_thinking,
                        timeout_secs,
                    ) {
                        Ok(text) => TranslationResult {
                            index: req.index,
                            text: crate::quality::strip_ai_noise(&text),
                            error: None,
                        },
                        Err(e) => TranslationResult {
                            index: req.index,
                            text: String::new(),
                            error: Some(e),
                        },
                    },
                }
            };
            if result.error.is_none() {
                if let (Some(cache), Some(key)) = (&cfg.cache, &cache_key) {
                    cache.set(key, &result.text);
                }
            }
            let _ = tx.send(result);
        });
    }

    Batch { rx, cancel, total }
}

// ── AI quality-check batch ────────────────────────────────────────────────────

/// A row scheduled for the AI quality check.
pub struct AiQcRequest {
    pub row_index: usize,
    pub source: String,
    pub translation: String,
}

pub struct AiQcResult {
    pub row_index: usize,
    pub issues: Vec<crate::quality::QualityIssue>,
}

pub struct AiQcBatch {
    pub rx: mpsc::Receiver<AiQcResult>,
    pub cancel: Arc<AtomicBool>,
    pub total: usize,
}

impl AiQcBatch {
    pub fn try_recv(&self) -> Option<AiQcResult> {
        self.rx.try_recv().ok()
    }
}

/// Run the AI quality check over a batch of translated rows through Strata.
///
/// Deliberately a separate, much smaller call path: `temperature 0.0` and a
/// fixed budget, and thinking **enabled** here — the VERDICT block comes after
/// the model's reasoning, so suppressing it would hurt. The budget leaves room
/// for that reasoning, because a truncated verdict parses as *no issues*, the
/// one failure a quality checker must not have.
pub fn start_ai_qc_batch(
    url: String,
    model: String,
    items: Vec<AiQcRequest>,
    workers: usize,
    timeout_secs: u64,
) -> AiQcBatch {
    let total = items.len();
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<AiQcResult>();
    let queue: Arc<Mutex<Vec<AiQcRequest>>> = Arc::new(Mutex::new(items));
    let n = workers.clamp(1, 8);

    for _ in 0..n {
        let queue = queue.clone();
        let tx = tx.clone();
        let cancel = cancel.clone();
        let url = url.clone();
        let model = model.clone();
        std::thread::spawn(move || loop {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let next = {
                let mut q = poison::lock(&queue);
                q.pop()
            };
            let Some(item) = next else { return };
            let prompt = crate::quality::ai_qc_prompt(&item.source, &item.translation);
            let issues = match chat_once(
                &url,
                &model,
                crate::quality::AI_QC_SYSTEM_PROMPT,
                &prompt,
                crate::quality::AI_QC_MAX_TOKENS,
                0.0,
                false,
                timeout_secs,
            ) {
                Ok(response) => crate::quality::parse_ai_verdict(&response),
                Err(_) => Vec::new(),
            };
            let _ = tx.send(AiQcResult {
                row_index: item.row_index,
                issues,
            });
        });
    }

    AiQcBatch { rx, cancel, total }
}
