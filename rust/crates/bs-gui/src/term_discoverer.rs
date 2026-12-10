//! Port of `gui/term_discoverer.py` — heuristic extraction of candidate
//! protected terms from loaded string pairs.
//!
//! Walk every source string and keep tokens that are Titlecase or ALL-CAPS and
//! appear **mid-sentence**. Boost a token when it appears unchanged in the
//! paired translation — the strongest signal that it is a proper noun the model
//! should leave alone. Filter out tokens already protected, stopwords, and
//! game-tag shapes (`<Alias=Player>`, `[PLYR]`, `%s`, `{0}`).

use std::collections::{HashMap, HashSet};

use serde::Serialize;

/// Word-like tokens: letters + optional internal hyphens/apostrophes.
fn token_regex() -> &'static fancy_regex::Regex {
    static RE: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::Regex::new(r"[A-Za-zЀ-ӿ][\w'\-]*[A-Za-zЀ-ӿ\w]|[A-Za-zЀ-ӿ]").unwrap()
    })
}

fn sentence_ends(word: &str) -> bool {
    matches!(
        word.trim_end(),
        w if w.ends_with('.') || w.ends_with('!') || w.ends_with('?') || w.ends_with('…')
    )
}

fn is_tag_shaped(token: &str) -> bool {
    let lower = token.to_lowercase();
    lower.starts_with('<') && lower.ends_with('>')
        || lower.starts_with("%s")
        || lower.starts_with("%d")
        || (lower.starts_with('{') && lower.ends_with('}'))
        || (lower.starts_with("[[") && lower.ends_with("]]"))
        || matches!(
            lower.as_str(),
            "[male]" | "[female]" | "[plyr]" | "[pter]"
        )
}

/// Very common words that appear capitalized purely due to sentence position or
/// UI convention — not proper nouns.
fn is_stopword(word: &str) -> bool {
    const STOPWORDS: &[&str] = &[
        "the", "a", "an", "and", "or", "but", "in", "on", "at", "to", "of", "for", "with", "by",
        "from", "as", "is", "was", "are", "were", "be", "been", "being", "have", "has", "had",
        "do", "does", "did", "will", "would", "shall", "should", "may", "might", "must", "can",
        "could", "that", "this", "these", "those", "it", "its", "you", "your", "he", "she",
        "they", "them", "their", "we", "our", "i", "me", "my", "not", "no", "yes", "all", "any",
        "each", "every", "some", "new", "old", "good", "bad", "more", "most", "other", "own",
        "same", "so", "than", "then", "there", "very", "just", "also", "only", "up", "out",
        "about", "after", "before", "here", "now", "when", "where", "who", "which", "what",
        "how", "if", "because", "while", "although", "though", "log", "note", "warning", "error",
        "info", "level", "type", "name", "item", "entry", "press", "hold", "select", "return",
        "back", "next", "save", "load",
        // Russian common words that appear in source strings
        "не", "на", "и", "в", "с", "к", "о", "по", "из", "за", "от", "до", "но", "как", "что",
        "это", "все", "для", "при", "без", "или", "уже", "так", "есть", "был", "нет", "да",
        "вы", "мы", "он", "она", "они",
    ];
    STOPWORDS.binary_search(&word).is_ok() || STOPWORDS.contains(&word)
}

#[derive(Debug, Clone, Serialize)]
pub struct CandidateTerm {
    pub term: String,
    pub category: String,
    /// total occurrences in source strings
    pub frequency: usize,
    /// times it appears unchanged in the paired translation
    pub cross_matches: usize,
    /// composite rank
    pub score: f32,
}

/// True when the token looks like a proper noun: Titlecase or ALL-CAPS, with at
/// least one ASCII letter (Cyrillic-only words do not survive into the target
/// script, so they are not candidates).
fn is_proper_candidate(token: &str) -> bool {
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_alphabetic() {
        return false;
    }
    if !token.chars().any(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let uppers = token.chars().filter(|c| c.is_uppercase()).count();
    let lowers = token.chars().filter(|c| c.is_lowercase()).count();
    if lowers > 0 && first.is_uppercase() {
        return true; // Titlecase
    }
    if uppers >= 2 && lowers == 0 {
        return true; // ALL-CAPS abbreviation (min 2, to skip "I", "A")
    }
    false
}

/// Tokens from `text` that are Titlecase or ALL-CAPS and appear mid-sentence
/// (not at position 0 or right after sentence-ending punctuation).
fn extract_mid_sentence_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut sentence_start = true;

    for word in text.split_whitespace() {
        let clean = word.trim_matches(|c: char| {
            "\"'«»()[]{}.,;:!?…-—–".contains(c)
        });
        if clean.is_empty() {
            sentence_start = sentence_ends(word);
            continue;
        }
        if !sentence_start {
            for m in token_regex().find_iter(clean).flatten() {
                let token = m.as_str();
                if is_proper_candidate(token) {
                    tokens.push(token.to_string());
                }
            }
        }
        sentence_start = sentence_ends(word);
    }
    tokens
}

/// Analyse `(original, translated)` pairs and return a ranked list of candidate
/// protected terms not already in `existing_terms`.
pub fn discover_terms(
    rows: &[(String, String)],
    existing_terms: Option<&HashSet<String>>,
    min_length: usize,
    max_candidates: usize,
) -> Vec<CandidateTerm> {
    let existing_lower: HashSet<String> = existing_terms
        .map(|set| set.iter().map(|t| t.to_lowercase()).collect())
        .unwrap_or_default();

    // token → (total occurrences, cross-match count)
    let mut freq: HashMap<String, (usize, usize)> = HashMap::new();

    for (original, translated) in rows {
        if original.is_empty() {
            continue;
        }
        let src_tokens = extract_mid_sentence_tokens(original);
        if src_tokens.is_empty() {
            continue;
        }
        let translated_lower = translated.to_lowercase();

        let mut seen_in_row: HashSet<String> = HashSet::new();
        for token in src_tokens {
            let lower = token.to_lowercase();
            if is_stopword(&lower) || existing_lower.contains(&lower) {
                continue;
            }
            if token.chars().count() < min_length || is_tag_shaped(&token) {
                continue;
            }
            let entry = freq.entry(token.clone()).or_insert((0, 0));
            entry.0 += 1;
            if !seen_in_row.contains(&token) && !translated.is_empty() && translated_lower.contains(&lower)
            {
                entry.1 += 1;
                seen_in_row.insert(token);
            }
        }
    }

    let mut candidates: Vec<CandidateTerm> = freq
        .into_iter()
        // require at least 2 occurrences OR at least 1 cross-match
        .filter(|(_, (total, cross))| *total >= 2 || *cross >= 1)
        .map(|(term, (total, cross))| CandidateTerm {
            score: cross as f32 * 3.0 + total as f32,
            term,
            category: "discovered".into(),
            frequency: total,
            cross_matches: cross,
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.term.cmp(&b.term))
    });
    candidates.truncate(max_candidates);
    candidates
}
