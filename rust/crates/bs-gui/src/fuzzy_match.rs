//! Port of `gui/fuzzy_match.py` — Levenshtein distance, longest common
//! substring/prefix, word-level distance, and the `FuzzyIndex` candidate
//! pre-filter for `best_fuzzy_match`.

// ── constants (mirror TESVT_RegexUtils.pas / TESVT_Const.pas) ────────────────

pub const PROXY_BASE_RATIO: f32 = 0.05; // proxybaseRatio
pub const LD_WORD_THRESHOLD_MAX: usize = 10; // iLDWordSearchThresholdMax
pub const LD_MAX_BREAK: usize = 25; // iLDMaxBreak

/// Accepted score ceiling for a "match" (matches with score > this are ignored).
pub const SCORE_CEILING: f32 = 99.0;

// ── unicode helpers ──────────────────────────────────────────────────────────

/// Unicode control-character ranges (from IsUnicodeControleChar in Pascal).
fn is_unicode_control(ch: char) -> bool {
    let cp = ch as u32;
    matches!(cp, 0x200E | 0x200F)
        || (0x0000..=0x001F).contains(&cp)
        || (0x007F..=0x009F).contains(&cp)
        || (0x202A..=0x202E).contains(&cp)
        || (0x2060..=0x206F).contains(&cp)
}

/// Strip Unicode format/control characters.
pub fn remove_unicode_control_chars(s: &str) -> String {
    s.chars().filter(|c| !is_unicode_control(*c)).collect()
}

/// True if ch falls in an Arabic Unicode range.
pub fn is_arabic_letter(ch: char) -> bool {
    let cp = ch as u32;
    (0x0600..=0x06FF).contains(&cp)
        || (0x0750..=0x077F).contains(&cp)
        || (0xFB50..=0xFDFF).contains(&cp)
        || (0xFE70..=0xFEFF).contains(&cp)
}

// ── char-level algorithms ────────────────────────────────────────────────────

