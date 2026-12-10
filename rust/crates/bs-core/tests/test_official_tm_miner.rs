//! Port of `tests/test_official_tm_miner.py` — synthetic in-memory text
//! indexes, no game files, no Qt.

use bs_core::official_tm_miner::{
    align_indexes, build_tm_pairs, is_glossary_source, looks_like_identifier, mine_glossary,
    lang_suffix, split_key, AlignedPair, GlossaryCandidate, MineResult, TextIndex,
};

/// (plugin base, extension, [(id, text)])
type RawIndex<'a> = &'a [(&'a str, &'a str, &'a [(u32, &'a str)])];

fn idx(entries: RawIndex<'_>) -> TextIndex {
    let mut out = TextIndex::new();
    for (base, ext, list) in entries {
        let mut m = std::collections::HashMap::new();
        for (id, text) in *list {
            m.insert(*id, text.to_string());
        }
        out.insert((base.to_string(), ext.to_string()), m);
    }
    out
}

fn ap(base: &str, ext: &str, id: u32, source: &str, target: &str) -> AlignedPair {
    AlignedPair {
        base: base.into(),
        ext: ext.into(),
        id,
        source: source.into(),
        target: target.into(),
    }
}

// ── filename parsing ─────────────────────────────────────────────────────────

#[test]
fn split_key_basic_and_case_insensitive() {
    assert_eq!(
        split_key("starfield_de.STRINGS", "de").unwrap(),
        ("starfield".to_string(), "strings".to_string())
    );
    assert_eq!(
        split_key("Blueprints_en.DLSTRINGS", "EN").unwrap(),
        ("blueprints".to_string(), "dlstrings".to_string())
    );
    // Backslash paths inside a BA2 name list.
    assert_eq!(
        split_key("strings\\starfield_pl.ilstrings", "pl").unwrap(),
        ("starfield".to_string(), "ilstrings".to_string())
    );
}

#[test]
fn split_key_rejects_wrong_lang_or_ext() {
    assert!(split_key("starfield_de.strings", "fr").is_none());
    assert!(split_key("starfield_de.txt", "de").is_none());
    assert!(split_key("starfield.strings", "de").is_none());
    // A plugin whose own name ends in the lang letters must not false-match.
    assert!(split_key("mymodde.strings", "de").is_none());
}

#[test]
fn lang_suffix_only_known_codes() {
    assert_eq!(lang_suffix("starfield_pl.ilstrings").as_deref(), Some("pl"));
    assert_eq!(lang_suffix("foo_zhhans.strings").as_deref(), Some("zhhans"));
    assert_eq!(lang_suffix("foo_xx.strings"), None);
    assert_eq!(lang_suffix("plainfile.strings"), None);
    assert_eq!(lang_suffix("foo_en.txt"), None);
}

// ── alignment ────────────────────────────────────────────────────────────────

#[test]
fn align_matches_only_shared_nonempty_ids() {
    let src = idx(&[("starfield", "strings", &[(1, "Search"), (2, "Open"), (3, "OnlyEnglish")])]);
    let tgt = idx(&[("starfield", "strings", &[(1, "Durchsuchen"), (2, ""), (3, ""), (9, "Fremd")])]);
    let aligned = align_indexes(&src, &tgt);
    // id 2 (empty target), id 3 (empty target), id 9 (no source) all drop out.
    assert_eq!(aligned.len(), 1);
    assert_eq!(aligned[0].id, 1);
    assert_eq!(aligned[0].source, "Search");
    assert_eq!(aligned[0].target, "Durchsuchen");
}

