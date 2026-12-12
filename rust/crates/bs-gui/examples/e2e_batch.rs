//! End-to-end at scale: load a real game file, translate a batch through the
//! production pipeline, quality-check and auto-fix, **save**, re-open the saved
//! file and verify it, then validate the output the way the "Validate
//! Translation Folder" tool does.
//!
//! ```bash
//! cargo run --release -p bs-gui --example e2e_batch -- "<x_ru.ILSTRINGS>" [n]
//! ```
//!
//! This is the translate → QC → save round trip the GUI performs, without a
//! window, so a whole batch can be checked for throughput and file integrity.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: e2e_batch <strings file> [count]");
        std::process::exit(2);
    };
    let count: usize = args.next().and_then(|c| c.parse().ok()).unwrap_or(50);
    let path = PathBuf::from(path);

    let url =
        std::env::var("STRATA_URL").unwrap_or_else(|_| bs_gui::strata::DEFAULT_URL.to_string());
    let model =
        std::env::var("STRATA_MODEL").unwrap_or_else(|_| bs_gui::strata::DEFAULT_MODEL.to_string());
    let source_lang = std::env::var("SRC_LANG").unwrap_or_else(|_| "ru".into());
    let target_lang = std::env::var("TGT_LANG").unwrap_or_else(|_| "uk".into());

    if !bs_gui::strata::is_up(&url) {
        eprintln!("✗ Strata is not answering {url}/health");
        std::process::exit(1);
    }

    // ── load ──
    let mut file = bs_core::strings_file::BethesdaStringFile::load(&path).expect("parse");
    let encoding = file.encoding.clone();
    println!(
        "loaded   {} entries from {}  (encoding {encoding})",
        file.strings.len(),
        file_name(&path)
    );

    // ── choose the batch: the first N strings with real prose ──
    let picked: Vec<(usize, u32, String)> = file
        .strings
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let text = s.get_string(&encoding);
            let trimmed = text.trim();
            (!trimmed.is_empty() && trimmed.chars().count() >= 4).then_some((i, s.id, text))
        })
        .take(count)
        .collect();
    if picked.is_empty() {
        eprintln!("✗ nothing to translate");
        std::process::exit(1);
    }
    println!("batch    {} strings", picked.len());

    // ── the pipeline ──
    let system_prompt = bs_gui::prompts::TranslationRequest {
        source_lang: source_lang.clone(),
        target_lang: target_lang.clone(),
        ..Default::default()
    }
    .to_system_prompt();
    let config = bs_gui::strata::StrataConfig {
        cache: None,
        url: url.clone(),
        model: model.clone(),
        system_prompt,
        workers: std::env::var("WORKERS")
            .ok()
            .and_then(|w| w.parse().ok())
            .unwrap_or(2),
        max_tokens: 1024,
        temperature: 0.3,
        disable_thinking: true,
        source_lang: source_lang.clone(),
        target_lang: target_lang.clone(),
        glossary: None,
        lore: None,
    };
    let protector = Arc::new(Mutex::new(bs_gui::term_protector::TermProtector::default()));
    let requests: Vec<bs_gui::strata::TranslationRequest> = picked
        .iter()
        .enumerate()
        .map(|(i, (_, _, text))| bs_gui::strata::TranslationRequest {
            index: i,
            string_id: String::new(),
            source: text.clone(),
            character_addendum: String::new(),
            retry_hint: String::new(),
            flawed_translation: String::new(),
        })
        .collect();

    let started = std::time::Instant::now();
    let batch = bs_gui::strata::start_batch(requests, config, Some(protector), 600);
    let mut answers: BTreeMap<usize, Result<String, String>> = BTreeMap::new();
    while answers.len() < picked.len() {
        if let Some(result) = batch.try_recv() {
            answers.insert(
                result.index,
                match result.error {
                    None => Ok(result.text),
                    Some(e) => Err(e),
                },
            );
        } else if started.elapsed() > std::time::Duration::from_secs(1800) {
            eprintln!("✗ batch timed out");
            break;
        } else {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let elapsed = started.elapsed();
    println!(
        "translated in {:.1}s  ({:.1} strings/min, {} workers)",
        elapsed.as_secs_f32(),
        picked.len() as f32 / elapsed.as_secs_f32() * 60.0,
        batch_workers()
    );

    // ── quality check + auto-fix, exactly as the GUI does ──
    let checker = bs_gui::quality::QualityChecker {
        target_language: target_lang.clone(),
        source_language: source_lang.clone(),
        glossary: None,
        ui_strings: false,
    };
    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut autofixed = 0usize;
    let mut codes: BTreeMap<String, usize> = BTreeMap::new();
    let mut write_back: Vec<(usize, String, String)> = Vec::new(); // file idx, id, text

    for (i, (file_index, id, source)) in picked.iter().enumerate() {
        match answers.remove(&i) {
            Some(Ok(text)) => {
                let report = checker.check(i, &format!("{id:08X}"), source, &text);
                let mut final_text = text.clone();
                for issue in &report.issues {
                    *codes.entry(issue.code.clone()).or_insert(0) += 1;
                    if issue.severity == bs_gui::quality::SEVERITY_ERROR {
                        errors += 1;
                        if errors <= 3 {
                            println!(
                                "  ! {id:08X} [{}] {}\n      src: {}\n      tgt: {}",
                                issue.code,
                                issue.message,
                                trim(source, 120),
                                trim(&final_text, 120)
                            );
                        }
                    } else if issue.severity == bs_gui::quality::SEVERITY_WARNING {
                        warnings += 1;
                    }
                }
                if report.has_issues() {
                    let (fixed, applied) = checker.auto_fix(source, &text, &report);
                    if !applied.is_empty() {
                        autofixed += 1;
                        final_text = fixed;
                    }
                }
                write_back.push((*file_index, format!("{id:08X}"), final_text));
            }
            Some(Err(e)) => {
                errors += 1;
                println!("  ✗ {id:08X}: {e}");
            }
            None => {
                errors += 1;
                println!("  ✗ {id:08X}: no answer");
            }
        }
    }
    println!("QC       {errors} error(s), {warnings} warning(s), {autofixed} row(s) auto-fixed");
    for (code, n) in &codes {
        println!("         {code} × {n}");
    }

    // ── write into the file object and save ──
    for (file_index, _, text) in &write_back {
        file.strings[*file_index].set_string(text, &encoding);
    }
    let out_dir = std::env::temp_dir().join("bs-e2e");
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let out_path = out_dir.join(target_name(&path, &target_lang));
    file.save(&out_path).expect("save");
    println!(
        "saved    {} ({} bytes)",
        out_path.display(),
        std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0)
    );

    // ── verify: re-open the saved file and compare every entry ──
    let reloaded = bs_core::strings_file::BethesdaStringFile::load(&out_path).expect("reload");
    let mut mismatches = 0usize;
    let mut leaked = 0usize;
    if reloaded.strings.len() != file.strings.len() {
        println!(
            "✗ entry count changed: {} → {}",
            file.strings.len(),
            reloaded.strings.len()
        );
        std::process::exit(1);
    }
    for (before, after) in file.strings.iter().zip(reloaded.strings.iter()) {
        if before.id != after.id {
            println!(
                "✗ id order changed at {:#010X} → {:#010X}",
                before.id, after.id
            );
            std::process::exit(1);
        }
        if before.get_string(&encoding) != after.get_string(&encoding) {
            mismatches += 1;
        }
        if bs_gui::quality::find_leaked_token(&after.get_string(&encoding)).is_some() {
            leaked += 1;
            println!(
                "✗ placeholder leaked into saved file at {:#010X}: {}",
                after.id,
                after.get_string(&encoding)
            );
        }
    }
    println!(
        "verify   {} entries re-read, {mismatches} text mismatch(es), {leaked} leak(s)",
        reloaded.strings.len()
    );

    // ── validate the saved translation against its source, as the GUI tool does ──
    let mut source_index: bs_core::strings_validator::IdIndex = Default::default();
    let mut translated_index: bs_core::strings_validator::IdIndex = Default::default();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let base = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .rsplit_once('_')
        .map(|(b, _)| b.to_string())
        .unwrap_or_else(|| path.file_stem().unwrap().to_string_lossy().to_string());
    source_index.insert(
        (base.clone(), ext.clone()),
        Some(file.strings.iter().map(|s| s.id).collect()),
    );
    translated_index.insert(
        (base.clone(), ext.clone()),
        Some(reloaded.strings.iter().map(|s| s.id).collect()),
    );
    let reports =
        bs_core::strings_validator::validate_translation(&source_index, &translated_index, 20);
    for report in &reports {
        println!(
            "validate {} .{}: {} (source {} / translated {})",
            report.base, report.ext, report.status, report.source_count, report.translated_count
        );
    }
    let ok = reports.iter().all(|r| r.status == "ok");

    println!();
    let failed = errors > 0 || mismatches > 0 || leaked > 0 || !ok;
    println!(
        "{}: {} translated, {} error(s), {} mismatch(es), {} leak(s), validator {}",
        if failed { "FAILED" } else { "PASSED" },
        write_back.len(),
        errors,
        mismatches,
        leaked,
        if ok { "ok" } else { "NOT ok" }
    );
    if failed {
        std::process::exit(1);
    }
}

fn batch_workers() -> u32 {
    std::env::var("WORKERS")
        .ok()
        .and_then(|w| w.parse().ok())
        .unwrap_or(2)
}

fn trim(text: &str, max: usize) -> String {
    let cleaned = text.replace('\n', "⏎");
    if cleaned.chars().count() <= max {
        cleaned
    } else {
        format!("{}…", cleaned.chars().take(max).collect::<String>())
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

/// `blueprintships-starfield_ru.STRINGS` → `blueprintships-starfield_uk.STRINGS`
fn target_name(path: &Path, target_lang: &str) -> String {
    let name = file_name(path);
    match name.rsplit_once('_') {
        Some((base, rest)) => {
            let ext = rest.split('.').next().unwrap_or("");
            let rest_ext = &rest[ext.len()..];
            format!("{base}_{target_lang}{rest_ext}")
        }
        None => format!("{target_lang}.{name}"),
    }
}
