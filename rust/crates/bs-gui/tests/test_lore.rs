//! Tests for lore retrieval + prompt snippet formatting.

use bs_gui::lore::{extract_query_terms, strip_markup, LoreArticle, LoreDb, LoreRagManager};

fn article(title: &str, content: &str, source: &str) -> LoreArticle {
    LoreArticle {
        title: title.into(),
        content: content.into(),
        source: source.into(),
        tags: String::new(),
    }
}

fn db_with(entries: &[(&str, &str)]) -> LoreDb {
    let mut db = LoreDb::new(None);
    for (title, content) in entries {
        db.upsert(article(title, content, "test"));
    }
    db
}

#[test]
fn markup_is_stripped() {
    assert_eq!(strip_markup("<b>Bold</b> text"), "Bold text");
    assert_eq!(
        strip_markup("[[House Va'ruun|Va'ruun]] is a faction"),
        "Va'ruun is a faction"
    );
    assert_eq!(strip_markup("== History ==\nLong ago"), "History Long ago");
    assert_eq!(strip_markup("a   b"), "a b");
}

#[test]
fn search_finds_the_article() {
    let db = db_with(&[
        (
            "House Va'ruun",
            "The House Va'ruun is a religious faction devoted to the Great Serpent.",
        ),
        ("Akila City", "The capital of the Freestar Collective."),
    ]);
    let hits = db.search("Va'ruun", 3);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "House Va'ruun");
    // The excerpt comes from the *content*, like FTS5's snippet().
    assert!(
        hits[0].excerpt.contains("<b>"),
        "matched terms are bolded: {}",
        hits[0].excerpt
    );
}

#[test]
fn apostrophe_query_still_matches() {
    // FTS5 mis-parses "Va'ruun" as a quoted phrase; stripping the apostrophe is
    // what makes the lookup work at all.
    let db = db_with(&[("House Va'ruun", "A religious faction.")]);
    assert_eq!(db.search("Va'ruun", 3).len(), 1);
    assert_eq!(db.search("House Va ruun", 3).len(), 1);
}

#[test]
fn multi_term_query_falls_back_to_tokens() {
    let db = db_with(&[("Akila City", "Capital of the Freestar Collective.")]);
    // "Akila Council" as a phrase would match nothing; the token retry finds it.
    assert!(!db.search("Akila Council", 3).is_empty());
}

#[test]
fn upsert_replaces_by_title() {
    let mut db = LoreDb::new(None);
    db.upsert(article("Akila City", "old text", "test"));
    db.upsert(article("Akila City", "new text", "test"));
    assert_eq!(db.article_count(), 1);
    assert_eq!(db.get_article_content("Akila City"), Some("new text"));
}

#[test]
fn delete_by_source_and_all() {
    let mut db = LoreDb::new(None);
    db.upsert(article("A", "text a", "uesp"));
    db.upsert(article("B", "text b", "wiki"));
    assert_eq!(db.delete_by_source("uesp"), 1);
    assert_eq!(db.article_count(), 1);
    db.delete_all();
    assert_eq!(db.article_count(), 0);
}

#[test]
fn json_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lore.json");
    {
        let mut db = LoreDb::new(Some(path.clone()));
        db.upsert(article(
            "Akila City",
            "Capital of the Freestar Collective.",
            "wiki",
        ));
        db.save().unwrap();
    }
    let reloaded = LoreDb::new(Some(path));
    assert_eq!(reloaded.article_count(), 1);
    assert_eq!(reloaded.search("Freestar", 3).len(), 1);
}

#[test]
fn query_terms_prefer_proper_nouns() {
    let q =
        extract_query_terms("<Alias=Player> arrived at Akila City with the Freestar Collective.");
    assert!(q.contains("Akila City"), "{q}");
    assert!(!q.contains("Alias"), "game tags must be stripped: {q}");
}

#[test]
fn query_terms_strip_printf_and_tokens() {
    let q = extract_query_terms("%s deals [Attack] damage near House Va'ruun");
    assert!(!q.contains('%'), "{q}");
    assert!(!q.contains("Attack"), "{q}");
    assert!(q.contains("House Va'ruun"), "{q}");
}

#[test]
fn query_terms_fallback_to_text_prefix() {
    let q = extract_query_terms("the quick brown fox jumps over the lazy dog repeatedly");
    assert!(q.starts_with("the quick brown fox"), "{q}");
}

#[test]
fn snippet_formats_with_title_and_pipes() {
    let db = db_with(&[
        (
            "House Va'ruun",
            "A religious faction devoted to the Great Serpent and its prophets.",
        ),
        (
            "Akila City",
            "The capital of the Freestar Collective, on the planet Akila.",
        ),
    ]);
    let rag = LoreRagManager::new(db);
    let snippet = rag.get_snippet("The House Va'ruun and Akila City delegations met.");
    assert!(!snippet.is_empty());
    assert!(snippet.contains("[House Va'ruun]") || snippet.contains("[Akila City]"));
    assert!(
        !snippet.contains("<b>"),
        "bold markers must be stripped: {snippet}"
    );
}

#[test]
fn snippet_is_empty_when_nothing_matches() {
    let db = db_with(&[("Akila City", "Capital of the Freestar Collective.")]);
    let rag = LoreRagManager::new(db);
    assert_eq!(
        rag.get_snippet("An unrelated sentence about nothing at all"),
        ""
    );
}

#[test]
fn snippet_respects_the_character_budget() {
    let db = db_with(&[("Long Article", &format!("Nova {}.", "detail ".repeat(300)))]);
    let mut rag = LoreRagManager::new(db);
    rag.max_snippet_chars = 120;
    let snippet = rag.get_snippet("Nova appears here");
    assert!(
        snippet.chars().count() <= 130,
        "got {}",
        snippet.chars().count()
    );
}

#[test]
fn disabled_manager_is_silent() {
    let db = db_with(&[("Akila City", "Capital of the Freestar Collective.")]);
    let mut rag = LoreRagManager::new(db);
    rag.enabled = false;
    assert_eq!(rag.get_snippet("Akila City"), "");
}

#[test]
fn empty_source_is_silent() {
    let db = db_with(&[("Akila City", "Capital.")]);
    let rag = LoreRagManager::new(db);
    assert_eq!(rag.get_snippet("   "), "");
}

#[test]
fn search_never_recurses_when_nothing_matches() {
    // Regression: the token fallback called `search()` again with the *same*
    // query, so a miss recursed until the stack overflowed — which is what
    // killed the GUI the first time a lore DB was wired in.
    let db = LoreDb::new(None);
    assert!(db.search("квантовий двигун", 4).is_empty());
    assert!(db.search("a b c d e f g", 4).is_empty());
}

#[test]
fn phrase_pass_then_or_pass() {
    let mut db = LoreDb::new(None);
    db.upsert(article(
        "Двигун",
        "Квантовий двигун стрибка працює на гелії-3.",
        "test",
    ));
    db.upsert(article("Щити", "Щити витримують кілька влучань.", "test"));

    // both words in one article: found by the phrase pass
    let hits = db.search("квантовий двигун", 4);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(hits[0].title == "Двигун");
    assert!(hits[0].excerpt.contains("<b>"));

    // only one of the two words present: the OR pass still finds it
    let hits = db.search("квантовий щити", 4);
    assert!(!hits.is_empty(), "an OR match must still be found");
}
