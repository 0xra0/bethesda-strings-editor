//! Port of `gui/advanced_search_dialog.py` — search engine for the Find &
//! Replace window (the UI lives in `app.rs`).
//!
//! Supports searching by ID, source, translation or all three, with literal or
//! regex matching, case sensitivity, whole-word, and a translated/pending
//! status filter. Regex errors return "no match" rather than panicking, the way
//! the Python dialog logs and skips.

use regex::RegexBuilder;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Column {
    Source,
    Translation,
    #[default]
    Both,
    All,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    Any,
    Translated,
    NotTranslated,
}

#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub text: String,
    pub id_text: String,
    pub column: Column,
    pub status: StatusFilter,
    pub is_regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            text: String::new(),
            id_text: String::new(),
            column: Column::Both,
            status: StatusFilter::Any,
            is_regex: false,
            case_sensitive: false,
            whole_word: false,
        }
    }
}

impl SearchQuery {
    fn pattern(&self) -> Option<String> {
        if self.text.is_empty() {
            return None;
        }
        let mut pattern = if self.is_regex {
            self.text.clone()
        } else {
            regex::escape(self.text.trim())
        };
        if self.whole_word {
            pattern = crate::trf!("\\b{pattern}\\b", pattern = pattern);
        }
        Some(pattern)
    }

    /// `None` when there is no pattern (the text column is unconstrained);
    /// `Some(None)` when a pattern was requested but does not compile — which
    /// must match nothing, the way the Python dialog logs and skips, and never
    /// degenerate into "match everything".
    fn build_matcher(&self) -> Option<Option<regex::Regex>> {
        let pattern = self.pattern()?;
        Some(
            RegexBuilder::new(&pattern)
                .case_insensitive(!self.case_sensitive)
                .build()
                .ok(),
        )
    }

    /// Parse the ID filter: `0x`-prefixed hex, decimal, or bare hex digits
    /// (the 8-hex form the table displays).
    ///
    /// Decimal is tried **first**, because `758` means seventy-five — the Python
    /// dialog only ever read `0x…` as hex and parsed everything else as decimal,
    /// so pasting a displayed `000002F6` silently matched nothing. Bare-hex is
    /// the port's addition for that case; `0x…` stays authoritative.
    /// `None` when no ID text was given (no filter);
    /// `Some(None)` when an ID was given but cannot be parsed (match nothing).
    pub fn id_filter(&self) -> Option<Option<u32>> {
        let text = self.id_text.trim();
        if text.is_empty() {
            return None;
        }
        let parsed = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
        {
            u32::from_str_radix(hex, 16).ok()
        } else if let Ok(value) = text.parse::<u32>() {
            Some(value)
        } else {
            u32::from_str_radix(text, 16).ok()
        };
        Some(parsed)
    }
}

/// One row as the search sees it: (string_id hex, source, translated, done).
pub struct SearchRow {
    pub id_hex: String,
    pub source: String,
    pub translation: String,
    pub translated: bool,
}

/// Return the indexes of rows matching the query.
pub fn perform_search(query: &SearchQuery, rows: &[SearchRow]) -> Vec<usize> {
    let id_filter = query.id_filter();
    if query.text.is_empty() && query.id_text.is_empty() && query.status == StatusFilter::Any {
        return Vec::new();
    }
    let matcher = query.build_matcher();

    rows.iter()
        .enumerate()
        .filter(|(_, row)| match query.status {
            StatusFilter::Any => true,
            StatusFilter::Translated => row.translated,
            StatusFilter::NotTranslated => !row.translated,
        })
        .filter(|(_, row)| match id_filter {
            None => true,
            Some(None) => false,
            Some(Some(id)) => u32::from_str_radix(&row.id_hex, 16) == Ok(id),
        })
        .filter(|(_, row)| match &matcher {
            // no text pattern: the column is unconstrained
            None => true,
            // the pattern did not compile: nothing matches
            Some(None) => false,
            Some(Some(re)) => {
                let source_match = re.is_match(&row.source);
                let translation_match = re.is_match(&row.translation);
                match query.column {
                    Column::Source => source_match,
                    Column::Translation => translation_match,
                    Column::Both => source_match || translation_match,
                    Column::All => source_match || translation_match || re.is_match(&row.id_hex),
                }
            }
        })
        .map(|(i, _)| i)
        .collect()
}

/// Replace in the translation column only, on the rows a search selected.
///
/// Rewrites the translation strings in place and returns
/// `(row index, replacements made)` for the rows that changed.
pub fn perform_replace(
    query: &SearchQuery,
    rows: &mut [(usize, String)], // (row index, current translation)
    replacement: &str,
) -> Vec<(usize, usize)> {
    let matcher = match query.build_matcher() {
        Some(Some(m)) => m,
        _ => return Vec::new(),
    };
    let mut changed = Vec::new();
    for (row_index, text) in rows.iter_mut() {
        if text.is_empty() {
            continue;
        }
        let mut count = 0usize;
        let new_text = matcher
            .replace_all(text.as_str(), |_: &regex::Captures| {
                count += 1;
                replacement.to_string()
            })
            .to_string();
        if count > 0 {
            *text = new_text;
            changed.push((*row_index, count));
        }
    }
    changed
}
