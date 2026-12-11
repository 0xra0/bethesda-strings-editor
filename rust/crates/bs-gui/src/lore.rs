//! Port of `gui/lore_rag_manager.py` + the searchable half of
//! `bethesda_strings/lore_db.py` — lore context retrieved per source string and
//! formatted for injection into the translation **user turn** (not the system
//! prompt, so prompt caching stays stable).
//!
//! The Python original stores articles in SQLite FTS5. This port keeps the same
//! contract (`upsert` / `search` / `get_snippet`) over an in-memory inverted
//! index persisted as JSON, ranked with a BM25-shaped score: an external
//! database file would add a heavyweight dependency for a feature whose whole
//! output is a short text snippet.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Keep per-article storage bounded (mirrors `_MAX_CONTENT_CHARS`).
const MAX_CONTENT_CHARS: usize = 8_000;

/// One lore article.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreArticle {
    pub title: String,
    /// raw text (markup is stripped on insert)
    pub content: String,
    /// "uesp", "starfield-wiki", "manual", …
    pub source: String,
    /// comma-separated category labels
    #[serde(default)]
    pub tags: String,
}

/// A search hit, as the snippet formatter consumes it.
#[derive(Debug, Clone, PartialEq)]
pub struct LoreHit {
    pub title: String,
    /// excerpt with `<b>…</b>` around matched terms (stripped by the formatter)
    pub excerpt: String,
    pub score: f32,
}