#[test]
fn align_respects_independent_ext_id_spaces() {
    // Same numeric id in two extensions is a DIFFERENT string — never cross-matched.
    let src = idx(&[
        ("sf", "strings", &[(1, "Search")]),
        ("sf", "dlstrings", &[(1, "Hello there.")]),
    ]);
    let tgt = idx(&[
        ("sf", "strings", &[(1, "Durchsuchen")]),
        ("sf", "dlstrings", &[(1, "Hallo.")]),
    ]);
    let aligned = align_indexes(&src, &tgt);
    let pairs: std::collections::HashSet<(String, String, String)> = aligned
        .iter()
        .map(|a| (a.ext.clone(), a.source.clone(), a.target.clone()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("strings".to_string(), "Search".to_string(), "Durchsuchen".to_string()),
            ("dlstrings".to_string(), "Hello there.".to_string(), "Hallo.".to_string()),
        ]
        .into_iter()
        .collect()
    );
}

#[test]
fn align_skips_plugins_missing_the_target_language() {
    let src = idx(&[("modA", "strings", &[(1, "Fire")]), ("modB", "strings", &[(1, "Ice")])]);
    let tgt = idx(&[("modA", "strings", &[(1, "Feuer")])]); // modB not localized
    let aligned = align_indexes(&src, &tgt);
    let bases: Vec<&str> = aligned.iter().map(|a| a.base.as_str()).collect();
    assert_eq!(bases, ["modA"]);
}

// ── TM building ──────────────────────────────────────────────────────────────

#[test]
fn build_tm_deduplicates_and_picks_majority_target() {
    let aligned = vec![
        ap("sf", "strings", 1, "Power", "Kraft"),
        ap("sf", "strings", 2, "Power", "Kraft"),
        ap("sf", "strings", 3, "Power", "Energie"), // minority
        ap("sf", "strings", 4, "Open", "Öffnen"),
    ];
    let tm: std::collections::HashMap<String, String> =
        build_tm_pairs(&aligned, false).into_iter().collect();
    assert_eq!(tm.get("Power").map(String::as_str), Some("Kraft")); // 2 vs 1
    assert_eq!(tm.get("Open").map(String::as_str), Some("Öffnen"));
    assert_eq!(tm.len(), 2);
}

#[test]
fn build_tm_drops_identity_by_default() {
    let aligned = vec![
        ap("sf", "strings", 1, "Search", "Durchsuchen"),
        ap("sf", "strings", 2, "Constellation", "Constellation"), // left in English
    ];
    let tm: std::collections::HashMap<String, String> =
        build_tm_pairs(&aligned, false).into_iter().collect();
    assert_eq!(tm.len(), 1);
    assert_eq!(tm.get("Search").map(String::as_str), Some("Durchsuchen"));

    let keep: std::collections::HashMap<String, String> =
        build_tm_pairs(&aligned, true).into_iter().collect();
    assert_eq!(keep.len(), 2);
    assert_eq!(keep.get("Constellation").map(String::as_str), Some("Constellation"));
}

// ── glossary source classification ───────────────────────────────────────────

#[test]
fn looks_like_identifier_cases() {
    assert!(looks_like_identifier("Human_Male_Hair_Cropped_Bang")); // snake_case id
    assert!(looks_like_identifier("meshes\\armor\\a.nif")); // path
    assert!(looks_like_identifier("textures/x.dds"));
    assert!(looks_like_identifier("script.pex")); // asset ext
    assert!(!looks_like_identifier("Med Pack")); // real term
    assert!(!looks_like_identifier("Constellation"));
}

#[test]
fn is_glossary_source_filters() {
    let ok = (4usize, 42usize);
    assert!(is_glossary_source("Med Pack", ok.0, ok.1));
    assert!(is_glossary_source("Search", ok.0, ok.1));
    assert!(!is_glossary_source("", ok.0, ok.1)); // empty
    assert!(!is_glossary_source(
        "This is a full descriptive sentence.",
        ok.0,
        ok.1
    )); // too long
    assert!(!is_glossary_source("Open the door quickly now please", ok.0, ok.1)); // too many words
    assert!(!is_glossary_source("Press [E] to continue:", ok.0, ok.1)); // ends with ':'
    assert!(!is_glossary_source("Human_Male_Hair", ok.0, ok.1)); // identifier
    assert!(is_glossary_source("12.7mm", ok.0, ok.1)); // caliber term kept
    assert!(!is_glossary_source("...", ok.0, ok.1)); // no letters
    assert!(!is_glossary_source("Line one\nLine two", ok.0, ok.1)); // multi-line
}

