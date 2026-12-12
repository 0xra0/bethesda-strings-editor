//! Live smoke test against a running Strata server, on a real game file.
//!
//! ```bash
//! cargo run --release -p bs-gui --example strata_smoke -- \
//!     "/path/to/Data/Strings/kinggathcreations_spaceship_ru.ILSTRINGS" [count]
//! ```
//!
//! It loads the file with `bs-core`, translates `count` (default 5) strings with
//! the *real* prompt stack through Strata, runs the mechanical quality checks on
//! each answer, and finishes with one AI quality check — the same three code
//! paths the app uses, without the GUI.

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: strata_smoke <strings file> [count]");
        std::process::exit(2);
    };
    let count: usize = args.next().and_then(|c| c.parse().ok()).unwrap_or(5);
    let path = PathBuf::from(path);

    let url =
        std::env::var("STRATA_URL").unwrap_or_else(|_| bs_gui::strata::DEFAULT_URL.to_string());
    let model =
        std::env::var("STRATA_MODEL").unwrap_or_else(|_| bs_gui::strata::DEFAULT_MODEL.to_string());
    // These files are `_ru`, so the meaningful live pair is ru → uk.
    let source_lang = std::env::var("SRC_LANG").unwrap_or_else(|_| "ru".into());
    let target_lang = std::env::var("TGT_LANG").unwrap_or_else(|_| "uk".into());

    println!("server   : {url}");
    println!("model    : {model}");
    println!("pair     : {source_lang} → {target_lang}");
    if !bs_gui::strata::is_up(&url) {
        eprintln!("✗ Strata is not answering {url}/health");
        std::process::exit(1);
    }
    let models = bs_gui::strata::list_models(&url);
    println!("serving  : {}", models.join(", "));
    println!();

    // ── load the real file ──
    let file = bs_core::strings_file::BethesdaStringFile::load(&path).unwrap_or_else(|e| {
        eprintln!("✗ cannot parse {}: {e}", path.display());
        std::process::exit(1);
    });
    // Use the file's *detected* encoding, exactly as the app does — a RU file
    // is not automatically CP1251 (these DeepL deliverables are UTF-8), and
    // reading UTF-8 as CP1251 produces mojibake that the model then translates.
    let encoding = file.encoding.clone();
    println!(
        "loaded   : {} entries from {}",
        file.strings.len(),
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    println!(
        "encoding : {encoding} (confidence {:.0}%, {})",
        file.encoding_confidence * 100.0,
        file.encoding_method
    );

    // ── pick sample strings: non-empty, long enough to be interesting ──
    let samples: Vec<(u32, String)> = file
        .strings
        .iter()
        .map(|s| (s.id, s.get_string(&encoding)))
        .filter(|(_, text)| {
            let n = text.trim().chars().count();
            (12..=200).contains(&n)
        })
        .take(count)
        .collect();
    if samples.is_empty() {
        eprintln!("✗ no suitable sample strings in this file");
        std::process::exit(1);
    }

    let system_prompt = bs_gui::prompts::TranslationRequest {
        source_lang: source_lang.clone(),
        target_lang: target_lang.clone(),
        ..Default::default()
    }
    .to_system_prompt();
    println!("system prompt: {} chars\n", system_prompt.chars().count());

    let checker = bs_gui::quality::QualityChecker {
        target_language: target_lang.clone(),
        source_language: source_lang.clone(),
        glossary: None,
        ui_strings: false,
    };

    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut failures = 0usize;

    for (id, source) in &samples {
        let user_turn = format!(
            "To {}:\n{source}",
            bs_gui::prompts::lang_display(&target_lang)
        );
        let started = std::time::Instant::now();
        let answer = bs_gui::strata::chat_once(
            &url,
            &model,
            &system_prompt,
            &user_turn,
            1024,
            0.3,
            true,
            600,
        );
        let elapsed = started.elapsed();

        println!("── {id:08X}   ({:.1}s)", elapsed.as_secs_f32());
        println!("  source : {}", trim(source, 150));
        match answer {
            Ok(translation) => {
                println!("  target : {}", trim(&translation, 150));
                let report = checker.check(0, &format!("{id:08X}"), source, &translation);
                if report.issues.is_empty() {
                    println!("  qc     : clean");
                } else {
                    for issue in &report.issues {
                        println!("  qc     : [{}] {}", issue.severity, issue.message);
                    }
                }
                pairs.push((source.clone(), translation));
            }
            Err(e) => {
                failures += 1;
                println!("  target : ✗ {e}");
            }
        }
        println!();
    }

    // ── one AI quality check, the same call the app makes ──
    if let Some((source, translation)) = pairs.first() {
        println!("── AI quality check on the first pair");
        let verdict = bs_gui::strata::chat_once(
            &url,
            &model,
            bs_gui::quality::AI_QC_SYSTEM_PROMPT,
            &bs_gui::quality::ai_qc_prompt(source, translation),
            bs_gui::quality::AI_QC_MAX_TOKENS,
            0.0,
            false,
            600,
        );
        match verdict {
            Ok(response) => {
                let issues = bs_gui::quality::parse_ai_verdict(&response);
                if issues.is_empty() {
                    println!("  verdict: no issues reported");
                } else {
                    for issue in &issues {
                        println!("  verdict: [{}] {}", issue.severity, issue.message);
                    }
                }
            }
            Err(e) => println!("  verdict: ✗ {e}"),
        }
    }

    // ── the production path: start_batch with the term protector ──
    // This is what the app runs (protect → call → restore → strip). Tagged
    // strings are the interesting case: the protector must hand every tag back.
    let tagged: Vec<(u32, String)> = file
        .strings
        .iter()
        .map(|s| (s.id, s.get_string(&encoding)))
        .filter(|(_, text)| {
            (text.contains('<') || text.contains('%') || text.contains('['))
                && text.trim().chars().count() <= 240
        })
        .take(3)
        .collect();

    if !tagged.is_empty() {
        println!(
            "── batch pipeline (term protector + QC) on {} tagged string(s)",
            tagged.len()
        );
        let protector = std::sync::Arc::new(std::sync::Mutex::new(
            bs_gui::term_protector::TermProtector::default(),
        ));
        let requests: Vec<bs_gui::strata::TranslationRequest> = tagged
            .iter()
            .enumerate()
            .map(|(i, (_, text))| bs_gui::strata::TranslationRequest {
                index: i,
                string_id: String::new(),
                source: text.clone(),
                character_addendum: String::new(),
                retry_hint: String::new(),
                flawed_translation: String::new(),
            })
            .collect();
        let config = bs_gui::strata::StrataConfig {
            cache: None,
            url: url.clone(),
            model: model.clone(),
            system_prompt: system_prompt.clone(),
            workers: 1,
            max_tokens: 1024,
            temperature: 0.3,
            disable_thinking: true,
            source_lang: source_lang.clone(),
            target_lang: target_lang.clone(),
            glossary: None,
            lore: None,
        };
        let batch = bs_gui::strata::start_batch(requests, config, Some(protector), 600);
        let mut done = 0usize;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
        let mut results: std::collections::BTreeMap<usize, (String, Option<String>)> =
            Default::default();
        while done < tagged.len() && std::time::Instant::now() < deadline {
            if let Some(result) = batch.try_recv() {
                done += 1;
                results.insert(result.index, (result.text, result.error));
            } else {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        for (index, (id, source)) in tagged.iter().enumerate() {
            println!("── {id:08X}");
            println!("  source : {}", trim(source, 150));
            match results.get(&index) {
                Some((text, None)) => {
                    println!("  target : {}", trim(text, 150));
                    let report = checker.check(0, &format!("{id:08X}"), source, text);
                    if report.issues.is_empty() {
                        println!("  qc     : clean");
                    } else {
                        for issue in &report.issues {
                            println!("  qc     : [{}] {}", issue.severity, issue.message);
                        }
                        // only an error counts as a failure; warnings are the
                        // app's auto-fix path and infos are advisory
                        if report
                            .issues
                            .iter()
                            .any(|i| i.severity == bs_gui::quality::SEVERITY_ERROR)
                        {
                            failures += 1;
                        }
                    }
                }
                Some((_, Some(e))) => {
                    failures += 1;
                    println!("  target : ✗ {e}");
                }
                None => {
                    failures += 1;
                    println!("  target : ✗ timed out");
                }
            }
        }
        println!();
    }

    println!();
    println!("done: {} translated, {} failed", pairs.len(), failures);
    if failures > 0 {
        std::process::exit(1);
    }
}

fn trim(text: &str, max: usize) -> String {
    let cleaned = text.replace('\n', "⏎");
    if cleaned.chars().count() <= max {
        cleaned
    } else {
        let head: String = cleaned.chars().take(max).collect();
        format!("{head}…")
    }
}
