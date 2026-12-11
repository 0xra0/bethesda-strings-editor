//! Port of `tests/test_pre_translation_estimator.py`.

use bs_gui::estimator::{ComplexityReport, PreTranslationEstimator, DEFAULT_WEIGHT_KEYS};

fn est(lang: &str) -> PreTranslationEstimator {
    PreTranslationEstimator::new(lang, None)
}

fn codes(r: &ComplexityReport) -> Vec<String> {
    r.issues.iter().map(|i| i.code.clone()).collect()
}

// ── basic scoring ───────────────────────────────────────────────────────────

#[test]
fn empty_string_is_trivial() {
    let r = est("English").estimate("", None);
    assert_eq!(r.score, 100);
    assert!(r.issues.is_empty());
    assert!(!r.suggest_review);
}

#[test]
fn short_code_is_trivial() {
    let r = est("English").estimate("UC", None);
    assert!(r.score >= 95, "score {}", r.score);
    assert!(r.issues.is_empty());
}

#[test]
fn simple_short_string_is_easy() {
    let r = est("English").estimate("Go to New Atlantis.", None);
    assert!(r.score >= 80, "score {}", r.score);
    assert_eq!(r.level(), "easy");
    assert!(!r.suggest_review);
}

#[test]
fn score_always_in_range() {
    let e = est("English");
    for text in ["", "UC", "Hello world", &"x".repeat(600), &"A ".repeat(200)] {
        let r = e.estimate(text, None);
        assert!((0..=100).contains(&r.score), "out of range: {}", r.score);
    }
}

// ── individual checks ───────────────────────────────────────────────────────

#[test]
fn long_text_penalised() {
    let e = est("English");
    let short = e.estimate("Short sentence.", None);
    let long = e.estimate(&"This is a very long sentence. ".repeat(25), None);
    assert!(long.score < short.score);
    assert!(
        codes(&long).iter().any(|c| c.contains("SOURCE")),
        "{:?}",
        codes(&long)
    );
}

#[test]
fn high_tag_density_penalised() {
    let r = est("English").estimate(
        "<Alias=Player> <font color='red'>[PLYR]</font> %s %s {var} \\n \\t more text",
        None,
    );
    assert!(
        codes(&r).iter().any(|c| c.contains("TAG_DENSITY")),
        "{:?}",
        codes(&r)
    );
    assert!(r.score < 85, "score {}", r.score);
}

#[test]
fn multiple_printf_penalised() {
    let r = est("English").estimate("Complete %s out of %s missions before %s.", None);
    assert!(
        codes(&r).contains(&"MULTIPLE_FORMAT_VARS".to_string()),
        "{:?}",
        codes(&r)
    );
}

#[test]
fn false_friends_english() {
    let r = est("English").estimate("Check the actual figure in the magazine.", None);
    assert!(
        codes(&r).contains(&"FALSE_FRIENDS".to_string()),
        "{:?}",
        codes(&r)
    );
    let detail = r
        .issues
        .iter()
        .find(|i| i.code == "FALSE_FRIENDS")
        .map(|i| i.detail.clone())
        .unwrap_or_default();
    assert!(
        ["actual", "figure", "magazine"]
            .iter()
            .any(|w| detail.contains(w)),
        "{detail}"
    );
}

#[test]
fn no_false_friends_for_russian_source() {
    let r = est("Russian").estimate("Check the actual figure in the magazine.", None);
    assert!(
        !codes(&r).contains(&"FALSE_FRIENDS".to_string()),
        "{:?}",
        codes(&r)
    );
}

#[test]
fn idiomatic_expression() {
    let r = est("English").estimate("The mission is not my cup of tea.", None);
    assert!(
        codes(&r).contains(&"IDIOMATIC_EXPRESSION".to_string()),
        "{:?}",
        codes(&r)
    );
}

#[test]
fn pronoun_ambiguity_short_string() {
    let r = est("English").estimate("He found it.", None);
    assert!(
        codes(&r).contains(&"AMBIGUOUS_PRONOUN".to_string()),
        "{:?}",
        codes(&r)
    );
}