// ── glossary mining ──────────────────────────────────────────────────────────

#[test]
fn mine_glossary_drops_identifiers_sentences_and_identity() {
    let aligned = vec![
        ap("sf", "strings", 1, "Search", "Durchsuchen"),
        ap("sf", "strings", 2, "Med Pack", "Sanitätspaket"),
        ap("sf", "strings", 3, "Human_Male_Hair", "Human_Male_Hair"), // id + identity
        ap("sf", "strings", 4, "Constellation", "Constellation"), // identity
        ap("sf", "strings", 5, "Long descriptive line here.", "…"), // sentence
    ];
    let gloss = mine_glossary(&aligned, 4, 42, 0.5, false, None);
    let got: std::collections::HashMap<&str, &str> =
        gloss.iter().map(|c| (c.source.as_str(), c.target.as_str())).collect();
    assert_eq!(got.len(), 2);
    assert_eq!(got.get("Search"), Some(&"Durchsuchen"));
    assert_eq!(got.get("Med Pack"), Some(&"Sanitätspaket"));
}

#[test]
fn mine_glossary_include_identity() {
    let aligned = vec![ap("sf", "strings", 1, "Constellation", "Constellation")];
    assert!(mine_glossary(&aligned, 4, 42, 0.5, false, None).is_empty());
    let gloss = mine_glossary(&aligned, 4, 42, 0.5, true, None);
    assert_eq!(gloss.len(), 1);
    assert_eq!(gloss[0].source, "Constellation");
    assert_eq!(gloss[0].target, "Constellation");
}

#[test]
fn mine_glossary_consistency_threshold() {
    // 'Fire' → 'Feuer' x1, 'Schießen' x1 → 50% share; default keeps it, a
    // stricter threshold drops the ambiguous term.
    let aligned = vec![
        ap("sf", "strings", 1, "Fire", "Feuer"),
        ap("sf", "strings", 2, "Fire", "Schießen"),
    ];
    let loose = mine_glossary(&aligned, 4, 42, 0.5, false, None);
    assert_eq!(loose.iter().map(|c| c.source.as_str()).collect::<Vec<_>>(), ["Fire"]);
    assert!(mine_glossary(&aligned, 4, 42, 0.75, false, None).is_empty());
}

#[test]
fn mine_glossary_sorted_by_count_desc() {
    let aligned = vec![
        ap("sf", "strings", 1, "Rare", "Selten"),
        ap("sf", "strings", 2, "Common", "Häufig"),
        ap("sf", "strings", 3, "Common", "Häufig"),
    ];
    let gloss = mine_glossary(&aligned, 4, 42, 0.5, false, None);
    let sources: Vec<&str> = gloss.iter().map(|c| c.source.as_str()).collect();
    assert_eq!(sources, ["Common", "Rare"]); // count 2 before count 1
    assert_eq!(gloss[0].count, 2);
    assert!((gloss[0].consistency - 1.0).abs() < 1e-6);
}

#[test]
fn mine_glossary_reference_annotation() {
    let aligned = vec![ap("sf", "strings", 7, "Search", "Durchsuchen")];
    let mut refs = std::collections::HashMap::new();
    let mut pl = TextIndex::new();
    pl.insert(
        ("sf".to_string(), "strings".to_string()),
        [(7u32, "Szukaj".to_string())].into_iter().collect(),
    );
    let mut ru = TextIndex::new();
    ru.insert(
        ("sf".to_string(), "strings".to_string()),
        [(7u32, "Поиск".to_string())].into_iter().collect(),
    );
    refs.insert("pl".to_string(), pl);
    refs.insert("ru".to_string(), ru);
    let gloss = mine_glossary(&aligned, 4, 42, 0.5, false, Some(&refs));
    assert_eq!(gloss.len(), 1);
    assert_eq!(gloss[0].refs.get("pl").map(String::as_str), Some("Szukaj"));
    assert_eq!(gloss[0].refs.get("ru").map(String::as_str), Some("Поиск"));
}