/// Classic Levenshtein edit distance (two-row DP).
pub fn levenshtein_distance(s: &str, t: &str) -> usize {
    let s: Vec<char> = s.chars().collect();
    let t: Vec<char> = t.chars().collect();
    let (n, m) = (s.len(), t.len());
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur: Vec<usize> = vec![0; m + 1];
    for i in 1..=n {
        cur[0] = i;
        for j in 1..=m {
            let cost = if s[i - 1] == t[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m]
}

/// Length of the longest common **substring** (contiguous).
pub fn longest_common_substring(s1: &str, s2: &str) -> usize {
    let a: Vec<char> = s1.chars().collect();
    let b: Vec<char> = s2.chars().collect();
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    let mut best = 0usize;
    for ai in a.iter() {
        for j in 0..b.len() {
            if *ai == b[j] {
                cur[j + 1] = prev[j] + 1;
                if cur[j + 1] > best {
                    best = cur[j + 1];
                }
            } else {
                cur[j + 1] = 0;
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    best
}

/// Length of the longest common prefix.
pub fn longest_common_prefix(s1: &str, s2: &str) -> usize {
    s1.chars()
        .zip(s2.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

// ── word-level algorithms ────────────────────────────────────────────────────

/// Stable 32-bit hash of a lowercased word (stands in for Python's `hash()`;
/// only equality matters for the distance, so any stable hash works).
fn word_hash(word: &str) -> u32 {
    // FNV-1a 32-bit on the lowercased word.
    let mut h: u32 = 0x811C_9DC5;
    for b in word.to_lowercase().as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Split `s` into words and return a list of their hash values.
pub fn tokenize(s: &str) -> Vec<u32> {
    s.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .map(word_hash)
        .collect()
}

/// Levenshtein distance on word-hash lists.
pub fn words_distance(words1: &[u32], words2: &[u32]) -> usize {
    let (n, m) = (words1.len(), words2.len());
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut cur: Vec<usize> = vec![0; m + 1];
    for i in 1..=n {
        cur[0] = i;
        for j in 1..=m {
            let cost = if words1[i - 1] == words2[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m]
}

// ── threshold helpers (ported from TESVT_RegexUtils.pas) ────────────────────

/// Max allowed word-level edit distance for a given source word count.
pub fn define_heuristic_threshold(word_count: usize) -> usize {
    if word_count == 0 {
        return 0;
    }
    if word_count == 1 {
        return 1;
    }
    ((word_count as f32 / 3.0).ceil() as usize + 1).min(LD_MAX_BREAK)
}

/// Compress small distances for long strings (adjustHeuristicResult).
pub fn adjust_heuristic_result(word_count: usize, ld: f32) -> f32 {
    if ld == 0.0 {
        return 0.0;
    }
    let tmp = word_count / 15;
    if ld <= tmp as f32 {
        0.55 + ld / 10.0
    } else {
        ld
    }
}

/// How many extra chars s2 may have over s1 (getSubTringThresholdInc).
pub fn substring_threshold_inc(length: usize) -> usize {
    match length {
        0..=3 => 0,
        4..=5 => 1,
        6..=8 => 2,
        9..=12 => 3,
        _ => 4,
    }
}

/// How many chars may be absent from the common run (getSubTringThresholdDec).
pub fn substring_threshold_dec(length: usize) -> usize {
    match length {
        0..=4 => 0,
        5..=6 => 1,
        7..=8 => 2,
        _ => 3,
    }
}

// ── string proxy (ported from GetStringProxy in TESVT_Const.pas) ─────────────

/// Return a 0-3 penalty for structural mismatches between source and
/// translation. Lower is better (0 = all three agree).
pub fn string_proxy(source: &str, translation: &str) -> usize {
    let mut penalty = 3usize;

    let src_has_upper = source.chars().any(char::is_uppercase);
    let src_has_lower = source.chars().any(char::is_lowercase);
    let tr_has_upper = translation.chars().any(char::is_uppercase);
    let tr_has_lower = translation.chars().any(char::is_lowercase);
    // Python's str.isupper(): at least one cased char and no lowercase.
    let src_is_upper = src_has_upper && !src_has_lower;
    let tr_is_upper = tr_has_upper && !tr_has_lower;
    if src_is_upper == tr_is_upper {
        penalty -= 1;
    }

    let has_digit_src = source.chars().any(|c| c.is_ascii_digit());
    let has_digit_tr = translation.chars().any(|c| c.is_ascii_digit());
    if has_digit_src == has_digit_tr {
        penalty -= 1;
    }

    let is_punct = |c: char| ".,!?;:-—–()[]{}\"'/\\".contains(c);
    let has_punc_src = source.chars().any(is_punct);
    let has_punc_tr = translation.chars().any(is_punct);
    if has_punc_src == has_punc_tr {
        penalty -= 1;
    }

    penalty
}

// ── main heuristic (ported from getWordsMatchHash) ───────────────────────────

/// True if `target` appears within `margin` positions of `start` in `words`.
fn word_near(words: &[u32], start: usize, margin: usize, target: u32) -> bool {
    let lo = start.saturating_sub(margin);
    let hi = (start + margin).min(words.len().saturating_sub(1));
    words[lo..=hi].contains(&target)
}

/// Compute a heuristic similarity score between `source` and `candidate`.
///
/// Returns None if the pair is too different to be useful. Returns 0.0–1.0 for
/// very close matches; higher values = worse match.
pub fn fuzzy_score(source: &str, candidate: &str, candidate_translation: &str) -> Option<f32> {
    let src_lower = source.to_lowercase();
    let cnd_lower = candidate.to_lowercase();

    // Fast-path: identical (same hash in Pascal)
    if src_lower == cnd_lower {
        let prx = if candidate_translation.is_empty() {
            0
        } else {
            string_proxy(source, candidate_translation)
        };
        return Some(0.01 + prx as f32 * PROXY_BASE_RATIO);
    }

    let src_words = tokenize(source);
    let cnd_words = tokenize(candidate);

    // Single-word path: use substring matching
    if src_words.len() == 1 && cnd_words.len() == 1 {
        return substring_score(source, candidate, candidate_translation);
    }

    // Multi-word path
    let threshold = define_heuristic_threshold(src_words.len());

    // Hard break: candidate has too many more words than source
    if cnd_words.len().saturating_sub(src_words.len()) > threshold {
        return None;
    }

    // Count words in source not found near their position in candidate
    let mut misses = 0usize;
    for (i, w) in src_words.iter().enumerate() {
        if !word_near(&cnd_words, i, threshold + 1, *w) {
            misses += 1;
            if misses >= threshold {
                return None;
            }
        }
    }

    let mut ld: f32 = SCORE_CEILING;
    if misses < LD_WORD_THRESHOLD_MAX.min(threshold + 1) {
        ld = words_distance(&src_words, &cnd_words) as f32;
    }

    if ld > threshold as f32 {
        return None;
    }

    ld = adjust_heuristic_result(src_words.len(), ld);

    if ld == 0.0 {
        ld = 0.5;
    }

    let prx = if candidate_translation.is_empty() {
        0
    } else {
        string_proxy(source, candidate_translation)
    };
    if ld < threshold as f32 + 1.0 {
        ld += prx as f32 * PROXY_BASE_RATIO;
    }

    if ld > threshold as f32 {
        return None;
    }

    Some(ld)
}

/// Score for single-word strings using substring overlap (getSubStringMatch).
pub fn substring_score(s1: &str, s2: &str, s2_translation: &str) -> Option<f32> {
    let l1 = s1.chars().count();
    let l2 = s2.chars().count();
    let s1l = s1.to_lowercase();
    let s2l = s2.to_lowercase();

    let lcs = if l1 < 8 {
        longest_common_prefix(&s1l, &s2l)
    } else {
        longest_common_substring(&s1l, &s2l)
    };

    let missing = l1.saturating_sub(lcs); // chars from s1 absent in common run
    let size_diff = l2.abs_diff(l1); // length difference

    if missing > substring_threshold_dec(l1) {
        return None;
    }
    if size_diff > substring_threshold_inc(l1) {
        return None;
    }

    let s_size = l1.max(l2) - lcs;
    let prx = if s2_translation.is_empty() {
        0
    } else {
        string_proxy(s1, s2_translation)
    };
    let base = if s_size == 0 { 0.1 } else { 0.55 };
    Some(s_size as f32 * 0.1 + base + prx as f32 * PROXY_BASE_RATIO)
}

// ── public convenience API ───────────────────────────────────────────────────

/// Ordered list of consecutive-digit runs in `s` (e.g. '28LY' → ['28']).
pub fn digit_runs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Return the best `(translation, score)` pair for `source` from `candidates`.
///
/// A digit guard rejects any candidate whose numeric runs differ from the
/// source's: a fuzzy match is textually close but semantically wrong when the
/// numbers disagree (e.g. reusing "28LY" for "30LY").
pub fn best_fuzzy_match<'a>(
    source: &str,
    candidates: impl IntoIterator<Item = (&'a str, &'a str)>,
    max_score: f32,
) -> Option<(&'a str, f32)> {
    let src_digits = digit_runs(source);
    let mut best_score: f32 = max_score + 1.0;
    let mut best_translation: Option<&'a str> = None;

    for (cnd_src, cnd_tr) in candidates {
        if digit_runs(cnd_src) != src_digits {
            continue;
        }
        if let Some(score) = fuzzy_score(source, cnd_src, cnd_tr) {
            if score < best_score {
                best_score = score;
                best_translation = Some(cnd_tr);
            }
        }
    }

    best_translation.map(|t| (t, best_score))
}

/// Candidate pre-filter for [`best_fuzzy_match`] over a large pool.
///
/// The filter is **sound** — it only drops candidates `fuzzy_score` would have
/// rejected anyway:
/// * multi-word sources must match at least `n - threshold + 1` source
///   positions, so the query-side multiplicity of shared words bounds reach;
/// * single-word sources take the substring path, which can match without
///   sharing a word — so they are also indexed by length.
///   Sources that tokenise to no words at all are kept in their own bucket.
pub struct FuzzyIndex {
    by_word: HashMap<u32, Vec<String>>,
    single_by_len: HashMap<usize, Vec<String>>,
    tokenless: Vec<String>,
    /// source → (insertion ordinal, word count)
    meta: HashMap<String, (usize, usize)>,
}

use std::collections::HashMap;

impl Default for FuzzyIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl FuzzyIndex {
    pub fn new() -> Self {
        Self {
            by_word: HashMap::new(),
            single_by_len: HashMap::new(),
            tokenless: Vec::new(),
            meta: HashMap::new(),
        }
    }

    /// Index one candidate source string.
    pub fn add(&mut self, source: &str) {
        if self.meta.contains_key(source) {
            return;
        }
        let words = tokenize(source);
        self.meta
            .insert(source.to_string(), (self.meta.len(), words.len()));
        if words.is_empty() {
            self.tokenless.push(source.to_string());
            return;
        }
        // A single-word source is reachable both ways: by word and by length.
        if words.len() == 1 {
            self.single_by_len
                .entry(source.chars().count())
                .or_default()
                .push(source.to_string());
        }
        let mut unique = words.clone();
        unique.sort_unstable();
        unique.dedup();
        for w in unique {
            self.by_word.entry(w).or_default().push(source.to_string());
        }
    }

    /// Every indexed source that could possibly score against `source`.
    ///
    /// Returned in insertion order, so scoring this list picks exactly the
    /// same winner a full scan would — including among equal-scoring candidates.
    pub fn candidates(&self, source: &str) -> Vec<&str> {
        let words = tokenize(source);
        if words.is_empty() {
            return self.tokenless.iter().map(String::as_str).collect();
        }

        let n = words.len();
        let threshold = define_heuristic_threshold(n);
        let required = n.saturating_sub(threshold) + 1; // positions that must match
        let max_words = n + threshold; // fuzzy_score's outright length break

        let mut multiplicity: HashMap<u32, usize> = HashMap::new();
        for w in &words {
            *multiplicity.entry(*w).or_insert(0) += 1;
        }

        // Upper bound, per candidate, on how many source positions could match.
        let mut reach: HashMap<&str, usize> = HashMap::new();
        for (w, mult) in &multiplicity {
            if let Some(cands) = self.by_word.get(w) {
                for cand in cands {
                    *reach.entry(cand.as_str()).or_insert(0) += mult;
                }
            }
        }

        let mut out: std::collections::HashSet<&str> = reach
            .iter()
            .filter(|(cand, bound)| {
                **bound >= required
                    && self
                        .meta
                        .get::<str>(cand)
                        .map(|m| m.1)
                        .unwrap_or(0)
                        <= max_words
            })
            .map(|(cand, _)| *cand)
            .collect();

        if n == 1 {
            // The substring path can match without sharing a word at all, so
            // the bound above does not apply — fall back to its length window.
            let len = source.chars().count();
            let span = substring_threshold_inc(len);
            for l in len.saturating_sub(span)..=(len + span) {
                if let Some(bucket) = self.single_by_len.get(&l) {
                    for cand in bucket {
                        out.insert(cand.as_str());
                    }
                }
            }
        }

        let mut result: Vec<(usize, &str)> = out
            .into_iter()
            .map(|cand| (self.meta.get(cand).map(|m| m.0).unwrap_or(usize::MAX), cand))
            .collect();
        result.sort_unstable();
        result.into_iter().map(|(_, cand)| cand).collect()
    }

    pub fn len(&self) -> usize {
        self.meta.len()
    }

    pub fn is_empty(&self) -> bool {
        self.meta.is_empty()
    }
}