/// Very light MediaWiki/HTML markup stripper for snippet quality.
pub fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        // [[link|text]] → keep "text"; [[text]] → keep "text"
        if chars[i] == '[' && i + 1 < chars.len() && chars[i + 1] == '[' {
            if let Some(close) = find_seq(&chars, i, "]]") {
                let inner: String = chars[i + 2..close].iter().collect();
                let kept = inner.rsplit('|').next().unwrap_or(&inner).to_string();
                out.push_str(&kept);
                i = close + 2;
                continue;
            }
        }
        // <tag> → drop
        if chars[i] == '<' {
            if let Some(close) = find_char(&chars, i, '>') {
                out.push(' ');
                i = close + 1;
                continue;
            }
        }
        // == heading == → drop the equals runs
        if chars[i] == '=' {
            let mut j = i;
            while j < chars.len() && chars[j] == '=' {
                j += 1;
            }
            if j - i >= 2 {
                // Find the closing run and skip *both* runs, so a heading
                // `== History ==` leaves only its text.
                if let Some(k) = (j..chars.len())
                    .find(|&k| chars[k] == '=' && (k + 1 >= chars.len() || chars[k + 1] == '='))
                {
                    // Keep the heading text between the two runs.
                    out.push(' ');
                    out.extend(chars[j..k].iter());
                    out.push(' ');
                    let mut after = k;
                    while after < chars.len() && chars[after] == '=' {
                        after += 1;
                    }
                    i = after;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    // Collapse runs of whitespace.
    let mut collapsed = String::with_capacity(out.len());
    let mut last_space = false;
    for ch in out.chars() {
        if ch.is_whitespace() {
            if !last_space {
                collapsed.push(' ');
            }
            last_space = true;
        } else {
            collapsed.push(ch);
            last_space = false;
        }
    }
    collapsed.trim().to_string()
}

fn find_char(chars: &[char], from: usize, target: char) -> Option<usize> {
    (from..chars.len()).find(|&j| chars[j] == target)
}

fn find_seq(chars: &[char], from: usize, seq: &str) -> Option<usize> {
    let needle: Vec<char> = seq.chars().collect();
    if needle.is_empty() {
        return None;
    }
    (from..chars.len().saturating_sub(needle.len() - 1))
        .find(|&j| j + needle.len() <= chars.len() && chars[j..j + needle.len()] == needle[..])
}

/// Tokenise for the inverted index: lowercase alphanumeric runs.
fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                current.push(lower);
            }
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// A lore index: articles plus an inverted token index.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LoreDb {
    articles: Vec<LoreArticle>,
    #[serde(skip)]
    index: HashMap<String, Vec<usize>>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl LoreDb {
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut db = Self {
            path: path.clone(),
            ..Self::default()
        };
        if let Some(p) = path {
            if p.exists() {
                db.load(&p);
            }
        }
        db
    }

    fn rebuild_index(&mut self) {
        self.index.clear();
        for (i, article) in self.articles.iter().enumerate() {
            let mut seen: Vec<String> = Vec::new();
            for token in tokenize(&format!("{} {}", article.title, article.content)) {
                if seen.contains(&token) {
                    continue;
                }
                seen.push(token.clone());
                self.index.entry(token).or_default().push(i);
            }
        }
    }

    fn load(&mut self, path: &Path) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(articles) = serde_json::from_str::<Vec<LoreArticle>>(&text) else {
            return;
        };
        self.articles = articles;
        self.rebuild_index();
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(&self.articles)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(path, json)
    }

    /// Insert or replace an article (matched by title).
    pub fn upsert(&mut self, article: LoreArticle) {
        let mut content = strip_markup(&article.content);
        if content.chars().count() > MAX_CONTENT_CHARS {
            content = content.chars().take(MAX_CONTENT_CHARS).collect();
        }
        let article = LoreArticle { content, ..article };
        match self.articles.iter_mut().find(|a| a.title == article.title) {
            Some(existing) => *existing = article,
            None => self.articles.push(article),
        }
        self.rebuild_index();
    }

    pub fn delete_by_source(&mut self, source: &str) -> usize {
        let before = self.articles.len();
        self.articles.retain(|a| a.source != source);
        self.rebuild_index();
        before - self.articles.len()
    }

    pub fn delete_all(&mut self) {
        self.articles.clear();
        self.index.clear();
    }

    pub fn article_count(&self) -> usize {
        self.articles.len()
    }

    pub fn sources(&self) -> Vec<(String, usize)> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for a in &self.articles {
            *counts.entry(a.source.clone()).or_default() += 1;
        }
        let mut out: Vec<(String, usize)> = counts.into_iter().collect();
        out.sort();
        out
    }

    pub fn list_articles(&self, limit: usize) -> Vec<&LoreArticle> {
        self.articles.iter().take(limit).collect()
    }

    pub fn get_article_content(&self, title: &str) -> Option<&str> {
        self.articles
            .iter()
            .find(|a| a.title == title)
            .map(|a| a.content.as_str())
    }

    /// BM25-shaped ranked search.
    ///
    /// Hits carry `<b>…</b>` around matched terms so the snippet formatter can
    /// strip them exactly as the Python version does.
    pub fn search(&self, query: &str, max_results: usize) -> Vec<LoreHit> {
        // FTS5 treats apostrophes as phrase delimiters, which mis-parses
        // "Va'ruun" — the original strips them, and so does this.
        let safe: String = query
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c.is_whitespace() || c == '-' {
                    c
                } else {
                    ' '
                }
            })
            .collect();
        let terms = tokenize(&safe);
        if terms.is_empty() {
            return Vec::new();
        }

        // Two passes, mirroring the SQLite implementation this ports: a **phrase**
        // query (every term must appear) and, only if that finds nothing, an
        // **OR** query over the individual terms.
        //
        // The fallback used to re-enter `search()` with `terms.join(" ")` — the
        // *same* query it had just run, so an empty result recursed forever and
        // the process died with a stack overflow the first time a lore DB was
        // present. It is one pass of logic now, and it can never re-enter.
        let mut per_term: Vec<&Vec<usize>> =
            terms.iter().filter_map(|t| self.index.get(t)).collect();
        let mut scores: HashMap<usize, f32> = HashMap::new();

        if per_term.len() == terms.len() && !per_term.is_empty() {
            // phrase pass: intersection of every term's document list
            per_term.sort_by_key(|docs| docs.len());
            let mut phrase: Vec<usize> = per_term[0].clone();
            for docs in &per_term[1..] {
                phrase.retain(|doc| docs.contains(doc));
            }
            for doc in phrase {
                *scores.entry(doc).or_insert(0.0) += terms.len() as f32;
            }
        }
        if scores.is_empty() {
            // OR pass: any term counts, which is what makes a two-word query
            // still find an article that only shares one of them
            for term in &terms {
                if let Some(docs) = self.index.get(term) {
                    for doc in docs {
                        *scores.entry(*doc).or_default() += 1.0;
                    }
                }
            }
        }

        let mut ranked: Vec<(usize, f32)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        ranked.truncate(max_results);

        ranked
            .into_iter()
            .map(|(doc, score)| {
                let article = &self.articles[doc];
                let excerpt = make_excerpt(&article.content, &terms, 28);
                LoreHit {
                    title: article.title.clone(),
                    excerpt,
                    score,
                }
            })
            .collect()
    }
}

/// Build a `snippet()`-style excerpt: ~`words` words around the first hit with
/// matched terms wrapped in `<b>`.
fn make_excerpt(content: &str, terms: &[String], words: usize) -> String {
    let tokens: Vec<&str> = content.split_whitespace().collect();
    if tokens.is_empty() {
        return String::new();
    }
    let hit = tokens.iter().position(|w| {
        let lower = w.to_lowercase();
        terms.iter().any(|t| lower.contains(t.as_str()))
    });
    let center = hit.unwrap_or(0);
    let half = words / 2;
    let start = center.saturating_sub(half);
    let end = (center + half).min(tokens.len());
    let mut excerpt = String::new();
    if start > 0 {
        excerpt.push('…');
    }
    for (i, token) in tokens[start..end].iter().enumerate() {
        if i > 0 {
            excerpt.push(' ');
        }
        let lower = token.to_lowercase();
        if terms.iter().any(|t| lower.contains(t.as_str())) {
            excerpt.push_str("<b>");
            excerpt.push_str(token);
            excerpt.push_str("</b>");
        } else {
            excerpt.push_str(token);
        }
    }
    if end < tokens.len() {
        excerpt.push('…');
    }
    excerpt
}

