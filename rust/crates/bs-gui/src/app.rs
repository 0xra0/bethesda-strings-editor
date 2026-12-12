//! Main application (port of `gui/main_window.py` + `gui/string_table.py` —
//! the working core: open/save strings·dlstrings·ilstrings·TXT·ESP, table,
//! editor pane, quality checks, Strata batch translation, themes, settings).

use crate::i18n::tr;
use crate::quality::{QualityChecker, QualityReport};
use crate::settings::{AppSettings, SUPPORTED_LANGUAGES};
use crate::strata::TranslationRequest;
use crate::translation_memory::TranslationMemory;
use bs_core::esp_handler::EspFile;
use bs_core::txt_handler::TxtStringFile;
use bs_core::BethesdaStringFile;
use std::path::PathBuf;

/// Table display mode (mirrors StringTableModel._mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableMode {
    #[default]
    Strings,
    Esp,
    Txt,
}

/// Row status colours mirror the Python model: pending / done / approved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowStatus {
    #[default]
    Pending,
    Translated,
    Approved,
}

/// One editable row in the string table.
#[derive(Debug, Clone, Default)]
pub struct StringRow {
    pub index: usize,
    /// Display ID: hex FormID for ESP, hex for strings, key for TXT.
    pub string_id: String,
    pub kind: String,
    pub source: String,
    pub translation: String,
    pub status: RowStatus,
    /// ESP: editor id. TXT: line number. Otherwise "".
    pub meta: String,
    pub length: usize,
}

/// What file is currently open.
enum Loaded {
    Strings(BethesdaStringFile),
    Esp(EspFile),
    Txt(TxtStringFile),
}

/// A queued quality result per row (severity string).
/// A background worker's single-shot result slot (the app polls these).
pub type SlotMutex<T> = std::sync::Arc<std::sync::Mutex<Option<T>>>;
/// A slot reference held in app state.
pub type WorkerSlot<T> = Option<SlotMutex<T>>;

#[derive(Default)]
pub struct EditorApp {
    pub settings: AppSettings,
    loaded: Option<Loaded>,
    pub file_path: Option<PathBuf>,
    pub file_name: String,
    pub mode: TableMode,
    pub rows: Vec<StringRow>,
    pub selected: Option<usize>,
    pub filter_text: String,
    pub filter_untranslated_only: bool,
    pub theme_index: usize,

    // Quality checking
    pub quality_reports: Vec<QualityReport>,
    /// QC-driven fix-mode retranslation queue: (index, id, source, flawed, hint).
    pub retranslation_queue: Option<Vec<RetranslationTask>>,
    pub quality_running: bool,

    // Translation memory (auto-loaded snapshot at startup, saved on exit).
    pub tm: TranslationMemory,
    /// Reuse of AI answers across sessions: keyed on model + language pair +
    /// source text, so an already-paid-for translation is never paid for again.
    pub cache: std::sync::Arc<crate::translation_cache::TranslationCache>,

    // Lore RAG (context snippets injected into the user turn).
    pub lore: Option<std::sync::Arc<std::sync::Mutex<crate::lore::LoreRagManager>>>,
    pub show_lore: bool,
    pub lore_import_title: String,
    pub lore_import_source: String,
    pub lore_import_body: String,

    // Glossary (global + per-project), consulted per string. Shared with the
    // translation workers so live edits apply without rebuilding the batch.
    pub glossary: Option<std::sync::Arc<std::sync::Mutex<crate::glossary::GlossaryManager>>>,

    /// Last `/health` result for the Strata server (None = not probed yet).
    /// Written by a background probe thread, never by the UI thread, so an
    /// unreachable server cannot freeze a frame.
    pub strata_online: std::sync::Arc<std::sync::Mutex<Option<bool>>>,
    /// A probe is in flight (keeps them from piling up).
    pub strata_probe_busy: std::sync::Arc<std::sync::atomic::AtomicBool>,

    // Strata batch translation
    pub batch: Option<RunningBatch>,
    pub batch_running: bool,
    pub batch_done: usize,
    pub batch_total: usize,
    pub batch_errors: usize,
    pub status_message: String,

    // Settings window state
    pub settings_state: crate::settings_window::SettingsState,
    // Tools window (width-fit, glyph coverage, validation, …)
    pub tools_state: crate::tools_window::ToolsState,
    /// Running batch-folder job, polled for its log and summary.
    pub batch_folder_job: Option<std::sync::Arc<crate::batch_folder::BatchFolderJob>>,
    /// NexusMods SSO in-flight state (URL slot, result slot, thread log).
    pub sso_url_slot: WorkerSlot<String>,
    pub sso_result_slot: WorkerSlot<Result<(), String>>,
    pub sso_log_slot: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
    /// Pre-flight confirmation before a batch starts.
    pub pending_batch: Option<PreflightBatch>,
    /// The confirmed pre-flight should not be shown twice for the same batch.
    pub skip_preflight_once: bool,
    /// Update-check results (background thread slots).
    pub update_result: WorkerSlot<Result<Option<(String, String)>, String>>,
    /// Ctrl+K command palette.
    pub palette_open: bool,
    /// Zen / Focus mode: full-screen one-string editor.
    pub focus_open: bool,
    /// BA2 archive being opened (held while the user picks an entry).
    pub ba2_archive: Option<bs_core::ba2_handler::Ba2File>,
    pub ba2_path: Option<PathBuf>,
    /// Entries awaiting the user's pick.
    pub ba2_pick: Option<Vec<String>>,
    /// Entry name of the loaded BA2 strings file (Save writes back into the
    /// archive when this is set).
    pub ba2_entry: Option<String>,
    /// Visual context preview: renders the selected string in a game widget.
    pub show_preview: bool,
    pub preview_preset: String,
    /// NexusMods Translation Browser (card-grid search + download actions).
    pub nexus_browser: crate::nexusmods_browser::NexusBrowser,
    /// Status-bar GPU segment (empty = no GPU confirmed yet, widget hidden —
    /// the detection probe can block, so it never runs on the UI thread).
    pub gpu_label: String,
    pub gpu_slot: WorkerSlot<String>,
    /// Detached table window: a second, pop-out view of the same rows for
    /// multi-monitor workflows; clicking a row in either window selects it in
    /// both (egui viewports over the same App state).
    pub detached_open: bool,
    /// Audio preview panel (original voice + TTS read-out).
    pub audio: crate::audio_panel::AudioPanel,
    pub audio_slots: std::sync::Arc<crate::audio_panel::AudioSlots>,
    pub audio_engine: std::sync::Arc<std::sync::Mutex<crate::audio_panel::AudioEngine>>,
    pub focus_draft: String,
    pub focus_row: usize,
    pub palette_query: String,
    pub palette_selected: usize,

    // Sessions + crash recovery
    pub sessions: Option<std::sync::Arc<std::sync::Mutex<crate::session::SessionStore>>>,
    pub autosave: Option<std::sync::Arc<crate::session::AutosaveStore>>,
    pub show_sessions: bool,
    pub session_name_edit: String,
    pub crash_recovery_offer: Option<crate::session::Autosave>,

    // Diff viewer
    pub show_diff: bool,
    pub diff_char_mode: bool,

    // Claude chat assistant
    pub chat_history: Vec<crate::chat::ChatMessage>,
    pub chat_input: String,
    pub chat_pending: WorkerSlot<Result<String, String>>,
    pub show_chat: bool,

    // AI quality check (Strata, same qwen4-35b server)
    pub ai_qc: Option<crate::strata::AiQcBatch>,
    pub ai_qc_running: bool,
    pub ai_qc_done: usize,

    // Security audit log (metadata only, never translated content)
    pub audit: Option<std::sync::Arc<crate::audit_log::AuditLog>>,

    // Macros
    pub macro_recorder: crate::macro_recorder::MacroRecorder,
    pub show_macros: bool,
    pub macro_pattern: String,
    pub macro_replacement: String,
    pub macro_ignore_case: bool,
    pub macro_field_source: bool,

    // Pre-translation complexity estimator (learns from manual corrections)
    pub estimator: Option<crate::estimator::PreTranslationEstimator>,
    pub estimator_reports: std::collections::HashMap<usize, crate::estimator::ComplexityReport>,
    pub show_estimator: bool,

    // Quality results window
    pub show_quality: bool,
    pub quality_severity_filter: String,

    // Consistency checker
    pub show_consistency: bool,
    pub consistency_groups: Vec<crate::quality::InconsistencyGroup>,

    // Translation-memory browser
    pub show_tm_browser: bool,
    pub tm_filter: String,

    // Glossary editor
    pub show_glossary: bool,
    pub glossary_filter: String,
    pub glossary_new_source: String,
    pub glossary_new_target: String,
    pub glossary_new_category: String,

    // Character profiles (personas that adapt the AI register per string).
    pub profiles: crate::profiles::ProfileManager,
    pub assignments: crate::profiles::ProfileAssignments,
    pub show_profiles: bool,
    pub profile_selected: usize,
    pub profile_name_edit: String,
    pub profile_formality: String,
    pub profile_contractions: bool,
    pub profile_temperature: f32,
    pub profile_addendum: String,

    // Find & Replace (advanced search).
    pub search: crate::search_window::SearchState,

    // TXT interchange export-mode dialog.
    pub show_txt_export: bool,
    pub txt_export_translated_only: bool,

    // Parity windows: glossary suggestions, protected terms, speaker panel,
    // context help and the GitHub update dialog.
    pub show_glossary_suggest: bool,
    pub show_protected_terms: bool,
    pub protected_terms_edit: Vec<(String, String)>,
    pub protected_new_term: String,
    pub protected_new_category: String,
    pub show_speaker: bool,
    pub speaker_form_id: String,
    pub show_whats_this: bool,
    /// When true, hover text shows the longer explanatory form.
    pub whats_this_mode: bool,
    pub show_update: bool,
    pub update_tag: String,
    pub update_changelog: String,

    // Full prompt editor with a live assembled-system-prompt preview.
    pub show_prompt_editor: bool,
    pub prompt_editor_source: String,
    pub prompt_editor_target: String,
    pub prompt_editor_style: String,
    pub prompt_editor_addendum: String,
    pub prompt_editor_dials: crate::prompts::Dials,
    pub prompt_editor_gender: String,
    pub prompt_editor_preview: String,

    // Term discovery (candidate protected terms).
    pub show_term_discovery: bool,
    pub discovered_terms: Vec<crate::term_discoverer::CandidateTerm>,

    // Companion strings of the loaded triplet (read-only reference).
    pub show_companion: bool,
    pub companion: Option<bs_core::triplet::TripletReference>,
    pub companion_filter: String,

    // Help windows.
    pub show_about: bool,
    pub show_shortcuts: bool,
    /// First-run welcome card (Python `tips_shown` parity).
    pub show_welcome: bool,
    pub welcome_opened_at: Option<std::time::Instant>,
    /// Transient bottom-right notifications: (message, expiry).
    pub toasts: Vec<(String, std::time::Instant)>,
    /// Cached background texture: (source path, decoded texture).
    pub background_texture: Option<(String, egui::TextureHandle)>,
    /// Pending first `g` of a Vim `gg` navigation.
    pub vim_g_at: Option<std::time::Instant>,
    /// Speaker panel's own copy of the voice list (independent of Audio panel).
    pub speaker_voices: Vec<String>,
    /// Quick-Add Glossary Term dialog state.
    pub show_quick_add_term: bool,
    pub quick_add_source: String,
    pub quick_add_target: String,
    pub quick_add_category: String,

    // Custom themes (egui flavor of gui/theme_dialog.py).
    pub custom_themes: Vec<crate::theme::CustomTheme>,
    pub show_theme_editor: bool,
    pub theme_editor_index: usize,
    pub theme_editor_loaded: String,
    pub theme_editor_form: crate::theme::CustomTheme,
    pub theme_new_name: String,
    pub theme_editor_status: String,

    // Right-click "Assign Character Profile…" on a table row.
    pub show_profile_assign: bool,
    pub profile_assign_row: Option<usize>,
    pub profile_assign_selected: usize,

    // Pre-batch player-gender nudge: the only_selected flag of the batch that
    // was paused, so "Set Gender…" can resume it.
    pub gender_nudge_batch: Option<bool>,
    pub gender_nudge_dont_warn: bool,
    pub gender_nudge_choice: String,
}

/// (row index, string id, source, flawed translation, QC retry hint).
type RetranslationTask = (usize, String, String, String, String);

pub const THEMES: &[&str] = crate::theme::BUILTIN_THEME_NAMES;

/// A batch waiting for the user to confirm the pre-flight estimate.
pub struct PreflightBatch {
    pub only_selected: bool,
    pub count: usize,
    pub total_chars: usize,
    /// Claude-API estimate (dollars), when the model routes there
    pub claude_cost_with_cache: Option<f64>,
    pub claude_cost_without_cache: Option<f64>,
    pub cache_savings_pct: f64,
}

/// A running translation batch, whichever backend is doing the work.
pub enum RunningBatch {
    Strata(crate::strata::Batch),
    Claude(crate::claude::ClaudeBatch),
}

impl RunningBatch {
    pub fn try_recv(&self) -> Option<(usize, String, Option<String>)> {
        match self {
            RunningBatch::Strata(b) => b.try_recv().map(|r| (r.index, r.text, r.error)),
            RunningBatch::Claude(b) => b.try_recv().map(|r| (r.index, r.text, r.error)),
        }
    }

    pub fn cancel(&self) {
        match self {
            RunningBatch::Strata(b) => b.cancel.store(true, std::sync::atomic::Ordering::Relaxed),
            RunningBatch::Claude(b) => b.cancel.store(true, std::sync::atomic::Ordering::Relaxed),
        }
    }

    pub fn total(&self) -> usize {
        match self {
            RunningBatch::Strata(b) => b.total,
            RunningBatch::Claude(b) => b.total,
        }
    }
}

fn language_name(code: &str) -> String {
    crate::settings::language_code_to_name(code)
        .unwrap_or(code)
        .to_string()
}

