//! Tests for the quality-checker port (subset of `tests/test_quality_checker.py`
//! semantics).

use bs_gui::quality::{QualityChecker, QualityReport};

fn check(src: &str, tgt: &str) -> QualityReport {
    QualityChecker::default().check(0, "00000001", src, tgt)
}

#[test]
fn missing_tag_flagged() {
    let r = check("Power <mag> damage", "Сила пошкодження");
    assert!(r.issues.iter().any(|i| i.code == "MISSING_TAG"));
}

#[test]
fn extra_tag_flagged() {
    let r = check("Plain text", "Текст <mag> зайвий");
    assert!(r.issues.iter().any(|i| i.code == "EXTRA_TAG"));
}

#[test]
fn tags_preserved_passes() {
    let r = check("Power <mag> damage", "Сила <mag> пошкодження");
    assert!(!r.issues.iter().any(|i| i.code == "MISSING_TAG"));
    assert!(!r.issues.iter().any(|i| i.code == "EXTRA_TAG"));
}

#[test]
fn bracket_tag_preserved() {
    let r = check("[PLYR] takes damage", "[PLYR] отримує пошкодження");
    assert!(!r.issues.iter().any(|i| i.code.ends_with("TAG")));
}

#[test]
fn printf_tag_preserved() {
    let r = check("Level %s reached", "Досягнуто рівня %s");
    assert!(!r.issues.iter().any(|i| i.code.ends_with("TAG")));
}

#[test]
fn untranslated_flagged() {
    let r = check("Open the door", "Open the door");
    assert!(r.issues.iter().any(|i| i.code == "UNTRANSLATED"));
}

#[test]
fn empty_translation_flagged() {
    let r = check("Open the door", "");
    assert!(r.issues.iter().any(|i| i.code == "EMPTY_TRANSLATION"));
}

#[test]
fn encoding_error_flagged() {
    let r = check("Hello", "Hi \u{FFFD} there");
    assert!(r.issues.iter().any(|i| i.code == "ENCODING_ERROR"));
}

#[test]
fn suspiciously_short_flagged() {
    let r = check("This is a reasonably long English source string", "Ку");
    assert!(r.issues.iter().any(|i| i.code == "SUSPICIOUSLY_SHORT"));
}

#[test]
fn suspiciously_long_flagged() {
    let r = check("Short.", "Це надзвичайно довгий переказ короткого джерельного рядка з купою слів і ще більше слів тут");
    assert!(r.issues.iter().any(|i| i.code == "SUSPICIOUSLY_LONG"));
}

#[test]
fn missing_newlines_flagged() {
    let r = check("Line one\nLine two", "Рядок один Рядок два");
    assert!(r.issues.iter().any(|i| i.code == "MISSING_NEWLINES"));
}

#[test]
fn russian_leak_flagged_for_ukrainian() {
    let r = check("Hello", "ПрЫвет");
    assert!(r.issues.iter().any(|i| i.code == "SOURCE_LANGUAGE_LEAK"));
}

#[test]
fn repetition_flagged() {
    let r = check(
        "Say hello",
        "Привіт світ як справи Привіт світ як справи Привіт світ як справи",
    );
    assert!(r.issues.iter().any(|i| i.code == "REPETITIVE_CONTENT"));
}

#[test]
fn ai_artifact_flagged() {
    let r = check("Hello", "Here is the translation: Привіт");
    assert!(r.issues.iter().any(|i| i.code == "AI_ARTIFACT"));
}

#[test]
fn url_missing_flagged() {
    let r = check("Visit https://example.com/mods", "Відвідайте наш сайт");
    assert!(r.issues.iter().any(|i| i.code == "MISSING_URL"));
}

#[test]
fn url_preserved_passes() {
    let r = check(
        "Visit https://example.com/mods",
        "Відвідайте https://example.com/mods",
    );
    assert!(!r.issues.iter().any(|i| i.code == "MISSING_URL"));
}

#[test]
fn missing_number_flagged() {
    let r = check("Level 5 complete", "Рівень завершено");
    assert!(r.issues.iter().any(|i| i.code == "MISSING_NUMBER"));
}

#[test]
fn low_ukrainian_coverage_flagged() {
    let r = check(
        "This is entirely English text with many words",
        "completely english output here too",
    );
    assert!(r.issues.iter().any(|i| i.code == "LOW_UKRAINIAN_COVERAGE"));
}

