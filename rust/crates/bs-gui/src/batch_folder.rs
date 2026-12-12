//! Batch retranslation of a whole folder of string files — the port of
//! `gui/batch_translate_dialog.py`'s worker loop, on top of the Strata batch
//! pipeline.
//!
//! The job runs on its own thread: it scans the target folder, pairs every file
//! with its source-language counterpart by module key, classifies rows
//! (untranslated / leak / keep), translates what is needed through the same
//! protect → call → restore pipeline the main window uses, quality-checks and
//! auto-fixes each answer, writes the file back in place, and logs progress.
//! Cancellation is checked between files and between batches.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::poison;

/// One folder pair + the translation knobs.
#[derive(Debug, Clone)]
pub struct BatchFolderConfig {
    /// Folder holding the translated (target-language) files, edited in place.
    pub target_dir: PathBuf,
    /// Optional folder holding source-language files to pair against. Without
    /// it, untranslated rows have no source text and cannot be translated —
    /// only leak rows (self-identifying) and auto-fixes run.
    pub source_dir: Option<PathBuf>,
    pub source_lang: String,
    pub target_lang: String,
    pub translate_untranslated: bool,
    pub retranslate_leaks: bool,
    // backend knobs
    pub url: String,
    pub model: String,
    pub workers: usize,
    pub max_tokens: u32,
    pub temperature: f32,
    pub timeout_secs: u64,
}

pub struct BatchFolderJob {
    pub cancel: Arc<AtomicBool>,
    /// Live log lines (newest last).
    pub log: Arc<Mutex<Vec<String>>>,
    /// `Some(summary)` when the job has finished.
    pub summary: Arc<Mutex<Option<String>>>,
}

impl BatchFolderJob {
    pub fn is_finished(&self) -> bool {
        self.summary.lock().map(|s| s.is_some()).unwrap_or(true)
    }

    pub fn log_lines(&self) -> Vec<String> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }

    pub fn summary(&self) -> Option<String> {
        poison::lock(&self.summary).clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn push_log(&self, line: impl Into<String>) {
        if let Ok(mut log) = self.log.lock() {
            log.push(line.into());
        }
    }
}

pub struct BatchFolderOutcome {
    pub files_scanned: usize,
    pub files_translated: usize,
    pub strings_translated: usize,
    pub strings_autofixed: usize,
    pub errors: usize,
}

/// Start the job. Returns immediately; poll `log`/`summary`.
pub fn start(
    config: BatchFolderConfig,
    cache: Option<Arc<crate::translation_cache::TranslationCache>>,
) -> Arc<BatchFolderJob> {
    let cancel = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(Vec::new()));
    let summary = Arc::new(Mutex::new(None));
    let job = Arc::new(BatchFolderJob {
        cancel: cancel.clone(),
        log: log.clone(),
        summary: summary.clone(),
    });

    let job_handle = job.clone();
    std::thread::spawn(move || {
        let outcome = run(&config, cache, &cancel, &job_handle);
        let text = match outcome {
            Ok(o) => crate::trfp!("Done: {} file(s) scanned, {} translated, {} string(s) written, {} auto-fixed, {} error(s)", o.files_scanned, o.files_translated, o.strings_translated, o.strings_autofixed, o.errors),
            Err(e) => crate::trf!("Failed: {e}", e = e),
        };
        if let Ok(mut guard) = log.lock() {
            guard.push(text.clone());
        }
        if let Ok(mut guard) = summary.lock() {
            *guard = Some(text);
        }
        let _ = job_handle;
    });

    job
}