impl EditorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut settings = AppSettings::load_settings();
        crate::i18n::set_locale(&settings.ui_language);
        // Font size preference.
        cc.egui_ctx.all_styles_mut(|style| {
            style.text_styles.insert(
                egui::TextStyle::Body,
                egui::FontId::proportional(settings.ui_font_size),
            );
        });
        let theme_index = THEMES
            .iter()
            .position(|t| **t == settings.theme)
            .unwrap_or(2);
        let check_updates_on_startup = settings.check_updates_on_startup;
        let audit_logging = settings.audit_logging;
        let encrypt_cache = settings.encrypt_cache;
        let show_welcome = !settings.tips_shown.iter().any(|t| t == "welcome-v1");
        let _ = &mut settings;
        let config_dir = crate::settings::config_dir();
        let custom_themes = crate::theme::load_custom_themes(&config_dir);
        // Install persisted prompt customizations and player gender so the very
        // first batch uses them (the settings window can change them later).
        crate::prompts::set_prompt_customizations(
            settings.custom_style_rules.clone(),
            settings.custom_prompt_addendum.clone(),
            settings.custom_prompt_dials.clone(),
        );
        crate::prompts::set_player_gender(&settings.player_gender);
        let mut app = Self {
            glossary: Some(std::sync::Arc::new(std::sync::Mutex::new(
                crate::glossary::GlossaryManager::new(&config_dir),
            ))),
            // These five were ported and tested but never constructed, so the
            // features they back (lore retrieval, named sessions, crash
            // recovery, the audit log and the difficulty estimator) silently did
            // nothing in the GUI. They are wired here, once, at startup.
            lore: Some(std::sync::Arc::new(std::sync::Mutex::new(
                crate::lore::LoreRagManager::new(crate::lore::LoreDb::new(Some(
                    config_dir.join("lore.json"),
                ))),
            ))),
            sessions: Some(std::sync::Arc::new(std::sync::Mutex::new(
                crate::session::SessionStore::new(&config_dir),
            ))),
            autosave: Some(std::sync::Arc::new(crate::session::AutosaveStore::new(
                &config_dir,
            ))),
            audit: Some(std::sync::Arc::new(crate::audit_log::AuditLog::new())),
            estimator: Some(crate::estimator::PreTranslationEstimator::new(
                &settings.default_source_lang,
                Some(config_dir.join("estimator-weights.json")),
            )),
            // Character profiles and their per-file assignments (never written
            // into the game file itself).
            profiles: crate::profiles::ProfileManager::new(&config_dir),
            assignments: crate::profiles::ProfileAssignments::new(&config_dir),
            profile_formality: "neutral".into(),
            show_welcome,
            custom_themes,
            settings,
            theme_index,
            ..Default::default()
        };
        // The audit log records file operations and settings changes (never
        // string content) to a rotating JSON-lines file, as the Python app does.
        if let Some(audit) = &app.audit {
            audit.configure(Some(config_dir.join("audit.jsonl")), true);
        }
        app.tm.load_snapshot(None);
        if !app.tm.is_empty() {
            app.status_message = crate::trfp!("Translation memory loaded: {} entries", app.tm.len());
        }
        app.cache
            .set_path(Some(config_dir.join("translation-cache.json")));
        app.cache.set_encrypted(encrypt_cache);
        if let Some(audit) = &app.audit {
            audit.configure(
                Some(config_dir.join("audit.jsonl")),
                audit_logging,
            );
        }
        app.nexus_browser = crate::nexusmods_browser::NexusBrowser::new(
            &app.settings.nexusmods_api_key,
            config_dir.clone(),
        );
        // GPU monitor: a 2 s poll thread like the Python `_GpuPollWorker`; the
        // widget stays hidden until the first reading confirms a GPU.
        {
            let slot: SlotMutex<String> = std::sync::Arc::new(std::sync::Mutex::new(None));
            let slot_for_thread = slot.clone();
            std::thread::spawn(move || loop {
                if let Some(stats) = crate::gpu_monitor::read_gpu_stats() {
                    if let Ok(mut guard) = slot_for_thread.lock() {
                        *guard = Some(stats.label());
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            });
            app.gpu_slot = Some(slot);
        }
        app.cache.load();
        if check_updates_on_startup {
            app.run_update_check();
        }
        // Offer back whatever the last run left behind if it did not exit cleanly.
        if let Some(store) = &app.autosave {
            if store.previous_run_crashed() {
                app.crash_recovery_offer = store.load();
            }
        }
        app
    }

    // ── file loading / saving ────────────────────────────────────────────────

    pub fn open_file(&mut self, path: &std::path::Path) -> Result<(), String> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        if ext == "ba2" {
            return self.open_ba2(path);
        }
        if ext == "esp" || ext == "esm" || ext == "esl" {
            let mut esp = EspFile::default();
            esp.load(path, "utf-8").map_err(|e| e.to_string())?;
            self.mode = TableMode::Esp;
            self.rows = esp
                .strings
                .iter()
                .enumerate()
                .map(|(i, s)| StringRow {
                    index: i,
                    string_id: format!("{:08X}", s.form_id),
                    kind: format!("{}.{}", s.record_sig, s.field_sig),
                    source: s.original.clone(),
                    translation: s.translation.clone(),
                    status: if s.translation.is_empty() {
                        RowStatus::Pending
                    } else {
                        RowStatus::Translated
                    },
                    meta: s.edid.clone(),
                    length: s.original.chars().count(),
                })
                .collect();
            self.loaded = Some(Loaded::Esp(esp));
        } else if ext == "txt" {
            let mut txt = TxtStringFile::new();
            txt.load(path).map_err(|e| e.to_string())?;
            self.mode = TableMode::Txt;
            self.rows = txt
                .strings
                .iter()
                .enumerate()
                .map(|(i, s)| StringRow {
                    index: i,
                    string_id: s.key.clone(),
                    kind: "txt".into(),
                    source: s.text.clone(),
                    translation: String::new(),
                    status: RowStatus::Pending,
                    meta: s.line_number.to_string(),
                    length: s.text.chars().count(),
                })
                .collect();
            self.loaded = Some(Loaded::Txt(txt));
        } else {
            let f = BethesdaStringFile::load(path).map_err(|e| e.to_string())?;
            let enc = f.encoding.clone();
            self.mode = TableMode::Strings;
            self.rows = f
                .strings
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let source_text = s.get_string(&enc);
                    let kind = crate::string_type::classify(&source_text, &ext);
                    StringRow {
                        index: i,
                        string_id: format!("{:08X}", s.id),
                        kind: format!("{} {}", kind.glyph(), kind.display()),
                        source: s.get_string(&enc),
                        translation: String::new(),
                        status: RowStatus::Pending,
                        meta: String::new(),
                        length: {
                            let mut d: &[u8] = &s.string_array;
                            if s.has_length_prefix && d.len() >= 4 {
                                d = &d[4..];
                            }
                            d.iter().take_while(|&&b| b != 0).count()
                        },
                    }
                })
                .collect();
            self.loaded = Some(Loaded::Strings(f));
        }

        self.file_path = Some(path.to_path_buf());
        self.file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        self.selected = None;
        self.quality_reports.clear();
        // Companion strings of a triplet load as read-only reference. They are
        // never merged into the saved file: the three extensions have
        // independent ID spaces (see bs_core::triplet).
        self.companion = None;
        self.show_companion = false;
        if matches!(self.mode, TableMode::Strings) {
            let mut reference = bs_core::triplet::TripletReference::new();
            for ext in ["strings", "dlstrings", "ilstrings"] {
                let sibling = path.with_extension(ext);
                if sibling == path || !sibling.is_file() {
                    continue;
                }
                if let Ok(sf) = BethesdaStringFile::load(&sibling) {
                    reference.add_file(&sibling, &sf, None);
                }
            }
            if reference.is_empty() {
                self.companion = None;
            } else {
                let total = reference.len();
                self.companion = Some(reference);
                self.status_message = crate::trf!("Loaded {total} companion string(s) from the sibling files (read-only)", total = total);
            }
            self.assignments.load(path);
        }
        self.settings.add_recent_file(&path.to_string_lossy());
        self.settings.last_open_dir = path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = self.settings.save_settings();
        // A `_ru` file is Russian whatever the settings say: adopt the locale the
        // file name declares, unless it would collide with the target.
        let mut adopted = String::new();
        if let Some(code) = crate::settings::locale_from_file_name(path) {
            if code != self.settings.default_source_lang
                && code != self.settings.default_target_lang
            {
                self.settings.default_source_lang = code.to_string();
                adopted = crate::trf!(" · source: {code}", code = code);
            }
        }
        crate::log_setup::info(&crate::trfp!("loaded {} strings from {}", self.rows.len(), path.display()));
        self.status_message = crate::trf!(
            "Loaded {count} strings from {file}{adopted}",
            count = self.rows.len(),
            file = self.file_name.clone(),
            adopted = adopted.clone(),
        );
        Ok(())
    }

    /// Score every row's source complexity before any AI call is made.
    pub fn refresh_estimates(&mut self) {
        let Some(estimator) = &self.estimator else {
            return;
        };
        let lang = self.settings.default_source_lang.clone();
        self.estimator_reports.clear();
        for (index, row) in self.rows.iter().enumerate() {
            self.estimator_reports
                .insert(index, estimator.estimate(&row.source, Some(&lang)));
        }
    }

    pub fn save_file(&mut self, path: Option<&std::path::Path>) -> Result<(), String> {
        let target = match (path, self.file_path.clone()) {
            (Some(p), _) => p.to_path_buf(),
            (None, Some(p)) => p,
            (None, None) => return Err("no file loaded".into()),
        };
        // A file loaded from a BA2 saves back into a copy of that archive,
        // replacing just its own entry (the Python app keeps the archive handle
        // for exactly this).
        if let (Some(archive_path), Some(entry)) = (&self.ba2_path, &self.ba2_entry.clone()) {
            let mut archive =
                bs_core::ba2_handler::Ba2File::open(archive_path).map_err(|e| e.to_string())?;
            let enc = match bs_core::encoding::encoding_pair_for_key(
                &self.settings.default_target_lang,
            ) {
                Some((primary, _)) => primary.to_string(),
                None => self.settings.target_encoding.clone(),
            };
            let mut bytes: Vec<u8> = Vec::new();
            if let Some(Loaded::Strings(f)) = self.loaded.as_mut() {
                for row in &self.rows {
                    if let Some(obj) = f.strings.get_mut(row.index) {
                        if !row.translation.is_empty() {
                            obj.set_string(&row.translation, &enc);
                        }
                    }
                }
                f.set_encoding(&enc);
                bytes = f.get_bytes();
            }
            let mut replacements = std::collections::HashMap::new();
            replacements.insert(entry.clone(), bytes);
            let out = target.with_extension("ba2");
            archive
                .save_with_replacement(&out, &replacements)
                .map_err(|e| e.to_string())?;
            self.status_message = crate::trfp!("Saved {}", out.display());
            if let Some(audit) = &self.audit {
                audit.file_saved(&out, "ba2", self.rows.len());
            }
            return Ok(());
        }

        // The save encoding follows the **target language**, exactly as the
        // Python app does (`get_encodings_for_locale(target)`): UTF-8 is the
        // Starfield default, with the locale's Windows codepage as the pair
        // member. `target_encoding` is only a fallback for a language the table
        // does not know. Saving a Ukrainian plugin as windows-1252 silently
        // writes `?` for every Cyrillic letter — the first ESP run did exactly
        // that, and the field looked translated while the game showed garbage.
        let enc = match bs_core::encoding::encoding_pair_for_key(&self.settings.default_target_lang)
        {
            Some((primary, _)) => primary.to_string(),
            None => self.settings.target_encoding.clone(),
        };
        match self.loaded.as_mut() {
            Some(Loaded::Strings(f)) => {
                for row in &self.rows {
                    if let Some(s) = f.strings.get_mut(row.index) {
                        if !row.translation.is_empty() {
                            s.set_string(&row.translation, &enc);
                        }
                    }
                }
                f.set_encoding(&enc);
                f.save(&target).map_err(|e| e.to_string())?;
            }
            Some(Loaded::Esp(esp)) => {
                for row in &self.rows {
                    if let Some(s) = esp.strings.get_mut(row.index) {
                        s.translation = row.translation.clone();
                    }
                }
                esp.save(&target, &enc).map_err(|e| e.to_string())?;
            }
            Some(Loaded::Txt(txt)) => {
                for row in &self.rows {
                    if let Some(s) = txt.strings.get_mut(row.index) {
                        s.set_string(row.translation.clone());
                    }
                }
                txt.save(&target).map_err(|e| e.to_string())?;
            }
            None => return Err("no file loaded".into()),
        }
        crate::log_setup::info(&crate::trfp!("saved {}", target.display()));
        self.status_message = crate::trfp!("Saved {}", target.display());
        if let Some(audit) = &self.audit {
            audit.file_saved(&target, "strings", self.rows.len());
        }
        Ok(())
    }

    // ── quality checking ─────────────────────────────────────────────────────

    pub fn run_quality_check(&mut self) {
        let checker = QualityChecker {
            target_language: self.settings.default_target_lang.clone(),
            source_language: self.settings.default_source_lang.clone(),
            glossary: self.glossary.clone(),
            ui_strings: false,
        };
        let rows: Vec<(String, String, String)> = self
            .rows
            .iter()
            .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
            .collect();
        self.quality_reports = checker.check_all(&rows);
        self.status_message = crate::trfp!("Quality check: {} issue(s) in {} row(s)", self.quality_reports
                .iter()
                .map(|r| r.issues.len())
                .sum::<usize>(), self.quality_reports.len());
    }

    /// Spell-check every translated row and fold the findings into the report.
    pub fn run_spell_check(&mut self) {
        let lang = self.settings.default_target_lang.clone();
        if !crate::spell_checker::is_available(&lang) {
            self.status_message =
                crate::trf!("No spell-check dictionary for {lang} — install hunspell or aspell", lang = lang);
            return;
        }
        let mut found = 0usize;
        for (index, row) in self.rows.iter().enumerate() {
            if row.translation.trim().is_empty() {
                continue;
            }
            let errors_suggestions =
                crate::spell_checker::check_spelling(&row.translation, &lang, &row.source);
            if errors_suggestions.is_empty() {
                continue;
            }
            let issues: Vec<crate::quality::QualityIssue> = errors_suggestions
                .iter()
                .map(|(word, suggestions)| crate::quality::QualityIssue {
                    severity: crate::quality::SEVERITY_WARNING.into(),
                    code: "SPELL_ERROR".into(),
                    message: crate::trf!("Misspelled \"{word}\"{arg0}", word = word, arg0 = if suggestions.is_empty() {
                            String::new()
                        } else {
                            crate::trfp!(" — try {}", suggestions.join(", "))
                        }),
                    detail: suggestions.join(", "),
                })
                .collect();
            found += issues.len();
            let string_id = row.string_id.clone();
            match self
                .quality_reports
                .iter_mut()
                .find(|r| r.row_index == index)
            {
                Some(report) => report.issues.extend(issues),
                None => self.quality_reports.push(crate::quality::QualityReport {
                    row_index: index,
                    string_id,
                    issues,
                }),
            }
        }
        self.status_message = crate::trf!("Spell check found {found} word(s)", found = found);
        self.show_quality = true;
    }

    /// Check Ukrainian gender agreement and report the mismatches.
    pub fn run_gender_check(&mut self) {
        let rows: Vec<(u32, String)> = self
            .rows
            .iter()
            .map(|r| {
                (
                    r.string_id.parse::<u32>().unwrap_or(0),
                    r.translation.clone(),
                )
            })
            .collect();
        let index_by_id: std::collections::HashMap<u32, usize> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.string_id.parse::<u32>().ok().map(|id| (id, i)))
            .collect();

        let mismatches = crate::quality::check_gender_agreement_rows(&rows);
        self.quality_reports
            .retain(|r| !r.issues.iter().any(|i| i.code == "GENDER_MISMATCH"));
        for mismatch in &mismatches {
            let index = index_by_id.get(&mismatch.string_id).copied().unwrap_or(0);
            let issue = crate::quality::QualityIssue {
                severity: crate::quality::SEVERITY_WARNING.into(),
                code: "GENDER_MISMATCH".into(),
                message: mismatch.message(),
                detail: mismatch.pattern.clone(),
            };
            match self
                .quality_reports
                .iter_mut()
                .find(|r| r.row_index == index)
            {
                Some(report) => report.issues.push(issue),
                None => {
                    let string_id = self
                        .rows
                        .get(index)
                        .map(|r| r.string_id.clone())
                        .unwrap_or_default();
                    self.quality_reports.push(crate::quality::QualityReport {
                        row_index: index,
                        string_id,
                        issues: vec![issue],
                    });
                }
            }
        }
        self.status_message = format!("{0} gender mismatch(es)", mismatches.len());
        self.show_quality = true;
    }

    /// Apply mechanical auto-fixes to every flagged row.
    pub fn run_auto_fix(&mut self) {
        let checker = QualityChecker {
            target_language: self.settings.default_target_lang.clone(),
            source_language: self.settings.default_source_lang.clone(),
            glossary: self.glossary.clone(),
            ui_strings: false,
        };
        let reports = std::mem::take(&mut self.quality_reports);
        let mut fixed = 0usize;
        for report in &reports {
            let Some(row) = self.rows.get_mut(report.row_index) else {
                continue;
            };
            let (new_text, applied) = checker.auto_fix(&row.source, &row.translation, report);
            if !applied.is_empty() {
                row.translation = new_text;
                row.status = RowStatus::Translated;
                fixed += 1;
            }
        }
        self.quality_reports = reports;
        self.status_message = crate::trf!("Auto-fix: {fixed} row(s) repaired", fixed = fixed);
    }

    /// Queue every issue that needs AI attention for fix-mode retranslation.
    /// The flawed translation and a code-level retry hint ride with each row,
    /// so the model edits only what QC actually flagged.
    pub fn run_auto_retranslate(&mut self) {
        let mut queue = Vec::new();
        for report in &self.quality_reports {
            if !report.issues.iter().any(|i| {
                crate::quality::RETRANSLATE_CODES.contains(&i.code.as_str())
            }) {
                continue;
            }
            let Some(row) = self.rows.get(report.row_index) else {
                continue;
            };
            let hint = crate::quality::build_retry_hint(&report.issues);
            queue.push((
                report.row_index,
                row.string_id.clone(),
                row.source.clone(),
                row.translation.clone(),
                hint,
            ));
        }
        if queue.is_empty() {
            self.status_message = "No issues need retranslation".into();
            return;
        }
        let count = queue.len();
        self.retranslation_queue = Some(queue);
        self.start_translation(false);
        self.status_message = crate::trf!("Queued {count} row(s) for AI retranslation", count = count);
    }

    // ── Strata batch translation ─────────────────────────────────────────────

    pub fn start_translation(&mut self, only_selected: bool) {
        if self.batch_running {
            return;
        }
        // Full three-layer system prompt (style rule, pair notes, examples,
        // dials, addendum, player gender) shared by every backend.
        let system_prompt = crate::prompts::TranslationRequest {
            source_lang: self.settings.default_source_lang.clone(),
            target_lang: self.settings.default_target_lang.clone(),
            ..Default::default()
        }
        .to_system_prompt();
        let cfg = crate::strata::StrataConfig {
            url: self.settings.strata_url.clone(),
            cache: if self.settings.enable_cache {
                Some(self.cache.clone())
            } else {
                None
            },
            model: self.settings.strata_model.clone(),
            system_prompt,
            workers: self.settings.strata_workers,
            max_tokens: self.settings.strata_max_tokens,
            temperature: self.settings.strata_temperature,
            disable_thinking: self.settings.strata_disable_thinking,
            source_lang: self.settings.default_source_lang.clone(),
            target_lang: self.settings.default_target_lang.clone(),
            glossary: self.settings.enable_glossary.then(|| self.glossary.clone()).flatten(),
            lore: self.settings.enable_lore_rag.then(|| self.lore.clone()).flatten(),
        };
        // Consulted before any model call so known strings are never
        // retranslated: exact ID, then exact source, then fuzzy.
        let mut tm_hits = 0usize;
        let mut requests: Vec<TranslationRequest> = Vec::new();
        if let Some(queue) = self.retranslation_queue.clone() {
            // QC-driven fix mode: keep the flawed translation as reference and
            // bypass the TM (a known translation is exactly what we are fixing).
            for (index, string_id, source, flawed, hint) in queue {
                requests.push(TranslationRequest {
                    index,
                    string_id: string_id.clone(),
                    source,
                    character_addendum: self.character_addendum_for(index, &string_id),
                    retry_hint: hint,
                    flawed_translation: flawed,
                });
            }
        } else {
        let row_snapshot: Vec<(usize, String, String)> = self
            .rows
            .iter()
            .map(|r| (r.index, r.string_id.clone(), r.source.clone()))
            .collect();
        for (index, string_id, source) in &row_snapshot {
            let untranslated = self
                .rows
                .get(*index)
                .map(|row| row.translation.is_empty())
                .unwrap_or(false);
            let candidate = if only_selected {
                Some(*index) == self.selected
            } else {
                untranslated
            };
            if !candidate || !untranslated {
                continue;
            }
            let id_lookup = string_id
                .parse::<u32>()
                .ok()
                .and_then(|id| self.tm.get_by_id(id).map(str::to_string));
            let hit = id_lookup
                .or_else(|| self.tm.get_by_source(source).map(str::to_string))
                // Python stores a 0..1 similarity ceiling; the Rust matcher
                // takes a maximum edit distance. 0.85 maps to the old 1.5.
                .or_else(|| {
                    let ceiling = self.settings.tm_fuzzy_max_score.clamp(0.5, 1.0);
                    self.tm.get_fuzzy(source, (1.0 - ceiling) * 10.0)
                });
            match hit {
                Some(t) => {
                    tm_hits += 1;
                    if let Some(row) = self.rows.get_mut(*index) {
                        row.translation = t;
                        row.status = RowStatus::Translated;
                    }
                }
                None => requests.push(TranslationRequest {
                    index: *index,
                    string_id: string_id.clone(),
                    source: source.clone(),
                    character_addendum: self.character_addendum_for(*index, string_id),
                    retry_hint: String::new(),
                    flawed_translation: String::new(),
                }),
            }
        }
        }
        if tm_hits > 0 {
            self.status_message = crate::trf!("Translation memory resolved {tm_hits} string(s)", tm_hits = tm_hits);
        }
        if requests.is_empty() {
            if tm_hits == 0 {
                self.status_message = "Nothing to translate".into();
            }
            return;
        }
        // Pre-batch player-gender nudge: an unset gender is only a problem when
        // the batch holds player-referring lines and the target inflects. It is
        // checked here, the single choke point for both Translate Selected and
        // Translate All, so the AI never has to guess a gender and be paid for
        // it. The dialog resumes the batch after the choice is made.
        if !self.check_player_gender_nudge(&requests, only_selected) {
            return;
        }
        let requests_len = requests.len();
        // Pre-flight: show what the batch will do before spending anything. The
        // Claude API gets a dollar estimate (prompt-caching aware); the local
        // Strata server and the CLI get counts only, because nothing is billed.
        let backend = crate::strata::backend_for_model(&self.settings.strata_model);
        if self.settings.enable_pre_translation_estimate
            && self.pending_batch.is_none()
            && !self.skip_preflight_once
        {
            let (with_cache, without_cache, savings) =
                if backend != crate::strata::BackendKind::Strata {
                    let estimate = crate::claude::estimate_batch_cost(
                        &self.settings.strata_model,
                        &requests
                            .iter()
                            .map(|r| crate::prompts::TranslationRequest {
                                original_text: r.source.clone(),
                                ..Default::default()
                            })
                            .collect::<Vec<_>>(),
                    );
                    (
                        Some(estimate["cost_with_cache"].as_f64().unwrap_or(0.0)),
                        Some(estimate["cost_without_cache"].as_f64().unwrap_or(0.0)),
                        estimate["cache_savings_pct"].as_f64().unwrap_or(0.0),
                    )
                } else {
                    (None, None, 0.0)
                };
            self.pending_batch = Some(PreflightBatch {
                only_selected,
                count: requests_len,
                total_chars: requests.iter().map(|r| r.source.chars().count()).sum(),
                claude_cost_with_cache: with_cache,
                claude_cost_without_cache: without_cache,
                cache_savings_pct: savings,
            });
            return;
        }
        self.skip_preflight_once = false;
        self.batch_total = requests.len();
        self.batch_done = 0;
        self.batch_errors = 0;
        // User-added protected terms (Discover Protected Terms / a hand-edited
        // file) ride the same protector as the built-ins.
        let protector: crate::strata::SharedProtector =
            std::sync::Arc::new(std::sync::Mutex::new({
                let mut protector = crate::term_protector::TermProtector::default();
                let user_terms = crate::settings::config_dir().join("protected_terms.txt");
                if user_terms.is_file() {
                    protector.load_custom_terms(&user_terms);
                }
                protector
            }));
        if let Some(audit) = &self.audit {
            audit.translation_start(
                &self.settings.strata_model,
                requests_len,
                &self.settings.default_source_lang,
                &self.settings.default_target_lang,
            );
        }
        // Route by model name: `claude-*` goes to Claude (API or CLI); anything
        // else goes to the local Strata server.
        let backend = crate::strata::backend_for_model(&self.settings.strata_model);
        self.batch = Some(if backend != crate::strata::BackendKind::Strata {
            let claude_requests = requests
                .into_iter()
                .map(|r| crate::claude::ClaudeBatchRequest {
                    index: r.index,
                    source: r.source,
                    character_addendum: r.character_addendum,
                    retry_hint: r.retry_hint,
                    flawed_translation: r.flawed_translation,
                })
                .collect();
            RunningBatch::Claude(crate::claude::start_claude_batch(
                claude_requests,
                self.settings.strata_model.clone(),
                crate::settings::load_claude_api_key().unwrap_or_default(),
                self.settings.default_source_lang.clone(),
                self.settings.default_target_lang.clone(),
                self.settings.strata_workers,
                self.settings.enable_term_protection.then_some(protector),
            ))
        } else {
            RunningBatch::Strata(crate::strata::start_batch(
                requests,
                cfg,
                self.settings.enable_term_protection.then_some(protector),
                self.settings.strata_timeout_secs.max(30),
            ))
        });
        self.retranslation_queue = None;
        self.batch_running = true;
        self.status_message = crate::trfp!("Translating {} strings…", self.batch_total);
    }

    /// Apply a result produced by the tools window.
    fn handle_tools_action(&mut self, action: crate::tools_window::ToolsAction) {
        use crate::tools_window::ToolsAction;
        match action {
            ToolsAction::ImportTmPairs(pairs) => {
                self.tm.add_pairs(pairs.clone(), false);
                let _ = self.tm.save_snapshot(None);
                // Pre-fill only pending rows so in-progress work is never clobbered.
                let mut filled = 0usize;
                for row in &mut self.rows {
                    if !row.translation.is_empty() {
                        continue;
                    }
                    if let Some(target) = self.tm.get_by_source(&row.source).map(str::to_string) {
                        row.translation = target;
                        row.status = RowStatus::Translated;
                        filled += 1;
                    }
                }
                self.status_message = crate::trf!("Merged {arg0} official pair(s); pre-filled {filled} pending row(s)", arg0 = pairs.len(), filled = filled);
            }
            ToolsAction::ImportGlossary(entries) => {
                if let Some(glossary) = &self.glossary {
                    let mut g = glossary.lock().unwrap();
                    let mut added = 0usize;
                    let existing: Vec<String> = g
                        .global_glossary
                        .entries()
                        .iter()
                        .map(|e| e.source_term.clone())
                        .collect();
                    for cand in entries {
                        if existing.contains(&cand.source) {
                            continue;
                        }
                        let mut entry =
                            crate::glossary::GlossaryEntry::new(&cand.source, &cand.target);
                        entry.category = "Official".into();
                        g.global_glossary.add_entry(entry);
                        added += 1;
                    }
                    let _ = g.global_glossary.save_json(None);
                    self.status_message = crate::trf!("Added {added} official glossary term(s)", added = added);
                }
            }
            ToolsAction::JumpToSource(text) => {
                // Select the first row whose source matches the dialogue text,
                // so a translator lands on the line they clicked in the tree.
                if let Some(index) = self
                    .rows
                    .iter()
                    .position(|row| row.source == text || row.translation == text)
                {
                    self.selected = Some(index);
                    self.status_message = crate::trf!("Jumped to {text}", text = text);
                } else {
                    self.status_message = crate::trf!("No row matches: {text}", text = text);
                }
            }
            ToolsAction::StartBatchFolder => {
                let state = &self.tools_state.batch;
                let Some(target_dir) = state.target_dir.clone() else {
                    return;
                };
                let config = crate::batch_folder::BatchFolderConfig {
                    target_dir,
                    source_dir: state.source_dir.clone(),
                    source_lang: self.settings.default_source_lang.clone(),
                    target_lang: self.settings.default_target_lang.clone(),
                    translate_untranslated: state.translate_untranslated,
                    retranslate_leaks: state.retranslate_leaks,
                    url: self.settings.strata_url.clone(),
                    model: self.settings.strata_model.clone(),
                    workers: self.settings.strata_workers.clamp(1, 8),
                    max_tokens: self.settings.strata_max_tokens,
                    temperature: self.settings.strata_temperature,
                    timeout_secs: self.settings.strata_timeout_secs.max(60),
                };
                let cache = self.settings.enable_cache.then(|| self.cache.clone());
                let job = crate::batch_folder::start(config, cache);
                self.batch_folder_job = Some(job);
                self.tools_state.batch.running = true;
                self.tools_state.batch.log.clear();
                self.tools_state.batch.summary = None;
                if let Some(audit) = &self.audit {
                    audit.settings_changed(&["batch folder started".to_string()]);
                }
            }
            ToolsAction::CancelBatchFolder => {
                if let Some(job) = &self.batch_folder_job {
                    job.cancel();
                }
            }
            ToolsAction::MigrateEsp(items) => {
                let mut filled = 0usize;
                for (form_id, record, field, _occ, translation) in items {
                    for row in &mut self.rows {
                        if !row.translation.is_empty() {
                            continue;
                        }
                        // ESP mode rows carry the FormID and record·field in
                        // their id; match loosely on FormID when present.
                        if row
                            .string_id
                            .to_uppercase()
                            .starts_with(&format!("{form_id:08X}"))
                        {
                            row.translation = translation.clone();
                            row.status = RowStatus::Translated;
                            filled += 1;
                            break;
                        }
                        let _ = (&record, &field);
                    }
                }
                self.status_message =
                    crate::trf!("Migrated {filled} translation(s) from the prior plugin", filled = filled);
            }
        }
    }

    /// Commit the settings window: persist the file and install the prompt
    /// customizations into the module state every backend reads.
    fn apply_settings(&mut self) {
        let state = &mut self.settings_state;
        // Fold the edited style override back into the overrides map.
        let target = self.settings.default_target_lang.clone();
        if state.style_override_edit.trim().is_empty() {
            state.style_overrides.remove(&target);
        } else {
            state
                .style_overrides
                .insert(target, state.style_override_edit.trim().to_string());
        }
        crate::prompts::set_prompt_customizations(
            state.style_overrides.clone(),
            state.addendum.clone(),
            state.dials.clone(),
        );
        crate::prompts::set_player_gender(&self.settings.player_gender);
        crate::i18n::set_locale(&self.settings.ui_language);
        let cache_was_encrypted = self.cache.is_encrypted();
        self.cache.set_encrypted(self.settings.encrypt_cache);
        if cache_was_encrypted != self.settings.encrypt_cache {
            self.cache.save(); // rewrite in the newly selected format
        }
        if let Some(audit) = &self.audit {
            audit.configure(
                Some(crate::settings::config_dir().join("audit.jsonl")),
                self.settings.audit_logging,
            );
            audit.settings_changed(&["security".into()]);
        }
        self.settings.custom_style_rules = state.style_overrides.clone();
        self.settings.custom_prompt_addendum = state.addendum.clone();
        self.settings.custom_prompt_dials = state.dials.clone();
        // Re-apply theme + font size.
        if let Some(i) = THEMES.iter().position(|t| **t == self.settings.theme) {
            self.theme_index = i;
        }
        match self.settings.save_settings() {
            Ok(()) => self.status_message = "Settings saved".into(),
            Err(e) => self.status_message = crate::trf!("Settings save failed: {e}", e = e),
        }
    }

    /// Snapshot the current work into a `WorkSession`.
    fn current_session(&self, name: &str) -> crate::session::WorkSession {
        let mut session = crate::session::WorkSession::new(
            name,
            self.file_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
                .as_str(),
        );
        session.filter_text = self.filter_text.clone();
        session.filter_untranslated_only = self.filter_untranslated_only;
        session.selected = self.selected;
        for row in &self.rows {
            if !row.translation.is_empty() && row.translation != row.source {
                session
                    .translations
                    .insert(row.string_id.clone(), row.translation.clone());
            }
        }
        session
    }

    /// Sessions window: list, save-as, load, delete.
    fn draw_sessions_window(&mut self, ctx: &egui::Context) {
        if !self.show_sessions {
            return;
        }
        let mut open = self.show_sessions;
        let mut load_name: Option<String> = None;
        let mut delete_name: Option<String> = None;
        egui::Window::new("Sessions")
            .open(&mut open)
            .default_width(520.0)
            .default_height(380.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.session_name_edit)
                            .hint_text(tr("Session name"))
                            .desired_width(240.0),
                    );
                    if ui
                        .add_enabled(
                            !self.session_name_edit.trim().is_empty() && self.loaded.is_some(),
                            egui::Button::new(tr("Save current as…")),
                        )
                        .clicked()
                    {
                        let name = self.session_name_edit.trim().to_string();
                        let session = self.current_session(&name);
                        let result = self
                            .sessions
                            .as_ref()
                            .unwrap()
                            .lock()
                            .unwrap()
                            .upsert(session);
                        self.status_message = match result {
                            Ok(()) => crate::trf!("Saved session \"{name}\"", name = name),
                            Err(e) => crate::trf!("Session save failed: {e}", e = e),
                        };
                    }
                });
                ui.separator();
                let sessions = self
                    .sessions
                    .as_ref()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .list()
                    .to_vec();
                if sessions.is_empty() {
                    ui.label(tr("No saved sessions yet."));
                }
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Grid::new("session_grid")
                            .num_columns(3)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("Name");
                                ui.strong("File");
                                ui.strong("");
                                ui.end_row();
                                for session in &sessions {
                                    ui.label(&session.name);
                                    ui.label(truncate(&session.file_path, 46));
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Load").clicked() {
                                            load_name = Some(session.name.clone());
                                        }
                                        if ui.small_button("🗑").clicked() {
                                            delete_name = Some(session.name.clone());
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.show_sessions = open;

        if let Some(name) = delete_name {
            let _ = self
                .sessions
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .remove(&name);
            self.status_message = crate::trf!("Deleted session \"{name}\"", name = name);
        }
        if let Some(name) = load_name {
            self.load_session(&name);
        }
    }

    /// Restore a session: open its file (if it is not the current one) and
    /// re-apply the filter, selection and in-progress translations.
    fn load_session(&mut self, name: &str) {
        let Some(session) = self
            .sessions
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .get(name)
            .cloned()
        else {
            return;
        };
        let current = self
            .file_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if !session.file_path.is_empty() && session.file_path != current {
            let path = std::path::PathBuf::from(&session.file_path);
            if path.exists() {
                if let Err(e) = self.open_file(&path) {
                    self.status_message = crate::trf!("Session open failed: {e}", e = e);
                    return;
                }
            } else {
                self.status_message = crate::trfp!("Session file not found: {}", session.file_path);
            }
        }
        self.filter_text = session.filter_text.clone();
        self.filter_untranslated_only = session.filter_untranslated_only;
        self.selected = session.selected;
        let mut restored = 0usize;
        for row in &mut self.rows {
            if let Some(t) = session.translations.get(&row.string_id) {
                row.translation = t.clone();
                row.status = RowStatus::Translated;
                restored += 1;
            }
        }
        self.status_message = crate::trf!(
            "Loaded session \"{name}\" ({restored} translation(s))",
            name = name,
            restored = restored,
        );
    }

    /// Offer an autosave back after an unclean exit.
    fn draw_crash_recovery(&mut self, ctx: &egui::Context) {
        let Some(snapshot) = self.crash_recovery_offer.clone() else {
            return;
        };
        let mut dismiss = false;
        let mut restore = false;
        egui::Window::new("Recover unsaved work?")
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(crate::trfp!("The previous session ended unexpectedly. {} unsaved translation(s)                      for {} can be restored.", snapshot.translations.len(), if snapshot.file_path.is_empty() {
                        "(no file)"
                    } else {
                        &snapshot.file_path
                    }));
                ui.horizontal(|ui| {
                    if ui.button(tr("Restore")).clicked() {
                        restore = true;
                    }
                    if ui.button(tr("Discard")).clicked() {
                        dismiss = true;
                    }
                });
            });
        if restore {
            let path = std::path::PathBuf::from(&snapshot.file_path);
            if path.exists() {
                let _ = self.open_file(&path);
            }
            let mut restored = 0usize;
            for row in &mut self.rows {
                if let Some(t) = snapshot.translations.get(&row.string_id) {
                    row.translation = t.clone();
                    row.status = RowStatus::Translated;
                    restored += 1;
                }
            }
            self.status_message = crate::trf!("Recovered {restored} translation(s)", restored = restored);
            self.crash_recovery_offer = None;
        } else if dismiss {
            if let Some(a) = &self.autosave {
                a.clear();
            }
            self.crash_recovery_offer = None;
        }
    }

    /// Probe the Strata server occasionally so the status dot stays honest.
    ///
    /// The probe runs on its own thread: `/health` has a timeout, and blocking
    /// the frame loop on an unreachable host would freeze the window.
    fn strata_health_tick(&mut self) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static LAST: AtomicU64 = AtomicU64::new(0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if now.saturating_sub(LAST.load(Ordering::Relaxed)) < 15 {
            return;
        }
        if self.strata_probe_busy.swap(true, Ordering::Relaxed) {
            return; // a probe is still running
        }
        LAST.store(now, Ordering::Relaxed);
        let url = self.settings.strata_url.clone();
        let slot = self.strata_online.clone();
        let busy = self.strata_probe_busy.clone();
        std::thread::spawn(move || {
            let online = crate::strata::is_up(&url);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(online);
            }
            busy.store(false, Ordering::Relaxed);
        });
    }

    /// Rolling autosave, written at most every few seconds while work exists.
    fn autosave_tick(&mut self) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static LAST: AtomicU64 = AtomicU64::new(0);
        if self.rows.is_empty() {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let last = LAST.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 10 {
            return;
        }
        LAST.store(now, Ordering::Relaxed);
        let mut data = crate::session::Autosave {
            file_path: self
                .file_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            ..crate::session::Autosave::default()
        };
        for row in &self.rows {
            if !row.translation.is_empty() && row.translation != row.source {
                data.translations
                    .insert(row.string_id.clone(), row.translation.clone());
            }
        }
        if data.translations.is_empty() {
            return;
        }
        if let Some(a) = &self.autosave {
            let _ = a.write(data);
        }
    }

    /// Claude chat panel: discuss the selected string, then apply its block.
    fn draw_chat_window(&mut self, ctx: &egui::Context) {
        if !self.show_chat {
            return;
        }
        let mut open = self.show_chat;
        let mut send = false;
        let mut apply = false;
        let pending = self.chat_pending.is_some();

        egui::Window::new("Chat about this string")
            .open(&mut open)
            .default_width(520.0)
            .default_height(560.0)
            .resizable(true)
            .show(ctx, |ui| {
                if let Some(index) = self.selected {
                    if let Some(row) = self.rows.get(index) {
                        ui.label(
                            egui::RichText::new(truncate(&row.source, 70))
                                .small()
                                .weak(),
                        );
                        if !row.translation.is_empty() {
                            ui.label(
                                egui::RichText::new(truncate(&row.translation, 70))
                                    .small()
                                    .weak(),
                            );
                        }
                    }
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height() - 90.0)
                    .auto_shrink(false)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for message in &self.chat_history {
                            let is_user = message.role == "user";
                            ui.horizontal_wrapped(|ui| {
                                let label = if is_user { "You" } else { "Claude" };
                                ui.label(egui::RichText::new(crate::trf!("{label}:", label = label)).strong());
                                ui.label(&message.content);
                            });
                            ui.add_space(4.0);
                        }
                        if pending {
                            ui.label(egui::RichText::new(tr("Claude is thinking…")).italics().weak());
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.chat_input)
                            .hint_text(tr("Ask about wording, register, terminology…"))
                            .desired_width(ui.available_width() - 200.0),
                    );
                    if ui
                        .add_enabled(
                            !pending && !self.chat_input.trim().is_empty(),
                            egui::Button::new(tr("Send")),
                        )
                        .clicked()
                    {
                        send = true;
                    }
                    let suggestion = crate::chat::last_code_block(&self.chat_history);
                    if ui
                        .add_enabled(
                            !suggestion.is_empty(),
                            egui::Button::new(tr("Use as translation")),
                        )
                        .clicked()
                    {
                        apply = true;
                    }
                    if ui.button(tr("Clear")).clicked() {
                        self.chat_history.clear();
                    }
                });
            });
        self.show_chat = open;

        if send {
            self.send_chat_message();
        }
        if apply {
            let suggestion = crate::chat::last_code_block(&self.chat_history);
            if let Some(index) = self.selected {
                if let Some(row) = self.rows.get_mut(index) {
                    row.translation = suggestion;
                    row.status = RowStatus::Translated;
                    self.status_message = "Applied the chat suggestion".into();
                }
            }
        }
    }

    /// Send the current input (with the string as context on the first turn)
    /// to Claude on a background thread.
    fn send_chat_message(&mut self) {
        if self.chat_pending.is_some() {
            return;
        }
        let text = self.chat_input.trim().to_string();
        if text.is_empty() {
            return;
        }
        // On the first turn, prepend the string context so the model knows what
        // "this string" refers to.
        let message = if self.chat_history.is_empty() {
            match self.selected.and_then(|i| self.rows.get(i)) {
                Some(row) => format!(
                    "{}\n\n{}",
                    crate::chat::context_prompt(
                        &row.source,
                        &row.translation,
                        &self.settings.default_target_lang,
                        &self.settings.default_source_lang,
                    ),
                    text
                ),
                None => text,
            }
        } else {
            text
        };
        self.chat_history
            .push(crate::chat::ChatMessage::user(&message));
        self.chat_input.clear();

        let messages = crate::chat::to_client_messages(&self.chat_history);
        let slot: std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let slot_for_thread = slot.clone();
        let model = self.settings.strata_model.clone();
        // MCP is chat-only: the settings toggle plus at least one complete row
        // enables the server-side tool loop. A partial row is skipped by
        // `mcp_request_kwargs` itself.
        let mcp_servers = if self.settings.enable_mcp {
            self.settings.mcp_servers.clone()
        } else {
            Vec::new()
        };

        std::thread::spawn(move || {
            let result = if crate::claude::is_claude_code_model(&model) {
                let client = crate::claude::ClaudeCodeClient::new(&model);
                client
                    .chat(&messages, crate::chat::CHAT_SYSTEM_PROMPT)
                    .map_err(|e| e.to_string())
            } else {
                // The API key lives in the settings key handling; an empty key
                // surfaces a clear error rather than silently failing.
                let client = crate::claude::ClaudeApiClient::new(
                    &crate::settings::load_claude_api_key().unwrap_or_default(),
                    &model,
                );
                client
                    .chat_mcp(
                        &messages,
                        crate::chat::CHAT_SYSTEM_PROMPT,
                        None,
                        &mcp_servers,
                    )
                    .map_err(|e| e.to_string())
            };
            if let Ok(mut guard) = slot_for_thread.lock() {
                *guard = Some(result);
            }
        });
        self.chat_pending = Some(slot);
    }

    /// Visual context preview: the selected string inside a game widget, with
    /// line counts and an overflow verdict. The preset auto-follows the string
    /// type unless the user picked one.
    fn draw_preview(&mut self, ctx: &egui::Context) {
        if !self.show_preview {
            return;
        }
        let Some(index) = self.selected else {
            return;
        };
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let source = row.source.clone();
        let translation = row.translation.clone();
        let string_id = row.string_id.clone();
        let kind = crate::string_type::classify(&source, "strings");
        let kind_name = match kind {
            crate::string_type::StringType::Dialogue => "DIALOGUE",
            crate::string_type::StringType::Quest => "QUEST",
            crate::string_type::StringType::Book => "BOOK",
            crate::string_type::StringType::Note => "NOTE",
            crate::string_type::StringType::Terminal => "TERMINAL",
            crate::string_type::StringType::Ui => "UI",
            crate::string_type::StringType::System => "SYSTEM",
            crate::string_type::StringType::Unknown => "UNKNOWN",
        };
        let auto_key = crate::preview::preset_for_kind(kind_name);
        if self.preview_preset.is_empty() {
            self.preview_preset = auto_key.to_string();
        }
        let presets = crate::preview::presets();
        let preset_key = if presets.iter().any(|(k, _)| *k == self.preview_preset) {
            self.preview_preset.clone()
        } else {
            auto_key.to_string()
        };
        let preset = presets
            .iter()
            .find(|(k, _)| *k == preset_key)
            .map(|(_, p)| p.clone())
            .unwrap();

        let which = if translation.is_empty() {
            &source
        } else {
            &translation
        };
        // The Python preview carries a live width-fit line: measure the drawn
        // text with real glyph advances against a game widget budget, not the
        // preview canvas (which resizes with the dock and cannot answer this).
        let fit_line = if translation.trim().is_empty()
            || !bs_core::width_fit::is_length_critical(&translation)
        {
            None
        } else {
            let metrics = bs_core::width_fit::load_bundled_metrics();
            metrics.values().next().and_then(|m| {
                let mut by_role = std::collections::HashMap::new();
                by_role.insert(bs_core::width_fit::ROLE_BODY.to_string(), m.clone());
                let rows = [bs_core::width_fit::ScanRow {
                    id: string_id.clone(),
                    original: source.clone(),
                    translated: translation.clone(),
                }];
                let result = bs_core::width_fit::scan_rows(&rows, &by_role, None, None);
                result.measured.first().map(|r| {
                    let pct = r.fill_ratio() * 100.0;
                    let colour = if !r.fits {
                        egui::Color32::from_rgb(220, 90, 90)
                    } else if pct >= 90.0 {
                        egui::Color32::from_rgb(230, 170, 60)
                    } else {
                        egui::Color32::from_rgb(120, 200, 120)
                    };
                    let approx = if r.is_approximate() { " ≈" } else { "" };
                    (
                        format!(
                            "{:.0}/{:.0}px ({:.0}%){} — {}",
                            r.width_px,
                            r.budget_px,
                            pct,
                            approx,
                            if r.fits { "fits" } else { "CLIPS" }
                        ),
                        colour,
                    )
                })
            })
        };
        egui::Window::new("Visual preview")
            .open(&mut self.show_preview)
            .default_width(720.0)
            .default_height(320.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(preset.label).strong());
                    ui.separator();
                    egui::ComboBox::from_id_salt("preview_preset")
                        .selected_text(preset.label)
                        .show_ui(ui, |ui| {
                            for (key, p) in &presets {
                                ui.selectable_value(
                                    &mut self.preview_preset,
                                    key.to_string(),
                                    p.label,
                                );
                            }
                        });
                    ui.separator();
                    ui.label(format!(
                        "{} chars · {} lines / max {}",
                        translation.chars().count(),
                        "?",
                        preset.max_lines
                    ));
                });
                ui.add_space(4.0);
                let canvas = ui.available_size_before_wrap();
                let stats = crate::preview::render(
                    ui,
                    &preset,
                    which,
                    canvas.x,
                    (canvas.y - 40.0).max(160.0),
                    None,
                );
                ui.add_space(4.0);
                let colour = if stats.overflow {
                    egui::Color32::from_rgb(220, 90, 90)
                } else if stats.lines as f32 >= stats.max_lines as f32 * 0.8 {
                    egui::Color32::from_rgb(230, 170, 60)
                } else {
                    egui::Color32::from_rgb(120, 200, 120)
                };
                ui.colored_label(
                    colour,
                    format!(
                        "{} line(s) of {} — {}",
                        stats.lines,
                        stats.max_lines,
                        if stats.overflow {
                            "OVERFLOWS the widget"
                        } else {
                            "fits"
                        }
                    ),
                );
                if let Some((line, colour)) = &fit_line {
                    ui.colored_label(*colour, line);
                }
            });
    }

    /// BA2 entry picker, shown when an archive carries several .strings files.
    fn draw_ba2_picker(&mut self, ctx: &egui::Context) {
        let Some(entries) = self.ba2_pick.clone() else {
            return;
        };
        let mut chosen: Option<String> = None;
        let mut cancel = false;
        egui::Window::new("Pick a strings file")
            .open(&mut self.ba2_pick.is_some())
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.label(tr("This archive carries several localisation files — pick the one to edit."));
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for entry in &entries {
                            if ui.button(entry.clone()).clicked() {
                                chosen = Some(entry.clone());
                            }
                        }
                    });
                ui.add_space(4.0);
                if ui.button(tr("Cancel")).clicked() {
                    cancel = true;
                }
            });
        if cancel {
            self.ba2_pick = None;
            self.ba2_archive = None;
        }
        if let Some(name) = chosen {
            if let Some(mut archive) = self.ba2_archive.take() {
                self.ba2_pick = None;
                if let Err(e) = self.open_ba2_entry(&mut archive, &name) {
                    self.status_message = crate::trf!("Open failed: {e}", e = e);
                }
            }
        }
    }

    /// Detached string list: a second top-level viewport sharing the app's row
    /// state, so a click in either window selects the same row.
    fn draw_detached_table(&mut self, ctx: &egui::Context) {
        if !self.detached_open {
            return;
        }
        let rows: Vec<(usize, String, String, String)> = self
            .rows
            .iter()
            .map(|r| {
                (
                    r.index,
                    r.string_id.clone(),
                    truncate(&r.source, 80),
                    truncate(&r.translation, 80),
                )
            })
            .collect();
        let selected = self.selected;
        let status_marks: Vec<char> = self
            .rows
            .iter()
            .map(|r| match r.status {
                RowStatus::Approved => '✓',
                RowStatus::Translated => '•',
                RowStatus::Pending => '□',
            })
            .collect();

        let mut picked: Option<usize> = None;
        let mut close = false;
        ctx.show_viewport_immediate(
            egui::ViewportId(egui::Id::new("detached_table")),
            egui::ViewportBuilder::default()
                .with_title("String list (detached)")
                .with_inner_size([720.0, 520.0]),
            |ctx, _class| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} row(s)", rows.len()));
                        ui.separator();
                        if ui.button(tr("Close")).clicked() {
                            close = true;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for (index, id, source, translation) in &rows {
                            let is_selected = selected == Some(*index);
                            let label = format!(
                                "{} {}  {}  │  {}",
                                status_marks[*index], id, source, translation
                            );
                            if ui
                                .add(
                                    egui::Button::new(egui::RichText::new(&label).monospace())
                                        .fill(if is_selected {
                                            egui::Color32::from_rgb(70, 90, 140)
                                        } else {
                                            egui::Color32::TRANSPARENT
                                        })
                                        .min_size(egui::vec2(ui.available_width(), 20.0)),
                                )
                                .clicked()
                            {
                                picked = Some(*index);
                            }
                        }
                    });
                });
            },
        );

        if let Some(index) = picked {
            self.selected = Some(index);
        }
        if close {
            self.detached_open = false;
        }
    }

    /// Pre-flight window: what a batch will do before it spends anything.
    fn draw_preflight(&mut self, ctx: &egui::Context) {
        let Some(preflight) = self.pending_batch.as_ref() else {
            return;
        };
        let count = preflight.count;
        let total_chars = preflight.total_chars;
        let with_cache = preflight.claude_cost_with_cache;
        let without_cache = preflight.claude_cost_without_cache;
        let savings = preflight.cache_savings_pct;
        let model = self.settings.strata_model.clone();
        let backend = crate::strata::backend_for_model(&model);
        let mut close = false;
        let mut start = false;
        let mut cancel = false;

        egui::Window::new("Translate — pre-flight")
            .open(&mut self.pending_batch.is_some())
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                let kind = match backend {
                    crate::strata::BackendKind::Strata => "local Strata server",
                    crate::strata::BackendKind::ClaudeApi => "Claude API",
                    crate::strata::BackendKind::ClaudeCodeCli => "Claude Code CLI (subscription)",
                };
                ui.heading(crate::trf!("{count} string(s) via {kind}", count = count, kind = kind));
                ui.add_space(4.0);
                ui.label(crate::trfp!("About {} thousand characters of source text.", total_chars / 1000));
                match backend {
                    crate::strata::BackendKind::Strata => {
                        ui.label(tr("Runs on your own machine — no cost beyond electricity."));
                    }
                    crate::strata::BackendKind::ClaudeCodeCli => {
                        ui.label(tr("Uses your Claude subscription — tokens, not billed dollars."));
                    }
                    crate::strata::BackendKind::ClaudeApi => {
                        if let (Some(wc), Some(wo)) = (with_cache, without_cache) {
                            ui.label(format!(
                                "Estimated cost with prompt caching: ${wc:.4}  (without: ${wo:.4}, saves {savings:.0}%)"
                            ));
                        }
                    }
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Start")).clicked() {
                        start = true;
                        close = true;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        cancel = true;
                        close = true;
                    }
                });
            });

        if cancel {
            self.pending_batch = None;
            self.status_message = "Batch cancelled at pre-flight.".into();
        }
        if start {
            // one-shot: start_translation again, past the pre-flight
            let only_selected = self
                .pending_batch
                .as_ref()
                .map(|p| p.only_selected)
                .unwrap_or(false);
            self.pending_batch = None;
            self.skip_preflight_once = true;
            self.start_translation(only_selected);
        }
        if close && !start && !cancel {
            // the window's ✕ was used
            self.pending_batch = None;
        }
    }

    /// Open a BA2 archive: extract the .strings entries it carries.
    ///
    /// One entry opens straight away; several show the picker dialog (the
    /// Python `BA2PickerDialog`), because the archive may bundle a full
    /// `*.strings/*.dlstrings/*.ilstrings` set plus leftovers and the user must
    /// choose which to edit. The archive handle is kept so Save writes back
    /// into the archive (`save_with_replacement`).
    pub fn open_ba2(&mut self, path: &std::path::Path) -> Result<(), String> {
        let mut archive = bs_core::ba2_handler::Ba2File::open(path).map_err(|e| e.to_string())?;
        let entries = archive.list_strings_files();
        if entries.is_empty() {
            return Err(format!(
                "{} carries no .strings files",
                path.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        if entries.len() == 1 {
            let name = entries[0].clone();
            return self.open_ba2_entry(&mut archive, &name);
        }
        self.ba2_archive = Some(archive);
        self.ba2_path = Some(path.to_path_buf());
        self.ba2_pick = Some(entries);
        Ok(())
    }

    /// Load one entry out of a held BA2 archive into the table.
    fn open_ba2_entry(
        &mut self,
        archive: &mut bs_core::ba2_handler::Ba2File,
        name: &str,
    ) -> Result<(), String> {
        let bytes = archive.extract(name).map_err(|e| e.to_string())?;
        let file = BethesdaStringFile::from_buffer(bytes, None).map_err(|e| e.to_string())?;
        let enc = file.encoding.clone();
        self.mode = TableMode::Strings;
        self.rows = file
            .strings
            .iter()
            .enumerate()
            .map(|(i, s)| StringRow {
                index: i,
                string_id: format!("{:08X}", s.id),
                kind: crate::string_type::classify(&s.get_string(&enc), "strings")
                    .display()
                    .to_string(),
                source: s.get_string(&enc),
                translation: String::new(),
                status: RowStatus::Pending,
                meta: String::new(),
                length: s.get_string(&enc).chars().count(),
            })
            .collect();
        self.ba2_pick = None;
        self.file_path = None;
        self.file_name = name.to_string();
        self.ba2_entry = Some(name.to_string());
        self.status_message = crate::trf!(
            "Loaded {count} strings from BA2 entry {name}",
            count = self.rows.len(),
            name = &self.file_name,
        );
        Ok(())
    }

    /// Open the audio preview panel, pre-filling the FormID from an ESP row.
    pub fn open_audio_panel(&mut self) {
        self.audio.open = true;
        if self.mode == TableMode::Esp {
            if let Some(index) = self.selected {
                if let Some(row) = self.rows.get(index) {
                    // the ESP table keys rows by FormID
                    self.audio.form_id_text = row.string_id.clone();
                }
            }
        }
    }

    /// Draw the audio preview window and poll its worker slots.
    fn draw_audio_panel(&mut self, ctx: &egui::Context) {
        if !self.audio.open {
            return;
        }
        let translation = self
            .selected
            .and_then(|i| self.rows.get(i))
            .map(|r| r.translation.clone())
            .unwrap_or_default();
        let target_lang = self.settings.default_target_lang.clone();
        let context = crate::audio_panel::AudioContext {
            translation,
            target_lang,
            tts_cache_dir: crate::settings::config_dir().join("tts"),
            piper_binary: self.settings.piper_binary.clone(),
            piper_model: self.settings.piper_model.clone(),
            espeak_binary: self.settings.espeak_binary.clone(),
            espeak_voice: if self.settings.espeak_voice.trim().is_empty() {
                self.settings.default_target_lang.clone()
            } else {
                self.settings.espeak_voice.clone()
            },
            espeak_speed: self.settings.espeak_speed,
            tts_engine: self.settings.tts_engine_type.clone(),
        };

        // the engine must be borrowed mutably outside the panel UI borrow
        let mut engine = self.audio_engine.lock().unwrap();
        let slots = self.audio_slots.clone();

        let mut resolve = false;
        let mut load = false;
        let mut speak = false;
        let mut stop = false;
        let mut set_dir: Option<PathBuf> = None;
        let mut open = self.audio.open;

        egui::Window::new("Audio preview")
            .open(&mut open)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Compare the original voice clip with a TTS read-out of the \
                         translation: if the synthesized line runs much longer than the \
                         original, the localisation will feel dragged or clipped in game.",
                    )
                    .small()
                    .weak(),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Choose game Data folder…")).clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            set_dir = Some(dir);
                        }
                    }
                    if let Some(dir) = &self.audio.data_dir {
                        ui.label(dir.display().to_string());
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(tr("FormID:"));
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.audio.form_id_text)
                            .hint_text(tr("00082C7A"))
                            .desired_width(110.0),
                    );
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        resolve = true;
                    }
                    if ui.button(tr("Load voice")).clicked() {
                        resolve = true;
                    }
                    if ui
                        .add_enabled(
                            !self.audio.voice_types.is_empty(),
                            egui::Button::new(tr("▶ Original")),
                        )
                        .clicked()
                    {
                        load = true;
                    }
                });
                ui.horizontal(|ui| {
                    let voices = self.audio.voice_types.clone();
                    if !voices.is_empty() {
                        egui::ComboBox::from_id_salt("voice_type")
                            .selected_text(
                                voices
                                    .get(self.audio.selected_voice)
                                    .cloned()
                                    .unwrap_or_default(),
                            )
                            .show_ui(ui, |ui| {
                                for (i, voice) in voices.iter().enumerate() {
                                    ui.selectable_value(&mut self.audio.selected_voice, i, voice);
                                }
                            });
                    }
                    if ui
                        .add_enabled(self.audio.tts_wav.is_some(), egui::Button::new(tr("▶ TTS")))
                        .clicked()
                    {
                        if let Some(path) = self.audio.tts_wav.clone() {
                            if let Err(e) = engine.play(&path) {
                                self.audio.status = Some(format!("✗ {e}"));
                            }
                        }
                    }
                    if ui
                        .add_enabled(
                            context.translation.is_empty(),
                            egui::Button::new(tr("Speak translation")),
                        )
                        .clicked()
                    {
                        speak = true;
                    }
                    if ui.button(tr("■ Stop")).clicked() {
                        stop = true;
                    }
                });

                // timing bars: the original duration is the budget the game gave
                // the line; the TTS bar shows how much of it the translation uses
                ui.add_space(6.0);
                let original_estimate = self
                    .selected
                    .and_then(|i| self.rows.get(i))
                    .map(|r| crate::tts_engine::estimate_duration(&r.source, "en"))
                    .unwrap_or(0.0);
                let ratio = self.audio.timing_ratio(original_estimate);
                if let Some(ratio) = ratio {
                    let colour = if ratio > 1.3 {
                        egui::Color32::from_rgb(220, 90, 90)
                    } else if ratio > 1.1 {
                        egui::Color32::from_rgb(230, 170, 60)
                    } else {
                        egui::Color32::from_rgb(120, 200, 120)
                    };
                    ui.label(format!(
                        "TTS read-out is {:.0}% of the estimated original duration",
                        ratio * 100.0
                    ));
                    let bar = egui::ProgressBar::new(ratio.clamp(0.0, 1.5))
                        .show_percentage()
                        .desired_width(320.0);
                    ui.add(bar);
                    if ratio > 1.3 {
                        ui.colored_label(
                            colour,
                            tr("Much longer than the original — consider a shorter phrasing."),
                        );
                    }
                }
                // who is speaking: the voice-type folder name is the most
                // reliable signal, parsed like the Python speaker panel does
                if let Some(voice) = self.audio.voice_types.get(self.audio.selected_voice) {
                    let speaker = crate::speaker_map::describe_voice_type(voice);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(crate::trfp!("Speaker: {}", speaker.display_name))
                                .strong(),
                        );
                        if !speaker.gender.is_empty() {
                            ui.label(egui::RichText::new(&speaker.gender).small().weak());
                        }
                        if !speaker.faction.is_empty() {
                            ui.label(egui::RichText::new(&speaker.faction).small().weak());
                        }
                    });
                }
                if let Some(status) = &self.audio.status {
                    ui.label(egui::RichText::new(status).small().weak());
                }
            });

        self.audio.open = open;
        if let Some(dir) = set_dir {
            self.audio.data_dir = Some(dir);
            self.audio.request_index(&slots);
        }
        if resolve {
            self.audio.resolve_form_id(&slots);
        }
        if load {
            self.audio.load_original(&slots);
        }
        if speak {
            self.audio.speak_translation(&slots, &context);
        }
        if stop {
            engine.stop();
        }
        self.audio.poll(&slots, &mut engine);
    }

    /// Zen / Focus mode: one string at a time over a dark full-screen surface.
    ///
    /// Navigation mirrors the Python overlay: Prev / Next-untranslated /
    /// Approve&Next (Ctrl+Enter), Escape exits. Edits write straight into the
    /// row so the main table stays in sync.
    fn draw_focus_overlay(&mut self, ctx: &egui::Context) {
        if !self.focus_open {
            return;
        }
        let Some(index) = self.selected else {
            self.focus_open = false;
            return;
        };
        self.focus_row = index;

        let Some(row_source) = self.rows.get(index).map(|r| r.source.clone()) else {
            self.focus_open = false;
            return;
        };
        // the draft loads lazily from the row (empty draft = not yet touched)
        // and is cleared on navigation, so switching rows never carries text

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(0x0d, 0x11, 0x17)))
            .show(ctx, |ui| {
                ui.add_space(24.0);
                ui.with_layout(
                    egui::Layout::top_down_justified(egui::Align::Center),
                    |ui| {
                        ui.set_max_width(ui.available_width() - 80.0);
                        ui.label(
                            egui::RichText::new(format!("{} / {}", index + 1, self.rows.len()))
                                .small()
                                .color(egui::Color32::GRAY),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(&row_source)
                                .size(17.0)
                                .color(egui::Color32::from_rgb(0xc9, 0xd1, 0xd9)),
                        );
                        ui.add_space(16.0);
                        let edit = ui.add(
                            egui::TextEdit::multiline(&mut self.focus_draft)
                                .desired_rows(6)
                                .font(egui::TextStyle::Body)
                                .desired_width(f32::INFINITY)
                                .code_editor(),
                        );
                        if edit.changed() {
                            if let Some(row) = self.rows.get_mut(index) {
                                row.translation = self.focus_draft.clone();
                                row.status = if self.focus_draft.trim().is_empty() {
                                    RowStatus::Pending
                                } else {
                                    RowStatus::Translated
                                };
                            }
                        }
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            if ui.button(tr("◀ Prev")).clicked() && index > 0 {
                                self.selected = Some(index - 1);
                                self.focus_draft.clear();
                            }
                            if ui.button(tr("Next untranslated (F7)")).clicked() {
                                self.focus_next_untranslated();
                            }
                            if ui.button(tr("Approve & Next (Ctrl+Enter)")).clicked() {
                                self.approve_current();
                                self.focus_next_untranslated();
                            }
                            if ui.button(tr("Exit (Esc)")).clicked() {
                                self.focus_open = false;
                            }
                        });
                    },
                );
            });

        // overlay keyboard shortcuts
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) {
                self.focus_open = false;
            }
            if i.key_pressed(egui::Key::Enter) && i.modifiers.ctrl {
                self.approve_current();
                self.focus_next_untranslated();
            }
            if i.key_pressed(egui::Key::F7) && i.modifiers.shift {
                // previous string
                if self.focus_row > 0 {
                    self.selected = Some(self.focus_row - 1);
                    self.focus_draft.clear();
                }
            }
        });
    }

    /// Move to the next untranslated row while focus mode is open, clearing the
    /// draft so the new row's translation is loaded.
    fn focus_next_untranslated(&mut self) {
        let start = self.selected.map(|s| s + 1).unwrap_or(0);
        for offset in 0..self.rows.len() {
            let idx = (start + offset) % self.rows.len().max(1);
            if self.rows.get(idx).is_some_and(|r| r.translation.is_empty()) {
                self.selected = Some(idx);
                self.focus_draft.clear();
                return;
            }
        }
        self.status_message = "No untranslated rows left.".into();
    }

    /// Ctrl+K command palette: type to filter, Enter runs, Escape closes.
    fn draw_command_palette(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            return;
        }
        let entries = crate::command_palette::search(&self.palette_query);
        let mut run_id: Option<String> = None;
        let mut close = false;

        egui::Window::new("Command palette")
            .open(&mut self.palette_open)
            .collapsible(false)
            .resizable(false)
            .default_width(660.0)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 40.0])
            .show(ctx, |ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.palette_query)
                        .hint_text(tr("Type a command…"))
                        .desired_width(620.0),
                );
                response.request_focus();
                ui.add_space(4.0);

                // keyboard navigation while the palette is open
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                    self.palette_selected =
                        (self.palette_selected + 1).min(entries.len().saturating_sub(1));
                }
                if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                    self.palette_selected = self.palette_selected.saturating_sub(1);
                }
                if ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && self.palette_selected < entries.len()
                {
                    run_id = Some(entries[self.palette_selected].id.to_string());
                }

                egui::ScrollArea::vertical()
                    .max_height(380.0)
                    .show(ui, |ui| {
                        if entries.is_empty() {
                            ui.weak("No matching command");
                        }
                        for (i, entry) in entries.iter().enumerate() {
                            let label = format!("{}  ·  {}", entry.name, entry.category);
                            let shortcut = if entry.shortcut.is_empty() {
                                String::new()
                            } else {
                                format!("  {}", entry.shortcut)
                            };
                            let selected = i == self.palette_selected;
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(crate::trf!("{label}{shortcut}", label = label, shortcut = shortcut))
                                            .monospace(),
                                    )
                                    .fill(if selected {
                                        egui::Color32::from_rgb(70, 90, 140)
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .min_size(egui::vec2(620.0, 22.0)),
                                )
                                .clicked()
                            {
                                run_id = Some(entry.id.to_string());
                            }
                            if selected {
                                ui.scroll_to_cursor(Some(egui::Align::Center));
                            }
                        }
                    });
            });
        let _ = &entries;

        if close {
            self.palette_open = false;
        }
        if let Some(id) = run_id {
            self.palette_open = false;
            self.run_palette_action(&id);
        }
    }

    /// Run a palette command. The ids match `command_palette::all_actions`.
    fn run_palette_action(&mut self, id: &str) {
        match id {
            "open" => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        "Bethesda files",
                        &[
                            "strings",
                            "dlstrings",
                            "ilstrings",
                            "esp",
                            "esm",
                            "esl",
                            "txt",
                        ],
                    )
                    .set_directory(&self.settings.last_open_dir)
                    .pick_file()
                {
                    if let Err(e) = self.open_file(&path) {
                        self.status_message = crate::trf!("Open failed: {e}", e = e);
                    }
                }
            }
            "save" => {
                if let Err(e) = self.save_file(None) {
                    self.status_message = crate::trf!("Save failed: {e}", e = e);
                }
            }
            "save_as" => {
                if let Some(path) = rfd::FileDialog::new().save_file() {
                    if let Err(e) = self.save_file(Some(&path)) {
                        self.status_message = crate::trf!("Save failed: {e}", e = e);
                    }
                }
            }
            "translate_all" => self.start_translation(false),
            "translate_selected" => self.start_translation(true),
            "cancel_batch" => self.cancel_batch(),
            "quality_check" => self.run_quality_check(),
            "auto_fix" => self.run_auto_fix(),
            "consistency" => {
                let rows: Vec<(String, String, String)> = self
                    .rows
                    .iter()
                    .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
                    .collect();
                self.consistency_groups = crate::quality::find_inconsistencies(&rows, 300, 2, 500);
                self.status_message = format!(
                    "{} inconsistent source string(s)",
                    self.consistency_groups.len()
                );
                self.show_consistency = true;
            }
            "gender_check" => self.run_gender_check(),
            "next_untranslated" => {
                let start = self.selected.map(|s| s + 1).unwrap_or(0);
                for offset in 0..self.rows.len() {
                    let idx = (start + offset) % self.rows.len().max(1);
                    if self.rows.get(idx).is_some_and(|r| r.translation.is_empty()) {
                        self.selected = Some(idx);
                        break;
                    }
                }
            }
            "advanced_search" => {
                self.palette_open = false;
                self.search.open = true;
                self.search.stale = true;
            }
            "tools" => self.tools_state.open = true,
            "batch_folder" => {
                self.tools_state.open = true;
                self.tools_state.tab = crate::tools_window::ToolsTab::BatchFolder;
            }
            "dialogue_tree" => {
                self.tools_state.open = true;
                self.tools_state.tab = crate::tools_window::ToolsTab::DialogueTree;
            }
            "glossary" => self.show_glossary = true,
            "quick_add_term" => self.show_quick_add_term = true,
            "lore" => self.show_lore = true,
            "sessions" => self.show_sessions = true,
            "macros" => self.show_macros = true,
            "diff" => self.show_diff = true,
            "tm_browser" => self.show_tm_browser = true,
            "nexus_browser" => self.nexus_browser.open = true,
            "settings" => {
                self.settings_state.reload_from_installed();
                self.settings_state.open = true;
            }
            "chat" => self.show_chat = true,
            "detached" => self.detached_open = true,
            "preview" => {
                if self.selected.is_some() {
                    self.show_preview = true;
                } else {
                    self.status_message = "Select a row first.".into();
                }
            }
            "focus" => {
                if self.selected.is_some() {
                    self.focus_open = true;
                    self.focus_draft.clear();
                } else {
                    self.status_message = "Select a row first.".into();
                }
            }
            "check_updates" => {
                self.status_message = self.run_update_check();
            }
            "theme_editor" => {
                self.palette_open = false;
                self.show_theme_editor = true;
            }
            "prompt_editor" => {
                self.palette_open = false;
                self.open_prompt_editor();
            }
            "glossary_suggest" => {
                self.palette_open = false;
                self.show_glossary_suggest = true;
            }
            "protected_terms" => {
                self.palette_open = false;
                self.load_protected_terms();
                self.show_protected_terms = true;
            }
            "speaker_panel" => {
                self.palette_open = false;
                self.show_speaker = true;
            }
            "whats_this" => {
                self.palette_open = false;
                self.show_whats_this = true;
            }
            "theme" => {
                // Cycle through built-ins *and* saved custom themes.
                let names = self.theme_names();
                let current = names
                    .iter()
                    .position(|n| n == &self.settings.theme)
                    .unwrap_or(0);
                let next = (current + 1) % names.len().max(1);
                self.settings.theme = names.get(next).cloned().unwrap_or_else(|| "Slate".into());
                let _ = self.settings.save_settings();
            }
            other => self.status_message = crate::trf!("Unknown command: {other}", other = other),
        }
    }

    /// Run a NexusMods SSO sign-in in the background.
    ///
    /// The browser URL is opened with `xdg-open` the moment the WebSocket is
    /// live; the key lands in the settings (obfuscated on save) and the
    /// reusable connection token is kept so the next sign-in can skip the
    /// browser while the grant is valid.
    fn poll_sso_request(&mut self) {
        if !self.settings_state.sso_request {
            return;
        }
        self.settings_state.sso_request = false;
        let slug = if self.settings.nexusmods_sso_slug.trim().is_empty() {
            crate::nexusmods_sso::application_slug()
        } else {
            self.settings.nexusmods_sso_slug.trim().to_string()
        };
        let token = {
            let t = self.settings.nexusmods_sso_token.clone();
            (!t.is_empty()).then_some(t)
        };

        // the URL callback runs on the SSO thread and must not touch the UI;
        // it parks the URL in a slot and opens the browser itself
        let url_slot = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let slot_for_cb = url_slot.clone();

        let result_slot: std::sync::Arc<std::sync::Mutex<Option<Result<(), String>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let slot_for_thread = result_slot.clone();
        let status_holder = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let status_for_thread = status_holder.clone();

        std::thread::spawn(move || {
            let outcome = crate::nexusmods_sso::request_api_key(
                &|url| {
                    if let Ok(mut slot) = slot_for_cb.lock() {
                        *slot = Some(url.to_string());
                    }
                    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
                },
                &slug,
                token.as_deref(),
                std::time::Duration::from_secs(180),
                None,
            );
            match outcome {
                Ok(result) => {
                    if let Ok(mut log) = status_for_thread.lock() {
                        log.push(format!("SSO_RESULT:{}", result.api_key));
                        log.push(format!("SSO_TOKEN:{}", result.connection_token));
                    }
                }
                Err(e) => {
                    let text = match e {
                        crate::nexusmods_sso::SsoError::Timeout(m) => m,
                        crate::nexusmods_sso::SsoError::Connection(m) => m,
                        crate::nexusmods_sso::SsoError::Cancelled => "SSO cancelled".into(),
                    };
                    if let Ok(mut log) = status_for_thread.lock() {
                        log.push(format!("SSO_ERROR:{text}"));
                    }
                }
            }
            if let Ok(mut guard) = slot_for_thread.lock() {
                *guard = Some(Ok(())); // flow finished; details are in the log
            }
        });

        // park the handles where update() can read them
        self.sso_url_slot = Some(url_slot);
        self.sso_result_slot = Some(result_slot);
        self.sso_log_slot = Some(status_holder);
    }

    /// Pick up the update-check result into the status bar.
    fn poll_update_check(&mut self) {
        let Some(slot) = &self.update_result else {
            return;
        };
        let finished = slot.lock().map(|g| g.is_some()).unwrap_or(false);
        if !finished {
            return;
        }
        if let Ok(mut guard) = slot.lock() {
            if let Some(Ok(outcome)) = guard.take() {
                self.status_message = match outcome {
                    Some((tag, changelog)) => {
                        self.update_tag = tag.clone();
                        self.update_changelog = changelog;
                        self.show_update = true;
                        crate::trf!("Update available: v{tag}", tag = tag)
                    }
                    None => "You are up to date.".into(),
                };
            } else {
                self.status_message = "Update check failed (offline?)".into();
            }
        }
        self.update_result = None;
    }

    /// Consume the SSO thread's URL and result slots.
    fn consume_sso_slots(&mut self) {
        if let Some(slot) = &self.sso_url_slot {
            if let Ok(mut guard) = slot.lock() {
                if let Some(url) = guard.take() {
                    self.settings_state.sso_status =
                        Some(crate::trf!("Open this URL to approve: {url}", url = url));
                }
            }
        }
        if let Some(slot) = &self.sso_result_slot {
            let finished = slot.lock().map(|g| g.is_some()).unwrap_or(false);
            if finished {
                if let Some(log_slot) = &self.sso_log_slot {
                    if let Ok(log) = log_slot.lock() {
                        for line in log.iter() {
                            if let Some(key) = line.strip_prefix("SSO_RESULT:") {
                                self.settings.nexusmods_api_key = key.to_string();
                                self.settings_state.sso_status =
                                    Some("Signed in — API key stored.".into());
                            } else if let Some(token) = line.strip_prefix("SSO_TOKEN:") {
                                self.settings.nexusmods_sso_token = token.to_string();
                            } else if let Some(error) = line.strip_prefix("SSO_ERROR:") {
                                self.settings_state.sso_status = Some(crate::trf!("✗ {error}", error = error));
                            }
                        }
                    }
                }
                let _ = self.settings.save_settings();
                self.sso_url_slot = None;
                self.sso_result_slot = None;
                self.sso_log_slot = None;
            }
        }
    }

    /// Pick up batch-folder job progress into the tools window.
    fn poll_batch_folder(&mut self) {
        let Some(job) = self.batch_folder_job.clone() else {
            return;
        };
        let lines = job.log_lines();
        if lines != self.tools_state.batch.log {
            self.tools_state.batch.log = lines;
        }
        if let Some(summary) = job.summary() {
            self.tools_state.batch.summary = Some(summary);
            self.tools_state.batch.running = false;
            self.batch_folder_job = None;
        }
    }

    /// Pick up the GPU monitor thread's latest reading (hidden until one lands).
    pub fn poll_gpu(&mut self) {
        let Some(slot) = &self.gpu_slot else { return };
        if let Ok(mut guard) = slot.lock() {
            if let Some(label) = guard.take() {
                self.gpu_label = label;
            }
        }
    }

    /// Pick up a finished chat reply.
    pub fn poll_chat(&mut self) {
        let Some(slot) = &self.chat_pending else {
            return;
        };
        let finished = {
            let guard = slot.lock().unwrap();
            guard.clone()
        };
        let Some(result) = finished else { return };
        self.chat_pending = None;
        match result {
            Ok(reply) => {
                self.chat_history
                    .push(crate::chat::ChatMessage::assistant(&reply));
            }
            Err(e) => {
                self.chat_history
                    .push(crate::chat::ChatMessage::assistant(&crate::trf!("(request failed: {e})", e = e)));
            }
        }
    }

    /// Lore library: paste/import articles, browse what is indexed.
    fn draw_lore_window(&mut self, ctx: &egui::Context) {
        if !self.show_lore {
            return;
        }
        let Some(lore) = self.lore.clone() else {
            return;
        };
        let mut open = self.show_lore;
        let mut save_needed = false;
        egui::Window::new("Lore Library")
            .open(&mut open)
            .default_width(760.0)
            .default_height(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                let (count, sources) = {
                    let rag = lore.lock().unwrap();
                    (rag.db.article_count(), rag.db.sources())
                };
                ui.horizontal(|ui| {
                    ui.label(crate::trf!("{count} article(s)", count = count));
                    for (source, n) in &sources {
                        ui.label(
                            egui::RichText::new(crate::trf!("· {source}: {n}", source = source, n = n))
                                .small()
                                .weak(),
                        );
                    }
                });
                ui.separator();
                ui.label(
                    egui::RichText::new(
                        "Relevant articles are injected into the user turn as \
                         \"Lore context: …\" so per-string variation never breaks prompt caching.",
                    )
                    .small()
                    .weak(),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.lore_import_title)
                            .hint_text(tr("Title"))
                            .desired_width(220.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.lore_import_source)
                            .hint_text(tr("Source (uesp / wiki / manual)"))
                            .desired_width(200.0),
                    );
                });
                ui.add(
                    egui::TextEdit::multiline(&mut self.lore_import_body)
                        .hint_text(tr("Article text (markup is stripped on insert)"))
                        .desired_rows(6)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal(|ui| {
                    let can_add = !self.lore_import_title.trim().is_empty()
                        && !self.lore_import_body.trim().is_empty();
                    if ui
                        .add_enabled(can_add, egui::Button::new(tr("Add article")))
                        .clicked()
                    {
                        let mut rag = lore.lock().unwrap();
                        rag.db.upsert(crate::lore::LoreArticle {
                            title: self.lore_import_title.trim().to_string(),
                            content: self.lore_import_body.clone(),
                            source: if self.lore_import_source.trim().is_empty() {
                                "manual".to_string()
                            } else {
                                self.lore_import_source.trim().to_string()
                            },
                            tags: String::new(),
                        });
                        save_needed = true;
                        self.lore_import_title.clear();
                        self.lore_import_body.clear();
                        self.status_message = "Lore article added".into();
                    }
                    if ui.button(tr("Import .txt folder…")).clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            let mut added = 0usize;
                            if let Ok(entries) = std::fs::read_dir(&dir) {
                                let mut rag = lore.lock().unwrap();
                                for entry in entries.flatten() {
                                    let path = entry.path();
                                    if path.extension().and_then(|e| e.to_str()) != Some("txt") {
                                        continue;
                                    }
                                    let Ok(body) = std::fs::read_to_string(&path) else {
                                        continue;
                                    };
                                    let title = path
                                        .file_stem()
                                        .map(|s| s.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    rag.db.upsert(crate::lore::LoreArticle {
                                        title,
                                        content: body,
                                        source: "import".into(),
                                        tags: String::new(),
                                    });
                                    added += 1;
                                }
                            }
                            save_needed = true;
                            self.status_message = crate::trf!("Imported {added} lore file(s)", added = added);
                        }
                    }
                    if ui.button(tr("Clear library")).clicked() {
                        lore.lock().unwrap().db.delete_all();
                        save_needed = true;
                        self.status_message = "Lore library cleared".into();
                    }
                });
                ui.separator();
                let titles: Vec<String> = {
                    let rag = lore.lock().unwrap();
                    rag.db
                        .list_articles(500)
                        .iter()
                        .map(|a| format!("{}  [{}]", a.title, a.source))
                        .collect()
                };
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        if titles.is_empty() {
                            ui.label(tr("No lore articles yet."));
                        }
                        for title in titles {
                            ui.label(title);
                        }
                    });
            });
        self.show_lore = open;
        if save_needed {
            if let Some(lore) = &self.lore {
                let _ = lore.lock().unwrap().db.save();
            }
        }
    }

    /// Macro editor/runner.
    fn draw_macro_window(&mut self, ctx: &egui::Context) {
        if !self.show_macros {
            return;
        }
        use crate::macro_recorder::{MacroField, MacroRow, MacroStatus, MacroStep};
        let mut open = self.show_macros;
        let mut run = false;
        let mut dry_run = false;
        let mut clear = false;
        egui::Window::new("Macros")
            .open(&mut open)
            .default_width(720.0)
            .default_height(440.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "A macro is a saved sequence of regex replacements and status changes, \
                         replayed over every visible row at once.",
                    )
                    .small()
                    .weak(),
                );
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.macro_pattern)
                            .hint_text(tr("Pattern (regex)"))
                            .desired_width(180.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.macro_replacement)
                            .hint_text(tr("Replacement"))
                            .desired_width(180.0),
                    );
                    ui.checkbox(&mut self.macro_ignore_case, tr("Ignore case"));
                    ui.checkbox(&mut self.macro_field_source, tr("Source field"));
                    if ui.button(tr("Add replace step")).clicked() && !self.macro_pattern.is_empty() {
                        self.macro_recorder.push(MacroStep::regex_replace(
                            &self.macro_pattern,
                            &self.macro_replacement,
                            if self.macro_field_source {
                                MacroField::Source
                            } else {
                                MacroField::Translated
                            },
                            self.macro_ignore_case,
                        ));
                        self.macro_pattern.clear();
                        self.macro_replacement.clear();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(tr("+ Set status: translated")).clicked() {
                        self.macro_recorder.push(MacroStep::SetStatus {
                            status: MacroStatus::Translated,
                        });
                    }
                    if ui.button(tr("+ Set status: approved")).clicked() {
                        self.macro_recorder.push(MacroStep::SetStatus {
                            status: MacroStatus::Approved,
                        });
                    }
                    if ui.button(tr("+ Set status: pending")).clicked() {
                        self.macro_recorder.push(MacroStep::SetStatus {
                            status: MacroStatus::Pending,
                        });
                    }
                    if ui.button(tr("Clear steps")).clicked() {
                        clear = true;
                    }
                });
                ui.separator();

                if self.macro_recorder.steps().is_empty() {
                    ui.label(tr("No steps yet."));
                } else {
                    for (i, step) in self.macro_recorder.steps().iter().enumerate() {
                        ui.label(format!("{}. {}", i + 1, step.description()));
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let has_steps = !self.macro_recorder.steps().is_empty();
                    if ui
                        .add_enabled(has_steps, egui::Button::new(tr("Dry run (count matches)")))
                        .clicked()
                    {
                        dry_run = true;
                    }
                    if ui
                        .add_enabled(has_steps, egui::Button::new(tr("Run on visible rows")))
                        .clicked()
                    {
                        run = true;
                    }
                    if ui.button(tr("Save macro…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("macro.json")
                            .save_file()
                        {
                            let json = self.macro_recorder.to_json();
                            self.status_message = match std::fs::write(&path, json) {
                                Ok(()) => crate::trfp!("Macro saved to {}", path.display()),
                                Err(e) => crate::trf!("Macro save failed: {e}", e = e),
                            };
                        }
                    }
                    if ui.button(tr("Load macro…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Macro", &["json"])
                            .pick_file()
                        {
                            match std::fs::read_to_string(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|t| crate::macro_recorder::MacroRecorder::from_json(&t))
                            {
                                Ok(loaded) => {
                                    self.macro_recorder = loaded;
                                    self.status_message = crate::trfp!("Loaded {} macro step(s)", self.macro_recorder.steps().len());
                                }
                                Err(e) => self.status_message = crate::trf!("Macro load failed: {e}", e = e),
                            }
                        }
                    }
                });
            });
        self.show_macros = open;
        if clear {
            self.macro_recorder.clear();
        }

        // Rows the macro runs over: whatever the filter currently shows.
        if run || dry_run {
            let visible = if self.rows.is_empty() {
                Vec::new()
            } else {
                self.visible_row_indices()
            };
            if dry_run {
                let probe: Vec<MacroRow> = self
                    .rows
                    .iter()
                    .map(|r| MacroRow {
                        source: r.source.clone(),
                        translation: r.translation.clone(),
                        status: match r.status {
                            RowStatus::Pending => MacroStatus::Pending,
                            RowStatus::Translated => MacroStatus::Translated,
                            RowStatus::Approved => MacroStatus::Approved,
                        },
                    })
                    .collect();
                let count = self.macro_recorder.count_matches(&probe, &visible);
                self.status_message = crate::trf!("Macro would modify {count} row(s)", count = count);
            } else {
                let mut modified = 0usize;
                for index in &visible {
                    if let Some(row) = self.rows.get_mut(*index) {
                        let mut probe = MacroRow {
                            source: row.source.clone(),
                            translation: row.translation.clone(),
                            status: match row.status {
                                RowStatus::Pending => MacroStatus::Pending,
                                RowStatus::Translated => MacroStatus::Translated,
                                RowStatus::Approved => MacroStatus::Approved,
                            },
                        };
                        if self.macro_recorder.apply_to_row(&mut probe) {
                            row.source = probe.source;
                            row.translation = probe.translation;
                            row.status = match probe.status {
                                MacroStatus::Pending => RowStatus::Pending,
                                MacroStatus::Translated => RowStatus::Translated,
                                MacroStatus::Approved => RowStatus::Approved,
                            };
                            modified += 1;
                        }
                    }
                }
                self.status_message = crate::trf!("Macro modified {modified} row(s)", modified = modified);
            }
        }
    }

    /// Pre-translation analysis: hardest pending strings first.
    fn draw_estimator_window(&mut self, ctx: &egui::Context) {
        if !self.show_estimator {
            return;
        }
        let mut open = self.show_estimator;
        let mut jump: Option<usize> = None;
        egui::Window::new("Pre-translation Analysis")
            .open(&mut open)
            .default_width(860.0)
            .default_height(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Complexity is scored from the source alone — before any model call. \
                         Strings are read easiest-first; the weights learn from your edits.",
                    )
                    .small()
                    .weak(),
                );
                ui.separator();
                let mut rows: Vec<(usize, i32, &str, &str, Vec<String>)> = self
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(index, row)| {
                        let report = self.estimator_reports.get(&index)?;
                        Some((
                            index,
                            report.score,
                            row.string_id.as_str(),
                            row.source.as_str(),
                            report.issues.iter().map(|i| i.code.clone()).collect(),
                        ))
                    })
                    .filter(|(index, _, _, _, _)| {
                        self.rows
                            .get(*index)
                            .map(|r| r.translation.is_empty())
                            .unwrap_or(false)
                    })
                    .collect();
                rows.sort_by_key(|(_, score, _, _, _)| *score);

                if rows.is_empty() {
                    ui.label(tr("Nothing pending to analyse."));
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Grid::new("estimator_grid")
                            .num_columns(4)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("Score");
                                ui.strong("ID");
                                ui.strong("Source");
                                ui.strong("Flags");
                                ui.end_row();
                                for (index, score, id, source, flags) in &rows {
                                    let color = if *score >= 80 {
                                        egui::Color32::from_rgb(120, 200, 120)
                                    } else if *score >= 60 {
                                        egui::Color32::from_rgb(220, 175, 80)
                                    } else {
                                        egui::Color32::from_rgb(220, 90, 90)
                                    };
                                    if ui
                                        .add(egui::Button::new(
                                            egui::RichText::new(crate::trf!("{score}", score = score)).color(color),
                                        ))
                                        .clicked()
                                    {
                                        jump = Some(*index);
                                    }
                                    ui.label(*id);
                                    ui.label(truncate(source, 58));
                                    ui.label(egui::RichText::new(flags.join(", ")).small());
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.show_estimator = open;
        if let Some(index) = jump {
            self.selected = Some(index);
            self.show_estimator = false;
        }
    }

    /// Side-by-side / inline diff of the selected row's source and translation.
    fn draw_diff_window(&mut self, ctx: &egui::Context) {
        if !self.show_diff {
            return;
        }
        let Some(index) = self.selected else {
            self.show_diff = false;
            return;
        };
        let Some(row) = self.rows.get(index) else {
            self.show_diff = false;
            return;
        };
        let source = row.source.clone();
        let translation = row.translation.clone();
        let mut open = self.show_diff;
        egui::Window::new("Diff — source vs translation")
            .open(&mut open)
            .default_width(820.0)
            .default_height(420.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::trfp!("ID {}", row.string_id));
                    ui.separator();
                    ui.selectable_value(&mut self.diff_char_mode, false, "Words");
                    ui.selectable_value(&mut self.diff_char_mode, true, "Characters");
                });
                ui.separator();
                let granularity = if self.diff_char_mode {
                    crate::diff_view::Granularity::Char
                } else {
                    crate::diff_view::Granularity::Word
                };
                let ops = crate::diff_view::diff(&source, &translation, granularity);
                ui.horizontal_wrapped(|ui| {
                    for op in &ops {
                        let (text, color) = match op {
                            crate::diff_view::DiffOp::Equal(t) => (t.clone(), egui::Color32::GRAY),
                            crate::diff_view::DiffOp::Delete(t) => {
                                (t.clone(), egui::Color32::from_rgb(220, 90, 90))
                            }
                            crate::diff_view::DiffOp::Insert(t) => {
                                (t.clone(), egui::Color32::from_rgb(120, 200, 120))
                            }
                        };
                        if text.trim().is_empty() && text.contains('\n') {
                            ui.end_row();
                        } else {
                            ui.label(egui::RichText::new(text).color(color).monospace());
                        }
                    }
                });
                ui.separator();
                let (changed_left, changed_right) = crate::diff_view::change_counts(&ops);
                ui.label(
                    egui::RichText::new(crate::trf!("{changed_left} character(s) removed, {changed_right} added", changed_left = changed_left, changed_right = changed_right))
                    .small()
                    .weak(),
                );
            });
        self.show_diff = open;
    }

    /// Quality results: every issue with its row, severity and fix hint.
    fn draw_quality_window(&mut self, ctx: &egui::Context) {
        if !self.show_quality {
            return;
        }
        let mut open = self.show_quality;
        let mut jump: Option<usize> = None;
        egui::Window::new("Quality Results")
            .open(&mut open)
            .default_width(880.0)
            .default_height(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                let total: usize = self.quality_reports.iter().map(|r| r.issues.len()).sum();
                ui.horizontal(|ui| {
                    ui.label(crate::trf!("{total} issue(s) in {arg0} row(s)", total = total, arg0 = self.quality_reports.len()));
                    ui.separator();
                    for sev in ["", "error", "warning", "info"] {
                        ui.selectable_value(
                            &mut self.quality_severity_filter,
                            sev.to_string(),
                            if sev.is_empty() { "All" } else { sev },
                        );
                    }
                    if ui.button(tr("Auto-fix issues")).clicked() {
                        self.run_auto_fix();
                        self.status_message = "Auto-fix applied".into();
                    }
                    if ui.button(tr("Auto-Retranslate Issues")).clicked() {
                        self.run_auto_retranslate();
                    }
                });
                ui.separator();
                if self.quality_reports.is_empty() {
                    ui.label(tr("No issues found."));
                    return;
                }
                let filter = self.quality_severity_filter.clone();
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Grid::new("quality_grid")
                            .num_columns(4)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("ID");
                                ui.strong("Severity");
                                ui.strong("Message");
                                ui.strong("");
                                ui.end_row();
                                for report in &self.quality_reports {
                                    for issue in &report.issues {
                                        if !filter.is_empty() && issue.severity != filter {
                                            continue;
                                        }
                                        ui.label(&report.string_id);
                                        let color = match issue.severity.as_str() {
                                            "error" => egui::Color32::from_rgb(220, 90, 90),
                                            "warning" => egui::Color32::from_rgb(220, 175, 80),
                                            _ => egui::Color32::from_rgb(150, 180, 220),
                                        };
                                        ui.colored_label(color, &issue.severity);
                                        ui.label(format!("{} ({})", issue.message, issue.code));
                                        if ui.small_button("Jump").clicked() {
                                            jump = Some(report.row_index);
                                        }
                                        ui.end_row();
                                    }
                                }
                            });
                    });
            });
        self.show_quality = open;
        if let Some(index) = jump {
            self.selected = Some(index);
            self.show_quality = false;
        }
    }

    /// Consistency window: one source rendered several ways, with a
    /// make-canonical action that rewrites every sibling row.
    fn draw_consistency_window(&mut self, ctx: &egui::Context) {
        if !self.show_consistency {
            return;
        }
        let mut open = self.show_consistency;
        let mut canonical: Option<(usize, String)> = None;
        egui::Window::new("Consistency")
            .open(&mut open)
            .default_width(820.0)
            .default_height(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                if self.consistency_groups.is_empty() {
                    ui.label(tr("No inconsistencies — every repeated source uses one translation."));
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        for (gi, group) in self.consistency_groups.iter().enumerate() {
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(truncate(&group.source, 70)).strong());
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} variant(s), {} row(s)",
                                        group.variant_count(),
                                        group.total_rows()
                                    ))
                                    .small()
                                    .weak(),
                                );
                            });
                            for (variant, row_indices) in &group.variants {
                                ui.horizontal(|ui| {
                                    ui.label(truncate(variant, 60));
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "({} row{})",
                                            row_indices.len(),
                                            if row_indices.len() == 1 { "" } else { "s" }
                                        ))
                                        .small()
                                        .weak(),
                                    );
                                    if ui.small_button("Make canonical").clicked() {
                                        canonical = Some((gi, variant.clone()));
                                    }
                                });
                            }
                        }
                    });
            });
        self.show_consistency = open;

        if let Some((gi, variant)) = canonical {
            if let Some(group) = self.consistency_groups.get(gi) {
                let source = group.source.clone();
                let mut changed = 0usize;
                for row in &mut self.rows {
                    if row.source.trim() == source && row.translation != variant {
                        row.translation = variant.clone();
                        row.status = RowStatus::Translated;
                        changed += 1;
                    }
                }
                self.status_message = crate::trf!("Made \"{arg0}\" canonical for {changed} row(s)", arg0 = truncate(&variant, 40), changed = changed);
                // Recompute so the list reflects the fix.
                let rows: Vec<(String, String, String)> = self
                    .rows
                    .iter()
                    .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
                    .collect();
                self.consistency_groups = crate::quality::find_inconsistencies(&rows, 300, 2, 500);
            }
        }
    }

    /// Translation-memory browser: searchable read-only table.
    /// Draw the NexusMods browser and consume any finished download.
    fn draw_nexus_browser(&mut self, ctx: &egui::Context) {
        if let Some(outcome) = self.nexus_browser.download_finished.take() {
            crate::nexusmods_browser::NexusBrowser::finish_download(self, outcome);
        }
        self.nexus_browser.draw(ctx);
    }

    fn draw_tm_browser(&mut self, ctx: &egui::Context) {
        if !self.show_tm_browser {
            return;
        }
        let mut open = self.show_tm_browser;
        egui::Window::new("Translation Memory")
            .open(&mut open)
            .default_width(720.0)
            .default_height(480.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{} entries", self.tm.len()));
                    ui.separator();
                    ui.label(tr("🔍"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.tm_filter)
                            .hint_text(tr("Filter ID, source or translation…"))
                            .desired_width(ui.available_width() - 8.0),
                    );
                });
                ui.separator();
                let filter = self.tm_filter.to_lowercase();
                let entries: Vec<(String, String, String)> = self
                    .tm
                    .entries()
                    .into_iter()
                    .filter(|(id, src, tgt)| {
                        filter.is_empty()
                            || id.to_lowercase().contains(&filter)
                            || src.to_lowercase().contains(&filter)
                            || tgt.to_lowercase().contains(&filter)
                    })
                    .take(2000)
                    .collect();
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Grid::new("tm_grid")
                            .num_columns(3)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("ID");
                                ui.strong("Source");
                                ui.strong("Translation");
                                ui.end_row();
                                for (id, src, tgt) in &entries {
                                    ui.label(id);
                                    ui.label(truncate(src, 44));
                                    ui.label(truncate(tgt, 44));
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.show_tm_browser = open;
    }

    /// Glossary editor: search, add, edit, delete, import/export, save.
    fn draw_glossary_window(&mut self, ctx: &egui::Context) {
        if !self.show_glossary {
            return;
        }
        let Some(glossary) = self.glossary.clone() else {
            return;
        };
        let mut open = self.show_glossary;
        let mut close_requested = false;
        egui::Window::new("Glossary")
            .open(&mut open)
            .default_width(760.0)
            .default_height(520.0)
            .resizable(true)
            .show(ctx, |ui| {
                // Scope indicator
                let (global_len, project_label) = {
                    let g = glossary.lock().unwrap();
                    (
                        g.global_glossary.len(),
                        g.project_glossary.as_ref().map(|p| p.label.clone()),
                    )
                };
                ui.horizontal(|ui| {
                    ui.label(crate::trf!("Global: {global_len} terms", global_len = global_len));
                    if let Some(label) = &project_label {
                        ui.separator();
                        ui.label(crate::trf!("Project ({label}) loaded", label = label));
                    }
                });
                ui.separator();

                // Search
                ui.horizontal(|ui| {
                    ui.label(tr("🔍"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.glossary_filter)
                            .hint_text(tr("Filter terms…"))
                            .desired_width(ui.available_width() - 8.0),
                    );
                });

                // Add form
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.glossary_new_source)
                            .hint_text(tr("Source term"))
                            .desired_width(180.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.glossary_new_target)
                            .hint_text(tr("Target term"))
                            .desired_width(180.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.glossary_new_category)
                            .hint_text(tr("Category"))
                            .desired_width(120.0),
                    );
                    if ui.button(tr("Add")).clicked() && !self.glossary_new_source.trim().is_empty() {
                        let mut entry = crate::glossary::GlossaryEntry::new(
                            self.glossary_new_source.trim(),
                            self.glossary_new_target.trim(),
                        );
                        entry.category = self.glossary_new_category.trim().to_string();
                        glossary.lock().unwrap().global_glossary.add_entry(entry);
                        self.glossary_new_source.clear();
                        self.glossary_new_target.clear();
                        self.status_message = "Glossary term added".into();
                    }
                });
                ui.separator();

                // Entry table
                let hits: Vec<(String, String, String, String)> = {
                    let g = glossary.lock().unwrap();
                    g.global_glossary
                        .search(&self.glossary_filter)
                        .iter()
                        .map(|e| {
                            (
                                e.id.clone(),
                                e.source_term.clone(),
                                e.target_term.clone(),
                                e.category.clone(),
                            )
                        })
                        .collect()
                };
                let mut to_delete: Option<String> = None;
                egui::ScrollArea::vertical()
                    .max_height(ui.available_height() - 80.0)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Grid::new("glossary_grid")
                            .num_columns(4)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("Source");
                                ui.strong("Target");
                                ui.strong("Category");
                                ui.strong("");
                                ui.end_row();
                                for (id, source, target, category) in &hits {
                                    ui.label(source);
                                    ui.label(target);
                                    ui.label(category);
                                    if ui.small_button("🗑").clicked() {
                                        to_delete = Some(id.clone());
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                if let Some(id) = to_delete {
                    glossary.lock().unwrap().global_glossary.remove_entry(&id);
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr("Import CSV…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("CSV", &["csv"])
                            .pick_file()
                        {
                            let result = glossary.lock().unwrap().global_glossary.import_csv(&path);
                            self.status_message = match result {
                                Ok(n) => crate::trf!("Imported {n} glossary term(s)", n = n),
                                Err(e) => crate::trf!("CSV import failed: {e}", e = e),
                            };
                        }
                    }
                    if ui.button(tr("Import TBX…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("TBX", &["tbx", "xml"])
                            .pick_file()
                        {
                            let result = glossary.lock().unwrap().global_glossary.import_tbx(&path);
                            self.status_message = match result {
                                Ok(n) => crate::trf!("Imported {n} glossary term(s)", n = n),
                                Err(e) => crate::trf!("TBX import failed: {e}", e = e),
                            };
                        }
                    }
                    if ui.button(tr("Export CSV…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("glossary.csv")
                            .save_file()
                        {
                            let result = glossary.lock().unwrap().global_glossary.export_csv(&path);
                            self.status_message = match result {
                                Ok(()) => crate::trfp!("Exported to {}", path.display()),
                                Err(e) => crate::trf!("CSV export failed: {e}", e = e),
                            };
                        }
                    }
                    if ui.button(tr("Export TBX…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("glossary.tbx")
                            .save_file()
                        {
                            let result = glossary.lock().unwrap().global_glossary.export_tbx(&path);
                            self.status_message = match result {
                                Ok(()) => crate::trfp!("Exported to {}", path.display()),
                                Err(e) => crate::trf!("TBX export failed: {e}", e = e),
                            };
                        }
                    }
                    if ui.button(tr("Save Glossary")).clicked() {
                        let result = glossary.lock().unwrap().global_glossary.save_json(None);
                        self.status_message = match result {
                            Ok(()) => "Glossary saved".into(),
                            Err(e) => crate::trf!("Glossary save failed: {e}", e = e),
                        };
                    }
                    if ui.button(tr("Close")).clicked() {
                        close_requested = true;
                    }
                });
            });
        self.show_glossary = open && !close_requested;
    }

    // ── new windows (search, profiles, discovery, companions, help) ─────────

    fn draw_search_window(&mut self, ctx: &egui::Context) {
        let rows: Vec<(String, String, String)> = self
            .rows
            .iter()
            .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
            .collect();
        match crate::search_window::draw(ctx, &mut self.search, &rows) {
            Some(crate::search_window::SearchAction::Jump(index)) => {
                self.selected = Some(index);
            }
            Some(crate::search_window::SearchAction::Replace(pairs)) => {
                let mut changed = 0usize;
                for (index, text) in pairs {
                    if let Some(row) = self.rows.get_mut(index) {
                        row.translation = text;
                        row.status = RowStatus::Translated;
                        changed += 1;
                    }
                }
                self.status_message = crate::trf!("Replaced in {changed} row(s)", changed = changed);
            }
            None => {}
        }
    }

    fn draw_profiles_window(&mut self, ctx: &egui::Context) {
        if !self.show_profiles {
            return;
        }
        let mut open = self.show_profiles;
        let ids: Vec<String> = self
            .profiles
            .all()
            .iter()
            .map(|p| p.profile_id.clone())
            .collect();
        if self.profile_selected >= ids.len() {
            self.profile_selected = 0;
        }
        let mut assign_requested = false;
        egui::Window::new("Character Profiles")
            .open(&mut open)
            .default_width(760.0)
            .default_height(540.0)
            .resizable(true)
            .show(ctx, |ui| {
                // Assign the selected profile to the current row.
                ui.horizontal(|ui| {
                    ui.label(tr("Assign to selected row:"));
                    let current = ids.get(self.profile_selected).cloned().unwrap_or_default();
                    egui::ComboBox::from_id_salt("profile_assign")
                        .selected_text(current.clone())
                        .show_ui(ui, |ui| {
                            for id in &ids {
                                if ui
                                    .selectable_label(self.profile_selected == ids.iter().position(|x| x == id).unwrap_or(0), id)
                                    .clicked()
                                {
                                    self.profile_selected = ids.iter().position(|x| x == id).unwrap_or(0);
                                }
                            }
                        });
                    if ui.button(tr("Assign")).clicked() {
                        assign_requested = true;
                    }
                    if ui.button(tr("Clear")).clicked() {
                        if let Some(index) = self.selected {
                            if let Some(id) = self
                                .rows
                                .get(index)
                                .and_then(|r| u32::from_str_radix(r.string_id.trim(), 16).ok())
                            {
                                self.assignments.set(id, None);
                                self.assignments.save();
                                self.status_message = "Character profile cleared".into();
                            }
                        }
                    }
                });
                ui.separator();

                let profiles: Vec<crate::profiles::CharacterProfile> =
                    self.profiles.all().into_iter().cloned().collect();
                ui.horizontal(|ui| {
                    // Left: list
                    ui.vertical(|ui| {
                        ui.set_min_width(230.0);
                        ui.label(egui::RichText::new(tr("Profiles")).strong());
                        egui::ScrollArea::vertical()
                            .max_height(380.0)
                            .show(ui, |ui| {
                                for (i, p) in profiles.iter().enumerate() {
                                    let badge = if p.is_builtin { "⚫" } else { "●" };
                                    if ui
                                        .selectable_label(
                                            self.profile_selected == i,
                                            crate::trf!("{badge} {arg0}", badge = badge, arg0 = p.name),
                                        )
                                        .clicked()
                                    {
                                        self.profile_selected = i;
                                        self.profile_name_edit = p.name.clone();
                                        self.profile_formality = p.formality.clone();
                                        self.profile_contractions = p.allow_contractions;
                                        self.profile_temperature = p.temperature.unwrap_or(0.0);
                                        self.profile_addendum = p.system_addendum.clone();
                                    }
                                }
                            });
                        ui.horizontal(|ui| {
                            if ui.small_button("＋ Add").clicked() {
                                let p = self.profiles.new_profile();
                                self.profile_selected = ids.len();
                                self.profile_name_edit = p.name.clone();
                                self.profile_formality = p.formality.clone();
                                self.profile_contractions = p.allow_contractions;
                                self.profile_temperature = 0.0;
                                self.profile_addendum = p.system_addendum.clone();
                                self.profiles.upsert(p);
                            }
                            if ui.small_button("⊞ Duplicate").clicked() {
                                if let Some(id) = ids.get(self.profile_selected) {
                                    let _ = self.profiles.duplicate(id);
                                }
                            }
                            if ui.small_button("✕ Delete").clicked() {
                                if let Some(id) = ids.get(self.profile_selected) {
                                    if !self.profiles.delete(id) {
                                        self.status_message =
                                            "Built-in profiles cannot be deleted".into();
                                    }
                                }
                            }
                        });
                    });
                    ui.separator();
                    // Right: edit form
                    ui.vertical(|ui| {
                        ui.set_min_width(440.0);
                        let builtin = ids
                            .get(self.profile_selected)
                            .and_then(|id| self.profiles.get(id).map(|p| p.is_builtin))
                            .unwrap_or(false);
                        if builtin {
                            ui.label(
                                egui::RichText::new(
                                    "ℹ Built-in profile: name and color are read-only; the addendum is editable.",
                                )
                                .small()
                                .weak(),
                            );
                        }
                        egui::Grid::new("profile_form").num_columns(2).show(ui, |ui| {
                            ui.label(tr("Name:"));
                            ui.add_enabled_ui(!builtin, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.profile_name_edit)
                                        .desired_width(300.0),
                                );
                            });
                            ui.end_row();
                            ui.label(tr("Formality:"));
                            ui.horizontal(|ui| {
                                for option in ["casual", "neutral", "formal"] {
                                    if ui
                                        .selectable_label(self.profile_formality == option, option)
                                        .clicked()
                                    {
                                        self.profile_formality = option.into();
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label(tr("Temperature:"));
                            ui.add(
                                egui::Slider::new(&mut self.profile_temperature, 0.0..=1.0)
                                    .fixed_decimals(2)
                                    .text("0.00 = worker default"),
                            );
                            ui.end_row();
                            ui.label(tr(""));
                            ui.checkbox(&mut self.profile_contractions, tr("Allow contractions"));
                            ui.end_row();
                        });
                        ui.label(tr("System prompt addendum:"));
                        ui.add(
                            egui::TextEdit::multiline(&mut self.profile_addendum)
                                .desired_rows(7)
                                .desired_width(f32::INFINITY),
                        );
                        ui.horizontal(|ui| {
                            if ui.button(tr("⟲ Regenerate from fields")).clicked() {
                                let tmp = crate::profiles::CharacterProfile {
                                    name: self.profile_name_edit.clone(),
                                    formality: self.profile_formality.clone(),
                                    allow_contractions: self.profile_contractions,
                                    ..Default::default()
                                };
                                self.profile_addendum = tmp.generate_addendum();
                            }
                            if ui.button(tr("Save changes")).clicked() {
                                if let Some(id) = ids.get(self.profile_selected) {
                                    let is_builtin = self
                                        .profiles
                                        .get(id)
                                        .map(|p| p.is_builtin)
                                        .unwrap_or(false);
                                    if let Some(p) = self.profiles.get_mut(id) {
                                        if !is_builtin {
                                            p.name = self.profile_name_edit.trim().to_string();
                                        }
                                        p.formality = self.profile_formality.clone();
                                        p.allow_contractions = self.profile_contractions;
                                        p.temperature = if self.profile_temperature > 0.0 {
                                            Some(self.profile_temperature)
                                        } else {
                                            None
                                        };
                                        p.system_addendum = self.profile_addendum.trim().to_string();
                                    }
                                    if let Some(p) = self.profiles.get(id).cloned() {
                                        self.profiles.upsert(p);
                                    }
                                    self.status_message = "Profile saved".into();
                                }
                            }
                        });
                    });
                });
            });
        if assign_requested {
            if let (Some(index), Some(profile_id)) = (self.selected, ids.get(self.profile_selected))
            {
                if let Some(id) = self
                    .rows
                    .get(index)
                    .and_then(|r| u32::from_str_radix(r.string_id.trim(), 16).ok())
                {
                    self.assignments.set(id, Some(profile_id));
                    self.assignments.save();
                    self.status_message = crate::trf!("Assigned {profile_id} to the selected row", profile_id = profile_id);
                }
            }
        }
        self.show_profiles = open;
    }

    fn draw_term_discovery_window(&mut self, ctx: &egui::Context) {
        if !self.show_term_discovery {
            return;
        }
        let mut open = self.show_term_discovery;
        let mut to_protect: Option<String> = None;
        egui::Window::new("Discover Protected Terms")
            .open(&mut open)
            .default_width(640.0)
            .default_height(460.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Candidate proper nouns found mid-sentence. \
                         A term kept unchanged in the translation scores higher.",
                    )
                    .small()
                    .weak(),
                );
                ui.separator();
                if self.discovered_terms.is_empty() {
                    ui.label(tr("No candidates found."));
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        egui::Grid::new("discovered_grid")
                            .num_columns(4)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("Term");
                                ui.strong("Count");
                                ui.strong("Kept");
                                ui.strong("");
                                ui.end_row();
                                for term in &self.discovered_terms {
                                    ui.label(&term.term);
                                    ui.label(term.frequency.to_string());
                                    ui.label(term.cross_matches.to_string());
                                    if ui.small_button("Protect").clicked() {
                                        to_protect = Some(term.term.clone());
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            });
        if let Some(term) = to_protect {
            self.protect_term(&term);
            self.discovered_terms.retain(|t| t.term != term);
        }
        self.show_term_discovery = open;
    }

    /// Add a term to the user protected-terms file (loaded by every batch).
    fn protect_term(&mut self, term: &str) {
        let path = crate::settings::config_dir().join("protected_terms.txt");
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        if !text.ends_with('\n') && !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&crate::trf!("{term},discovered\n", term = term));
        match std::fs::write(&path, text) {
            Ok(()) => self.status_message = crate::trf!("Protected \"{term}\"", term = term),
            Err(e) => self.status_message = crate::trf!("Could not save protected term: {e}", e = e),
        }
    }

    fn draw_companion_window(&mut self, ctx: &egui::Context) {
        if !self.show_companion {
            return;
        }
        let Some(companion) = &self.companion else {
            self.show_companion = false;
            return;
        };
        let mut open = self.show_companion;
        let mut rows: Vec<(String, u32, String, String)> = companion
            .iter_entries()
            .map(|e| (e.ext.clone(), e.string_id, e.text.clone(), e.source.clone()))
            .collect();
        rows.sort_by_key(|(ext, id, _, _)| (ext.clone(), *id));
        let filter = self.companion_filter.to_lowercase();
        egui::Window::new("Companion Strings (read-only)")
            .open(&mut open)
            .default_width(720.0)
            .default_height(480.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{} entries from {} sibling file(s). \
                         Each extension has its own ID space; these are never saved into the open file.",
                        companion.len(),
                        companion.file_count()
                    ))
                    .small()
                    .weak(),
                );
                ui.horizontal(|ui| {
                    ui.label(tr("🔍"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.companion_filter)
                            .hint_text(tr("Filter ID or text…"))
                            .desired_width(ui.available_width() - 8.0),
                    );
                });
                ui.separator();
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    egui::Grid::new("companion_grid")
                        .num_columns(4)
                        .striped(true)
                        .show(ui, |ui| {
                            ui.strong("Type");
                            ui.strong("ID");
                            ui.strong("Text");
                            ui.strong("File");
                            ui.end_row();
                            for (ext, id, text, source) in rows.iter().take(2000) {
                                let id_hex = format!("{id:08X}");
                                if !filter.is_empty()
                                    && !id_hex.to_lowercase().contains(&filter)
                                    && !text.to_lowercase().contains(&filter)
                                {
                                    continue;
                                }
                                ui.label(ext);
                                ui.label(id_hex);
                                ui.label(truncate(text, 52));
                                ui.label(egui::RichText::new(source).small().weak());
                                ui.end_row();
                            }
                        });
                });
            });
        self.show_companion = open;
    }

    fn draw_help_windows(&mut self, ctx: &egui::Context) {
        if self.show_about {
            let mut open = self.show_about;
            egui::Window::new("About")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.heading(tr("Bethesda Strings Editor (Rust)"));
                    ui.label(crate::trfp!("Version {}", env!("CARGO_PKG_VERSION")));
                    ui.label(tr("Rust/egui port of the Python/PySide6 editor."));
                    ui.label(tr("Licence: GPL-3.0."));
                    ui.separator();
                    let log_path = crate::log_setup::log_path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "(none)".into());
                    ui.label(crate::trf!("Log file: {log_path}", log_path = log_path));
                    ui.label(crate::trfp!("Config: {}", crate::settings::config_dir().display()));
                });
            self.show_about = open;
        }
        if self.show_shortcuts {
            let mut open = self.show_shortcuts;
            egui::Window::new("Keyboard Shortcuts")
                .open(&mut open)
                .default_width(420.0)
                .show(ctx, |ui| {
                    egui::Grid::new("shortcut_grid")
                        .num_columns(2)
                        .striped(true)
                        .show(ui, |ui| {
                            for (key, action) in [
                                ("Ctrl+O", "Open a file"),
                                ("Ctrl+S", "Save"),
                                ("Ctrl+K", "Command palette"),
                                ("Ctrl+F", "Find & Replace"),
                                ("Ctrl+M", "Macros"),
                                ("Ctrl+Enter", "Approve the current row"),
                                ("F7", "Next untranslated"),
                                ("Shift+F7", "Previous untranslated (focus mode)"),
                                ("Ctrl+Alt+D", "Apply translation to identical sources"),
                                ("Ctrl+Alt+K", "Consistency check"),
                                ("F1", "This dialog"),
                                ("Escape", "Close / cancel"),
                            ] {
                                ui.label(egui::RichText::new(key).monospace());
                                ui.label(action);
                                ui.end_row();
                            }
                        });
                });
            self.show_shortcuts = open;
        }
    }

    fn draw_gender_nudge(&mut self, ctx: &egui::Context) {
        if self.gender_nudge_batch.is_none() {
            return;
        }
        let mut resume: Option<bool> = None; // Some(continue_with_choice)
        let mut cancel = false;
        egui::Window::new("Player Gender")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(crate::trfp!("This batch contains player-referring strings and the target ({}) \
                     inflects for gender. Choose how the player is addressed:", language_name(&self.settings.default_target_lang)));
                ui.add_space(6.0);
                for (value, label) in [
                    ("male", "Masculine forms"),
                    ("female", "Feminine forms"),
                    ("neutral", "Gender-neutral phrasing"),
                ] {
                    ui.radio_value(&mut self.gender_nudge_choice, value.to_string(), label);
                }
                ui.checkbox(&mut self.gender_nudge_dont_warn, tr("Don't warn me again"));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr("Set Gender & Continue")).clicked() {
                        resume = Some(true);
                    }
                    if ui.button(tr("Translate Anyway")).clicked() {
                        resume = Some(false);
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if let Some(with_choice) = resume {
            if with_choice {
                self.settings.player_gender = self.gender_nudge_choice.clone();
                crate::prompts::set_player_gender(&self.settings.player_gender);
            }
            if self.gender_nudge_dont_warn {
                self.settings.warn_player_gender_unset = false;
            }
            let _ = self.settings.save_settings();
            let only_selected = self.gender_nudge_batch.take().unwrap_or(false);
            self.start_translation(only_selected);
        } else if cancel {
            self.gender_nudge_batch = None;
            self.status_message = "Translation cancelled (player gender not set)".into();
        }
    }

    pub fn poll_batch(&mut self) {
        if !self.batch_running {
            return;
        }
        let Some(batch) = &self.batch else { return };
        let mut errors = 0usize;
        while let Some((index, text, error)) = batch.try_recv() {
            self.batch_done += 1;
            if let Some(err) = &error {
                errors += 1;
                self.status_message = crate::trf!("Translation error: {err}", err = err);
                continue;
            }
            if let Some(row) = self.rows.get_mut(index) {
                let cleaned = crate::quality::strip_ai_noise(&text);
                row.translation = cleaned;
                row.status = RowStatus::Translated;
            }
        }
        if errors > 0 {
            self.batch_errors += errors;
        }
        if self.batch_done >= self.batch_total {
            self.batch_running = false;
            self.batch = None;
            if let Some(audit) = &self.audit {
                audit.translation_complete(
                    self.batch_total,
                    self.batch_done.saturating_sub(self.batch_errors),
                    self.batch_errors,
                );
            }
            let failed = self.batch_errors;
            let msg = format!(
                "{}/{} strings translated{}",
                self.batch_done,
                self.batch_total,
                if failed > 0 {
                    format!(", {failed} failed")
                } else {
                    String::new()
                }
            );
            // Batch-complete desktop notification (Python `_on_ollama_finished`).
            crate::desktop_notify::send_notification("Translation complete", &msg, 5000);
            self.show_toast(crate::trf!("Translation complete — {msg}", msg = msg));
            self.batch_errors = 0;
            if self.settings.auto_self_review {
                self.run_quality_check();
            }
            if self.settings.auto_save && self.file_path.is_some() {
                if let Err(e) = self.save_file(None) {
                    self.status_message = crate::trf!("Auto-save failed: {e}", e = e);
                }
            }
        }
    }

    /// Start the AI quality check over every translated row.
    pub fn start_ai_qc(&mut self) {
        if self.ai_qc_running {
            return;
        }
        let items: Vec<crate::strata::AiQcRequest> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.translation.trim().is_empty())
            .map(|(index, r)| crate::strata::AiQcRequest {
                row_index: index,
                source: r.source.clone(),
                translation: r.translation.clone(),
            })
            .take(500) // keep a review batch focused, not a full pass
            .collect();
        if items.is_empty() {
            self.status_message = "No translated rows to check".into();
            return;
        }
        let total = items.len();
        self.ai_qc_done = 0;
        self.ai_qc_running = true;
        self.ai_qc = Some(crate::strata::start_ai_qc_batch(
            self.settings.strata_url.clone(),
            self.settings.ai_qc_model.clone(),
            items,
            self.settings.strata_workers.clamp(1, 4),
            self.settings.strata_timeout_secs.max(30),
        ));
        self.status_message = crate::trf!("AI quality check running on {total} row(s)…", total = total);
    }

    /// Drain finished AI checks into the quality reports.
    pub fn poll_ai_qc(&mut self) {
        if !self.ai_qc_running {
            return;
        }
        let Some(batch) = &self.ai_qc else { return };
        let mut received = 0usize;
        let mut collected: Vec<(usize, Vec<crate::quality::QualityIssue>)> = Vec::new();
        while let Some(result) = batch.try_recv() {
            received += 1;
            if !result.issues.is_empty() {
                collected.push((result.row_index, result.issues));
            }
        }
        if received > 0 {
            self.ai_qc_done += received;
            for (row_index, issues) in collected {
                let string_id = self
                    .rows
                    .get(row_index)
                    .map(|r| r.string_id.clone())
                    .unwrap_or_default();
                match self
                    .quality_reports
                    .iter_mut()
                    .find(|r| r.row_index == row_index)
                {
                    Some(report) => report.issues.extend(issues),
                    None => self.quality_reports.push(crate::quality::QualityReport {
                        row_index,
                        string_id,
                        issues,
                    }),
                }
            }
        }
        let total = self.ai_qc.as_ref().map(|b| b.total).unwrap_or(0);
        if self.ai_qc_done >= total {
            self.ai_qc_running = false;
            self.ai_qc = None;
            let flagged = self
                .quality_reports
                .iter()
                .filter(|r| !r.issues.is_empty())
                .count();
            self.status_message = crate::trf!("AI quality check finished — {flagged} row(s) flagged", flagged = flagged);
            self.show_quality = true;
        }
    }

    pub fn cancel_batch(&mut self) {
        if let Some(batch) = &self.batch {
            batch.cancel();
        }
        self.batch_running = false;
        self.batch = None;
        self.status_message = "Translation cancelled".into();
    }

    // ── helpers ──────────────────────────────────────────────────────────────

    fn row_has_quality_issue(&self, row_index: usize) -> Option<&QualityReport> {
        self.quality_reports
            .iter()
            .find(|r| r.row_index == row_index)
    }

    // ── import / export actions ───────────────────────────────────────────────

    fn export_sst_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("translations.sst.xml")
            .add_filter("xTranslator SST XML", &["xml", "sst"])
            .save_file()
        else {
            return;
        };
        let rows: Vec<(String, String, String)> = self
            .rows
            .iter()
            .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
            .collect();
        let list_idx = self
            .file_path
            .as_ref()
            .and_then(|p| p.extension().and_then(|e| e.to_str()))
            .map(crate::exports::sst_list_index)
            .unwrap_or(0);
        let result = crate::exports::export_sst(
            &rows,
            &path,
            list_idx,
            &self.settings.default_source_lang,
            &self.settings.default_target_lang,
        );
        self.status_message = match result {
            Ok(n) => crate::trf!(
                "Exported {n} entr(y/ies) to {path}",
                n = n,
                path = path.display(),
            ),
            Err(e) => crate::trf!("SST export failed: {e}", e = e),
        };
    }

    fn import_sst_file(&mut self) {
        if self.rows.is_empty() {
            self.status_message = "Open a file before importing an SST XML".into();
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("xTranslator SST XML", &["xml", "sst"])
            .pick_file()
        else {
            return;
        };
        let result = crate::exports::import_sst(&path);
        let pairs = match result {
            Ok(p) => p,
            Err(e) => {
                self.status_message = crate::trf!("SST import failed: {e}", e = e);
                return;
            }
        };
        // Match by sID first (xTranslator's primary key), then by source text.
        let index_by_id: std::collections::HashMap<u32, usize> = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                u32::from_str_radix(r.string_id.trim(), 16)
                    .ok()
                    .map(|id| (id, i))
            })
            .collect();
        let mut applied = 0usize;
        for (id, translation) in pairs {
            if let Some(&index) = index_by_id.get(&id) {
                if let Some(row) = self.rows.get_mut(index) {
                    if row.translation.is_empty() && !translation.trim().is_empty() {
                        row.translation = translation;
                        row.status = RowStatus::Translated;
                        applied += 1;
                    }
                }
            }
        }
        self.status_message = crate::trf!("Imported {applied} SST translation(s) (pending rows only)", applied = applied);
    }

    fn export_tmx_file(&mut self) {
        if self.tm.is_empty() {
            self.status_message = "No translation memory loaded".into();
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("translation_memory.tmx")
            .add_filter("TMX", &["tmx"])
            .save_file()
        else {
            return;
        };
        let pairs: Vec<(String, String)> = self
            .tm
            .entries()
            .into_iter()
            .filter(|(_, source, _)| !source.is_empty())
            .map(|(_, source, translation)| (source, translation))
            .collect();
        let result = crate::exports::export_tmx(
            &pairs,
            &path,
            &self.settings.default_source_lang,
            &self.settings.default_target_lang,
        );
        self.status_message = match result {
            Ok(n) => crate::trf!(
                "Exported {n} TM unit(s) to {path}",
                n = n,
                path = path.display(),
            ),
            Err(e) => crate::trf!("TMX export failed: {e}", e = e),
        };
    }

    fn export_training_file(&mut self) {
        let rows: Vec<(String, String, String)> = self
            .rows
            .iter()
            .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
            .collect();
        let system_prompt = crate::prompts::TranslationRequest {
            source_lang: self.settings.default_source_lang.clone(),
            target_lang: self.settings.default_target_lang.clone(),
            ..Default::default()
        }
        .to_system_prompt();
        let target_name = language_name(&self.settings.default_target_lang);
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("training_data.jsonl")
            .add_filter("JSONL dataset", &["jsonl"])
            .save_file()
        else {
            return;
        };
        let result = crate::exports::export_training_jsonl(
            &rows,
            &self.quality_reports,
            &system_prompt,
            &target_name,
            &path,
            true, // clean only: rows with a quality error are excluded
        );
        self.status_message = match result {
            Ok(n) => crate::trf!(
                "Exported {n} training example(s) to {path}",
                n = n,
                path = path.display(),
            ),
            Err(e) => crate::trf!("Training-data export failed: {e}", e = e),
        };
    }

    fn export_quality_report(&mut self) {
        if self.quality_reports.is_empty() {
            self.status_message = "No quality report to export — run a check first".into();
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("quality_report.json")
            .add_filter("JSON quality report", &["json"])
            .save_file()
        else {
            return;
        };
        let json = crate::exports::build_quality_json(&self.quality_reports);
        self.status_message = match std::fs::write(&path, json) {
            Ok(()) => crate::trfp!("Quality report exported to {}", path.display()),
            Err(e) => crate::trf!("Quality report export failed: {e}", e = e),
        };
    }

    fn import_quality_report(&mut self) {
        if self.rows.is_empty() {
            self.status_message = "Open a file before importing a quality report".into();
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON quality report", &["json"])
            .pick_file()
        else {
            return;
        };
        let rows: Vec<(String, String, String)> = self
            .rows
            .iter()
            .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
            .collect();
        match crate::exports::load_quality_json(&path, &rows) {
            Ok(reports) => {
                self.quality_reports = reports;
                self.show_quality = true;
                self.status_message = crate::trfp!("Imported quality report — {} row(s) flagged", self.quality_reports.len());
            }
            Err(e) => self.status_message = crate::trf!("Quality report import failed: {e}", e = e),
        }
    }

    fn export_settings_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("settings.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        self.status_message = match crate::exports::export_settings(&self.settings, &path) {
            Ok(()) => crate::trfp!("Settings exported to {}", path.display()),
            Err(e) => crate::trf!("Settings export failed: {e}", e = e),
        };
    }

    fn import_settings_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        match crate::exports::import_settings(&path) {
            Ok(settings) => {
                self.settings = settings;
                self.apply_settings();
                self.settings_state.reload_from_installed();
                let _ = self.settings.save_settings();
                self.status_message = crate::trfp!("Settings imported from {}", path.display());
            }
            Err(e) => self.status_message = crate::trf!("Settings import failed: {e}", e = e),
        }
    }

    fn select_player_referring_rows(&mut self) {
        let count = self
            .rows
            .iter()
            .filter(|r| crate::quality::is_player_referring(&r.source))
            .count();
        self.filter_text.clear();
        if let Some(index) = self
            .rows
            .iter()
            .position(|r| crate::quality::is_player_referring(&r.source))
        {
            self.selected = Some(index);
        }
        self.status_message =
            crate::trf!("{count} player-referring string(s) found — the player gender applies to them", count = count);
    }

    fn refresh_discovered_terms(&mut self) {
        let pairs: Vec<(String, String)> = self
            .rows
            .iter()
            .map(|r| (r.source.clone(), r.translation.clone()))
            .collect();
        let existing: std::collections::HashSet<String> = std::collections::HashSet::new();
        self.discovered_terms =
            crate::term_discoverer::discover_terms(&pairs, Some(&existing), 3, 300);
        self.show_term_discovery = true;
        self.status_message = format!(
            "{} candidate term(s) — review before adding to the protected list",
            self.discovered_terms.len()
        );
    }

    /// The system-prompt addendum for one row, from its assigned character
    /// profile (empty when unassigned or the profile has no addendum).
    fn character_addendum_for(&self, _row_index: usize, string_id: &str) -> String {
        let Ok(id) = u32::from_str_radix(string_id.trim(), 16) else {
            return String::new();
        };
        let Some(profile_id) = self.assignments.get(id) else {
            return String::new();
        };
        self.profiles
            .get(profile_id)
            .map(|p| p.prompt_directive())
            .unwrap_or_default()
    }

    /// True to continue the batch, false when the nudge dialog was shown and
    /// the batch paused (the dialog resumes it).
    fn check_player_gender_nudge(
        &mut self,
        requests: &[TranslationRequest],
        only_selected: bool,
    ) -> bool {
        if !self.settings.warn_player_gender_unset {
            return true;
        }
        if !self.settings.player_gender.trim().is_empty() {
            return true;
        }
        if !crate::prompts::is_gendered_target(&self.settings.default_target_lang) {
            return true;
        }
        let count = requests
            .iter()
            .filter(|r| crate::quality::is_player_referring(&r.source))
            .count();
        if count == 0 {
            return true;
        }
        self.gender_nudge_batch = Some(only_selected);
        self.gender_nudge_choice = "male".into();
        self.gender_nudge_dont_warn = false;
        self.status_message =
            crate::trf!("{count} player-referring string(s) in the batch — choose the player gender", count = count);
        false
    }

    fn visible_row_indices(&self) -> Vec<usize> {
        let filter = self.filter_text.to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                if self.filter_untranslated_only && !r.translation.is_empty() {
                    return false;
                }
                filter.is_empty()
                    || r.source.to_lowercase().contains(&filter)
                    || r.translation.to_lowercase().contains(&filter)
                    || r.string_id.to_lowercase().contains(&filter)
            })
            .map(|(i, _)| i)
            .collect()
    }
}