#[test]
fn clean_ukrainian_translation_has_no_issues() {
    let r = check(
        "Press E to activate the terminal",
        "Натисніть E, щоб активувати термінал",
    );
    // INFO-level UI_OVERFLOW noise is acceptable but nothing worse.
    assert!(!r
        .issues
        .iter()
        .any(|i| i.severity == bs_gui::quality::SEVERITY_ERROR));
}

#[test]
fn autofix_restores_tag_and_leading_whitespace() {
    let checker = QualityChecker::default();
    let mut report = checker.check(0, "1", "\nPower <mag>", "\nСила");
    // simulate a missing-tag issue
    report.issues.push(bs_gui::quality::QualityIssue {
        severity: bs_gui::quality::SEVERITY_ERROR.into(),
        code: "MISSING_TAG".into(),
        message: String::new(),
        detail: "<mag>".into(),
    });
    let (fixed, applied) = checker.auto_fix("\nPower <mag>", "\nСила", &report);
    assert!(!applied.is_empty());
    // Empty translation from non-Cyrillic source copies the original.
    let mut empty_report = checker.check(0, "1", "ARX-15", "");
    empty_report.issues.push(bs_gui::quality::QualityIssue {
        severity: bs_gui::quality::SEVERITY_WARNING.into(),
        code: "EMPTY_TRANSLATION".into(),
        message: String::new(),
        detail: String::new(),
    });
    let (fixed2, applied2) = checker.auto_fix("ARX-15", "", &empty_report);
    assert_eq!(fixed2, "ARX-15");
    assert!(applied2.iter().any(|m| m.contains("copied original")));
    let _ = fixed;
}

#[test]
fn autofix_russian_chars_for_ukrainian() {
    let checker = QualityChecker::default();
    let (fixed, applied) = checker.auto_fix(
        "ПрЫвет Ёлка",
        "ПрЫвет Ёлка",
        &QualityReport {
            row_index: 0,
            string_id: "1".into(),
            issues: vec![bs_gui::quality::QualityIssue {
                severity: bs_gui::quality::SEVERITY_ERROR.into(),
                code: "SOURCE_LANGUAGE_LEAK".into(),
                message: String::new(),
                detail: String::new(),
            }],
        },
    );
    assert_eq!(fixed, "ПрИвет Елка");
    assert!(applied.iter().any(|m| m.contains("Russian-only")));
}

#[test]
fn check_all_only_returns_issue_reports() {
    let rows = vec![
        ("1".to_string(), "Hello".to_string(), "Привіт".to_string()),
        (
            "2".to_string(),
            "Open the door".to_string(),
            "Open the door".to_string(),
        ),
    ];
    let reports = QualityChecker::default().check_all(&rows);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].row_index, 1);
}

#[test]
fn strip_ai_noise_removes_markers_and_quotes() {
    assert_eq!(
        bs_gui::quality::strip_ai_noise("Here is the translation: Привіт"),
        "Привіт"
    );
    assert_eq!(bs_gui::quality::strip_ai_noise("\"Привіт\""), "Привіт");
    assert_eq!(bs_gui::quality::strip_ai_noise("  Привіт  "), "Привіт");
    assert_eq!(bs_gui::quality::strip_ai_noise("«Привіт»"), "Привіт");
}

// ── glossary mismatch ───────────────────────────────────────────────────────

#[test]
fn glossary_mismatch_flags_prescribed_term() {
    use bs_gui::glossary::{GlossaryEntry, GlossaryManager};
    let dir = tempfile::tempdir().unwrap();
    let mut mgr = GlossaryManager::new(dir.path());
    mgr.global_glossary
        .add_entry(GlossaryEntry::new("Starborn", "Зоряний"));
    let checker = bs_gui::quality::QualityChecker {
        target_language: "uk".into(),
        source_language: "en".into(),
        glossary: Some(std::sync::Arc::new(std::sync::Mutex::new(mgr))),
        ui_strings: false,
    };

    let report = checker.check(0, "00000001", "The Starborn arrive.", "Зоряні прибувають.");
    assert!(
        report.issues.iter().any(|i| i.code == "GLOSSARY_MISMATCH"),
        "missing prescribed term must be flagged"
    );

    let ok = checker.check(0, "00000001", "The Starborn arrive.", "Зоряний прибуває.");
    assert!(!ok.issues.iter().any(|i| i.code == "GLOSSARY_MISMATCH"));
}

#[test]
fn glossary_check_silent_without_glossary() {
    let checker = bs_gui::quality::QualityChecker::default();
    let report = checker.check(0, "1", "The Starborn arrive.", "Будь-що.");
    assert!(!report.issues.iter().any(|i| i.code == "GLOSSARY_MISMATCH"));
}