// ── RAG manager ───────────────────────────────────────────────────────────────

/// Capitalised multi-word phrase: "House Va'ruun", "Akila City".
fn proper_noun_phrases(text: &str) -> Vec<String> {
    let mut phrases: Vec<String> = Vec::new();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0usize;
    while i < words.len() {
        let word = words[i].trim_matches(|c: char| !c.is_alphanumeric() && c != '\'');
        let starts_upper = word
            .chars()
            .next()
            .map(|c| c.is_uppercase())
            .unwrap_or(false);
        if !starts_upper || word.chars().count() < 2 {
            i += 1;
            continue;
        }
        let mut phrase = word.to_string();
        let mut j = i + 1;
        while j < words.len() && j - i < 4 {
            let next = words[j].trim_matches(|c: char| !c.is_alphanumeric() && c != '\'');
            if next
                .chars()
                .next()
                .map(|c| c.is_uppercase())
                .unwrap_or(false)
            {
                phrase.push(' ');
                phrase.push_str(next);
                j += 1;
            } else {
                break;
            }
        }
        phrases.push(phrase);
        i = j;
    }
    phrases
}

/// Strip protected tokens, game tags, printf specs and binding tokens.
fn clean_for_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        // [[STRUCT_BREAK_x]] / [[TK_x]] / [[BTAG_x]]
        if chars[i] == '['
            && i + 1 < chars.len()
            && chars[i + 1] == '['
            && find_seq(&chars, i, "]]").is_some()
        {
            if let Some(close) = find_seq(&chars, i, "]]") {
                i = close + 2;
                continue;
            }
        }
        // <Alias=…> etc.
        if chars[i] == '<' {
            if let Some(close) = find_char(&chars, i, '>') {
                i = close + 1;
                out.push(' ');
                continue;
            }
        }
        // %s / %d / %1$s
        if chars[i] == '%' {
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].is_ascii_digit()
                    || "-+ #0".contains(chars[j])
                    || chars[j] == '.'
                    || chars[j] == '$')
            {
                j += 1;
            }
            if j < chars.len() && "sdfgexXoubcpn%".contains(chars[j]) {
                i = j + 1;
                out.push(' ');
                continue;
            }
        }
        // [Attack] binding token
        if chars[i] == '[' {
            if let Some(close) = find_char(&chars, i, ']') {
                let inner: String = chars[i + 1..close].iter().collect();
                if inner
                    .chars()
                    .next()
                    .map(|c| c.is_uppercase())
                    .unwrap_or(false)
                    && inner.chars().all(|c| c.is_alphanumeric() || c == '_')
                {
                    i = close + 1;
                    out.push(' ');
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.trim().to_string()
}

/// Return an FTS-style query string from the most prominent proper nouns.
pub fn extract_query_terms(text: &str) -> String {
    let clean = clean_for_query(text);
    let mut nouns = proper_noun_phrases(&clean);
    if !nouns.is_empty() {
        nouns.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
        nouns.dedup();
        nouns.truncate(6);
        return nouns.join(" ");
    }
    clean
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Queries the lore database and formats context snippets for AI prompts.
pub struct LoreRagManager {
    pub db: LoreDb,
    pub max_snippet_chars: usize,
    pub max_results: usize,
    pub enabled: bool,
}

impl LoreRagManager {
    pub fn new(db: LoreDb) -> Self {
        Self {
            db,
            max_snippet_chars: 480,
            max_results: 3,
            enabled: true,
        }
    }

    /// Return a formatted lore context string, or "" if nothing is relevant.
    pub fn get_snippet(&self, source_text: &str) -> String {
        if !self.enabled || source_text.trim().is_empty() {
            return String::new();
        }
        let query = extract_query_terms(source_text);
        if query.is_empty() {
            return String::new();
        }
        let results = self.db.search(&query, self.max_results);
        if results.is_empty() {
            return String::new();
        }

        let mut parts: Vec<String> = Vec::new();
        let mut chars_used = 0usize;
        for hit in &results {
            let excerpt = hit.excerpt.replace("<b>", "").replace("</b>", "");
            let mut snippet = format!("[{}] {}", hit.title, excerpt.trim());
            if chars_used + snippet.chars().count() > self.max_snippet_chars {
                let remaining = self.max_snippet_chars.saturating_sub(chars_used);
                if remaining < 40 {
                    break;
                }
                snippet = snippet.chars().take(remaining).collect::<String>();
                if let Some(pos) = snippet.rfind(' ') {
                    snippet.truncate(pos);
                }
                snippet.push('…');
            }
            chars_used += snippet.chars().count() + 3; // separator " | "
            parts.push(snippet);
        }
        parts.join(" | ")
    }
}
