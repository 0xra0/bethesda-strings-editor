//! Port of `gui/term_protector.py` — Term Protector v3: position-aware term
//! protection with overlap resolution, combined regex patterns, deterministic
//! `[[TK_{md5[:6]}_{n}]]` tokens, mangled-token repair and template-anchored
//! restoration.

use fancy_regex::Regex;
use md5::{Digest, Md5};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use crate::poison;

/// Categories that represent game-world proper nouns and lore terms. By
/// default these are NOT protected — the AI is expected to translate them.
pub const SOFT_CATEGORIES: [&str; 15] = [
    "faction",
    "company",
    "ship",
    "character",
    "location",
    "creature",
    "resource",
    "system",
    "ui",
    "game_term",
    "company_prefix",
    "company_full",
    "location_suffix",
    "lore",
    "star_system_name",
];

/// A protected term that should not be translated.
#[derive(Debug, Clone)]
pub struct ProtectedTerm {
    pub term: String,
    pub category: String,
    pub case_sensitive: bool,
    /// enforce word boundaries around the term
    pub word_boundary: bool,
}

/// A single match of a protected term in text.
#[derive(Debug, Clone)]
pub struct TermMatch {
    pub start: usize,
    pub end: usize,
    pub original_text: String,
    pub token: String,
    pub category: String,
}