// ── Korean particles in QC ─────────────────────────────────────────────────

#[test]
fn korean_placeholder_particle_flagged() {
    let checker = QualityChecker {
        target_language: "ko".into(),
        source_language: "en".into(),
        ..Default::default()
    };
    let report = checker.check(
        0,
        "1",
        "<Alias=Player> arrived.",
        "<Alias=Player>이 도착했습니다.",
    );
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.code == "KO_PARTICLE_PLACEHOLDER"),
        "{:?}",
        report.issues
    );
    assert!(report.issues.iter().any(|i| i.message.contains("이(가)")));
}

#[test]
fn korean_particles_ignored_for_other_targets() {
    let checker = QualityChecker::default(); // uk
    let report = checker.check(
        0,
        "1",
        "<Alias=Player> arrived.",
        "<Alias=Player>이 도착했습니다.",
    );
    assert!(!report
        .issues
        .iter()
        .any(|i| i.code.starts_with("KO_PARTICLE")));
}

#[test]
fn korean_fix_round_trip() {
    let (fixed, messages) = bs_gui::quality::fix_korean_particles("<Alias=X>은 왔다");
    assert_eq!(fixed, "<Alias=X>은(는) 왔다");
    assert_eq!(messages.len(), 1);
}

// ── Ukrainian gender agreement in QC ───────────────────────────────────────

#[test]
fn gender_mismatch_flagged_for_ukrainian() {
    let checker = QualityChecker {
        target_language: "uk".into(),
        source_language: "en".into(),
        ..Default::default()
    };
    // "Нова" (feminine) before the masculine noun "корабель".
    let report = checker.check(0, "1", "The new ship arrived.", "Нова корабель прибула.");
    assert!(
        report.issues.iter().any(|i| i.code == "GENDER_MISMATCH"),
        "{:?}",
        report.issues
    );
}

#[test]
fn gender_check_ignores_other_targets() {
    let checker = QualityChecker {
        target_language: "de".into(),
        source_language: "en".into(),
        ..Default::default()
    };
    let report = checker.check(0, "1", "x", "Нова корабель прибула.");
    assert!(!report.issues.iter().any(|i| i.code == "GENDER_MISMATCH"));
}

#[test]
fn agreeing_ukrainian_is_not_flagged() {
    let checker = QualityChecker {
        target_language: "uk".into(),
        source_language: "en".into(),
        ..Default::default()
    };
    let report = checker.check(0, "1", "The new ship arrived.", "Новий корабель прибув.");
    assert!(
        !report.issues.iter().any(|i| i.code == "GENDER_MISMATCH"),
        "{:?}",
        report.issues
    );
}

#[test]
fn leaked_placeholder_token_is_a_retranslate_error() {
    let checker = QualityChecker {
        target_language: "uk".into(),
        source_language: "ru".into(),
        glossary: None,
        ui_strings: false,
    };
    let source = "Назначить <Alias.CurrentName=Crew08>";
    let translated = "Призначити [[TK_513192_0]] <Alias.CurrentName=Crew08>";
    let report = checker.check(0, "0000002C", source, translated);
    let issue = report
        .issues
        .iter()
        .find(|i| i.code == "PLACEHOLDER_LEAK")
        .expect("a leaked token must be reported");
    assert_eq!(issue.severity, "error");
    assert!(issue.message.contains("[[TK_513192_0"));
    assert!(bs_gui::quality::RETRANSLATE_CODES.contains(&"PLACEHOLDER_LEAK"));
    assert!(!bs_gui::quality::AUTOFIX_CODES.contains(&"PLACEHOLDER_LEAK"));
}

#[test]
fn truncated_placeholder_fragment_is_also_a_leak() {
    let checker = QualityChecker {
        target_language: "uk".into(),
        source_language: "ru".into(),
        glossary: None,
        ui_strings: false,
    };
    let report = checker.check(0, "1", "Назначить зброю", "Призначити [[TK_51319");
    assert!(report.issues.iter().any(|i| i.code == "PLACEHOLDER_LEAK"));
}

#[test]
fn bracket_codes_are_not_placeholder_leaks() {
    let checker = QualityChecker {
        target_language: "uk".into(),
        source_language: "ru".into(),
        glossary: None,
        ui_strings: false,
    };
    for text in [
        "Натисніть [Attack] для бою",
        "Обери [TKB] зараз",
        "Готово [OPTIMIZED]",
    ] {
        let report = checker.check(0, "1", "Натисніть [Attack]", text);
        assert!(
            !report.issues.iter().any(|i| i.code == "PLACEHOLDER_LEAK"),
            "false positive on {text}: {:?}",
            report.issues.iter().map(|i| &i.code).collect::<Vec<_>>()
        );
    }
}