fn run(
    config: &BatchFolderConfig,
    cache: Option<Arc<crate::translation_cache::TranslationCache>>,
    cancel: &AtomicBool,
    log: &BatchFolderJob,
) -> Result<BatchFolderOutcome, String> {
    log.push_log(crate::trfp!("Scanning {} …", config.target_dir.display()));
    let targets = bs_core::batch_folder::find_binary_files(&config.target_dir);
    if targets.is_empty() {
        return Err("no binary string files found in the target folder".into());
    }
    log.push_log(format!("{} file(s) found", targets.len()));

    // source lookup by module key
    let mut sources: HashMap<bs_core::batch_folder::ModuleKey, HashMap<u32, String>> =
        HashMap::new();
    if let Some(source_dir) = &config.source_dir {
        let source_files = bs_core::batch_folder::find_binary_files(source_dir);
        log.push_log(crate::trfp!("Source folder: {} file(s) in {}", source_files.len(), source_dir.display()));
        for path in &source_files {
            if let Some(key) = bs_core::batch_folder::module_key(path) {
                match bs_core::batch_folder::load_source_lookup(path) {
                    Ok(lookup) => {
                        sources.insert(key, lookup);
                    }
                    Err(e) => log.push_log(crate::trf!("  ! skipping {arg0}: {e}", arg0 = path.display(), e = e)),
                }
            }
        }
    }

    let system_prompt = crate::prompts::TranslationRequest {
        source_lang: config.source_lang.clone(),
        target_lang: config.target_lang.clone(),
        ..Default::default()
    }
    .to_system_prompt();
    let checker = crate::quality::QualityChecker {
        target_language: config.target_lang.clone(),
        source_language: config.source_lang.clone(),
        glossary: None,
        ui_strings: false,
    };
    let protector = Arc::new(Mutex::new(crate::term_protector::TermProtector::default()));

    let mut outcome = BatchFolderOutcome {
        files_scanned: targets.len(),
        files_translated: 0,
        strings_translated: 0,
        strings_autofixed: 0,
        errors: 0,
    };

    for target in &targets {
        if cancel.load(Ordering::Relaxed) {
            log.push_log("Stopped by user.");
            break;
        }
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let Some(key) = bs_core::batch_folder::module_key(target) else {
            continue;
        };
        let source_lookup = sources.get(&key);
        if source_lookup.is_none() && config.translate_untranslated {
            log.push_log(crate::trf!("  {name}: no source pair — auto-fix only", name = name));
        }
        let plan = bs_core::batch_folder::plan_file(
            target,
            source_lookup,
            config.retranslate_leaks,
            &config.source_lang,
            &config.target_lang,
        )?;
        let mut wanted: Vec<usize> = Vec::new();
        if config.translate_untranslated {
            wanted.extend(plan.untranslated.iter().copied());
        }
        wanted.extend(plan.leaks.iter().copied());
        if wanted.is_empty() {
            log.push_log(crate::trf!("  {name}: nothing to do", name = name));
            continue;
        }
        log.push_log(crate::trf!("  {name}: {arg0} untranslated, {arg1} leak(s) → translating", name = name, arg0 = plan.untranslated.len(), arg1 = plan.leaks.len()));

        let requests: Vec<crate::strata::TranslationRequest> = wanted
            .iter()
            .enumerate()
            .map(|(k, &row)| crate::strata::TranslationRequest {
                index: k,
                string_id: String::new(),
                source: plan.rows[row].0.clone(),
                character_addendum: String::new(),
                retry_hint: String::new(),
                flawed_translation: String::new(),
            })
            .collect();
        let cfg = crate::strata::StrataConfig {
            cache: cache.clone(),
            url: config.url.clone(),
            model: config.model.clone(),
            system_prompt: system_prompt.clone(),
            workers: config.workers,
            max_tokens: config.max_tokens,
            temperature: config.temperature,
            disable_thinking: true,
            source_lang: config.source_lang.clone(),
            target_lang: config.target_lang.clone(),
            glossary: None,
            lore: None,
        };
        let batch =
            crate::strata::start_batch(requests, cfg, Some(protector.clone()), config.timeout_secs);

        let mut translations: HashMap<usize, String> = HashMap::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3600);
        let mut answers: HashMap<usize, Result<String, String>> = HashMap::new();
        while answers.len() < wanted.len() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Some(result) = batch.try_recv() {
                answers.insert(
                    result.index,
                    match result.error {
                        None => Ok(result.text),
                        Some(e) => Err(e),
                    },
                );
            } else if std::time::Instant::now() > deadline {
                break;
            } else {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }

        let mut file_errors = 0usize;
        let mut written = 0usize;
        let mut autofixed = 0usize;
        for (k, &row) in wanted.iter().enumerate() {
            let Some(answer) = answers.get(&k) else {
                file_errors += 1;
                continue;
            };
            match answer {
                Ok(text) => {
                    let (source, current) = &plan.rows[row];
                    let report = checker.check(k, &name, source, text);
                    let (fixed, applied) = checker.auto_fix(source, text, &report);
                    if !applied.is_empty() {
                        autofixed += 1;
                    }
                    let final_text = if fixed.trim().is_empty() {
                        continue; // a failed translation must not blank a row
                    } else {
                        fixed
                    };
                    if &final_text != current {
                        translations.insert(row, final_text);
                        written += 1;
                    }
                }
                Err(e) => {
                    file_errors += 1;
                    log.push_log(crate::trf!("    ✗ row {row}: {e}", row = row, e = e));
                }
            }
        }

        if !translations.is_empty() {
            let saved =
                bs_core::batch_folder::apply_and_save(target, &plan.encoding, &translations)?;
            log.push_log(crate::trf!("  {name}: wrote {saved} string(s)", name = name, saved = saved));
            outcome.files_translated += 1;
        }
        outcome.strings_translated += written;
        outcome.strings_autofixed += autofixed;
        outcome.errors += file_errors;
    }

    Ok(outcome)
}

/// Convenience for tests and previews: count what a folder *would* do.
pub fn dry_run(
    target_dir: &Path,
    retranslate_leaks: bool,
    source_lang: &str,
    target_lang: &str,
) -> Result<usize, String> {
    let targets = bs_core::batch_folder::find_binary_files(target_dir);
    let mut total = 0usize;
    for target in &targets {
        let plan = bs_core::batch_folder::plan_file(
            target,
            None,
            retranslate_leaks,
            source_lang,
            target_lang,
        )?;
        total += plan.untranslated.len() + plan.leaks.len();
    }
    Ok(total)
}
