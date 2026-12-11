//! Ports of `tests/test_fuzzy_digit_guard.py`, `tests/test_fuzzy_index.py`,
//! `tests/test_translation_memory_size.py` and
//! `tests/test_translation_memory_snapshot.py`.

use bs_gui::fuzzy_match::{
    best_fuzzy_match, digit_runs, fuzzy_score, levenshtein_distance, FuzzyIndex,
};
use bs_gui::translation_memory::TranslationMemory;

// ── digit guard ──────────────────────────────────────────────────────────────

#[test]
fn digit_runs_extraction() {
    assert_eq!(digit_runs("28LY"), ["28"]);
    assert_eq!(digit_runs("Level 3"), ["3"]);
    assert_eq!(digit_runs("v2.5 patch 10"), ["2", "5", "10"]);
    assert!(digit_runs("no digits").is_empty());
}

#[test]
fn digit_mismatched_candidates_rejected() {
    let pool = [
        ("28LY range", "28 світлових років"),
        ("30LY range", "30 світлових років"),
        ("Level 3 reward", "Нагорода 3-го рівня"),
        ("Level 5 reward", "Нагорода 5-го рівня"),
    ];
    let r = best_fuzzy_match("30LY range", pool.iter().map(|(a, b)| (*a, *b)), 5.0);
    assert_eq!(r.map(|(t, _)| t), Some("30 світлових років"));

    let r = best_fuzzy_match("Level 5 reward", pool.iter().map(|(a, b)| (*a, *b)), 5.0);
    assert_eq!(r.map(|(t, _)| t), Some("Нагорода 5-го рівня"));
}

#[test]
fn digitless_sources_unaffected() {
    let pool = [("Open the door", "Відчиніть двері")];
    let r = best_fuzzy_match("Open door", pool.iter().map(|(a, b)| (*a, *b)), 5.0);
    assert!(r.is_some());
}

#[test]
fn exact_identical_scores_best() {
    let pool = [
        ("Hello world", "Привіт світ"),
        ("Hello worlds", "Привіт світи"),
        ("Completely different", "Абсолютно інше"),
    ];
    let r = best_fuzzy_match("Hello world", pool.iter().map(|(a, b)| (*a, *b)), 5.0).unwrap();
    assert_eq!(r.0, "Привіт світ");
    assert!(r.1 < 0.2, "exact match must score near zero, got {}", r.1);
}

// ── fuzzy score sanity ───────────────────────────────────────────────────────

#[test]
fn levenshtein_basics() {
    assert_eq!(levenshtein_distance("kitten", "sitting"), 3);
    assert_eq!(levenshtein_distance("abc", "abc"), 0);
    assert_eq!(levenshtein_distance("", "abc"), 3);
}

#[test]
fn multi_word_close_match_scores() {
    let s = fuzzy_score("Open the airlock door", "Open the airlock gate", "");
    assert!(s.is_some(), "near match must score");
    let far = fuzzy_score("Open the airlock door", "Completely unrelated text", "");
    assert!(far.is_none(), "unrelated must be rejected");
}

#[test]
fn single_word_substring_path() {
    // "Reload" / "Reloads" can match without sharing a word token.
    let s = fuzzy_score("Reload", "Reloads", "");
    assert!(s.is_some());
    let s = fuzzy_score("Reload", "Completely", "");
    assert!(s.is_none());
}

// ── FuzzyIndex soundness (differential) ─────────────────────────────────────

