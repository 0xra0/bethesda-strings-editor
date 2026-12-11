//! Tests for the Ukrainian gender-agreement checker.
//!
//! `word_list` is a stub covering exactly the stems the neuter-adjective check
//! needs, so the real 271 k-word list is never read (and its absence in CI never
//! changes a verdict).

use bs_gui::gender_checker::{
    adj_gender, check_gender_agreement, gender_label, is_neut_adj, noun_gender, tokenize, F, M, N,
};

/// Stub dictionary: only "свіжий"/"свіжій"-style stems resolve as real words.
fn stub_word(word: &str) -> Option<bool> {
    Some(matches!(word, "свіжий" | "свіжій" | "новій" | "новїй"))
}

#[test]
fn gender_labels() {
    assert_eq!(gender_label(M), "чол. (M)");
    assert_eq!(gender_label(F), "жін. (F)");
    assert_eq!(gender_label(N), "сер. (N)");
}

#[test]
fn noun_dictionary_lookup() {
    assert_eq!(noun_gender("корабель"), Some(M));
    assert_eq!(noun_gender("Місія"), Some(F), "lookup is case-insensitive");
    assert_eq!(noun_gender("місце"), Some(N));
    assert_eq!(noun_gender("незнайомеслово"), None);
}

#[test]
fn tokenizer_keeps_cyrillic_words_and_apostrophes() {
    let tokens = tokenize("Об'єкт — це місце, 5 %s!");
    assert!(tokens.contains(&"Об'єкт".to_string()), "{tokens:?}");
    assert!(tokens.contains(&"місце".to_string()));
    assert!(!tokens.iter().any(|t| t.chars().any(|c| c.is_ascii_digit())));
}

#[test]
fn masculine_adjective_detected_from_ending() {
    assert_eq!(adj_gender("новий", Some(stub_word)).as_deref(), Some(M));
    assert_eq!(adj_gender("останній", Some(stub_word)).as_deref(), Some(M));
}

#[test]
fn determiner_table_wins() {
    // A short feminine determiner is in the table, so it is detected even though
    // the -а/-я ending alone is never guessed.
    assert_eq!(adj_gender("нова", Some(stub_word)).as_deref(), Some(F));
}

#[test]
fn neuter_adjective_needs_a_real_stem() {
    assert!(is_neut_adj("свіже", Some(stub_word)));
    assert!(
        !is_neut_adj("переможе", Some(stub_word)),
        "a verb is not an adjective"
    );
    assert!(
        !is_neut_adj("свіже", None),
        "no word list → refuse to guess"
    );
}

#[test]
fn noun_ending_in_e_is_not_flagged_as_neuter_adjective() {
    // "море" is a neuter noun, not an adjective, so it must not be tagged.
    assert!(!is_neut_adj("море", Some(stub_word)));
}

#[test]
fn agreeing_string_has_no_mismatch() {
    let rows = vec![(1u32, "Новий корабель прибув".to_string())];
    assert!(check_gender_agreement(&rows, Some(stub_word)).is_empty());
}

#[test]
fn neuter_adjective_before_masculine_noun_is_flagged() {
    let rows = vec![(7u32, "Нове корабель прибув".to_string())];
    let issues = check_gender_agreement(&rows, Some(stub_word));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].adj_token, "Нове");
    assert_eq!(issues[0].noun_token, "корабель");
    assert_eq!(issues[0].adj_gender, N);
    assert_eq!(issues[0].noun_gender, M);
    assert_eq!(issues[0].pattern, "adj→noun");
    assert_eq!(issues[0].string_id, 7);
}

#[test]
fn feminine_determiner_before_masculine_noun_is_flagged() {
    let rows = vec![(1u32, "Нова корабель прибув".to_string())];
    let issues = check_gender_agreement(&rows, Some(stub_word));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].adj_gender, F);
}

#[test]
fn masculine_adjective_before_neuter_noun_is_flagged() {
    let rows = vec![(1u32, "Свіжий місце знайдено".to_string())];
    let issues = check_gender_agreement(&rows, Some(stub_word));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].noun_gender, N);
}

#[test]
fn inflected_nouns_are_skipped() {
    // "корабля" (genitive) is not in the dictionary → no check, by design.
    let rows = vec![(1u32, "Нове корабля прибув".to_string())];
    assert!(check_gender_agreement(&rows, Some(stub_word)).is_empty());
}

#[test]
fn empty_translation_is_skipped() {
    let rows = vec![(1u32, "   ".to_string())];
    assert!(check_gender_agreement(&rows, Some(stub_word)).is_empty());
}

#[test]
fn no_duplicate_reports_for_one_token() {
    let rows = vec![(1u32, "Нове корабель".to_string())];
    let issues = check_gender_agreement(&rows, Some(stub_word));
    // The same token pair must not be reported twice (patterns A and B).
    assert!(issues.len() <= 1, "{issues:?}");
}

#[test]
fn context_snippet_brackets_the_adjective() {
    let rows = vec![(
        1u32,
        "Дуже довгий текст, який веде до Нове корабель у кінці речення.".to_string(),
    )];
    let issues = check_gender_agreement(&rows, Some(stub_word));
    assert_eq!(issues.len(), 1);
    let context = issues[0].context();
    assert!(context.contains("Нове"), "{context}");
    assert!(context.starts_with('…'), "{context}");
}

#[test]
fn message_is_human_readable() {
    let rows = vec![(1u32, "Нове корабель".to_string())];
    let issues = check_gender_agreement(&rows, Some(stub_word));
    let message = issues[0].message();
    assert!(message.contains("Нове"));
    assert!(message.contains("корабель"));
    assert!(message.contains("сер. (N)"));
}
