//! Port of the Python advanced-search semantics: column scoping, status filter,
//! ID filter (0x-hex / bare hex / decimal), whole-word, case toggle, regex
//! errors degrading to "no match", and replace-in-translation-only.

use bs_gui::advanced_search::*;

fn rows() -> Vec<SearchRow> {
    vec![
        SearchRow {
            id_hex: "000002F6".into(),
            source: "Shields are offline.".into(),
            translation: "Щити відключені.".into(),
            translated: true,
        },
        SearchRow {
            id_hex: "000002F7".into(),
            source: "Journal entry 4".into(),
            translation: "".into(),
            translated: false,
        },
        SearchRow {
            id_hex: "000002F8".into(),
            source: "Brother Nadir has not returned.".into(),
            translation: "Брат Надир не повернувся.".into(),
            translated: true,
        },
    ]
}

fn q() -> SearchQuery {
    SearchQuery {
        text: "shield".into(),
        ..Default::default()
    }
}

#[test]
fn literal_search_is_case_insensitive_and_scoped_by_column() {
    let data = rows();
    assert_eq!(perform_search(&q(), &data), vec![0]);
    // translation-only scope does not see the English source
    assert!(perform_search(
        &SearchQuery {
            column: Column::Translation,
            ..q()
        },
        &data
    )
    .is_empty());
}

#[test]
fn case_sensitive_toggle() {
    let data = rows();
    assert!(
        perform_search(
            &SearchQuery {
                case_sensitive: true,
                ..q()
            },
            &data
        )
        .is_empty(),
        "no capitalized 'Shield' in the data"
    );
    assert_eq!(
        perform_search(
            &SearchQuery {
                case_sensitive: true,
                text: "Shields".into(),
                ..Default::default()
            },
            &data
        ),
        vec![0]
    );
}

#[test]
fn regex_and_whole_word() {
    let data = rows();
    let hits = perform_search(
        &SearchQuery {
            text: r"\b(entry \d)\b".into(),
            is_regex: true,
            ..Default::default()
        },
        &data,
    );
    assert_eq!(hits, vec![1]);
    // whole word: "shield" must not match inside "shielded"
    let wordy = vec![SearchRow {
        id_hex: "1".into(),
        source: "Shielded from fire".into(),
        translation: String::new(),
        translated: false,
    }];
    assert!(perform_search(
        &SearchQuery {
            whole_word: true,
            ..q()
        },
        &wordy
    )
    .is_empty());
    assert_eq!(perform_search(&q(), &wordy), vec![0]);
}

#[test]
fn status_and_id_filters() {
    let data = rows();
    // only untranslated rows
    assert_eq!(
        perform_search(
            &SearchQuery {
                text: String::new(),
                status: StatusFilter::NotTranslated,
                ..Default::default()
            },
            &data
        ),
        vec![1]
    );
    // ID in hex, 0x-prefixed, and decimal forms all match the same row
    for id in ["000002F6", "0x2F6", "2F6", "758"] {
        assert_eq!(
            perform_search(
                &SearchQuery {
                    id_text: id.into(),
                    ..Default::default()
                },
                &data
            ),
            vec![0],
            "{id}"
        );
    }
    assert!(
        perform_search(
            &SearchQuery {
                id_text: "zz".into(),
                ..Default::default()
            },
            &data
        )
        .is_empty(),
        "an unparseable ID matches nothing"
    );
}

#[test]
fn empty_query_matches_nothing() {
    let data = rows();
    assert!(perform_search(&SearchQuery::default(), &data).is_empty());
}

#[test]
fn invalid_regex_matches_nothing_instead_of_panicking() {
    let data = rows();
    let hits = perform_search(
        &SearchQuery {
            text: "(unclosed".into(),
            is_regex: true,
            ..Default::default()
        },
        &data,
    );
    assert!(hits.is_empty());
}

#[test]
fn replace_touches_only_the_translation_column() {
    let mut targets = vec![(0usize, "Щити відключені.".to_string()), (1, String::new())];
    let query = SearchQuery {
        text: "відключені".into(),
        ..Default::default()
    };
    let changed = perform_replace(&query, &mut targets, "вимкнені");
    assert_eq!(changed, vec![(0, 1)]);
    assert_eq!(targets[0].1, "Щити вимкнені.");
    assert_eq!(targets[1].1, "", "an empty translation is never touched");
}