#[test]
fn index_matches_full_scan_winner() {
    let pool = [
        "Hello world",
        "Hello worlds",
        "Completely different",
        "Open the airlock",
        "Open the cargo bay",
        "Reload",
        "Reloads",
        "Scan the surface",
        "Scan the planet",
    ];
    let translations: HashMap<&str, &str> = [
        ("Hello world", "Привіт світ"),
        ("Hello worlds", "Привіт світи"),
        ("Completely different", "Абсолютно інше"),
        ("Open the airlock", "Відчинити шлюз"),
        ("Open the cargo bay", "Відчинити вантажний відсік"),
        ("Reload", "Перезарядити"),
        ("Reloads", "Перезаряджає"),
        ("Scan the surface", "Сканувати поверхню"),
        ("Scan the planet", "Сканувати планету"),
    ]
    .into_iter()
    .collect();

    let mut index = FuzzyIndex::new();
    for s in &pool {
        index.add(s);
    }

    for query in [
        "Hello world",
        "Open the airlock",
        "Scan the planet",
        "Reload",
        "Completely different",
    ] {
        let full = best_fuzzy_match(query, pool.iter().map(|s| (*s, translations[*s])), 5.0);
        let via_index = {
            let candidates: Vec<(&str, &str)> = index
                .candidates(query)
                .into_iter()
                .map(|c| (c, translations[c]))
                .collect();
            best_fuzzy_match(query, candidates, 5.0)
        };
        assert_eq!(
            full.map(|(t, _)| t),
            via_index.map(|(t, _)| t),
            "index must find the same winner for {query:?}"
        );
    }
}

#[test]
fn index_narrows_the_pool() {
    let mut index = FuzzyIndex::new();
    for s in [
        "Alpha beta gamma",
        "Completely unrelated words here",
        "Another totally separate string",
    ] {
        index.add(s);
    }
    let candidates = index.candidates("Alpha beta gamma");
    assert!(
        candidates.len() < 3,
        "filter must drop unreachable candidates"
    );
}

#[test]
fn tokenless_sources_reach_only_each_other() {
    let mut index = FuzzyIndex::new();
    index.add("...");
    index.add("Hello world");
    let candidates = index.candidates("...");
    assert_eq!(candidates, ["..."]);
}

#[test]
fn insertion_order_determinism_for_ties() {
    let mut index = FuzzyIndex::new();
    index.add("Aaa bbb");
    index.add("Aaa bbb ccc");
    let c1 = index.candidates("Aaa bbb");
    let c2 = index.candidates("Aaa bbb");
    assert_eq!(c1, c2);
}

#[test]
fn index_add_is_idempotent() {
    let mut index = FuzzyIndex::new();
    index.add("Same string");
    index.add("Same string");
    assert_eq!(index.len(), 1);
}

// ── translation memory ───────────────────────────────────────────────────────

fn tmp_strings_file(id: u32, _source: &str, translated: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let mut data: Vec<u8> = Vec::new();
    let mut blob: Vec<u8> = Vec::new();
    data.extend_from_slice(&1u32.to_le_bytes());
    // placeholder; fixed below
    let _dir_start = 8usize;
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&id.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    blob.extend_from_slice(translated.as_bytes());
    blob.push(0);
    let size = blob.len() as u32;
    data[4..8].copy_from_slice(&size.to_le_bytes());
    data.extend_from_slice(&blob);
    std::fs::write(tmp.path().join("test.strings"), data).unwrap();
    tmp
}

#[test]
fn tm_size_counts_both_indexes() {
    let mut tm = TranslationMemory::new();
    assert!(tm.is_empty());
    assert_eq!(tm.len(), 0);

    // source-keyed (miner-style) entries alone must make the TM non-empty —
    // this is the regression that silently switched the TM off everywhere.
    let added = tm.add_pairs([("Search".to_string(), "Durchsuchen".to_string())], false);
    assert_eq!(added, 1);
    assert!(!tm.is_empty());
    assert_eq!(tm.len(), 1);

    // get_by_source resolves
    assert_eq!(tm.get_by_source("Search"), Some("Durchsuchen"));
    // get_by_id does not (no ID entry)
    assert_eq!(tm.get_by_id(0x1234), None);
}

#[test]
fn tm_snapshot_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let mut tm = TranslationMemory::new();
    tm.add_pairs(
        [
            ("Search".to_string(), "Durchsuchen".to_string()),
            ("Open".to_string(), "Öffnen".to_string()),
        ],
        false,
    );
    let path = tmp.path().join("tm.json");
    tm.save_snapshot(Some(&path)).unwrap();

    let mut tm2 = TranslationMemory::new();
    let ids = tm2.load_snapshot(Some(&path));
    assert_eq!(ids, 0); // source-keyed only
    assert!(!tm2.is_empty());
    assert_eq!(tm2.get_by_source("Search"), Some("Durchsuchen"));
    assert_eq!(tm2.get_by_source("Open"), Some("Öffnen"));
    assert_eq!(tm2.len(), 2);
}