/// Clear selection (Delete key behaviour from the Python table).
impl EditorApp {
    pub fn clear_translation(&mut self, row_index: usize) {
        if let Some(row) = self.rows.get_mut(row_index) {
            row.translation.clear();
            row.status = RowStatus::Pending;
        }
    }

    pub fn approve_current(&mut self) {
        if let Some(sel) = self.selected {
            if let Some(row) = self.rows.get_mut(sel) {
                if !row.translation.is_empty() {
                    row.status = RowStatus::Approved;
                }
            }
        }
    }

    pub fn apply_to_identical(&mut self, row_index: usize) {
        let Some(src) = self.rows.get(row_index) else {
            return;
        };
        if src.translation.is_empty() {
            return;
        }
        let source_text = src.source.clone();
        let translation = src.translation.clone();
        let mut applied = 0usize;
        for row in &mut self.rows {
            if row.source == source_text && row.translation.is_empty() {
                row.translation = translation.clone();
                row.status = RowStatus::Translated;
                applied += 1;
            }
        }
        self.status_message = crate::trf!("Applied to {applied} identical source(s)", applied = applied);
    }

    /// Built-ins first, then saved custom themes. Used by both the settings
    /// combo and the F6 cycle so a custom theme is a first-class choice.
    fn theme_names(&self) -> Vec<String> {
        let mut names: Vec<String> = THEMES.iter().map(|t| (*t).to_string()).collect();
        for t in &self.custom_themes {
            if t.name.trim().is_empty() {
                continue;
            }
            if !names.iter().any(|n| n.eq_ignore_ascii_case(&t.name)) {
                names.push(t.name.clone());
            }
        }
        names
    }