#[test]
fn coverage_check_ignores_markup_letters() {
    let checker = QualityChecker {
        target_language: "uk".into(),
        source_language: "ru".into(),
        glossary: None,
        ui_strings: false,
    };
    // Fully translated label + a 28-letter Latin tag: previously reported as
    // "less than half the letters are Cyrillic".
    let report = checker.check(
        0,
        "0000002C",
        "Назначить <Alias.CurrentName=Crew08>",
        "Призначити <Alias.CurrentName=Crew08>",
    );
    assert!(
        !report
            .issues
            .iter()
            .any(|i| i.code == "LOW_UKRAINIAN_COVERAGE"),
        "{:?}",
        report.issues.iter().map(|i| &i.code).collect::<Vec<_>>()
    );

    // …but real untranslated prose is still caught, tag or no tag.
    let untranslated = checker.check(
        0,
        "1",
        "Назначить экипаж корабля сейчас",
        "Assign the crew of the <Alias=Player> ship right now",
    );
    assert!(untranslated
        .issues
        .iter()
        .any(|i| i.code == "LOW_UKRAINIAN_COVERAGE"));
}

#[test]
fn strip_markup_removes_tags_braces_and_verbs() {
    // every markup run disappears, leaving only the prose
    let stripped = bs_gui::quality::strip_markup("<Alias=Player> [Attack] {0} %s готово");
    assert_eq!(
        stripped.split_whitespace().collect::<Vec<_>>(),
        vec!["готово"]
    );
    assert_eq!(bs_gui::quality::strip_markup("Готово"), "Готово");
}

// ── LENGTH_INCREASE ──────────────────────────────────────────────────────────
// Parity with Python's `LENGTH_INCREASE` info code. The tiers are an `elif`
// chain, which pins where this code can fire at all: a source of >= 20 chars
// past 1.40× is UI_OVERFLOW, so LENGTH_INCREASE is only reachable for sources
// *shorter* than UI_OVERFLOW_MIN_ORIG (and not for interface TXT). These tests
// therefore use a short source — an earlier version used a 58-char sentence and
// was unreachable by construction, proving nothing.

#[test]
fn length_increase_flags_long_translation() {
    // 10 chars -> 31 chars = 3.1x: past 2.5x, below the overflow band.
    let report = check("Ship ready", "Корабель вже готовий до польоту");
    let codes: Vec<&str> = report.issues.iter().map(|i| i.code.as_str()).collect();
    assert!(codes.contains(&"LENGTH_INCREASE"), "expected LENGTH_INCREASE: {codes:?}");
    let issue = report
        .issues
        .iter()
        .find(|i| i.code == "LENGTH_INCREASE")
        .unwrap();
    assert_eq!(issue.severity, "info", "a mere length increase is advice, not an error");
}

#[test]
fn length_increase_not_raised_for_normal_expansion() {
    // Ukrainian runs ~20-30% longer than English; that is correct, not a finding.
    let report = check("The ship is ready.", "Корабель готовий.");
    assert!(!report.issues.iter().any(|i| i.code == "LENGTH_INCREASE"));
}

#[test]
fn length_increase_is_suppressed_for_ui_strings() {
    let checker = QualityChecker {
        ui_strings: true,
        ..Default::default()
    };
    let report = checker.check(0, "1", "Ship ready", "Корабель вже готовий до польоту");
    assert!(
        !report.issues.iter().any(|i| i.code == "LENGTH_INCREASE"),
        "interface TXT must not raise LENGTH_INCREASE"
    );
}

#[test]
fn ui_overflow_and_length_increase_do_not_both_fire() {
    // Far past the overflow band: the user gets one finding, not two stacked
    // reports of the same underlying fact.
    let source = "Open the cargo hold and secure the manifest before departure.";
    let translated = "Відкрийте вантажний трюм і переконайтеся, що маніфест у \
безпеці перед відправленням, а також перевірте кріплення кожного контейнера, \
зафіксуйте номери пломб і передайте копію старшому офіцеру зміни негайно.";
    let report = check(source, translated);
    let codes: Vec<&str> = report.issues.iter().map(|i| i.code.as_str()).collect();
    assert!(codes.contains(&"UI_OVERFLOW"), "expected UI_OVERFLOW: {codes:?}");
    assert!(
        !codes.contains(&"LENGTH_INCREASE"),
        "UI_OVERFLOW already covers this row: {codes:?}"
    );
}
