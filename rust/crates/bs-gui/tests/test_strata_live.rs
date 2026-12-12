//! Live diagnosis against a running Strata server. `#[ignore]`d: it needs the
//! server *and* the real game files, so it must never run in CI.
//!
//! ```bash
//! STRATA_FILE="/path/x_ru.STRINGS" cargo test -p bs-gui --test test_strata_live \
//!     -- --ignored --nocapture
//! ```

fn file_path() -> Option<std::path::PathBuf> {
    std::env::var("STRATA_FILE")
        .ok()
        .map(std::path::PathBuf::from)
}

fn url() -> String {
    std::env::var("STRATA_URL").unwrap_or_else(|_| bs_gui::strata::DEFAULT_URL.to_string())
}

fn model() -> String {
    std::env::var("STRATA_MODEL").unwrap_or_else(|_| bg_model())
}

fn bg_model() -> String {
    bs_gui::strata::DEFAULT_MODEL.to_string()
}

/// The long multi-line string that lost its body in the live run: shows the
/// protected text, the model's raw answer and the restored result side by side.
#[test]
#[ignore]
fn diagnose_multiline_string() {
    let Some(path) = file_path() else {
        eprintln!("STRATA_FILE not set — skipping");
        return;
    };
    let file = bs_core::strings_file::BethesdaStringFile::load(&path).unwrap();
    let enc = file.encoding.clone();

    // the string with the most line breaks, i.e. the worst case for the
    // template restore
    let (id, source) = file
        .strings
        .iter()
        .map(|s| (s.id, s.get_string(&enc)))
        .filter(|(_, t)| t.matches('\n').count() >= 2 && t.chars().count() < 400)
        .max_by_key(|(_, t)| t.matches('\n').count())
        .expect("a multi-line string");

    println!("id       : {id:08X}");
    println!("source   :\n{source}\n");

    let mut protector = bs_gui::term_protector::TermProtector::default();
    let (protected, map) = protector.protect_text(&source, None);
    println!("protected:\n{protected}\n");
    println!("tokens   : {}", map.len());

    let system_prompt = bs_gui::prompts::TranslationRequest {
        source_lang: "ru".into(),
        target_lang: "uk".into(),
        ..Default::default()
    }
    .to_system_prompt();
    let user_turn = format!("To Ukrainian:\n{protected}");

    let raw = bs_gui::strata::chat_once(
        &url(),
        &model(),
        &system_prompt,
        &user_turn,
        1024,
        0.3,
        true,
        600,
    )
    .expect("model answer");
    println!("raw answer:\n{raw}\n");

    let restored = protector.restore_text(&raw, &map, &protected);
    println!("restored:\n{restored}\n");

    assert!(
        !bs_gui::quality::find_leaked_token(&restored).is_some(),
        "no placeholder leak"
    );
}

/// The Cyrillic-coverage check must not count tag/placeholder text as Latin
/// letters, or every short label followed by a long `<Alias…>` looks untranslated.
#[test]
#[ignore]
fn diagnose_coverage_false_positive() {
    let checker = bs_gui::quality::QualityChecker {
        target_language: "uk".into(),
        source_language: "ru".into(),
        glossary: None,
        ui_strings: false,
    };
    let source = "Назначить <Alias.CurrentName=Crew08>";
    let translated = "Призначити <Alias.CurrentName=Crew08>";
    let report = checker.check(0, "0000002C", source, translated);
    for issue in &report.issues {
        println!("[{}] {} — {}", issue.severity, issue.code, issue.message);
    }
    assert!(
        !report
            .issues
            .iter()
            .any(|i| i.code == "LOW_TARGET_COVERAGE" || i.code == "LOW_UKRAINIAN_COVERAGE"),
        "a fully translated label next to a tag must not read as untranslated"
    );
}