    fn valid_theme_name(name: &str) -> bool {
        let name = name.trim();
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_')
    }

    fn persist_custom_themes(&mut self) -> Result<(), String> {
        crate::theme::save_custom_themes(&crate::settings::config_dir(), &self.custom_themes)
            .map_err(|e| e.to_string())
    }

    fn seed_theme_form_from(&mut self, name: &str) {
        if let Some(t) = self.custom_themes.iter().find(|t| t.name == name) {
            self.theme_editor_form = t.clone();
            return;
        }
        let mut form = crate::theme::CustomTheme {
            name: name.to_string(),
            ..Default::default()
        };
        if let Some(v) = crate::theme::visuals_for(name, &self.custom_themes) {
            form.panel_fill = crate::theme::color_to_hex(v.panel_fill);
            form.window_fill = crate::theme::color_to_hex(v.window_fill);
            form.selection = crate::theme::color_to_hex(v.selection.bg_fill);
            form.hover = crate::theme::color_to_hex(v.widgets.hovered.bg_fill);
            form.text = v
                .override_text_color
                .map(crate::theme::color_to_hex)
                .unwrap_or_else(|| {
                    crate::theme::color_to_hex(v.widgets.noninteractive.text_color())
                });
        }
        self.theme_editor_form = form;
    }