#[test]
fn mine_glossary_reference_missing_id_is_omitted() {
    let aligned = vec![ap("sf", "strings", 7, "Search", "Durchsuchen")];
    let mut refs = std::collections::HashMap::new();
    let mut pl = TextIndex::new();
    pl.insert(
        ("sf".to_string(), "strings".to_string()),
        [(99u32, "Nieznane".to_string())].into_iter().collect(), // id 7 not present
    );
    refs.insert("pl".to_string(), pl);
    let gloss = mine_glossary(&aligned, 4, 42, 0.5, false, Some(&refs));
    assert_eq!(gloss.len(), 1);
    assert!(gloss[0].refs.is_empty());
}

// ── MineResult ───────────────────────────────────────────────────────────────

#[test]
fn mine_result_truthiness() {
    let empty = MineResult::default();
    assert!(empty.is_empty());
    let with_tm = MineResult {
        tm_pairs: vec![("a".into(), "b".into())],
        ..Default::default()
    };
    assert!(!with_tm.is_empty());
    let with_gloss = MineResult {
        glossary: vec![GlossaryCandidate {
            source: "a".into(),
            target: "b".into(),
            count: 1,
            consistency: 1.0,
            refs: Default::default(),
        }],
        ..Default::default()
    };
    assert!(!with_gloss.is_empty());
}

// ── full pipeline over a synthetic Data folder ───────────────────────────────

#[test]
fn mine_official_end_to_end_synthetic() {
    let tmp = tempfile::tempdir().unwrap();
    use std::io::Write as _;
    // Build starfield_en.strings and starfield_de.strings plus a strings file
    // for a mod that ships only English (must drop out of the alignment).
    let write_strings = |path: &std::path::Path, entries: &[(u32, &str)]| {
        let mut data: Vec<u8> = Vec::new();
        let mut dir: Vec<(u32, u32)> = Vec::new();
        let mut blob: Vec<u8> = Vec::new();
        for (id, text) in entries {
            dir.push((*id, blob.len() as u32));
            blob.extend_from_slice(text.as_bytes());
            blob.push(0);
        }
        data.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        data.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        for (id, rel) in dir {
            data.extend_from_slice(&id.to_le_bytes());
            data.extend_from_slice(&rel.to_le_bytes());
        }
        data.extend_from_slice(&blob);
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(&data).unwrap();
    };

    write_strings(
        &tmp.path().join("starfield_en.strings"),
        &[(1, "Search"), (2, "Med Pack"), (3, "Constellation")],
    );
    write_strings(
        &tmp.path().join("starfield_de.strings"),
        &[(1, "Durchsuchen"), (2, "Sanitätspaket"), (3, "Constellation")],
    );
    write_strings(&tmp.path().join("mymod_en.strings"), &[(1, "Fire")]);

    let result = bs_core::official_tm_miner::mine_official(
        tmp.path(),
        "en",
        "de",
        &[],
        None,
        true,
        true,
        4,
        42,
        0.5,
        false,
        None,
    );
    assert_eq!(result.aligned_pairs, 3);
    assert_eq!(result.plugin_count, 1);
    let tm: std::collections::HashMap<String, String> = result.tm_pairs.iter().cloned().collect();
    assert_eq!(tm.get("Search").map(String::as_str), Some("Durchsuchen"));
    // Constellation was left in English → identity dropped by default.
    assert!(!tm.contains_key("Constellation"));
    let gloss_sources: Vec<&str> = result.glossary.iter().map(|c| c.source.as_str()).collect();
    assert!(gloss_sources.contains(&"Search"));
    assert!(!gloss_sources.contains(&"Constellation"));
}