/// Structural patterns that must ALWAYS be protected.
const STRUCTURAL_PATTERNS: &[(&str, &str)] = &[
    // Single-word ASCII bracket tokens (game codes like [Attack]); Cyrillic
    // content and bracket spans containing spaces are left unprotected.
    (r"\[[^\]\sЀ-ӿ]+\]", "bracket_id"),
    (r"\b[0-9A-Fa-f]{8}\b", "form_id"),
    (r"\{[^}]*\}", "brace_var"),
    (r"%[-+0#]*\d*(?:\.\d+)?[sdfoxXciuFeEgGp%]", "printf_var"),
    (r"</?[a-zA-Z][^>]*/?>", "xml_tag"),
    (r"</?alias[^>]*>", "alias_tag"),
    (
        r"<(?:Alias|Token|TokenAlias|Global|CurrentName|relat|basename|repetitions)[^>]*>",
        "bethesda_placeholder",
    ),
    (r"<mag>", "mag_tag"),
    (r"<dur>", "dur_tag"),
    (r"<\d+\.[A-Za-z]+>", "numeric_placeholder"),
    (r"\\n", "newline"),
    (r"\\t", "tab"),
    (r#"\\"#, "escaped_quote"),
    (
        r"(?<=[\s>])([A-Za-zА-Яа-яЄєІіЇїҐґ]{1,5})/([A-Za-zА-Яа-яЄєІіЇїҐґ]{1,5})(?=[\s<])",
        "unit_abbrev",
    ),
    (r"/([A-Za-zА-Яа-яЄєІіЇїҐґ])\b", "slash_unit"),
    (
        r"\b(?=[A-Za-z]*\d)[A-Z][a-z]?(?:\d*[A-Z][a-z]?)*\d*\b",
        "chemical_formula",
    ),
    (
        r#"\b[A-Za-z][A-Za-z0-9]*(?:_[A-Za-z0-9*]*)+(?=\s|$|"|<|\[)"#,
        "asset_id",
    ),
    // Deliberately-obfuscated in-game codes / encrypted-note text: a run of
    // ASCII alphanumerics + code symbols holding at least one letter AND at
    // least one *qualifying* char (a digit or a strong symbol $ # @). Weak
    // symbols ^ ! ' ~ never qualify on their own, so don't/Hello!/$500 stay.
    (
        r"(?<![A-Za-z0-9$#@^!'~])(?=[A-Za-z0-9$#@^!'~]*[A-Za-z])(?=[A-Za-z0-9$#@^!'~]*[0-9$#@])[A-Za-z0-9$#@^!'~]{3,}(?![A-Za-z0-9$#@^!'~])",
        "obf_code",
    ),
    (r"\b[B-DF-HJ-NP-TV-Z]{3,}\b", "obf_acronym"),
    // Planet/system designation: ONE capitalised Cyrillic word, a well-formed
    // Roman numeral, and an optional single-letter body suffix. The unbounded
    // predecessor swallowed verbs and «CD-плеер» — see the Python docstring.
    (
        r"\b[А-ЯЁЄІЇҐ][а-яёєіїґ]+(?:[-–—][А-ЯЁЄІЇҐ][а-яёєіїґ]+)*\s+(?=[IVX])X{0,3}(?:IX|IV|V?I{0,3})(?:[-–—][a-z])?(?![A-Za-z])",
        "star_system_name",
    ),
];

/// Contextual patterns for auto-detecting proper nouns.
const CONTEXT_PATTERNS: &[(&str, &str)] = &[
    (
        r"\b([A-Z][a-zA-Z]*)(?= (?:Employee|Worker|Staff|Dialogue|Corp|Inc|Ltd|LLC|Company))",
        "company_prefix",
    ),
    (
        r"\b([A-Z][a-zA-Z]*(?: [A-Z][a-zA-Z]*)*) (?:Industries|Technologies|Corporation)\b",
        "company_full",
    ),
    (
        r"\b([A-Z][a-zA-Z]*(?: [A-Z][a-zA-Z]*)*) (?:City|Station|Port|Yard|Depot|Outpost)\b",
        "location_suffix",
    ),
];

/// Default protected terms (Starfield-specific).
const DEFAULT_PROTECTED_TERMS: &[(&str, &str)] = &[
    ("United Colonies", "faction"),
    ("Freestar Collective", "faction"),
    ("House Va'ruun", "faction"),
    ("Freestar Rangers", "faction"),
    ("UC Vanguard", "faction"),
    ("UC SysDef", "faction"),
    ("UC Security", "faction"),
    ("Ecliptic", "faction"),
    ("Constellation", "faction"),
    ("SysDef", "faction"),
    ("UC", "faction"),
    ("Ryujin Industries", "company"),
    ("Hopetech", "company"),
    ("Stroud-Eklund", "company"),
    ("GalBank", "company"),
    ("Taiyo", "company"),
    ("Terrabrew", "company"),
    ("Chunks", "company"),
    ("Deimos", "company"),
    ("Masako", "company"),
    ("Generdyne", "company"),
    ("New Atlantis", "location"),
    ("Akila City", "location"),
    ("Cydonia", "location"),
    ("The Lodge", "location"),
    ("The Key", "location"),
    ("The Well", "location"),
    ("Neon", "location"),
    ("Jemison", "location"),
    ("Vectera", "location"),
    ("Porrima", "location"),
    ("Andraphon", "location"),
    ("Paradiso", "location"),
    ("Gagarin", "location"),
    ("Mars", "location"),
    ("Earth", "location"),
    ("Procyon", "location"),
    ("Narion", "location"),
    ("Charybdis", "location"),
    ("ComSpike", "company"),
    ("Sarah Morgan", "character"),
    ("Sam Coe", "character"),
    ("Walter Stroud", "character"),
    ("Barrett", "character"),
    ("Andreja", "character"),
    ("Vladimir", "character"),
    ("Noel", "character"),
    ("Delgado", "character"),
    ("Imogene", "character"),
    ("Cora", "character"),
    ("Heller", "character"),
    ("Akechi", "character"),
    ("Starborn Guardian", "ship"),
    ("Frontier", "ship"),
    ("Razorleaf", "ship"),
    ("Aurora", "ship"),
    ("New Game Plus", "system"),
    ("Unity", "system"),
    ("Terrormorph", "creature"),
    ("Terrormorphs", "creature"),
    ("Ashta", "creature"),
    ("Helium-3", "resource"),
    ("Aluminum", "resource"),
    ("Titanium", "resource"),
    ("Tungsten", "resource"),
    ("Cobalt", "resource"),
    ("Zirconium", "resource"),
    ("Neodymium", "resource"),
    ("Europium", "resource"),
    ("Ruthenium", "resource"),
    ("Yttrium", "resource"),
    ("Beryllium", "resource"),
    ("Vanadium", "resource"),
    ("Rhodium", "resource"),
    ("Iridium", "resource"),
    ("Palladium", "resource"),
    ("Osmium", "resource"),
    ("HUD", "ui"),
    ("GPS", "ui"),
    ("NPC", "ui"),
    ("CEO", "ui"),
    ("LTD", "ui"),
    ("VIP", "ui"),
    ("VFX", "ui"),
    ("SFX", "ui"),
    ("FX", "ui"),
];

fn never_protect() -> &'static HashSet<&'static str> {
    static SET: std::sync::OnceLock<HashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        [
            "a", "an", "the", "and", "or", "but", "not", "no", "so", "yet", "for", "of", "in",
            "on", "at", "to", "by", "from", "with", "about", "i", "me", "my", "you", "your", "he",
            "him", "his", "she", "her", "it", "its", "we", "us", "our", "they", "them", "their",
            "is", "am", "are", "was", "were", "be", "been", "being", "have", "has", "had", "do",
            "does", "did", "will", "would", "shall", "should", "may", "might", "must", "can",
            "could", "this", "that", "these", "those", "what", "which", "who", "whom", "if",
            "then", "than", "too", "very", "just", "also", "even", "only", "still", "already",
            "always", "never", "often", "now", "here", "there", "when", "where", "why", "how",
            "all", "each", "every", "both", "few", "more", "most", "other", "some", "such", "any",
            "same", "well", "back", "again", "up", "down", "out", "off", "over", "under", "into",
            "through", "new", "old", "big", "small", "good", "bad", "right", "left", "first",
            "last", "next", "final", "main", "key", "one", "two", "get", "got", "go", "went",
            "come", "came", "make", "made", "take", "took", "give", "gave", "know", "knew",
            "think", "thought", "say", "said", "see", "saw", "look", "looked", "want", "wanted",
            "use", "used", "try", "tried", "find", "found", "tell", "told", "ask", "asked", "work",
            "worked", "call", "called", "need", "needed", "like", "help",
        ]
        .into_iter()
        .collect()
    })
}