    /// Theme Manager — create/edit/save/delete/import/export themes. QSS is a
    /// Qt concept, so export is JSON with the egui color fields instead.
    fn draw_theme_editor(&mut self, ctx: &egui::Context) {
        if !self.show_theme_editor {
            return;
        }
        let mut names = self.theme_names();
        // An unsaved draft is a temporary list entry. Without it the next frame
        // resets the out-of-range index to the first built-in and silently
        // overwrites the form the user is editing.
        let draft = self.theme_editor_form.name.trim().to_string();
        if !draft.is_empty() && !names.iter().any(|n| n == &draft) {
            names.push(draft.clone());
        }
        if self.theme_editor_index >= names.len() {
            self.theme_editor_index = 0;
        }
        let selected = names
            .get(self.theme_editor_index)
            .cloned()
            .unwrap_or_default();
        if self.theme_editor_loaded != selected
            && (THEMES.contains(&selected.as_str())
                || self.custom_themes.iter().any(|t| t.name == selected))
        {
            self.seed_theme_form_from(&selected);
            self.theme_editor_loaded = selected.clone();
        }
        let editing_name = self.theme_editor_form.name.trim().to_string();
        let builtin = THEMES.contains(&editing_name.as_str());

        let mut open = self.show_theme_editor;
        egui::Window::new("Theme Manager")
            .open(&mut open)
            .default_width(880.0)
            .default_height(560.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(230.0);
                        ui.label(egui::RichText::new(tr("Available themes")).strong());
                        egui::ScrollArea::vertical()
                            .max_height(400.0)
                            .show(ui, |ui| {
                                for (i, name) in names.iter().enumerate() {
                                    let custom =
                                        self.custom_themes.iter().any(|t| &t.name == name);
                                    let label = if custom {
                                        crate::trf!("✏ {name}  (custom)", name = name)
                                    } else {
                                        name.clone()
                                    };
                                    if ui
                                        .selectable_label(self.theme_editor_index == i, label)
                                        .clicked()
                                    {
                                        self.theme_editor_index = i;
                                    }
                                }
                            });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.theme_new_name)
                                    .hint_text(tr("New theme name"))
                                    .desired_width(130.0),
                            );
                            if ui.button(tr("New")).clicked() {
                                let name = self.theme_new_name.trim().to_string();
                                if !Self::valid_theme_name(&name) {
                                    self.theme_editor_status =
                                        "Name may only use letters, digits, spaces, - and _".into();
                                } else if names.iter().any(|n| n == &name) {
                                    self.theme_editor_status =
                                        crate::trf!("A theme named '{name}' already exists", name = name);
                                } else {
                                    let mut form = self.theme_editor_form.clone();
                                    form.name = name.clone();
                                    form.description.clear();
                                    self.theme_editor_form = form;
                                    self.theme_editor_loaded = name.clone();
                                    self.theme_editor_index = names.len();
                                    self.theme_new_name.clear();
                                    self.theme_editor_status =
                                        crate::trf!("'{name}' is unsaved — click Save", name = name);
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!builtin, egui::Button::new(tr("Save")))
                                .clicked()
                            {
                                let name = self.theme_editor_form.name.trim().to_string();
                                if !Self::valid_theme_name(&name) {
                                    self.theme_editor_status = "Enter a valid theme name".into();
                                } else if THEMES.contains(&name.as_str()) {
                                    self.theme_editor_status =
                                        "Built-in names cannot be overwritten".into();
                                } else if self.theme_editor_form.visuals().is_none() {
                                    self.theme_editor_status =
                                        "Every color must be a #rrggbb value".into();
                                } else {
                                    // Renaming an existing custom theme must not
                                    // leave the old copy behind.
                                    let previous = self.theme_editor_loaded.trim();
                                    if !previous.is_empty()
                                        && previous != name
                                        && !THEMES.contains(&previous)
                                    {
                                        if let Some(i) =
                                            self.custom_themes.iter().position(|t| t.name == previous)
                                        {
                                            self.custom_themes.remove(i);
                                        }
                                    }
                                    let existing = self
                                        .custom_themes
                                        .iter()
                                        .position(|t| t.name == name);
                                    let form = self.theme_editor_form.clone();
                                    match existing {
                                        Some(i) => self.custom_themes[i] = form,
                                        None => self.custom_themes.push(form),
                                    }
                                    self.settings.theme = name.clone();
                                    self.theme_editor_loaded = name.clone();
                                    self.status_message = match self.persist_custom_themes() {
                                        Ok(()) => crate::trf!("Theme '{name}' saved", name = name),
                                        Err(e) => crate::trf!("Theme save failed: {e}", e = e),
                                    };
                                    let _ = self.settings.save_settings();
                                }
                            }
                            if ui
                                .add_enabled(!builtin, egui::Button::new(tr("Delete")))
                                .clicked()
                            {
                                if let Some(i) = self
                                    .custom_themes
                                    .iter()
                                    .position(|t| t.name == editing_name)
                                {
                                    self.custom_themes.remove(i);
                                    let result = self.persist_custom_themes();
                                    self.theme_editor_form = crate::theme::CustomTheme::default();
                                    self.theme_editor_loaded.clear();
                                    self.theme_editor_index = 0;
                                    self.status_message = match result {
                                        Ok(()) => crate::trf!("Theme '{editing_name}' deleted", editing_name = editing_name),
                                        Err(e) => crate::trf!("Theme delete failed: {e}", e = e),
                                    };
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui.button(tr("Import JSON…")).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Theme", &["json"])
                                    .pick_file()
                                {
                                    match std::fs::read_to_string(&path)
                                        .ok()
                                        .and_then(|s| serde_json::from_str::<crate::theme::CustomTheme>(&s).ok())
                                    {
                                        Some(mut t) => {
                                            if t.name.trim().is_empty() {
                                                t.name = path
                                                    .file_stem()
                                                    .map(|s| s.to_string_lossy().to_string())
                                                    .unwrap_or_else(|| "Imported".into());
                                            }
                                            let base = t.name.clone();
                                            let mut suffix = 1;
                                            while THEMES.contains(&t.name.as_str())
                                                || self.custom_themes.iter().any(|x| x.name == t.name)
                                            {
                                                t.name = crate::trf!("{base}_{suffix}", base = base, suffix = suffix);
                                                suffix += 1;
                                            }
                                            let name = t.name.clone();
                                            self.custom_themes.push(t);
                                            self.status_message = match self.persist_custom_themes() {
                                                Ok(()) => crate::trf!("Imported theme '{name}'", name = name),
                                                Err(e) => crate::trf!("Theme import failed: {e}", e = e),
                                            };
                                        }
                                        None => {
                                            self.theme_editor_status =
                                                "Could not read that theme JSON".into();
                                        }
                                    }
                                }
                            }
                            if ui.button(tr("Import QSS…")).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Qt stylesheet", &["qss", "css"])
                                    .pick_file()
                                {
                                    let name = path
                                        .file_stem()
                                        .map(|s| s.to_string_lossy().to_string())
                                        .unwrap_or_else(|| "Imported QSS".into());
                                    match std::fs::read_to_string(&path)
                                        .ok()
                                        .and_then(|qss| crate::theme::theme_from_qss(&qss, &name))
                                    {
                                        Some(theme) => {
                                            self.theme_editor_form = theme;
                                            self.theme_editor_status = tr(
                                                "QSS colors imported — check them, then Save",
                                            )
                                            .to_string();
                                        }
                                        None => {
                                            self.theme_editor_status =
                                                "No usable QSS colors found".into();
                                        }
                                    }
                                }
                            }
                            if ui.button(tr("Export JSON…")).clicked() {
                                if let Some(path) =
                                    rfd::FileDialog::new().add_filter("Theme", &["json"]).save_file()
                                {
                                    match serde_json::to_string_pretty(&self.theme_editor_form) {
                                        Ok(text) => {
                                            if let Err(e) = std::fs::write(&path, text) {
                                                self.theme_editor_status =
                                                    crate::trf!("Export failed: {e}", e = e);
                                            }
                                        }
                                        Err(e) => {
                                            self.theme_editor_status = crate::trf!("Export failed: {e}", e = e);
                                        }
                                    }
                                }
                            }
                        });
                    });

                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_min_width(480.0);
                        ui.horizontal(|ui| {
                            ui.label(tr("Name:"));
                            ui.add_enabled(
                                !builtin,
                                egui::TextEdit::singleline(&mut self.theme_editor_form.name)
                                    .desired_width(260.0),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr("Description:"));
                            ui.add_enabled(
                                !builtin,
                                egui::TextEdit::singleline(&mut self.theme_editor_form.description)
                                    .desired_width(260.0),
                            );
                        });
                        ui.separator();
                        for (label, field) in [
                            ("Panel:", &mut self.theme_editor_form.panel_fill),
                            ("Window:", &mut self.theme_editor_form.window_fill),
                            ("Selection:", &mut self.theme_editor_form.selection),
                            ("Hover:", &mut self.theme_editor_form.hover),
                            ("Text:", &mut self.theme_editor_form.text),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(label);
                                ui.add_enabled(
                                    !builtin,
                                    egui::TextEdit::singleline(field).desired_width(120.0),
                                );
                            });
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!builtin, egui::Button::new(tr("Preview / Use")))
                                .clicked()
                            {
                                match self.theme_editor_form.visuals() {
                                    Some(v) => {
                                        let name = self.theme_editor_form.name.trim().to_string();
                                        let form = self.theme_editor_form.clone();
                                        match self
                                            .custom_themes
                                            .iter()
                                            .position(|t| t.name == name)
                                        {
                                            Some(i) => self.custom_themes[i] = form,
                                            None => self.custom_themes.push(form),
                                        }
                                        self.settings.theme = name.clone();
                                        ctx.set_visuals(v);
                                        self.theme_editor_status =
                                            crate::trf!("Previewing '{name}' — Save to keep it", name = name);
                                    }
                                    None => {
                                        self.theme_editor_status =
                                            "Every color must be a #rrggbb value".into();
                                    }
                                }
                            }
                            ui.label(
                                egui::RichText::new(&self.theme_editor_status).small().weak(),
                            );
                        });
                    });
                });
            });
        self.show_theme_editor = open;
    }

    /// Right-click handler target: assign/clear the character profile for one
    /// row without going through the full profile editor.
    fn draw_profile_assign(&mut self, ctx: &egui::Context) {
        if !self.show_profile_assign {
            return;
        }
        let Some(row_index) = self.profile_assign_row else {
            self.show_profile_assign = false;
            return;
        };
        let Some((row_id_hex, source_preview)) = self
            .rows
            .get(row_index)
            .map(|r| (r.string_id.clone(), r.source.clone()))
        else {
            self.show_profile_assign = false;
            return;
        };
        let ids: Vec<String> = self
            .profiles
            .all()
            .iter()
            .map(|p| p.profile_id.clone())
            .collect();
        if self.profile_assign_selected >= ids.len() {
            self.profile_assign_selected = 0;
        }

        let mut open = self.show_profile_assign;
        let mut assign: Option<String> = None;
        let mut clear = false;
        egui::Window::new("Assign Character Profile")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(crate::trfp!("String {} — {}", row_id_hex, truncate(&source_preview, 52)));
                if ids.is_empty() {
                    ui.label(tr("No profiles yet — create one in Character Profiles…"));
                } else {
                    egui::ComboBox::from_id_salt("assign_profile")
                        .selected_text(
                            ids.get(self.profile_assign_selected)
                                .cloned()
                                .unwrap_or_default(),
                        )
                        .show_ui(ui, |ui| {
                            for (i, id) in ids.iter().enumerate() {
                                if ui
                                    .selectable_label(self.profile_assign_selected == i, id)
                                    .clicked()
                                {
                                    self.profile_assign_selected = i;
                                }
                            }
                        });
                    if ui.button(tr("Assign")).clicked() {
                        assign = ids.get(self.profile_assign_selected).cloned();
                    }
                }
                if ui.button(tr("Clear assignment")).clicked() {
                    clear = true;
                }
            });
        self.show_profile_assign = open;
        let Ok(id) = u32::from_str_radix(row_id_hex.trim(), 16) else {
            return;
        };
        if let Some(pid) = assign {
            self.assignments.set(id, Some(&pid));
            self.assignments.save();
            self.status_message = crate::trf!("Assigned profile '{pid}' to {row_id_hex}", pid = pid, row_id_hex = row_id_hex);
        } else if clear {
            self.assignments.set(id, None);
            self.assignments.save();
            self.status_message = crate::trf!("Cleared profile for {row_id_hex}", row_id_hex = row_id_hex);
        }
    }

    /// Open the full prompt editor, seeded from the currently installed
    /// customizations (the same three layers all backends read).
    fn open_prompt_editor(&mut self) {
        let (rules, addendum, dials) = crate::prompts::get_prompt_customizations();
        let target = self.settings.default_target_lang.clone();
        self.prompt_editor_source = self.settings.default_source_lang.clone();
        self.prompt_editor_target = target.clone();
        self.prompt_editor_style = rules.get(&target).cloned().unwrap_or_default();
        self.prompt_editor_addendum = addendum;
        self.prompt_editor_dials = dials;
        self.prompt_editor_gender = crate::prompts::get_player_gender();
        self.show_prompt_editor = true;
        self.refresh_prompt_preview();
    }

    /// Build the preview by briefly installing the *edited* customizations,
    /// exactly as the Python dialog does. The dialog is modal, so no batch can
    /// observe the temporary state.
    fn refresh_prompt_preview(&mut self) {
        let (saved_rules, saved_addendum, saved_dials) =
            crate::prompts::get_prompt_customizations();
        let saved_gender = crate::prompts::get_player_gender();
        let mut rules = saved_rules.clone();
        let target = if self.prompt_editor_target.trim().is_empty() {
            self.settings.default_target_lang.clone()
        } else {
            self.prompt_editor_target.clone()
        };
        if self.prompt_editor_style.trim().is_empty() {
            rules.remove(&target);
        } else {
            rules.insert(target.clone(), self.prompt_editor_style.trim().to_string());
        }
        crate::prompts::set_prompt_customizations(
            rules,
            self.prompt_editor_addendum.clone(),
            self.prompt_editor_dials.clone(),
        );
        crate::prompts::set_player_gender(&self.prompt_editor_gender);
        let request = crate::prompts::TranslationRequest {
            source_lang: self.prompt_editor_source.clone(),
            target_lang: target,
            original_text: "Example source text.".into(),
            ..Default::default()
        };
        self.prompt_editor_preview = request.to_system_prompt();
        crate::prompts::set_prompt_customizations(saved_rules, saved_addendum, saved_dials);
        crate::prompts::set_player_gender(&saved_gender);
    }

    fn draw_prompt_editor(&mut self, ctx: &egui::Context) {
        if !self.show_prompt_editor {
            return;
        }
        self.refresh_prompt_preview();
        let mut open = self.show_prompt_editor;
        let mut save = false;
        let mut close = false;
        egui::Window::new("Translation Prompt Editor")
            .open(&mut open)
            .default_width(1180.0)
            .default_height(720.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("Source:"));
                    let current_source = self.prompt_editor_source.clone();
                    egui::ComboBox::from_id_salt("prompt_source")
                        .selected_text(crate::settings::language_code_to_name(&current_source)
                            .unwrap_or(&current_source))
                        .show_ui(ui, |ui| {
                            for (name, code) in crate::settings::SUPPORTED_LANGUAGES {
                                if ui
                                    .selectable_label(current_source == *code, *name)
                                    .clicked()
                                {
                                    self.prompt_editor_source = (*code).to_string();
                                }
                            }
                        });
                    ui.label(tr("Target:"));
                    let current_target = self.prompt_editor_target.clone();
                    egui::ComboBox::from_id_salt("prompt_target")
                        .selected_text(crate::settings::language_code_to_name(&current_target)
                            .unwrap_or(&current_target))
                        .show_ui(ui, |ui| {
                            for (name, code) in crate::settings::SUPPORTED_LANGUAGES {
                                if ui
                                    .selectable_label(current_target == *code, *name)
                                    .clicked()
                                {
                                    let (rules, _, _) = crate::prompts::get_prompt_customizations();
                                    self.prompt_editor_target = (*code).to_string();
                                    self.prompt_editor_style =
                                        rules.get(*code).cloned().unwrap_or_default();
                                }
                            }
                        });
                    ui.label(tr("Player gender:"));
                    egui::ComboBox::from_id_salt("prompt_gender")
                        .selected_text(match self.prompt_editor_gender.as_str() {
                            "male" => "Masculine",
                            "female" => "Feminine",
                            "neutral" => "Neutral",
                            _ => "Unspecified",
                        })
                        .show_ui(ui, |ui| {
                            for (value, label) in [
                                ("", "Unspecified"),
                                ("male", "Masculine"),
                                ("female", "Feminine"),
                                ("neutral", "Neutral"),
                            ] {
                                if ui
                                    .selectable_label(self.prompt_editor_gender == value, label)
                                    .clicked()
                                {
                                    self.prompt_editor_gender = value.to_string();
                                }
                            }
                        });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(500.0);
                        ui.label(egui::RichText::new(tr("Translation preferences (dials)")).strong());
                        for spec in crate::prompts::PROMPT_DIALS {
                            ui.horizontal(|ui| {
                                ui.label(spec.label);
                                if spec.multi {
                                    let mut selected = self
                                        .prompt_editor_dials
                                        .multi
                                        .get(spec.key)
                                        .cloned()
                                        .unwrap_or_default();
                                    for (key, label, _) in spec.options {
                                        let mut on = selected.iter().any(|s| s == key);
                                        if ui.checkbox(&mut on, *label).changed() {
                                            selected.retain(|s| s != key);
                                            if on {
                                                selected.push((*key).to_string());
                                            }
                                            if selected.is_empty() {
                                                self.prompt_editor_dials.multi.remove(spec.key);
                                            } else {
                                                self.prompt_editor_dials
                                                    .multi
                                                    .insert(spec.key.to_string(), selected.clone());
                                            }
                                        }
                                    }
                                } else {
                                    let current = self
                                        .prompt_editor_dials
                                        .single
                                        .get(spec.key)
                                        .cloned()
                                        .unwrap_or_else(|| spec.default.to_string());
                                    for (key, label, _) in spec.options {
                                        if ui.radio(current == *key, *label).clicked() {
                                            if *key == spec.default {
                                                self.prompt_editor_dials.single.remove(spec.key);
                                            } else {
                                                self.prompt_editor_dials.single.insert(
                                                    spec.key.to_string(),
                                                    (*key).to_string(),
                                                );
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        ui.separator();
                        ui.label(egui::RichText::new(tr("Rule 1 override (target language)")).strong());
                        let default_rule =
                            crate::prompts::default_style_rule(&self.prompt_editor_target);
                        ui.add(
                            egui::TextEdit::multiline(&mut self.prompt_editor_style)
                                .hint_text(crate::trf!("Built-in: {default_rule}", default_rule = default_rule))
                                .desired_rows(4)
                                .desired_width(f32::INFINITY),
                        );
                        ui.separator();
                        ui.label(egui::RichText::new(tr("Global addendum")).strong());
                        ui.add(
                            egui::TextEdit::multiline(&mut self.prompt_editor_addendum)
                                .desired_rows(5)
                                .desired_width(f32::INFINITY),
                        );
                        ui.horizontal(|ui| {
                            save = ui.button(tr("Save")).clicked();
                            if ui.button(tr("Close")).clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_min_width(520.0);
                        ui.label(
                            egui::RichText::new(tr("Preview — assembled system prompt")).strong(),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Token-preservation rules 2–7 are fixed and shown here.",
                            )
                            .small()
                            .weak(),
                        );
                        egui::ScrollArea::vertical()
                            .auto_shrink(false)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.prompt_editor_preview)
                                        .desired_width(f32::INFINITY)
                                        .font(egui::FontId::monospace(12.0)),
                                );
                            });
                    });
                });
            });
        if close {
            open = false;
        }
        if save {
            let target = if self.prompt_editor_target.trim().is_empty() {
                self.settings.default_target_lang.clone()
            } else {
                self.prompt_editor_target.clone()
            };
            let mut rules = self.settings.custom_style_rules.clone();
            if self.prompt_editor_style.trim().is_empty() {
                rules.remove(&target);
            } else {
                rules.insert(target.clone(), self.prompt_editor_style.trim().to_string());
            }
            self.settings.custom_style_rules = rules.clone();
            self.settings.custom_prompt_addendum = self.prompt_editor_addendum.clone();
            self.settings.custom_prompt_dials = self.prompt_editor_dials.clone();
            self.settings.player_gender = self.prompt_editor_gender.clone();
            crate::prompts::set_prompt_customizations(
                rules,
                self.prompt_editor_addendum.clone(),
                self.prompt_editor_dials.clone(),
            );
            crate::prompts::set_player_gender(&self.prompt_editor_gender);
            self.settings_state.reload_from_installed();
            self.settings_state.style_override_edit.clear();
            let _ = self.settings.save_settings();
            self.status_message = "Prompt customizations saved".into();
            open = false;
        }
        self.show_prompt_editor = open;
    }

    /// Import translations from any of the three TXT formats Python accepts,
    /// matching by numeric string ID (never by source text).
    fn import_txt_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Text files", &["txt"])
            .pick_file()
        else {
            return;
        };
        match crate::exports::import_txt(&path) {
            Ok(pairs) => {
                let map: std::collections::HashMap<u32, String> = pairs
                    .into_iter()
                    .map(|(id, _source, target)| (id, target))
                    .collect();
                let mut imported = 0usize;
                for row in &mut self.rows {
                    if let Ok(id) = u32::from_str_radix(row.string_id.trim(), 16) {
                        if let Some(target) = map.get(&id) {
                            row.translation = target.clone();
                            row.status = RowStatus::Translated;
                            imported += 1;
                        }
                    }
                }
                self.status_message = crate::trf!("Imported {imported} translation(s) from {arg0}", imported = imported, arg0 = path.display());
            }
            Err(e) => self.status_message = crate::trf!("TXT import failed: {e}", e = e),
        }
    }

    fn export_txt_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Text files", &["txt"])
            .save_file()
        else {
            return;
        };
        let rows: Vec<(String, String, String)> = self
            .rows
            .iter()
            .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
            .collect();
        let source_name = self
            .file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".into());
        match crate::exports::export_txt(
            &rows,
            &source_name,
            self.txt_export_translated_only,
            &path,
        ) {
            Ok(n) => self.status_message = crate::trf!(
                "Exported {n} string(s) to {path}",
                n = n,
                path = path.display(),
            ),
            Err(e) => self.status_message = crate::trf!("TXT export failed: {e}", e = e),
        }
    }

    fn draw_txt_export(&mut self, ctx: &egui::Context) {
        if !self.show_txt_export {
            return;
        }
        let mut open = self.show_txt_export;
        let mut export = false;
        let mut close = false;
        egui::Window::new("Export to TXT")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(tr("Export mode:"));
                ui.radio_value(&mut self.txt_export_translated_only, false, "All strings");
                ui.radio_value(&mut self.txt_export_translated_only, true, "Translated only");
                ui.separator();
                ui.horizontal(|ui| {
                    export = ui.button(tr("Export…")).clicked();
                    if ui.button(tr("Cancel")).clicked() {
                        close = true;
                    }
                });
            });
        if close {
            open = false;
        }
        self.show_txt_export = open;
        if export {
            self.export_txt_file();
        }
    }

    /// OK/failure colour, switched to blue/amber for colour-blind users.
    fn hover_help(&self, short: &str, long: &str) -> String {
        if self.whats_this_mode {
            long.to_string()
        } else {
            short.to_string()
        }
    }

    fn status_color(&self, ok: bool) -> egui::Color32 {
        if self.settings.color_blind_mode {
            if ok {
                egui::Color32::from_rgb(80, 150, 240)
            } else {
                egui::Color32::from_rgb(235, 185, 40)
            }
        } else if ok {
            egui::Color32::from_rgb(120, 200, 120)
        } else {
            egui::Color32::from_rgb(220, 90, 90)
        }
    }

    fn run_update_check(&mut self) -> String {
        let slot: SlotMutex<Result<Option<(String, String)>, String>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let slot_for_thread = slot.clone();
        let current = env!("CARGO_PKG_VERSION").to_string();
        std::thread::spawn(move || {
            let outcome = match crate::updater::check_for_update(&current) {
                Ok(Some((tag, changelog, _assets))) => Ok(Some((tag, changelog))),
                Ok(None) => Ok(None),
                Err(crate::updater::UpdateError::None) => Ok(None),
                Err(crate::updater::UpdateError::Network(e)) => Err(e),
            };
            if let Ok(mut guard) = slot_for_thread.lock() {
                *guard = Some(outcome);
            }
        });
        self.update_result = Some(slot);
        "Checking for updates…".into()
    }

    fn draw_update(&mut self, ctx: &egui::Context) {
        if !self.show_update {
            return;
        }
        let mut open = self.show_update;
        let mut close = false;
        egui::Window::new("Update available")
            .open(&mut open)
            .default_width(680.0)
            .default_height(420.0)
            .show(ctx, |ui| {
                ui.heading(crate::trfp!("Version {}", self.update_tag));
                ui.label(
                    "https://github.com/0xra0/bethesda-strings-editor/releases",
                );
                ui.separator();
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.update_changelog)
                            .desired_width(f32::INFINITY)
                            .font(egui::FontId::monospace(12.0)),
                    );
                });
                if ui.button(tr("Close")).clicked() {
                    close = true;
                }
            });
        if close {
            open = false;
        }
        self.show_update = open;
    }

    /// Small modal for adding one glossary term without opening the editor.
    /// First-run tip card; dismissed once and remembered in `tips_shown`.
    fn draw_welcome(&mut self, ctx: &egui::Context) {
        if !self.show_welcome {
            return;
        }
        let mut open = true;
        let mut dismiss = false;
        let started = self
            .welcome_opened_at
            .get_or_insert_with(std::time::Instant::now);
        let fade = ((started.elapsed().as_secs_f32() / 0.35).clamp(0.0, 1.0) * 255.0) as u8;
        let base = ctx.style().visuals.window_fill;
        let frame = egui::Frame::window(&ctx.style()).fill(egui::Color32::from_rgba_unmultiplied(
            base.r(), base.g(), base.b(), fade,
        ));
        egui::Window::new(tr("Welcome to Bethesda Strings Editor"))
            .frame(frame)
            .open(&mut open)
            .default_width(480.0)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(tr("Open a .strings/.dlstrings file or a Starfield plugin, then:"));
                ui.label(format!("• {}", tr("Pick source and target languages in Settings → Language.")));
                ui.label(format!(
                    "• {}",
                    tr("Set a Strata URL/model (or a claude-* model) in Settings → Backend.")
                ));
                ui.label(format!(
                    "• {}",
                    tr("Translate, review the Quality Results, then save to a new path.")
                ));
                ui.separator();
                if ui.button(tr("Got it")).clicked() {
                    dismiss = true;
                }
            });
        if dismiss || !open {
            self.show_welcome = false;
            if !self.settings.tips_shown.iter().any(|t| t == "welcome-v1") {
                self.settings.tips_shown.push("welcome-v1".into());
                let _ = self.settings.save_settings();
            }
        }
    }

    fn draw_quick_add_term(&mut self, ctx: &egui::Context) {
        if !self.show_quick_add_term {
            return;
        }
        let mut open = self.show_quick_add_term;
        let mut add = false;
        egui::Window::new(tr("Quick Add Glossary Term"))
            .open(&mut open)
            .default_width(420.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(tr("Add a source → target pair to the global glossary."))
                        .small()
                        .weak(),
                );
                ui.horizontal(|ui| {
                    ui.label(tr("Source:"));
                    ui.add(egui::TextEdit::singleline(&mut self.quick_add_source).desired_width(180.0));
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Target:"));
                    ui.add(egui::TextEdit::singleline(&mut self.quick_add_target).desired_width(180.0));
                });
                ui.horizontal(|ui| {
                    ui.label(tr("Category:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.quick_add_category).desired_width(180.0),
                    );
                });
                ui.separator();
                if ui
                    .add_enabled(
                        !self.quick_add_source.trim().is_empty()
                            && !self.quick_add_target.trim().is_empty(),
                        egui::Button::new(tr("Add term")),
                    )
                    .clicked()
                {
                    add = true;
                }
            });
        if add {
            if let Some(glossary) = &self.glossary {
                let mut guard = glossary.lock().unwrap();
                guard.global_glossary.add_entry(crate::glossary::GlossaryEntry::new(
                    self.quick_add_source.trim(),
                    self.quick_add_target.trim(),
                ));
                self.status_message = match guard.global_glossary.save_json(None) {
                    Ok(()) => tr("Glossary term added").to_string(),
                    Err(e) => crate::trf!("Glossary save failed: {e}", e = e),
                };
            }
            self.quick_add_source.clear();
            self.quick_add_target.clear();
            self.quick_add_category.clear();
        }
        self.show_quick_add_term = open;
    }

    fn draw_whats_this(&mut self, ctx: &egui::Context) {
        if !self.show_whats_this {
            return;
        }
        let mut open = self.show_whats_this;
        egui::Window::new("What's This")
            .open(&mut open)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.heading(tr("Guide to the editor"));
                for line in [
                    "String table — click a row to edit it; double-click approves it.",
                    "Translation — run batches, quality checks, glossary/TM tools.",
                    "Tools — width-fit, fonts, VMAD, version diffs, official TM, plugins.",
                    "Visual preview — shows the selected line in its in-game widget and its width budget.",
                    "Audio — original voice clip and TTS timing for one FormID.",
                    "Ctrl+K opens the command palette; F1 lists all shortcuts.",
                ] {
                    ui.label(crate::trf!("• {line}", line = line));
                }
            });
        self.show_whats_this = open;
    }

    fn draw_speaker(&mut self, ctx: &egui::Context) {
        if !self.show_speaker {
            return;
        }
        if self.speaker_voices != self.audio.voice_types {
            self.speaker_voices = self.audio.voice_types.clone();
        }
        let voices = self.speaker_voices.clone();
        let speakers = crate::speaker_map::describe_voice_types(&voices);
        let mut open = self.show_speaker;
        egui::Window::new("Speaker Panel")
            .open(&mut open)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr("FormID:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.speaker_form_id).desired_width(140.0),
                    );
                    if ui.button(tr("Look up")).clicked() {
                        self.audio.form_id_text = self.speaker_form_id.clone();
                        let slots = self.audio_slots.clone();
                        self.audio.resolve_form_id(&slots);
                    }
                });
                ui.separator();
                if speakers.is_empty() {
                    ui.label(tr("No speaker resolved for this FormID."));
                } else {
                    for s in &speakers {
                        ui.heading(&s.display_name);
                        ui.label(format!(
                            "{} · {} · {}",
                            if s.gender.is_empty() { "?" } else { &s.gender },
                            if s.faction.is_empty() { "—" } else { &s.faction },
                            s.category
                        ));
                        ui.label(
                            egui::RichText::new(&s.raw).small().weak(),
                        );
                        ui.separator();
                    }
                }
            });
        self.show_speaker = open;
    }

    /// Vim `@`: replay the recorded macro on the selected row only.
    fn replay_macro_on_selected(&mut self) {
        use crate::macro_recorder::{MacroRow, MacroStatus};
        let Some(index) = self.selected else {
            self.status_message = "Select a row before replaying a macro".into();
            return;
        };
        if self.macro_recorder.steps().is_empty() {
            self.status_message = "No macro recorded yet (press q)".into();
            return;
        }
        let Some(row) = self.rows.get(index) else { return };
        let mut probe = MacroRow {
            source: row.source.clone(),
            translation: row.translation.clone(),
            status: match row.status {
                RowStatus::Pending => MacroStatus::Pending,
                RowStatus::Translated => MacroStatus::Translated,
                RowStatus::Approved => MacroStatus::Approved,
            },
        };
        if self.macro_recorder.apply_to_row(&mut probe) {
            if let Some(row) = self.rows.get_mut(index) {
                row.translation = probe.translation;
                row.status = match probe.status {
                    MacroStatus::Pending => RowStatus::Pending,
                    MacroStatus::Translated => RowStatus::Translated,
                    MacroStatus::Approved => RowStatus::Approved,
                };
            }
            self.status_message = "Macro replayed on the selected row".into();
        } else {
            self.status_message = "Macro matched nothing on this row".into();
        }
    }

    fn load_protected_terms(&mut self) {
        let path = crate::settings::config_dir().join("protected_terms.txt");
        self.protected_terms_edit.clear();
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let (term, category) = line
                    .split_once(',')
                    .map(|(a, b)| (a.trim(), b.trim()))
                    .unwrap_or((line, "custom"));
                self.protected_terms_edit
                    .push((term.to_string(), category.to_string()));
            }
        }
    }

    fn draw_protected_terms(&mut self, ctx: &egui::Context) {
        if !self.show_protected_terms {
            return;
        }
        let mut open = self.show_protected_terms;
        let mut save = false;
        let mut remove: Option<usize> = None;
        let mut close = false;
        egui::Window::new("Protected Terms")
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(
                    "Terms here are locked before every AI call (Term,Category per line).",
                );
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        let mut i = 0;
                        while i < self.protected_terms_edit.len() {
                            let (term, category) = self.protected_terms_edit[i].clone();
                            ui.horizontal(|ui| {
                                ui.label(term);
                                ui.label(
                                    egui::RichText::new(category).small().weak(),
                                );
                                if ui.small_button("✕").clicked() {
                                    remove = Some(i);
                                }
                            });
                            i += 1;
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.protected_new_term)
                            .hint_text(tr("Term"))
                            .desired_width(180.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.protected_new_category)
                            .hint_text(tr("Category"))
                            .desired_width(120.0),
                    );
                    if ui.button(tr("Add")).clicked() {
                        let term = self.protected_new_term.trim().to_string();
                        if !term.is_empty() {
                            let category = if self.protected_new_category.trim().is_empty() {
                                "custom".to_string()
                            } else {
                                self.protected_new_category.trim().to_string()
                            };
                            self.protected_terms_edit.push((term, category));
                            self.protected_new_term.clear();
                            self.protected_new_category.clear();
                        }
                    }
                });
                ui.horizontal(|ui| {
                    save = ui.button(tr("Save")).clicked();
                    if ui.button(tr("Close")).clicked() {
                        close = true;
                    }
                });
            });
        if let Some(i) = remove {
            if i < self.protected_terms_edit.len() {
                self.protected_terms_edit.remove(i);
            }
        }
        if save {
            let path = crate::settings::config_dir().join("protected_terms.txt");
            let mut text = String::from("# User-protected terms, one per line: Term,Category\n");
            for (term, category) in &self.protected_terms_edit {
                text.push_str(&crate::trf!("{term},{category}\n", term = term, category = category));
            }
            match std::fs::write(&path, text) {
                Ok(()) => self.status_message = crate::trfp!("Saved {} protected term(s)", self.protected_terms_edit.len()),
                Err(e) => self.status_message = crate::trf!("Protected terms save failed: {e}", e = e),
            }
        }
        if close {
            open = false;
        }
        self.show_protected_terms = open;
    }

    fn draw_glossary_suggest(&mut self, ctx: &egui::Context) {
        if !self.show_glossary_suggest {
            return;
        }
        let source = self
            .selected
            .and_then(|i| self.rows.get(i))
            .map(|r| r.source.clone())
            .unwrap_or_default();
        let mut suggestions: Vec<(String, String)> = Vec::new();
        if let Some(manager) = &self.glossary {
            let guard = manager.lock().unwrap();
            for (_start, _end, term) in guard.find_terms_in_text(&source) {
                if let Some((_, entry)) = guard.all_entries().into_iter().find(|(_, e)| {
                    e.source_term.eq_ignore_ascii_case(&term)
                }) {
                    suggestions.push((entry.source_term.clone(), entry.target_term.clone()));
                }
            }
        }
        let mut open = self.show_glossary_suggest;
        egui::Window::new("Glossary Suggestions")
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(tr("Canonical terms found in the selected source string:"));
                ui.separator();
                if suggestions.is_empty() {
                    ui.label(tr("No glossary term appears in this string."));
                }
                for (source_term, target_term) in &suggestions {
                    ui.horizontal(|ui| {
                        ui.label(crate::trf!("{source_term} → {target_term}", source_term = source_term, target_term = target_term));
                        if ui.small_button("Insert").clicked() {
                            if let Some(index) = self.selected {
                                if let Some(row) = self.rows.get_mut(index) {
                                    if !row.translation.is_empty() {
                                        row.translation.push(' ');
                                    }
                                    row.translation.push_str(target_term);
                                    row.status = RowStatus::Translated;
                                }
                            }
                        }
                    });
                }
            });
        self.show_glossary_suggest = open;
    }

    /// Draw the configured wallpaper behind every panel. The image is decoded
    /// once and cached until the path changes.
    fn paint_background(&mut self, ctx: &egui::Context) {
        use egui::{Color32, ColorImage, TextureOptions};
        if !self.settings.background_enabled || self.settings.background_path.trim().is_empty() {
            return;
        }
        let path = self.settings.background_path.clone();
        let need_reload = self
            .background_texture
            .as_ref()
            .is_none_or(|(cached, _)| cached != &path);
        if need_reload {
            let texture = image::open(&path).ok().map(|img| {
                let rgb = img.to_rgb8();
                let (w, h) = rgb.dimensions();
                let pixels = rgb
                    .pixels()
                    .map(|p| Color32::from_rgb(p[0], p[1], p[2]))
                    .collect();
                let image = ColorImage::new([w as usize, h as usize], pixels);
                ctx.load_texture("background", image, TextureOptions::LINEAR)
            });
            self.background_texture = texture.map(|t| (path.clone(), t));
        }
        let Some((_, texture)) = &self.background_texture else {
            return;
        };
        let rect = ctx.content_rect();
        let alpha = (self.settings.background_opacity.clamp(0.05, 0.9) * 255.0) as u8;
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
        let fit = self.settings.background_fit_mode.as_str();
        egui::Area::new(egui::Id::new("background_wallpaper"))
            .order(egui::Order::Background)
            .fixed_pos(rect.min)
            .movable(false)
            .interactable(false)
            .show(ctx, |ui| {
                let [tw, th] = texture.size();
                let (iw, ih) = (tw as f32, th as f32);
                let scale = if fit == "fill" {
                    (rect.width().max(1.0) / iw).max(rect.height().max(1.0) / ih)
                } else if fit == "stretch" {
                    rect.width() / iw
                } else {
                    (rect.width() / iw).min(rect.height() / ih)
                };
                let size = egui::vec2(iw * scale, ih * scale);
                if fit == "stretch" {
                    ui.painter().image(
                        texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        tint,
                    );
                } else {
                    let centered = egui::Rect::from_center_size(rect.center(), size);
                    ui.painter().image(
                        texture.id(),
                        centered,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        tint,
                    );
                }
            });
    }

    fn show_toast(&mut self, message: String) {
        self.toasts
            .push((message, std::time::Instant::now() + std::time::Duration::from_secs(4)));
    }

    fn draw_overlays(&mut self, ctx: &egui::Context, hover_valid: bool) {
        let now = std::time::Instant::now();
        self.toasts.retain(|(_, until)| *until > now);
        if hover_valid {
            let rect = ctx.content_rect();
            egui::Area::new(egui::Id::new("drop_overlay"))
                .fixed_pos(rect.min)
                .movable(false)
                .interactable(false)
                .show(ctx, |ui| {
                    ui.set_min_size(rect.size());
                    ui.painter().rect_filled(
                        rect,
                        0.0,
                        egui::Color32::from_rgba_unmultiplied(16, 185, 129, 48),
                    );
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Drop to open",
                        egui::FontId::proportional(28.0),
                        egui::Color32::from_rgb(120, 255, 180),
                    );
                });
        }
        let toasts = self.toasts.clone();
        for (i, (message, until)) in toasts.iter().enumerate() {
            let remaining = until.saturating_duration_since(now).as_secs_f32();
            let alpha = (remaining / 0.5).clamp(0.0, 1.0);
            let colour = egui::Color32::from_rgba_unmultiplied(
                0x20,
                0x24,
                0x2b,
                (230.0 * alpha) as u8,
            );
            egui::Area::new(egui::Id::new(("toast", i)))
                .anchor(
                    egui::Align2::RIGHT_BOTTOM,
                    egui::vec2(-16.0, -20.0 - i as f32 * 44.0),
                )
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(colour)
                        .corner_radius(6.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.colored_label(egui::Color32::WHITE, message);
                        });
                });
        }
    }
}

