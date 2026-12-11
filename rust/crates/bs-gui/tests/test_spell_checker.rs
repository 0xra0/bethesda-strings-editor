//! Tests for the spell-checker candidate filter and pipe-output parser.
//! Backend probing is environmental, so it is asserted only for its shape.

use bs_gui::spell_checker::{
    candidate_words, check_spelling, detect_backend, dict_name_for_lang, is_available,
    parse_pipe_output, Backend,
};

#[test]
fn language_codes_map_to_dictionary_names() {
    assert_eq!(dict_name_for_lang("uk"), Some("uk_UA"));
    assert_eq!(dict_name_for_lang("UK_UA"), Some("uk_UA"));
    assert_eq!(dict_name_for_lang("de"), Some("de_DE"));
    assert_eq!(dict_name_for_lang("ptbr"), Some("pt_BR"));
    assert_eq!(dict_name_for_lang("klingon"), None);
}

#[test]
fn proper_nouns_are_skipped() {
    // Every NPC, planet and faction is capitalised in game text, so checking
    // them would be all false positives.
    let words = candidate_words("The Starborn met Sarah Morgan on Akila.", "");
    for proper in ["Starborn", "Sarah", "Morgan", "Akila"] {
        assert!(
            !words.iter().any(|w| w.eq_ignore_ascii_case(proper)),
            "{proper} must not be checked: {words:?}"
        );
    }
    // Lowercase content words still are.
    assert!(words.contains(&"met".to_string()), "{words:?}");
}

#[test]
fn acronyms_are_skipped() {
    let words = candidate_words("The UC and FC and H3 arrived.", "");
    assert!(
        !words.iter().any(|w| w == "UC" || w == "FC" || w == "H3"),
        "{words:?}"
    );
    assert!(words.contains(&"arrived".to_string()), "{words:?}");
}

#[test]
fn short_words_and_digits_are_skipped() {
    let words = candidate_words("an of 42 x1y2 xy2z", "");
    assert!(words.is_empty(), "{words:?}");
}

#[test]
fn lowercase_content_words_are_checked() {
    let words = candidate_words("the quikc brown fox", "");
    assert!(words.contains(&"quikc".to_string()), "{words:?}");
    assert!(words.contains(&"brown".to_string()));
    assert!(words.contains(&"fox".to_string()));
}

#[test]
fn words_from_the_source_are_excluded() {
    let words = candidate_words("the starborn and the quikc fox", "starborn quikc");
    assert!(!words.contains(&"starborn".to_string()));
    assert!(
        !words.contains(&"quikc".to_string()),
        "game terms survive verbatim"
    );
    assert!(words.contains(&"fox".to_string()));
}

#[test]
fn duplicates_appear_once() {
    let words = candidate_words("quikc quikc quikc", "");
    assert_eq!(words.iter().filter(|w| *w == "quikc").count(), 1);
    // Comparison is case-insensitive on the dedup key.
    let words = candidate_words("quikc QUikc", "");
    assert_eq!(words.len(), 1);
}

#[test]
fn tags_and_printf_specifiers_are_not_words() {
    let words = candidate_words("<Alias=Player> dealt %s damage", "");
    assert!(!words.iter().any(|w| w.contains("Alias")), "{words:?}");
    assert!(!words.iter().any(|w| w == "s"), "{words:?}");
    assert!(words.contains(&"dealt".to_string()));
}

#[test]
fn punctuation_is_trimmed() {
    let words = candidate_words("«quikc», (brown)!", "");
    assert!(words.contains(&"quikc".to_string()), "{words:?}");
    assert!(words.contains(&"brown".to_string()), "{words:?}");
}

#[test]
fn pipe_output_parses_hits_and_suggestions() {
    let stdout = "@/usr/share/hunspell/uk_UA.dic\n@(#) International Ispell\n\
                  *\n& quikc 3 0: quick, quack, quirk\n#\n*\n";
    let words = vec![
        "okword".to_string(),
        "quikc".to_string(),
        "zzzunknown".to_string(),
        "another".to_string(),
    ];
    let errors = parse_pipe_output(stdout, &words);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_eq!(errors[0].0, "quikc");
    assert_eq!(errors[0].1, vec!["quick", "quack", "quirk"]);
    assert_eq!(errors[1].0, "zzzunknown");
    assert!(errors[1].1.is_empty(), "'#' means no suggestions");
}

#[test]
fn backend_none_means_silence() {
    // Whatever this machine has, the contract must hold: if the backend is None,
    // no word is ever reported.
    let backend = detect_backend("uk");
    if backend == Backend::None {
        assert!(check_spelling("quikc brown fox", "uk", "").is_empty());
        assert!(!is_available("uk"));
    } else {
        assert!(is_available("uk"));
    }
}

#[test]
fn unknown_language_is_never_available() {
    assert!(!is_available("klingon"));
    assert!(check_spelling("anything", "klingon", "").is_empty());
}