fn md5_hex6(s: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(s.as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()[..6]
        .to_string()
}

fn make_token(term_text: &str, occurrence: usize) -> String {
    // Deterministic token: [[TK_{md5[:6]}_{occurrence}]] — the same term
    // always produces the same token prefix across retries.
    format!("[[TK_{}_{occurrence}]]", md5_hex6(term_text))
}

/// Position-aware term protection with overlap resolution.
pub struct TermProtector {
    pub protected_terms: HashMap<String, ProtectedTerm>,
    /// lowercase term -> category (case-insensitive terms)
    ci_term_map: HashMap<String, String>,
    structural_patterns: Vec<(Regex, String)>,
    context_patterns: Vec<(Regex, String)>,
    dirty: Mutex<bool>,
    compiled: Mutex<Option<Compiled>>,
}

struct Compiled {
    regex_cs: Option<Regex>,
    regex_ci: Option<Regex>,
    /// fingerprint of the term set last compiled
    term_key: HashSet<(String, bool, bool)>,
}

impl Default for TermProtector {
    fn default() -> Self {
        Self::new(None, None, None)
    }
}

impl TermProtector {
    pub fn new(
        protected_terms: Option<Vec<ProtectedTerm>>,
        structural_patterns: Option<&[(&str, &str)]>,
        context_patterns: Option<&[(&str, &str)]>,
    ) -> Self {
        let mut structural = Vec::new();
        for (pattern, category) in structural_patterns.unwrap_or(STRUCTURAL_PATTERNS) {
            if let Ok(re_) = Regex::new(pattern) {
                structural.push((re_, category.to_string()));
            }
        }
        let mut context = Vec::new();
        for (pattern, category) in context_patterns.unwrap_or(CONTEXT_PATTERNS) {
            if let Ok(re_) = Regex::new(pattern) {
                context.push((re_, category.to_string()));
            }
        }
        let mut this = Self {
            protected_terms: HashMap::new(),
            ci_term_map: HashMap::new(),
            structural_patterns: structural,
            context_patterns: context,
            dirty: Mutex::new(true),
            compiled: Mutex::new(None),
        };
        for (term, category) in DEFAULT_PROTECTED_TERMS {
            this.add_term(term, category, true);
        }
        if let Some(terms) = protected_terms {
            for t in terms {
                this.add_protected_term(t);
            }
        }
        this
    }

    pub fn add_term(&mut self, term: &str, category: &str, case_sensitive: bool) {
        if never_protect().contains(&term.to_lowercase().as_str()) {
            return;
        }
        self.protected_terms.insert(
            term.to_string(),
            ProtectedTerm {
                term: term.to_string(),
                category: category.to_string(),
                case_sensitive,
                word_boundary: true,
            },
        );
        if !case_sensitive {
            self.ci_term_map
                .insert(term.to_lowercase(), category.to_string());
        }
        if let Ok(mut d) = self.dirty.lock() {
            *d = true;
        }
    }

    pub fn add_protected_term(&mut self, pt: ProtectedTerm) {
        if never_protect().contains(&pt.term.to_lowercase().as_str()) {
            return;
        }
        if !pt.case_sensitive {
            self.ci_term_map
                .insert(pt.term.to_lowercase(), pt.category.clone());
        }
        self.protected_terms.insert(pt.term.clone(), pt);
        if let Ok(mut d) = self.dirty.lock() {
            *d = true;
        }
    }

    pub fn remove_term(&mut self, term: &str) {
        if let Some(pt) = self.protected_terms.remove(term) {
            if !pt.case_sensitive {
                self.ci_term_map.remove(&term.to_lowercase());
            }
        }
        if let Ok(mut d) = self.dirty.lock() {
            *d = true;
        }
    }

    /// Load a user terms file: `Term,Category` per line; `#` comments.
    pub fn load_custom_terms(&mut self, file_path: &Path) -> usize {
        let Ok(text) = std::fs::read_to_string(file_path) else {
            return 0;
        };
        let mut count = 0usize;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((term, category)) = line.split_once(',') {
                self.add_term(term.trim(), category.trim(), true);
                count += 1;
            }
        }
        count
    }

    /// Load a plain game-terms file (one term per line, case-insensitive).
    pub fn load_game_terms(&mut self, file_path: &Path) -> usize {
        let Ok(text) = std::fs::read_to_string(file_path) else {
            return 0;
        };
        let mut count = 0usize;
        for line in text.lines() {
            let term = line.trim();
            if !term.is_empty() && !term.starts_with('#') && term.chars().count() >= 3 {
                self.add_term(term, "game_term", false);
                count += 1;
            }
        }
        count
    }

    fn recompile_if_needed(&self) {
        let mut dirty = poison::lock(&self.dirty);
        if !*dirty {
            return;
        }
        // Content-hash check: skip compilation if the term set is unchanged.
        let current_key: HashSet<(String, bool, bool)> = self
            .protected_terms
            .values()
            .map(|pt| (pt.term.clone(), pt.case_sensitive, pt.word_boundary))
            .collect();

        let mut compiled = poison::lock(&self.compiled);
        if let Some(existing) = &*compiled {
            if existing.term_key == current_key {
                *dirty = false;
                return;
            }
        }

        // Length-descending sort — longest-first alternation so the regex
        // engine commits to the longest match ("UC Vanguard" before "UC").
        let mut sorted: Vec<&ProtectedTerm> = self.protected_terms.values().collect();
        sorted.sort_by_key(|pt| std::cmp::Reverse(pt.term.chars().count()));

        let mut cs_terms: Vec<String> = Vec::new();
        let mut ci_terms: Vec<String> = Vec::new();
        for pt in sorted {
            let mut pattern = regex::escape(&pt.term);
            if pt.word_boundary {
                pattern = crate::trf!(r"\b{pattern}\b", pattern = pattern);
            }
            if pt.case_sensitive {
                cs_terms.push(pattern);
            } else {
                ci_terms.push(pattern);
            }
        }

        let regex_cs = if cs_terms.is_empty() {
            None
        } else {
            Regex::new(&cs_terms.join("|")).ok()
        };
        let regex_ci = if ci_terms.is_empty() {
            None
        } else {
            Regex::new(&format!("(?i){}", ci_terms.join("|"))).ok()
        };

        *compiled = Some(Compiled {
            regex_cs,
            regex_ci,
            term_key: current_key,
        });
        *dirty = false;
    }

    fn find_spans(
        &self,
        text: &str,
        exclude: &HashSet<String>,
        regex_cs: Option<&Regex>,
        regex_ci: Option<&Regex>,
    ) -> Vec<(usize, usize, String, String)> {
        let mut spans: Vec<(usize, usize, String, String)> = Vec::new();

        // 1. Structural patterns
        for (pattern, category) in &self.structural_patterns {
            if exclude.contains(category) {
                continue;
            }
            for m in find_all(pattern, text) {
                spans.push(m);
            }
        }

        // 2. Context patterns
        for (pattern, category) in &self.context_patterns {
            if exclude.contains(category) {
                continue;
            }
            for m in find_all(pattern, text) {
                spans.push(m);
            }
        }

        // 3. CS terms
        if let Some(re_) = regex_cs {
            for (start, end, term_text) in find_all_spans(re_, text) {
                let category = self
                    .protected_terms
                    .get(&term_text)
                    .map(|pt| pt.category.clone())
                    .unwrap_or_else(|| "protected".to_string());
                if !exclude.contains(&category) {
                    spans.push((start, end, term_text, category));
                }
            }
        }

        // 4. CI terms
        if let Some(re_) = regex_ci {
            for (start, end, term_text) in find_all_spans(re_, text) {
                let category = self
                    .ci_term_map
                    .get(&term_text.to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| "protected".to_string());
                if !exclude.contains(&category) {
                    spans.push((start, end, term_text, category));
                }
            }
        }

        spans
    }

    /// Replace protected terms with unique placeholder tokens.
    ///
    /// Returns `(protected_text, token_map)`.
    pub fn protect_text(
        &mut self,
        text: &str,
        exclude_categories: Option<&[&str]>,
    ) -> (String, HashMap<String, String>) {
        if text.is_empty() {
            return (text.to_string(), HashMap::new());
        }

        self.recompile_if_needed();
        let compiled = poison::lock(&self.compiled);
        let (regex_cs, regex_ci) = match &*compiled {
            Some(c) => (c.regex_cs.as_ref(), c.regex_ci.as_ref()),
            None => (None, None),
        };

        let exclude: HashSet<String> = exclude_categories
            .map(|cats| cats.iter().map(|c| c.to_string()).collect())
            .unwrap_or_default();

        let spans = self.find_spans(text, &exclude, regex_cs, regex_ci);

        // Assign deterministic tokens keyed on the term text + occurrence index.
        let mut occurrence_counter: HashMap<String, usize> = HashMap::new();
        let mut matches: Vec<TermMatch> = Vec::new();
        for (start, end, original, category) in spans {
            let h = md5_hex6(&original);
            let n = occurrence_counter.entry(h).or_insert(0);
            let token = make_token(&original, *n);
            *n += 1;
            matches.push(TermMatch {
                start,
                end,
                original_text: original,
                token,
                category,
            });
        }

        // Resolve overlaps: sort by start, longest first; keep non-overlapping.
        matches.sort_by(|a, b| {
            a.start
                .cmp(&b.start)
                .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
        });
        let mut resolved: Vec<TermMatch> = Vec::new();
        let mut last_end: isize = -1;
        for m in matches {
            if m.start as isize >= last_end {
                last_end = m.end as isize;
                resolved.push(m);
            }
        }

        // Replace right-to-left so earlier byte offsets stay valid.
        let mut result = text.to_string();
        let mut token_map: HashMap<String, String> = HashMap::new();
        for m in resolved.iter().rev() {
            result = format!("{}{}{}", &result[..m.start], m.token, &result[m.end..]);
            token_map.insert(m.token.clone(), m.original_text.clone());
        }

        (result, token_map)
    }

    /// Restore tokens to their original text using `protected_text` as a
    /// structural template. Handles mangled tokens, reordering and clumping.
    pub fn restore_text(
        &self,
        text: &str,
        token_map: &HashMap<String, String>,
        protected_text: &str,
    ) -> String {
        if token_map.is_empty() && protected_text.is_empty() {
            return text.to_string();
        }

        // 1. Normalize mangled tokens back to standard format.
        let normalized = self.normalize_tokens(text, token_map);

        let mut all_token_ids: Vec<&String> = token_map.keys().collect();
        all_token_ids.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));

        // Simple iterative replacement when no template is provided.
        if protected_text.is_empty() {
            let replaced = iterative_replace(&normalized, &all_token_ids, token_map);
            return scrub_residual_tokens(&replaced, token_map);
        }

        // 2. Template tokenization: markers (tokens and newlines) vs content slots.
        let marker_re = build_marker_regex(&all_token_ids);
        let template_parts = split_into_parts(protected_text, &marker_re);
        let translated_markers = collect_markers(&normalized, &marker_re);

        // If the model dropped ALL tokens, skip the template approach entirely.
        let token_markers_found = translated_markers.keys().any(|mk| !mk.starts_with('\n'));
        if !all_token_ids.is_empty() && !token_markers_found {
            let replaced = iterative_replace(&normalized, &all_token_ids, token_map);
            return scrub_residual_tokens(&replaced, token_map);
        }

        // 3. Content extraction and layout restoration.
        let mut used: HashSet<usize> = HashSet::new();
        for positions in translated_markers.values() {
            for (start, end) in positions {
                for j in *start..*end {
                    used.insert(j);
                }
            }
        }

        let chars: Vec<char> = normalized.chars().collect();
        let get_anchor_pos = |current_idx: usize, direction: isize| -> usize {
            let mut curr = current_idx as isize + direction;
            while curr >= 0 && (curr as usize) < template_parts.len() {
                let part = &template_parts[curr as usize];
                if let Part::Marker { content, .. } = part {
                    let marker_key = marker_key(content);
                    if let Some(m_list) = translated_markers.get(&marker_key) {
                        if part.marker_index() < m_list.len() {
                            let (s, e) = m_list[part.marker_index()];
                            return if direction == -1 { e } else { s };
                        }
                    }
                }
                curr += direction;
            }
            if direction == -1 {
                0
            } else {
                chars.len()
            }
        };

        let mut final_parts: Vec<String> = Vec::new();
        for (i, part) in template_parts.iter().enumerate() {
            match part {
                Part::Marker { content, .. } => final_parts.push(content.clone()),
                Part::Text { content } => {
                    let mut start_pos = get_anchor_pos(i, -1);
                    let mut end_pos = get_anchor_pos(i, 1);
                    // Handle reordered markers.
                    if start_pos > end_pos {
                        std::mem::swap(&mut start_pos, &mut end_pos);
                    }
                    let mut slot_content = String::new();
                    for (idx, ch) in chars
                        .iter()
                        .enumerate()
                        .take(end_pos.min(chars.len()))
                        .skip(start_pos)
                    {
                        if !used.contains(&idx) {
                            slot_content.push(*ch);
                            used.insert(idx);
                        }
                    }
                    final_parts.push(merge_whitespace(content, &slot_content));
                }
            }
        }

        let result = final_parts.concat();
        let replaced = iterative_replace(&result, &all_token_ids, token_map);
        scrub_residual_tokens(&replaced, token_map)
    }

    /// Repair LLM-mangled tokens back to their canonical form.
    ///
    /// Handles: uppercase hex hash, space-for-underscore, Cyrillic Т/К
    /// homoglyphs, backtick wrapping, tokens truncated at end of output.
    pub fn normalize_tokens(&self, text: &str, token_map: &HashMap<String, String>) -> String {
        if token_map.is_empty() {
            return text.to_string();
        }

        let mut t = text.to_string();

        // 1. Fix truncated tokens at end of output.
        let trunc_dbl = Regex::new(r"\[\[TK_[0-9a-fA-F]{6}_\d+$").unwrap();
        if let Ok(Some(m)) = trunc_dbl.find(&t) {
            let fixed = format!("{}]]", m.as_str());
            let end = m.end();
            t = format!("{}{}", &t[..end], fixed);
        }
        let trunc_sgl = Regex::new(r"\[TK:\d+$").unwrap();
        if let Ok(Some(m)) = trunc_sgl.find(&t) {
            let fixed = format!("{}]", m.as_str());
            let end = m.end();
            t = format!("{}{}", &t[..end], fixed);
        }

        // 2. Build lookup: normalised keys → canonical token.
        let mut lookup: HashMap<String, String> = HashMap::new();
        for token in token_map.keys() {
            let dbl = Regex::new(r"^\[\[(.+)\]\]$").unwrap();
            if let Ok(Some(m)) = dbl.captures(token) {
                let inner = m.get(1).unwrap().as_str();
                let (strip_k, under_k) = norm_inner(inner);
                lookup.entry(strip_k).or_insert_with(|| token.clone());
                lookup.entry(under_k).or_insert_with(|| token.clone());
                let hash_re = Regex::new(r"([0-9a-fA-F]{6})[_\s]+(\d+)$").unwrap();
                if let Ok(Some(hm)) = hash_re.captures(inner) {
                    let key = format!(
                        "tk_{}_{}",
                        hm.get(1).unwrap().as_str().to_lowercase(),
                        hm.get(2).unwrap().as_str()
                    );
                    lookup.entry(key).or_insert_with(|| token.clone());
                }
            } else {
                let sgl = Regex::new(r"^\[(.+)\]$").unwrap();
                if let Ok(Some(m)) = sgl.captures(token) {
                    let (strip_k, _) = norm_inner(m.get(1).unwrap().as_str());
                    lookup.entry(strip_k).or_insert_with(|| token.clone());
                }
            }
        }
        if lookup.is_empty() {
            return t;
        }

        // Strip backticks wrapped around tokens.
        let bt_dbl = Regex::new(r"`(\[\[TK_[0-9a-fA-F]{6}_\d+\]\])`").unwrap();
        t = bt_dbl.replace_all(&t, "$1").into_owned();
        let bt_sgl = Regex::new(r"`(\[TK:\d+\])`").unwrap();
        t = bt_sgl.replace_all(&t, "$1").into_owned();

        // Fix double-bracket tokens (also catches Cyrillic-prefix variants).
        let dbl_re = Regex::new(r"\[\[\s*([^\]]*?)\s*\]\]").unwrap();
        t = dbl_re
            .replace_all(&t, |caps: &fancy_regex::Captures| {
                let raw = caps.get(1).unwrap().as_str();
                let (strip_k, under_k) = norm_inner(raw);
                let found = lookup.get(&strip_k).or_else(|| lookup.get(&under_k));
                match found {
                    Some(f) => f.clone(),
                    None => {
                        let hash_re = Regex::new(r"([0-9a-fA-F]{6})[_\s]+(\d+)").unwrap();
                        match hash_re.captures(raw).ok().flatten() {
                            Some(hm) => {
                                let key = format!(
                                    "tk_{}_{}",
                                    hm.get(1).unwrap().as_str().to_lowercase(),
                                    hm.get(2).unwrap().as_str()
                                );
                                lookup
                                    .get(&key)
                                    .cloned()
                                    .unwrap_or_else(|| caps.get(0).unwrap().as_str().to_string())
                            }
                            None => caps.get(0).unwrap().as_str().to_string(),
                        }
                    }
                }
            })
            .into_owned();

        // Fix single-bracket tokens (ASCII TK or Cyrillic ТК prefix).
        let sgl_re = Regex::new(r"(?<!\[)\[\s*([ТTтt][КKкk][^\]]*?)\s*\]").unwrap();
        t = sgl_re
            .replace_all(&t, |caps: &fancy_regex::Captures| {
                let (strip_k, _) = norm_inner(caps.get(1).unwrap().as_str());
                match lookup.get(&strip_k) {
                    Some(f) => f.clone(),
                    None => caps.get(0).unwrap().as_str().to_string(),
                }
            })
            .into_owned();

        t
    }

    pub fn total_terms(&self) -> usize {
        self.protected_terms.len()
    }
}