fn supported_drop_path(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("strings" | "dlstrings" | "ilstrings" | "esp" | "esm" | "esl" | "ba2" | "txt")
    )
}

impl eframe::App for EditorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        crate::theme::apply_theme(ctx, &self.settings.theme, &self.custom_themes);
        self.paint_background(ctx);
        // Drag & drop open with the same extension filter as the file dialog.
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path {
                if let Err(e) = self.open_file(&path) {
                    self.show_toast(crate::trf!("Open failed: {e}", e = e));
                }
            }
        }
        let hover_valid = ctx.input(|i| {
            i.raw.hovered_files.iter().any(|f| {
                f.path
                    .as_ref()
                    .map(|p| supported_drop_path(p))
                    .unwrap_or(false)
            })
        });
        self.poll_batch();
        self.poll_ai_qc();
        self.poll_chat();
        self.poll_batch_folder();
        self.poll_sso_request();
        self.consume_sso_slots();
        self.poll_update_check();
        self.strata_health_tick();
        self.poll_gpu();
        // Repaint while a batch runs.
        if self.batch_running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        // ── menu bar ──
        // Settings window (modal-ish overlay); Save writes settings + prompt state.
        let theme_names = self.theme_names();
        if crate::settings_window::draw(
            ctx,
            &mut self.settings_state,
            &mut self.settings,
            &theme_names,
        ) {
            self.apply_settings();
        }
        if self.settings_state.open_theme_editor {
            self.settings_state.open_theme_editor = false;
            self.show_theme_editor = true;
        }
        if self.settings_state.open_prompt_editor {
            self.settings_state.open_prompt_editor = false;
            self.open_prompt_editor();
        }

        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button(tr("File"), |ui| {
                    if ui.button(tr("Open…")).clicked() {
                        ui.close();
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter(
                                "Bethesda files",
                                &[
                                    "strings",
                                    "dlstrings",
                                    "ilstrings",
                                    "esp",
                                    "esm",
                                    "esl",
                                    "txt",
                                ],
                            )
                            .set_directory(&self.settings.last_open_dir)
                            .pick_file()
                        {
                            if let Err(e) = self.open_file(&path) {
                                self.status_message = crate::trf!("Open failed: {e}", e = e);
                            }
                        }
                    }
                    if ui
                        .add_enabled(self.loaded.is_some(), egui::Button::new(tr("Save")))
                        .clicked()
                    {
                        ui.close();
                        if let Err(e) = self.save_file(None) {
                            self.status_message = crate::trf!("Save failed: {e}", e = e);
                        }
                    }
                    if ui
                        .add_enabled(self.loaded.is_some(), egui::Button::new(tr("Save As…")))
                        .clicked()
                    {
                        ui.close();
                        if let Some(path) = rfd::FileDialog::new().save_file() {
                            if let Err(e) = self.save_file(Some(&path)) {
                                self.status_message = crate::trf!("Save failed: {e}", e = e);
                            }
                        }
                    }
                    ui.separator();
                    ui.menu_button(tr("Open Recent"), |ui| {
                        let recent = self.settings.recent_files.clone();
                        if recent.is_empty() {
                            ui.label(egui::RichText::new(tr("No recent files")).weak());
                        }
                        for path in recent {
                            if ui.button(path.clone()).clicked() {
                                ui.close();
                                if let Err(e) = self.open_file(std::path::Path::new(&path)) {
                                    self.status_message = crate::trf!("Open failed: {e}", e = e);
                                }
                            }
                        }
                    });
                    ui.separator();
                    if ui.button(tr("Import XML (SST)…")).clicked() {
                        ui.close();
                        self.import_sst_file();
                    }
                    if ui.button(tr("Export XML (SST)…")).clicked() {
                        ui.close();
                        self.export_sst_file();
                    }
                    if ui.button(tr("Import from TXT…  (Ctrl+I)")).clicked() {
                        ui.close();
                        self.import_txt_file();
                    }
                    if ui.button(tr("Export to TXT…  (Ctrl+E)")).clicked() {
                        ui.close();
                        self.show_txt_export = true;
                    }
                    if ui
                        .add_enabled(
                            !self.tm.is_empty(),
                            egui::Button::new(tr("Export Translation Memory as TMX…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.export_tmx_file();
                    }
                    if ui
                        .add_enabled(
                            !self.rows.is_empty(),
                            egui::Button::new(tr("Export Training Data (JSONL)…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.export_training_file();
                    }
                    ui.separator();
                    if ui.button(tr("Export Settings…")).clicked() {
                        ui.close();
                        self.export_settings_file();
                    }
                    if ui.button(tr("Import Settings…")).clicked() {
                        ui.close();
                        self.import_settings_file();
                    }
                    ui.separator();
                    if ui.button(tr("Sessions…")).clicked() {
                        ui.close();
                        self.show_sessions = true;
                    }
                    ui.separator();
                    if ui.button(tr("Quit")).clicked() {
                        ui.close();
                        let _ = self.settings.save_settings();
                        std::process::exit(0);
                    }
                });
                ui.menu_button(tr("Edit"), |ui| {
                    if ui.button(tr("Find & Replace…  (Ctrl+F)")).clicked() {
                        ui.close();
                        self.search.open = true;
                        self.search.stale = true;
                    }
                    ui.separator();
                    if ui
                        .add_enabled(
                            self.selected.is_some(),
                            egui::Button::new(tr("Copy Source → Translation  (Ctrl+Shift+V)")),
                        )
                        .clicked()
                    {
                        ui.close();
                        if let Some(index) = self.selected {
                            let source = self.rows.get(index).map(|r| r.source.clone());
                            if let (Some(source), Some(row)) = (source, self.rows.get_mut(index)) {
                                row.translation = source;
                                row.status = RowStatus::Translated;
                            }
                        }
                    }
                });
                ui.menu_button(tr("Translation"), |ui| {
                    let target_name = language_name(&self.settings.default_target_lang);
                    if ui
                        .add_enabled(
                            self.loaded.is_some() && !self.batch_running,
                            egui::Button::new(crate::trf!("Translate All Pending ({target_name})", target_name = target_name)),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.start_translation(false);
                    }
                    if ui
                        .add_enabled(
                            self.selected.is_some() && !self.batch_running,
                            egui::Button::new(tr("Translate Selected")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.start_translation(true);
                    }
                    if ui
                        .add_enabled(self.batch_running, egui::Button::new(tr("Cancel batch")))
                        .clicked()
                    {
                        ui.close();
                        self.cancel_batch();
                    }
                    ui.separator();
                    if ui.button(tr("Browse NexusMods…")).clicked() {
                        ui.close();
                        self.nexus_browser.open = true;
                    }
                    ui.separator();
                    if ui.button(tr("Run Quality Check")).clicked() {
                        ui.close();
                        self.run_quality_check();
                    }
                    if ui
                        .add_enabled(
                            !self.quality_reports.is_empty(),
                            egui::Button::new(tr("Quality Results…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.show_quality = true;
                    }
                    if ui
                        .add_enabled(
                            self.selected.is_some(),
                            egui::Button::new(tr("Diff Source vs Translation")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.show_diff = true;
                    }
                    if ui
                        .add_enabled(
                            self.selected.is_some(),
                            egui::Button::new(tr("Ask Claude about this string…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.show_chat = true;
                    }
                    if ui
                        .add_enabled(self.selected.is_some(), egui::Button::new(tr("Audio Preview…")))
                        .clicked()
                    {
                        ui.close();
                        self.open_audio_panel();
                    }
                    if ui
                        .add_enabled(
                            self.selected.is_some(),
                            egui::Button::new(tr("Visual Context Preview…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.show_preview = true;
                    }
                    if ui.button(tr("Lore Library…")).clicked() {
                        ui.close();
                        self.show_lore = true;
                    }
                    if ui.button(tr("Macros…  (Ctrl+M)")).clicked() {
                        ui.close();
                        self.show_macros = true;
                    }
                    if ui
                        .add_enabled(
                            self.settings.enable_ai_qc
                                && !self.ai_qc_running
                                && !self.rows.is_empty(),
                            egui::Button::new(tr("AI Quality Check (Strata)")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.start_ai_qc();
                    }
                    if ui.button(tr("Pre-translation Analysis…")).clicked() {
                        ui.close();
                        self.refresh_estimates();
                        self.show_estimator = true;
                    }
                    if ui.button(tr("Check Spelling")).clicked() {
                        ui.close();
                        self.run_spell_check();
                    }
                    if ui.button(tr("Check Gender Agreement")).clicked() {
                        ui.close();
                        self.run_gender_check();
                    }
                    if ui.button(tr("Check Consistency…")).clicked() {
                        ui.close();
                        let rows: Vec<(String, String, String)> = self
                            .rows
                            .iter()
                            .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
                            .collect();
                        self.consistency_groups =
                            crate::quality::find_inconsistencies(&rows, 300, 2, 500);
                        self.status_message = format!(
                            "{} inconsistent source string(s)",
                            self.consistency_groups.len()
                        );
                        self.show_consistency = true;
                    }
                    if ui
                        .add_enabled(
                            !self.quality_reports.is_empty(),
                            egui::Button::new(tr("Auto-fix Issues")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.run_auto_fix();
                    }
                    ui.separator();
                    if ui.button(tr("Find Player-Referring Strings")).clicked() {
                        ui.close();
                        self.select_player_referring_rows();
                    }
                    if ui.button(tr("Prompt Editor…")).clicked() {
                        ui.close();
                        self.open_prompt_editor();
                    }
                    if ui.button(tr("Glossary Suggestions…")).clicked() {
                        ui.close();
                        self.show_glossary_suggest = true;
                    }
                    if ui.button(tr("Protected Terms…")).clicked() {
                        ui.close();
                        self.load_protected_terms();
                        self.show_protected_terms = true;
                    }
                    if ui.button(tr("Speaker Panel…")).clicked() {
                        ui.close();
                        self.show_speaker = true;
                    }
                    if ui.button(tr("Character Profiles…")).clicked() {
                        ui.close();
                        self.show_profiles = true;
                    }
                    if ui
                        .add_enabled(
                            !self.rows.is_empty(),
                            egui::Button::new(tr("Discover Protected Terms…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.refresh_discovered_terms();
                    }
                    if ui
                        .add_enabled(
                            self.companion.is_some(),
                            egui::Button::new(tr("Companion Strings…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.show_companion = true;
                    }
                    if ui
                        .add_enabled(
                            !self.quality_reports.is_empty(),
                            egui::Button::new(tr("Export Quality Report…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.export_quality_report();
                    }
                    if ui
                        .add_enabled(
                            !self.rows.is_empty(),
                            egui::Button::new(tr("Import Quality Report…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.import_quality_report();
                    }
                    if ui.button(tr("Glossary Editor…")).clicked() {
                        ui.close();
                        self.show_glossary = true;
                    }
                    if ui.button(tr("Tools…")).clicked() {
                        ui.close();
                        self.tools_state.open = true;
                    }
                    if ui
                        .add_enabled(
                            !self.tm.is_empty(),
                            egui::Button::new(tr("Browse Translation Memory…")),
                        )
                        .clicked()
                    {
                        ui.close();
                        self.show_tm_browser = true;
                    }
                });
                if ui
                    .button(tr("Settings…"))
                    .on_hover_text(self.hover_help(
                        &tr("Backend, languages, prompts, appearance and security"),
                        &tr("Opens Settings. Backend selects Strata, an OpenAI-compatible server such as Ollama, or Claude; Language picks source/target; Prompt edits rules; Security controls cache encryption."),
                    ))
                    .clicked()
                {
                    self.settings_state.reload_from_installed();
                    self.settings_state.open = true;
                }
                ui.menu_button(tr("Windows"), |ui| {
                    ui.checkbox(&mut self.tools_state.open, tr("Tools"));
                    ui.checkbox(&mut self.settings_state.open, tr("Settings"));
                    ui.checkbox(&mut self.search.open, tr("Find & Replace"));
                    ui.checkbox(&mut self.show_quality, tr("Quality Results"));
                    ui.checkbox(&mut self.show_glossary, tr("Glossary"));
                    ui.checkbox(&mut self.show_glossary_suggest, tr("Glossary Suggestions"));
                    ui.checkbox(&mut self.show_protected_terms, tr("Protected Terms"));
                    ui.checkbox(&mut self.show_speaker, tr("Speaker Panel"));
                    ui.checkbox(&mut self.show_lore, tr("Lore Library"));
                    ui.checkbox(&mut self.show_sessions, tr("Sessions"));
                    ui.checkbox(&mut self.show_macros, tr("Macros"));
                    ui.checkbox(&mut self.show_preview, tr("Visual Context Preview"));
                    ui.checkbox(&mut self.show_diff, tr("Version Diff"));
                    ui.checkbox(&mut self.show_tm_browser, tr("Translation Memory"));
                    ui.checkbox(&mut self.audio.open, tr("Audio / Voice"));
                    ui.checkbox(&mut self.nexus_browser.open, tr("NexusMods Browser"));
                });
                ui.menu_button(tr("Help"), |ui| {
                    ui.checkbox(
                        &mut self.whats_this_mode,
                        tr("What's This mode (longer hover help)"),
                    );
                    if ui.button(tr("What's This…")).clicked() {
                        ui.close();
                        self.show_whats_this = true;
                    }
                    if ui.button(tr("Check for Updates…")).clicked() {
                        ui.close();
                        self.status_message = self.run_update_check();
                    }
                    if ui.button(tr("Keyboard Shortcuts…  (F1)")).clicked() {
                        ui.close();
                        self.show_shortcuts = true;
                    }
                    if ui.button(tr("About…")).clicked() {
                        ui.close();
                        self.show_about = true;
                    }
                });
                ui.menu_button(tr("Theme"), |ui| {
                    for (i, theme) in THEMES.iter().enumerate() {
                        if ui.selectable_label(self.theme_index == i, *theme).clicked() {
                            self.theme_index = i;
                            self.settings.theme = theme.to_string();
                            let _ = self.settings.save_settings();
                        }
                    }
                    ui.separator();
                    ui.menu_button(tr("Target language"), |ui| {
                        for (name, code) in SUPPORTED_LANGUAGES {
                            if ui
                                .selectable_label(self.settings.default_target_lang == *code, *name)
                                .clicked()
                            {
                                self.settings.default_target_lang = code.to_string();
                                self.settings.target_encoding = match *code {
                                    "uk" | "ru" => "windows-1251".into(),
                                    "pl" | "cs" => "windows-1250".into(),
                                    _ => "windows-1252".into(),
                                };
                                let _ = self.settings.save_settings();
                            }
                        }
                    });
                });
            });
        });

        // ── toolbar ──
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&self.file_name).strong());
                if !self.file_name.is_empty() {
                    ui.label(format!("({:?})", self.mode));
                }
                ui.separator();
                ui.checkbox(&mut self.filter_untranslated_only, tr("Untranslated only"))
                    .on_hover_text(self.hover_help(
                        &tr("Show only rows with no translation yet"),
                        &tr("Filters the table to pending rows. Use F7 to jump to the next untranslated row without changing the filter."),
                    ));
                ui.separator();
                if ui
                    .button(tr("🔍 Quality Check"))
                    .on_hover_text(self.hover_help(
                        &tr("Run mechanical checks on every translated row"),
                        &tr("Scans translations for broken tags, placeholders, source-language leakage, length and newline mismatches, AI repetition and gender agreement. Results open in a separate window."),
                    ))
                    .clicked()
                {
                    self.run_quality_check();
                }
                if ui
                    .add_enabled(
                        !self.quality_reports.is_empty(),
                        egui::Button::new(tr("🔧 Auto-fix")),
                    )
                    .on_hover_text(self.hover_help(
                        &tr("Repair rows flagged by the quality check"),
                        &tr("Applies safe mechanical fixes such as restoring dropped formatting tokens and Korean particles. Critical issues still require a retranslation or manual edit."),
                    ))
                    .clicked()
                {
                    self.run_auto_fix();
                }
            });
        });

        // ── status bar ──
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let total = self.rows.len();
                let done = self
                    .rows
                    .iter()
                    .filter(|r| !r.translation.is_empty())
                    .count();
                let pct = (done * 100).checked_div(total).unwrap_or(0);
                if total > 0 {
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .animate(true)
                            .desired_width(120.0),
                    );
                }
                ui.label(crate::trf!(
                    "Total {total} · Done {done} ({pct}%) · Left {left}",
                    total = total,
                    done = done,
                    pct = pct,
                    left = total - done,
                ));
                ui.separator();
                if self.batch_running {
                    ui.spinner();
                    ui.label(crate::trf!(
                        "Translating {done}/{total}…",
                        done = self.batch_done,
                        total = self.batch_total,
                    ));
                } else {
                    ui.label(&self.status_message);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Backend indicator: the model name plus a liveness dot, so a
                    // dead Strata server is visible before a batch is started.
                    let online = *self.strata_online.lock().unwrap();
                    let (dot, mut colour) = match online {
                        Some(true) => ("●", self.status_color(true)),
                        Some(false) => ("●", self.status_color(false)),
                        None => ("○", egui::Color32::GRAY),
                    };
                    // Gentle pulse so a live backend reads as active without
                    // competing with the table for attention.
                    if online.is_some() {
                        let t = ctx.input(|i| i.time);
                        let alpha = (170.0 + 85.0 * (t * 2.0).sin().abs()) as u8;
                        colour = egui::Color32::from_rgba_unmultiplied(
                            colour.r(), colour.g(), colour.b(), alpha,
                        );
                    }
                    ui.colored_label(colour, dot)
                        .on_hover_text(self.hover_help(
                            &tr("Local Strata server status"),
                            &tr("Green means the configured OpenAI-compatible server answered a probe; amber/red means it did not. Translate from the Settings → Backend tab to change the URL or model."),
                        ));
                    ui.label(egui::RichText::new(&self.settings.strata_model).small());
                    ui.label(egui::RichText::new(tr("Strata")).small().weak());
                    if !self.gpu_label.is_empty() {
                        ui.separator();
                        ui.label(egui::RichText::new(&self.gpu_label).small().weak());
                    }
                });
            });
        });

        // ── editor pane ──
        egui::SidePanel::right("editor")
            .resizable(true)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.heading(tr("String editor"));
                ui.separator();
                if let Some(sel) = self.selected {
                    let has_qc_issue = self.row_has_quality_issue(sel).map(|r| r.issues.len());
                    if let Some(row) = self.rows.get_mut(sel) {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&row.string_id).strong());
                            ui.label(egui::RichText::new(&row.kind).weak());
                            ui.label(format!("{} chars", row.length));
                            if let Some(n) = has_qc_issue {
                                ui.colored_label(egui::Color32::RED, crate::trf!("⚠ {n} issue(s)", n = n));
                            }
                        });
                        ui.separator();
                        ui.group(|ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new(tr("Source")).weak());
                            let mut src = row.source.clone();
                            ui.add(
                                egui::TextEdit::multiline(&mut src)
                                    .desired_rows(4)
                                    .interactive(false),
                            );
                        });
                        ui.add_space(4.0);
                        ui.group(|ui| {
                            ui.set_min_width(ui.available_width());
                            ui.label(egui::RichText::new(tr("Translation")).weak());
                            let status_before = row.status;
                            let source_for_learning = row.source.clone();
                            let translated_before = row.translation.clone();
                            if ui
                                .add(
                                    egui::TextEdit::multiline(&mut row.translation).desired_rows(5),
                                )
                                .changed()
                            {
                                // A manual edit of an already-AI-translated row is
                                // the learning signal: it tells the estimator which
                                // source features keep needing human attention.
                                if status_before == RowStatus::Translated
                                    && row.translation != translated_before
                                {
                                    if let Some(estimator) = &mut self.estimator {
                                        let lang = self.settings.default_source_lang.clone();
                                        estimator
                                            .record_correction(&source_for_learning, Some(&lang));
                                    }
                                }
                                row.status = if row.translation.is_empty() {
                                    RowStatus::Pending
                                } else {
                                    RowStatus::Translated
                                };
                            }
                            ui.horizontal(|ui| {
                                if ui.button(tr("✓ Approve (Ctrl+Enter)")).clicked()
                                    && !row.translation.is_empty()
                                {
                                    row.status = RowStatus::Approved;
                                }
                                if ui.button(tr("✗ Clear (Del)")).clicked() {
                                    row.translation.clear();
                                    row.status = RowStatus::Pending;
                                }
                            });
                        });
                    }
                } else {
                    ui.label(tr("Select a row to edit it."));
                }
            });

        // ── string table ──
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("🔍"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter_text)
                        .hint_text(tr("Filter (ID, source or translation)…"))
                        .desired_width(ui.available_width() - 60.0),
                );
            });
            ui.separator();

            let visible = self.visible_row_indices();
            let row_h = ui.text_style_height(&egui::TextStyle::Body);
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(
                ui,
                row_h,
                visible.len(),
                |ui, range| {
                    for vi in range {
                        let row_index = visible[vi];
                        let Some(row) = self.rows.get(row_index) else {
                            continue;
                        };
                        let selected = self.selected == Some(row_index);
                        let status_mark = match row.status {
                            // Pending rows show the complexity tier instead of a
                            // bare circle: it tells the translator what to expect
                            // *before* spending a model call.
                            RowStatus::Pending => self
                                .estimator_reports
                                .get(&row_index)
                                .map(|r| r.status_icon())
                                .unwrap_or("○"),
                            RowStatus::Translated => "●",
                            RowStatus::Approved => "✓",
                        };
                        let has_qc = self.row_has_quality_issue(row_index).is_some();
                        let row_id_hex = row.string_id.clone();
                        let label = format!(
                            "{} {}  {}  {}  {}",
                            status_mark,
                            row.string_id,
                            truncate(&row.source, 40),
                            truncate(&row.translation, 40),
                            if has_qc { "⚠" } else { "" },
                        );
                        let response = ui.selectable_label(selected, label);
                        if response.clicked() {
                            self.selected = Some(row_index);
                        }
                        if response.double_clicked() {
                            self.selected = Some(row_index);
                            self.approve_current();
                        }
                        response.context_menu(|ui| {
                            self.selected = Some(row_index);
                            if ui.button(tr("Assign Character Profile…")).clicked() {
                                let ids: Vec<String> = self
                                    .profiles
                                    .all()
                                    .iter()
                                    .map(|p| p.profile_id.clone())
                                    .collect();
                                let current = u32::from_str_radix(row_id_hex.trim(), 16)
                                    .ok()
                                    .and_then(|id| self.assignments.get(id))
                                    .unwrap_or("")
                                    .to_string();
                                self.profile_assign_selected = ids
                                    .iter()
                                    .position(|id| id == &current)
                                    .unwrap_or(0);
                                self.profile_assign_row = Some(row_index);
                                self.show_profile_assign = true;
                            }
                        });
                    }
                },
            );
        });

        {
            let rows: Vec<(String, String, String)> = self
                .rows
                .iter()
                .map(|r| (r.string_id.clone(), r.source.clone(), r.translation.clone()))
                .collect();
            let target = self.settings.default_target_lang.clone();
            if let Some(action) =
                crate::tools_window::draw(ctx, &mut self.tools_state, &rows, &target)
            {
                self.handle_tools_action(action);
            }
        }
        self.draw_sessions_window(ctx);
        self.draw_crash_recovery(ctx);
        self.autosave_tick();
        self.draw_chat_window(ctx);
        self.draw_lore_window(ctx);
        self.draw_macro_window(ctx);
        self.draw_estimator_window(ctx);
        self.draw_diff_window(ctx);
        self.draw_quality_window(ctx);
        self.draw_consistency_window(ctx);
        self.draw_tm_browser(ctx);
        self.draw_glossary_window(ctx);
        self.draw_search_window(ctx);
        self.draw_profiles_window(ctx);
        self.draw_term_discovery_window(ctx);
        self.draw_companion_window(ctx);
        self.draw_welcome(ctx);
        self.draw_help_windows(ctx);
        self.draw_theme_editor(ctx);
        self.draw_prompt_editor(ctx);
        self.draw_txt_export(ctx);
        self.draw_glossary_suggest(ctx);
        self.draw_protected_terms(ctx);
        self.draw_speaker(ctx);
        self.draw_whats_this(ctx);
        self.draw_quick_add_term(ctx);
        self.draw_update(ctx);
        self.draw_profile_assign(ctx);
        self.draw_gender_nudge(ctx);

        self.draw_command_palette(ctx);
        self.draw_focus_overlay(ctx);
        self.draw_audio_panel(ctx);
        self.draw_preflight(ctx);
        self.draw_detached_table(ctx);
        self.draw_ba2_picker(ctx);
        self.draw_preview(ctx);
        self.nexus_browser.poll(ctx);
        self.draw_nexus_browser(ctx);

        // keyboard shortcuts
        let typing = ctx.memory(|m| m.focused().is_some());
        let visible_rows = self.visible_row_indices();
        ctx.input(|i| {
            if i.key_pressed(egui::Key::Enter) && i.modifiers.ctrl && !i.modifiers.shift {
                self.approve_current();
            }
            if i.key_pressed(egui::Key::M) && i.modifiers.ctrl {
                self.show_macros = true;
            }
            if i.key_pressed(egui::Key::K) && i.modifiers.ctrl {
                self.palette_open = !self.palette_open;
                self.palette_query.clear();
                self.palette_selected = 0;
            }
            if i.key_pressed(egui::Key::F7) {
                // next untranslated
                let start = self.selected.map(|s| s + 1).unwrap_or(0);
                for offset in 0..self.rows.len() {
                    let idx = (start + offset) % self.rows.len().max(1);
                    if self.rows.get(idx).is_some_and(|r| r.translation.is_empty()) {
                        self.selected = Some(idx);
                        break;
                    }
                }
            }
            if i.key_pressed(egui::Key::F) && i.modifiers.ctrl {
                self.search.open = true;
                self.search.stale = true;
            }
            if i.key_pressed(egui::Key::I) && i.modifiers.ctrl {
                self.import_txt_file();
            }
            if i.key_pressed(egui::Key::E) && i.modifiers.ctrl {
                self.show_txt_export = true;
            }
            if i.key_pressed(egui::Key::F1) {
                self.show_shortcuts = true;
            }
            if i.key_pressed(egui::Key::V) && i.modifiers.ctrl && i.modifiers.shift {
                if let Some(index) = self.selected {
                    let source = self.rows.get(index).map(|r| r.source.clone());
                    if let (Some(source), Some(row)) = (source, self.rows.get_mut(index)) {
                        row.translation = source;
                        row.status = RowStatus::Translated;
                    }
                }
            }
            if i.key_pressed(egui::Key::D) && i.modifiers.ctrl && i.modifiers.alt {
                if let Some(sel) = self.selected {
                    self.apply_to_identical(sel);
                }
            }
            // Vim-style row navigation, only when no text field has focus.
            if !typing && (i.key_pressed(egui::Key::J) || i.key_pressed(egui::Key::K)) {
                let down = i.key_pressed(egui::Key::J);
                if !visible_rows.is_empty() {
                    let current = self
                        .selected
                        .and_then(|s| visible_rows.iter().position(|&r| r == s))
                        .unwrap_or(0);
                    let next = if down {
                        (current + 1).min(visible_rows.len() - 1)
                    } else {
                        current.saturating_sub(1)
                    };
                    self.selected = Some(visible_rows[next]);
                }
            }
            if !typing
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && !i.modifiers.command
            {
                let g_pending = self
                    .vim_g_at
                    .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(600));
                if !g_pending {
                    self.vim_g_at = None;
                }
                if i.key_pressed(egui::Key::G) && i.modifiers.shift {
                    self.vim_g_at = None;
                    self.selected = visible_rows.last().copied();
                } else if i.key_pressed(egui::Key::G) {
                    if g_pending {
                        self.vim_g_at = None;
                        self.selected = visible_rows.first().copied();
                    } else {
                        self.vim_g_at = Some(std::time::Instant::now());
                    }
                } else if i.key_pressed(egui::Key::Q) {
                    self.vim_g_at = None;
                    self.show_macros = true;
                } else if i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "@")) {
                    self.vim_g_at = None;
                    self.replay_macro_on_selected();
                }
            }
        });
        self.draw_overlays(ctx, hover_valid);
    }

    fn on_exit(&mut self) {
        if !self.tm.is_empty() {
            let _ = self.tm.save_snapshot(None);
        }
        let _ = self.settings.save_settings();
        // Mark the autosave clean so the next start doesn't offer recovery.
        if let Some(a) = &self.autosave {
            a.mark_clean_exit();
        }
        if let Some(audit) = &self.audit {
            audit.app_close();
        }
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out.replace('\n', "⏎")
}
