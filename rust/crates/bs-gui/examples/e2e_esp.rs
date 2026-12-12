//! End-to-end ESP/ESM test: load a real plugin, translate a sample through the
//! production pipeline, save a translated copy, re-open it and verify that every
//! translated field landed on the right occurrence of its field signature.
//!
//! ```bash
//! cargo run --release -p bs-gui --example e2e_esp -- <plugin> [count]
//! ```
//!
//! The write-back is the risky part: a record repeats one field signature many
//! times (a WEAP's FULL names the weapon and then every modification grade), and
//! extraction and patching must agree on "does this occurrence count". A
//! mismatch shifts every later slot and silently puts another field's
//! translation in the wrong place, so the verification here compares the saved
//! plugin against the *original*, field by field.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn trim(text: &str, max: usize) -> String {
    let cleaned = text.replace('\n', "⏎");
    if cleaned.chars().count() <= max {
        cleaned
    } else {
        format!("{}…", cleaned.chars().take(max).collect::<String>())
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: e2e_esp <plugin> [count]");
        std::process::exit(2);
    };
    let count: usize = args.next().and_then(|c| c.parse().ok()).unwrap_or(20);
    let path = PathBuf::from(path);

    let url =
        std::env::var("STRATA_URL").unwrap_or_else(|_| bs_gui::strata::DEFAULT_URL.to_string());
    let model =
        std::env::var("STRATA_MODEL").unwrap_or_else(|_| bs_gui::strata::DEFAULT_MODEL.to_string());
    let source_lang = std::env::var("SRC_LANG").unwrap_or_else(|_| "en".into());
    let target_lang = std::env::var("TGT_LANG").unwrap_or_else(|_| "uk".into());

    if !bs_gui::strata::is_up(&url) {
        eprintln!("✗ Strata is not answering {url}/health");
        std::process::exit(1);
    }

    // ── load the plugin ──
    // Starfield stores plugin text as UTF-8 (ASCII for an English file), and a
    // translated copy must be written back in the *target* language's encoding
    // — windows-1252 turns every Cyrillic letter into `?`.
    let encoding = bs_core::encoding::encoding_pair_for_key(&target_lang)
        .map(|(primary, _)| primary)
        .unwrap_or("utf-8")
        .to_string();
    let mut esp = bs_core::esp_handler::EspFile::default();
    esp.load(&path, &encoding).expect("parse plugin");
    println!(
        "loaded    {} translatable field(s) from {} (localized={})",
        esp.strings.len(),
        path.file_name().unwrap_or_default().to_string_lossy(),
        esp.is_localized
    );
    if esp.is_localized {
        eprintln!("✗ this plugin is localized — its text lives in .strings files");
        std::process::exit(1);
    }
    let originals: Vec<(u32, String, String)> = esp
        .strings
        .iter()
        .map(|e| (e.form_id, e.field_sig.clone(), e.original.clone()))
        .collect();

    // ── pick a spread of rows: dialogue (INFO), names (FULL) and descriptions ──
    let mut chosen: Vec<usize> = Vec::new();
    let mut seen_fields: std::collections::BTreeSet<String> = Default::default();
    for (i, entry) in esp.strings.iter().enumerate() {
        let text = entry.original.trim();
        if text.chars().count() < 8 || text.chars().count() > 220 {
            continue;
        }
        // cover as many record types as possible within the count
        if (seen_fields.len() < 8 || seen_fields.contains(&entry.record_sig))
            && (seen_fields.insert(entry.record_sig.clone()) || chosen.len() < count)
        {
            chosen.push(i);
        }
        if chosen.len() >= count {
            break;
        }
    }
    // fallback: just the first `count` prose rows
    if chosen.len() < count {
        for (i, entry) in esp.strings.iter().enumerate() {
            if chosen.contains(&i) {
                continue;
            }
            let n = entry.original.trim().chars().count();
            if (8..220).contains(&n) {
                chosen.push(i);
                if chosen.len() >= count {
                    break;
                }
            }
        }
    }
    println!("batch     {} field(s)", chosen.len());

    // ── translate through the production pipeline ──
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
        workers: 2,
        max_tokens: 1024,
        temperature: 0.3,
        disable_thinking: true,
        source_lang: source_lang.clone(),
        target_lang: target_lang.clone(),
        glossary: None,
        lore: None,
    };
    let protector = Arc::new(Mutex::new(bs_gui::term_protector::TermProtector::default()));
    let requests: Vec<bs_gui::strata::TranslationRequest> = chosen
        .iter()
        .enumerate()
        .map(|(k, &i)| bs_gui::strata::TranslationRequest {
            index: k,
            string_id: String::new(),
            source: esp.strings[i].original.clone(),
            character_addendum: String::new(),
            retry_hint: String::new(),
            flawed_translation: String::new(),
        })
        .collect();

    let started = std::time::Instant::now();
    let batch = bs_gui::strata::start_batch(requests, config, Some(protector), 600);
    let mut answers: std::collections::BTreeMap<usize, Result<String, String>> = Default::default();
    while answers.len() < chosen.len() {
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
        "translated in {:.1}s  ({:.1} strings/min)",
        elapsed.as_secs_f32(),
        chosen.len() as f32 / elapsed.as_secs_f32() * 60.0
    );

    // ── quality-check, auto-fix, write into the plugin ──
    let checker = bs_gui::quality::QualityChecker {
        target_language: target_lang.clone(),
        source_language: source_lang.clone(),
        glossary: None,
        ui_strings: false,
    };
    let mut errors = 0usize;
    let mut codes: std::collections::BTreeMap<String, usize> = Default::default();
    for (k, &i) in chosen.iter().enumerate() {
        let Some(Ok(text)) = answers.remove(&k) else {
            errors += 1;
            println!("  ✗ {:08X}: no answer", esp.strings[i].form_id);
            continue;
        };
        let report = checker.check(
            k,
            &format!("{:08X}", esp.strings[i].form_id),
            &esp.strings[i].original,
            &text,
        );
        for issue in &report.issues {
            *codes.entry(issue.code.clone()).or_insert(0) += 1;
            if issue.severity == bs_gui::quality::SEVERITY_ERROR {
                errors += 1;
                if errors <= 3 {
                    println!(
                        "  ! {:08X} [{}] {}  src: {}  tgt: {}",
                        esp.strings[i].form_id,
                        issue.code,
                        issue.message,
                        trim(&esp.strings[i].original, 70),
                        trim(&text, 70)
                    );
                }
            }
        }
        let (fixed, _) = checker.auto_fix(&esp.strings[i].original, &text, &report);
        esp.strings[i].translation = fixed;
    }
    println!("QC        {errors} error(s)");
    for (code, n) in &codes {
        println!("          {code} × {n}");
    }

    // ── save a translated copy ──
    let out_dir = std::env::temp_dir().join("bs-e2e-esp");
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let out_path = out_dir.join("StarbornPrime_uk.esm");
    let save_started = std::time::Instant::now();
    esp.save(&out_path, &encoding).expect("save plugin");
    println!(
        "saved     {} ({} bytes) in {:.1}s",
        out_path.display(),
        std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0),
        save_started.elapsed().as_secs_f32()
    );

    // ── verify: re-open the saved plugin and compare every field ──
    let mut check = bs_core::esp_handler::EspFile::default();
    check.load(&out_path, &encoding).expect("reload plugin");
    println!("reloaded  {} translatable field(s)", check.strings.len());
    if check.strings.len() != originals.len() {
        println!(
            "✗ field count changed: {} → {}",
            originals.len(),
            check.strings.len()
        );
        std::process::exit(1);
    }

    let translated_rows: std::collections::HashSet<usize> = chosen.iter().copied().collect();
    let mut wrong = 0usize;
    let mut untranslated_kept = 0usize;
    for (i, entry) in check.strings.iter().enumerate() {
        let (_, field, original) = &originals[i];
        if field != &entry.field_sig {
            println!("✗ field signature drifted at row {i}");
            std::process::exit(1);
        }
        if translated_rows.contains(&i) {
            let want = &esp.strings[i].translation;
            if &entry.original != want {
                wrong += 1;
                if wrong <= 3 {
                    println!(
                        "✗ {:08X} {}: saved {:?} != wrote {:?}",
                        entry.form_id, field, entry.original, want
                    );
                }
            }
        } else if &entry.original != original {
            wrong += 1;
            if wrong <= 3 {
                println!(
                    "✗ untouched row {i} ({:08X} {}) changed: {:?} != {:?}",
                    entry.form_id, field, entry.original, original
                );
            }
        }
        if entry.original.trim().is_empty() {
            untranslated_kept += 1;
        }
    }
    println!(
        "verify    {wrong} misplaced field(s), {untranslated_kept} empty field(s) untouched-ok"
    );

    println!();
    let failed = errors > 0 || wrong > 0;
    println!(
        "{}: {} translated, {errors} QC error(s), {wrong} misplaced field(s)",
        if failed { "FAILED" } else { "PASSED" },
        chosen.len()
    );
    if failed {
        std::process::exit(1);
    }
}