// ── helpers ──────────────────────────────────────────────────────────────────

/// Cyrillic homoglyphs models substitute for the ASCII "TK" prefix.
fn translit_tk(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'Т' => 'T',
            'К' => 'K',
            'т' => 't',
            'к' => 'k',
            other => other,
        })
        .collect()
}

/// Return (strip-spaces key, space-as-underscore key), both lowercased, with
/// Cyrillic homoglyphs mapped to ASCII.
fn norm_inner(raw: &str) -> (String, String) {
    let ascii = translit_tk(raw);
    let strip = ascii.replace(' ', "").to_lowercase();
    let under = ascii.replace(' ', "_").to_lowercase();
    (strip, under)
}

fn iterative_replace(
    text: &str,
    all_token_ids: &[&String],
    token_map: &HashMap<String, String>,
) -> String {
    let mut result = text.to_string();
    for _ in 0..10 {
        let mut changed = false;
        for token in all_token_ids {
            if let Some(orig) = token_map.get(*token) {
                if result.contains(token.as_str()) {
                    result = result.replace(token.as_str(), orig);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    result
}

/// Repair placeholders the model truncated, and remove the ones that cannot be
/// resolved.
///
/// `iterative_replace` only restores **complete** tokens. A model that cuts a
/// placeholder short (`[[TK_51319` for `[[TK_513192_0]]`) leaves that fragment in
/// the output, and a fragment saved into a `.strings` file ships as literal
/// garbage next to the term it was meant to stand in for. So:
///
/// * a fragment that is a **prefix** of exactly one known token is repaired —
///   the term is put back where the placeholder was;
/// * anything else matching the placeholder shape is **removed**, because a
///   mangled token can never be correct and leaving it in the file is worse.
///
/// The pattern requires `[[TK_`/`[[TK:` (or the model collapsing one bracket),
/// so an ordinary bracket code such as `[TKB]` is never touched.
fn scrub_residual_tokens(text: &str, token_map: &HashMap<String, String>) -> String {
    if !text.contains("TK_") && !text.contains("TK:") {
        return text.to_string();
    }
    let Ok(re) = Regex::new(r"\[\[?TK[:_]([0-9a-zA-Z_]*)\]?\]?") else {
        return text.to_string();
    };

    // Token inner text (without the brackets) → its term.
    let inners: Vec<(String, &String)> = token_map
        .iter()
        .map(|(token, term)| {
            let inner = token
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim_start_matches("TK")
                .trim_start_matches(['_', ':'])
                .to_string();
            (inner, term)
        })
        .collect();

    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for m in re.find_iter(text).filter_map(|m| m.ok()) {
        out.push_str(&text[last..m.start()]);
        let fragment = m
            .as_str()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_start_matches("TK")
            .trim_start_matches(['_', ':']);
        let fragment_lower = fragment.to_ascii_lowercase();
        let repair = if fragment.is_empty() {
            None
        } else {
            let mut hits = inners
                .iter()
                .filter(|(inner, _)| inner.to_ascii_lowercase().starts_with(&fragment_lower));
            match (hits.next(), hits.next()) {
                // exactly one candidate: unambiguous repair
                (Some((_, term)), None) => Some((*term).clone()),
                _ => None,
            }
        };
        if let Some(term) = repair {
            out.push_str(&term);
        }
        // unresolved fragments are dropped rather than shipped
        last = m.end();
    }
    out.push_str(&text[last..]);
    out
}

fn build_marker_regex(all_token_ids: &[&String]) -> Regex {
    if all_token_ids.is_empty() {
        return Regex::new(r"(\n+)").unwrap();
    }
    let escaped: Vec<String> = all_token_ids.iter().map(|t| regex::escape(t)).collect();
    Regex::new(&format!("({}|\\n+)", escaped.join("|"))).unwrap()
}

#[derive(Debug)]
enum Part {
    Text { content: String },
    Marker { content: String, index: usize },
}

impl Part {
    fn marker_index(&self) -> usize {
        match self {
            Part::Marker { index, .. } => *index,
            Part::Text { .. } => 0,
        }
    }
}

fn marker_key(content: &str) -> String {
    if content.starts_with('\n') {
        "\n+".to_string()
    } else {
        content.to_string()
    }
}

fn split_into_parts(text: &str, marker_re: &Regex) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut last_pos = 0usize;
    let mut marker_counts: HashMap<String, usize> = HashMap::new();

    for m in marker_re.find_iter(text).filter_map(|m| m.ok()) {
        if m.start() > last_pos {
            parts.push(Part::Text {
                content: text[last_pos..m.start()].to_string(),
            });
        }
        let content = m.as_str().to_string();
        let key = marker_key(&content);
        let idx = marker_counts.entry(key).or_insert(0);
        parts.push(Part::Marker {
            content,
            index: *idx,
        });
        *idx += 1;
        last_pos = m.end();
    }
    if last_pos < text.len() {
        parts.push(Part::Text {
            content: text[last_pos..].to_string(),
        });
    }
    parts
}

type MarkerPositions = HashMap<String, Vec<(usize, usize)>>;

/// Marker positions as **character** indices, not byte offsets.
///
/// The restore path builds `let chars: Vec<char> = text.chars().collect()` and
/// indexes it with these numbers, so they must be in the same unit. They used
/// to be byte offsets, which agree with character indices only for ASCII: a
/// Cyrillic translation ("Призначити " is 2 bytes per char) shifted every anchor
/// and the template splicer cut straight through the placeholder token, leaking
/// `[[TK_51319` into the saved string *and* losing the protected term.
fn collect_markers(text: &str, marker_re: &Regex) -> MarkerPositions {
    let mut out: MarkerPositions = HashMap::new();
    for m in marker_re.find_iter(text).filter_map(|m| m.ok()) {
        let key = marker_key(m.as_str());
        let start = text[..m.start()].chars().count();
        let end = start + m.as_str().chars().count();
        out.entry(key).or_default().push((start, end));
    }
    out
}

/// Preserves original's prefix/suffix whitespace while taking translated's
/// core content. If translated content is missing, falls back to whitespace
/// only — never to the source-language original.
fn merge_whitespace(original: &str, translated: &str) -> String {
    if original.is_empty() {
        return translated.to_string();
    }
    let pre_ws: String = original.chars().take_while(|c| c.is_whitespace()).collect();
    let post_ws: String = original
        .chars()
        .rev()
        .take_while(|c| c.is_whitespace())
        .collect();

    let original_content = original.trim();
    let translated_content = translated.trim();

    if original_content.is_empty() {
        return original.to_string();
    }
    if translated_content.is_empty() {
        return crate::trf!("{pre_ws}{post_ws}", pre_ws = pre_ws, post_ws = post_ws);
    }
    crate::trf!("{pre_ws}{translated_content}{post_ws}", pre_ws = pre_ws, translated_content = translated_content, post_ws = post_ws)
}

/// fancy_regex's find_iter returns Results — flatten them (a malformed pattern
/// is skipped at compile time, so a mid-scan error is treated as no match).
fn find_all(re_: &fancy_regex::Regex, text: &str) -> Vec<(usize, usize, String, String)> {
    re_.find_iter(text)
        .filter_map(|m| m.ok())
        .map(|mm| (mm.start(), mm.end(), mm.as_str().to_string(), String::new()))
        .collect()
}

fn find_all_spans(re_: &fancy_regex::Regex, text: &str) -> Vec<(usize, usize, String)> {
    re_.find_iter(text)
        .filter_map(|m| {
            m.ok()
                .map(|mm| (mm.start(), mm.end(), mm.as_str().to_string()))
        })
        .collect()
}