#[test]
fn tm_snapshot_missing_and_malformed_safe() {
    let tmp = tempfile::tempdir().unwrap();
    let mut tm = TranslationMemory::new();
    assert_eq!(tm.load_snapshot(Some(&tmp.path().join("missing.json"))), 0);
    let bad = tmp.path().join("bad.json");
    std::fs::write(&bad, "{not json").unwrap();
    assert_eq!(tm.load_snapshot(Some(&bad)), 0);
    assert!(tm.is_empty());
}

#[test]
fn tm_snapshot_hex_id_shape() {
    let tmp = tempfile::tempdir().unwrap();
    let mut tm = TranslationMemory::new();
    // Load an ID-keyed entry from a file
    let tmpdir = tmp_strings_file(0x1234, "Hello", "Привіт");
    tm.load_strings_file(&tmpdir.path().join("test.strings"));
    assert_eq!(tm.get_by_id(0x1234), Some("Привіт"));

    let path = tmp.path().join("tm.json");
    tm.save_snapshot(Some(&path)).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("\"1234\""),
        "ids stored as hex strings: {text}"
    );

    let mut tm2 = TranslationMemory::new();
    tm2.load_snapshot(Some(&path));
    assert_eq!(tm2.get_by_id(0x1234), Some("Привіт"));
}

#[test]
fn tm_load_txt_export_fills_both_maps() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("tm.txt");
    std::fs::write(
        &path,
        "0 0x00000007 \"Hello\" \"Привіт\"\n1 0x00000008 \"Open\" \"\"\n",
    )
    .unwrap();
    let mut tm = TranslationMemory::new();
    let n = tm.load(&path);
    assert_eq!(n, 1, "empty translation line is skipped");
    assert_eq!(tm.get_by_id(7), Some("Привіт"));
    assert_eq!(tm.get_by_source("Hello"), Some("Привіт"));
    assert_eq!(tm.len(), 1, "one logical entry, not two");
}

#[test]
fn tm_load_strings_file_id_keyed() {
    let tmp = tmp_strings_file(7, "Hello", "Привіт");
    let mut tm = TranslationMemory::new();
    let n = tm.load_strings_file(&tmp.path().join("test.strings"));
    assert_eq!(n, 1);
    assert_eq!(tm.get_by_id(7), Some("Привіт"));
    assert_eq!(tm.len(), 1);
}

#[test]
fn tm_fuzzy_lookup_after_both_exact_miss() {
    let mut tm = TranslationMemory::new();
    tm.add_pairs(
        [
            (
                "Open the airlock door".to_string(),
                "Відчиніть двері шлюзу".to_string(),
            ),
            (
                "Close the cargo bay".to_string(),
                "Зачиніть вантажний відсік".to_string(),
            ),
        ],
        false,
    );
    // exact miss → fuzzy
    let r = tm.get_fuzzy("Open the airlock gate", 3.0);
    assert_eq!(r.as_deref(), Some("Відчиніть двері шлюзу"));
    // digit mismatch is rejected by the guard
    assert_eq!(tm.get_fuzzy("Level 5 reward", 3.0), None);
}

#[test]
fn tm_add_pairs_prefer_existing() {
    let mut tm = TranslationMemory::new();
    tm.add_pairs([("Term".to_string(), "Hand-curated".to_string())], false);
    let added = tm.add_pairs([("Term".to_string(), "Mined".to_string())], true);
    assert_eq!(added, 0);
    assert_eq!(tm.get_by_source("Term"), Some("Hand-curated"));
    let added = tm.add_pairs([("Term".to_string(), "Mined".to_string())], false);
    assert_eq!(added, 0, "existing source is updated, not added");
    assert_eq!(tm.get_by_source("Term"), Some("Mined"));
}

use std::collections::HashMap;