#[test]
fn pronoun_ambiguity_suppressed_with_proper_noun() {
    let r = est("English").estimate("Commander Barrett said he will arrive soon.", None);
    assert!(
        !codes(&r).contains(&"AMBIGUOUS_PRONOUN".to_string()),
        "a proper noun anchors the pronoun: {:?}",
        codes(&r)
    );
}

#[test]
fn control_characters() {
    let r = est("English").estimate("Normal text\u{7}with bell char", None);
    assert!(
        codes(&r).contains(&"CONTROL_CHARS".to_string()),
        "{:?}",
        codes(&r)
    );
}

#[test]
fn suggest_review_for_hard() {
    let hard = format!(
        "[MALE]Commander[FEMALE]Officer, your mission: %s %s — \
         <Alias=Target> has been found at <font color='red'>[PLYR]</font> \
         marker. This operation costs an arm and a leg but the actual \
         figures in the magazine confirm it. {}",
        "[MALE]Commander[FEMALE]Officer, your mission: %s %s — \
         <Alias=Target> has been found at <font color='red'>[PLYR]</font> \
         marker. This operation costs an arm and a leg but the actual \
         figures in the magazine confirm it. "
            .repeat(3)
    );
    let r = est("English").estimate(&hard, None);
    assert!(r.score < 60, "expected hard, got {}", r.score);
    assert!(r.suggest_review);
}

// ── level / icon ────────────────────────────────────────────────────────────

#[test]
fn levels() {
    for (score, level) in [
        (100, "easy"),
        (80, "easy"),
        (79, "medium"),
        (60, "medium"),
        (59, "hard"),
        (0, "hard"),
    ] {
        assert_eq!(
            ComplexityReport {
                score,
                ..Default::default()
            }
            .level(),
            level
        );
    }
}

#[test]
fn status_icons() {
    assert_eq!(
        ComplexityReport {
            score: 80,
            ..Default::default()
        }
        .status_icon(),
        "○"
    );
    assert_eq!(
        ComplexityReport {
            score: 60,
            ..Default::default()
        }
        .status_icon(),
        "◑"
    );
    assert_eq!(
        ComplexityReport {
            score: 59,
            ..Default::default()
        }
        .status_icon(),
        "●"
    );
}

// ── learning / weight persistence ───────────────────────────────────────────

#[test]
fn record_correction_bumps_weight() {
    let mut e = est("English");
    let before = e.get_weights()["ambiguous_pronoun"];
    for _ in 0..5 {
        e.record_correction("He found it.", Some("English"));
    }
    let after = e.get_weights()["ambiguous_pronoun"];
    assert!(after > before, "weight should increase: {before} → {after}");
}

#[test]
fn weight_bumped_only_for_active_features() {
    let mut e = est("English");
    let long_but_clear = "Sarah Morgan briefed the crew on the mission details. ".repeat(5);
    for _ in 0..5 {
        e.record_correction(&long_but_clear, Some("English"));
    }
    let w = e.get_weights();
    assert!(w["length_chars"] > 1.0, "length_chars should be bumped");
    assert_eq!(
        w["ambiguous_pronoun"], 1.0,
        "ambiguous_pronoun must not move"
    );
}

#[test]
fn weight_capped_at_max() {
    let mut e = est("English");
    for _ in 0..100 {
        e.record_correction("He found it.", Some("English"));
    }
    assert!(e.get_weights()["ambiguous_pronoun"] <= 3.0);
}

#[test]
fn reset_weights() {
    let mut e = est("English");
    for _ in 0..5 {
        e.record_correction("He found it.", Some("English"));
    }
    e.reset_weights();
    let w = e.get_weights();
    for key in DEFAULT_WEIGHT_KEYS {
        assert_eq!(w[*key], 1.0, "{key} should be back to default");
    }
}

#[test]
fn weights_persist_to_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("weights.json");
    {
        let mut e = PreTranslationEstimator::new("English", Some(path.clone()));
        for _ in 0..5 {
            e.record_correction("He found it.", Some("English"));
        }
    }
    let reloaded = PreTranslationEstimator::new("English", Some(path));
    assert!(
        reloaded.get_weights()["ambiguous_pronoun"] > 1.0,
        "the learned weight must survive a restart"
    );
}
