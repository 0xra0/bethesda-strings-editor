//! Port of the Python term_discoverer behaviour: mid-sentence proper nouns,
//! cross-match boost, stopwords/tags filtered, ranked by score.

use bs_gui::term_discoverer::discover_terms;
use std::collections::HashSet;

fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn finds_mid_sentence_proper_nouns_and_ranks_cross_matches_first() {
    let rows = pairs(&[
        (
            "Sarah Morgan leads the expedition to Akila City.",
            "Сара Морган ведёт экспедицию в Akila City.",
        ),
        (
            "Talk to Sarah Morgan before you land.",
            "Поговорите с Sarah Morgan перед посадкой.",
        ),
        (
            "Ask Sarah Morgan about the Artifact.",
            "Спросите Sarah Morgan об Артефакте.",
        ),
        (
            "Akila City is under Constellation control.",
            "Akila City под контролем Constellation.",
        ),
        ("Return to the ship when ready.", "Вернитесь на корабль."),
    ]);
    let out = discover_terms(&rows, None, 3, 50);
    assert!(!out.is_empty());
    // "Sarah" is mid-sentence in two rows; row 1's sentence-initial occurrence
    // is correctly skipped (that is sentence position, not a proper noun) — and
    // every mid-sentence occurrence survives into the translation, so the
    // cross-match boost ranks it above a name with none
    let sarah = out.iter().find(|c| c.term == "Sarah").expect("Sarah found");
    assert_eq!(sarah.frequency, 2);
    assert_eq!(sarah.cross_matches, 2);
    assert!(
        (sarah.score - 8.0).abs() < f32::EPSILON,
        "2 cross × 3 + 2 freq = 8"
    );
    let first = &out[0];
    assert!(first.score >= sarah.score);
}

#[test]
fn sentence_initial_words_are_not_candidates() {
    let rows = pairs(&[
        ("Return to the lodge.", "Вернитесь в ложу."),
        ("Save often.", "Сохраняйтесь чаще."),
    ]);
    assert!(
        discover_terms(&rows, None, 3, 50).is_empty(),
        "sentence-initial capitalized words are position, not proper nouns"
    );
}

#[test]
fn stopwords_tags_and_known_terms_are_filtered() {
    let rows = pairs(&[
        (
            "Press <Alias=Player> to select the New Game option %s",
            "Натисніть <Alias=Player> щоб обрати New Game %s",
        ),
        (
            "The Press release from UC was clear.",
            "Прес-реліз від UC був чітким.",
        ),
    ]);
    let existing: HashSet<String> = ["uc".to_string()].into();
    let out = discover_terms(&rows, Some(&existing), 3, 50);
    assert!(
        out.iter().all(|c| c.term != "Press"),
        "{:?}",
        out.iter().map(|c| &c.term).collect::<Vec<_>>()
    );
    assert!(
        out.iter().all(|c| c.term != "UC"),
        "already-protected terms are skipped"
    );
}

#[test]
fn cyrillic_only_words_are_not_candidates() {
    // A Cyrillic word does not survive into the target script, so it is never
    // a protected-term candidate even when capitalized mid-sentence.
    let rows = pairs(&[(
        "Поговорите с Акилой о городе Акила.",
        "Поговоримо з Акілою про місто Акіла.",
    )]);
    assert!(discover_terms(&rows, None, 3, 50).is_empty());
}

#[test]
fn min_length_and_cap_are_honoured() {
    let rows = pairs(&[(
        "The Uc and Boz factions met at Akila.",
        "Фракції Uc і Boz зустрілись в Akila.",
    )]);
    let out = discover_terms(&rows, None, 3, 1);
    // min_length filters 2-letter tokens; the cap keeps only one candidate
    assert!(out.iter().all(|c| c.term.chars().count() >= 3));
    assert!(out.len() <= 1);
}
