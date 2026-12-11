//! Port of `gui/pre_translation_estimator.py` — scores a source string 0–100
//! (100 = trivially easy) *before* any AI call, and learns from manual
//! corrections by nudging the weights of the features that keep triggering them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use fancy_regex::Regex;

use crate::quality::{QualityIssue, SEVERITY_ERROR, SEVERITY_INFO, SEVERITY_WARNING};

/// English words whose Ukrainian cognates carry different meanings.
pub const EN_UK_FALSE_FRIENDS: &[(&str, &str)] = &[
    ("accurate", "акуратний = neat/tidy (not accurate)"),
    ("fabric", "фабрика = factory (not fabric/cloth)"),
    ("magazine", "магазин = store (not a periodical)"),
    ("sympathetic", "симпатичний = attractive (not empathetic)"),
    (
        "pathetic",
        "патетичний = theatrical/passionate (not pitiful)",
    ),
    ("baton", "батон = loaf of bread (not a stick)"),
    ("cabinet", "кабінет = office/study (not a cupboard)"),
    ("decade", "декада = 10-day period (not 10 years)"),
    ("eventual", "евентуальний = possible/contingent (not final)"),
    ("actual", "актуальний = current/relevant (not factual)"),
    (
        "intelligent",
        "інтелігентний = cultured/educated (not smart)",
    ),
    ("argument", "аргумент = evidence/reasoning (not a quarrel)"),
    ("figure", "фігура = shape/form (not a number)"),
    ("pretend", "претендувати = to claim/aspire (not to fake)"),
    ("control", "контроль = oversight/checking (not to operate)"),
    (
        "realize",
        "реалізувати = to implement/sell (not to become aware)",
    ),
    ("novel", "новела = short story/novella (not a full novel)"),
    ("lecture", "лекція = university lecture; нотація = scolding"),
    (
        "original",
        "оригінальний = unusual/eccentric (not the source copy)",
    ),
];

/// Russian words whose Ukrainian cognates differ (RU→UK source analysis).
pub const RU_UK_FALSE_FRIENDS: &[(&str, &str)] = &[
    ("неділя", "RU: week → UK: Sunday"),
    ("луна", "RU: moon → UK: echo"),
    ("уродливый", "RU: beautiful → UK: ugly (уродливий)"),
    ("черствый", "RU: stale (bread) → UK: callous/heartless"),
    (
        "неловко",
        "RU: awkward → UK: inappropriate (незручно = uncomfortable)",
    ),
    (
        "позор",
        "RU: shame → UK: display/show (ганьба = shame in UK)",
    ),
    ("живот", "RU: belly → archaic UK: life"),
];

/// The nine feature keys, in the order the estimator evaluates them.
pub const DEFAULT_WEIGHT_KEYS: &[&str] = &[
    "length_chars",
    "tag_density",
    "multi_printf",
    "false_friends",
    "idioms",
    "ambiguous_pronoun",
    "mixed_script",
    "weird_format",
    "multi_sentence",
];

const DEFAULT_WEIGHTS: &[(&str, f64)] = &[
    ("length_chars", 1.0),
    ("tag_density", 1.0),
    ("multi_printf", 1.0),
    ("false_friends", 1.0),
    ("idioms", 1.0),
    ("ambiguous_pronoun", 1.0),
    ("mixed_script", 1.0),
    ("weird_format", 1.0),
    ("multi_sentence", 1.0),
];

fn tag_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        // `<`/`>` alternation plus `\[nt"]`; written as a raw `r#""#` string
        // because the escape-sequence alternative contains a double quote.
        Regex::new(
            r#"(?i)(<[A-Za-z][^>]*>|</[A-Za-z][^>]*>|\[[A-Z][A-Za-z0-9_/]+\]|%[sdfoxXceEgGpn%]|\{[^}]+\}|\\[nt"])"#,
        )
        .expect("tag regex")
    })
}

fn printf_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"%[sdfoxXceEgGpn]").expect("printf regex"))
}

fn idiom_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let patterns = [
            r"\bbeat around the bush\b",
            r"\bbreak a leg\b",
            r"\bcold turkey\b",
            r"\bcost an arm and a leg\b",
            r"\bhit the nail on the head\b",
            r"\bkick the bucket\b",
            r"\blet the cat out of the bag\b",
            r"\bonce in a blue moon\b",
            r"\bspill the beans\b",
            r"\bunder the weather\b",
            r"\bup in the air\b",
            r"\bbite the bullet\b",
            r"\bdrop the ball\b",
            r"\bget cold feet\b",
            r"\bjump on the bandwagon\b",
            r"\bkill two birds with one stone\b",
            r"\bpull someone.{0,5}s leg\b",
            r"\bthrow in the towel\b",
            r"\bwhen pigs fly\b",
            r"\bthe ball is in your court\b",
            r"\bover the moon\b",
            r"\bnot my cup of tea\b",
            r"\bon the fence\b",
            r"\bcut corners\b",
            r"\bburn (your |their |the )?bridges\b",
        ];
        Regex::new(&format!("(?i){}", patterns.join("|"))).expect("idiom regex")
    })
}

fn pronoun_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)\b(he|she|it|they|him|her|them|his|their|its)\b").expect("pronoun regex")
    })
}

fn repeated_char_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(.)\1{4,}").expect("repeat regex"))
}

fn control_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]").expect("control regex"))
}

fn sentence_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"[.!?]+(?:\s|$)").expect("sentence regex"))
}

fn has_latin(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_alphabetic())
}

fn has_cyrillic(text: &str) -> bool {
    text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

/// Characters from an unusual (non-Latin, non-Cyrillic) script block.
fn has_unusual_script(text: &str) -> bool {
    text.chars().any(|c| {
        let cp = c as u32;
        // Latin, Cyrillic, general punctuation, currency/math symbols, spacing,
        // digits and ASCII punctuation/symbols are all expected.
        !(cp <= 0x7F
            || (0x0400..=0x04FF).contains(&cp)  // Cyrillic
            || (0x2000..=0x2BFF).contains(&cp)  // punctuation/misc symbols
            || (0x2100..=0x214F).contains(&cp)  // letterlike symbols
            || (0x2150..=0x218F).contains(&cp)  // number forms
            || (0xFB00..=0xFB4F).contains(&cp)  // Latin ligatures
            || c.is_whitespace()
            || c.is_numeric())
    })
}

/// Pre-translation complexity estimate for one source string.
#[derive(Debug, Clone, Default)]
pub struct ComplexityReport {
    /// 0–100 (100 = trivially easy)
    pub score: i32,
    pub issues: Vec<QualityIssue>,
    pub suggest_review: bool,
}

impl ComplexityReport {
    /// Easy / medium / hard tier.
    pub fn level(&self) -> &'static str {
        if self.score >= 80 {
            "easy"
        } else if self.score >= 60 {
            "medium"
        } else {
            "hard"
        }
    }

    /// Single icon used in the Status column for pending rows.
    pub fn status_icon(&self) -> &'static str {
        if self.score >= 80 {
            "○" // open circle — easy
        } else if self.score >= 60 {
            "◑" // half-filled — medium
        } else {
            "●" // filled — hard / flagged for review
        }
    }
}

/// Estimates source-string complexity before AI translation.
///
/// `estimate()` is read-only and safe from multiple threads;
/// `record_correction()` mutates the weights.
pub struct PreTranslationEstimator {
    pub source_lang: String,
    weights_path: Option<PathBuf>,
    weights: HashMap<String, f64>,
    correction_counts: HashMap<String, u32>,
}

const CORRECTION_THRESHOLD: u32 = 5;
const MAX_WEIGHT: f64 = 3.0;
const MIN_WEIGHT: f64 = 0.3;
const LEARNING_RATE: f64 = 0.15;

impl PreTranslationEstimator {
    pub fn new(source_lang: &str, weights_path: Option<PathBuf>) -> Self {
        let mut this = Self {
            source_lang: source_lang.to_lowercase(),
            weights_path,
            weights: DEFAULT_WEIGHTS
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect(),
            correction_counts: DEFAULT_WEIGHTS
                .iter()
                .map(|(k, _)| (k.to_string(), 0))
                .collect(),
        };
        if let Some(path) = this.weights_path.clone() {
            if path.exists() {
                this.load_weights(&path);
            }
        }
        this
    }

    fn weight(&self, feature: &str) -> f64 {
        self.weights.get(feature).copied().unwrap_or(1.0)
    }

    /// Return a complexity report for `text`. Never panics.
    pub fn estimate(&self, text: &str, source_lang: Option<&str>) -> ComplexityReport {
        self.estimate_inner(text, source_lang)
    }

    /// Signal that the AI translation of `text` was manually corrected.
    pub fn record_correction(&mut self, text: &str, source_lang: Option<&str>) {
        let lang = source_lang
            .map(|l| l.to_lowercase())
            .unwrap_or_else(|| self.source_lang.clone());
        let stripped = text.trim();
        if stripped.is_empty() {
            return;
        }

        let active = self.active_features(stripped, &lang);
        let mut bumped = false;
        for (feature, is_active) in active {
            if !is_active {
                continue;
            }
            let count = self.correction_counts.entry(feature.clone()).or_insert(0);
            *count += 1;
            if *count >= CORRECTION_THRESHOLD {
                let old = self.weight(&feature);
                let new = MAX_WEIGHT.min(old + LEARNING_RATE * (MAX_WEIGHT - old));
                self.weights.insert(feature.clone(), new);
                self.correction_counts.insert(feature, 0);
                bumped = true;
            }
        }
        if bumped {
            self.save_weights();
        }
    }

    pub fn get_weights(&self) -> HashMap<String, f64> {
        self.weights.clone()
    }

    pub fn reset_weights(&mut self) {
        self.weights = DEFAULT_WEIGHTS
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        self.correction_counts = DEFAULT_WEIGHTS
            .iter()
            .map(|(k, _)| (k.to_string(), 0))
            .collect();
        self.save_weights();
    }

    fn estimate_inner(&self, text: &str, source_lang: Option<&str>) -> ComplexityReport {
        let lang = source_lang
            .map(|l| l.to_lowercase())
            .unwrap_or_else(|| self.source_lang.clone());
        let stripped = text.trim();

        if stripped.is_empty() {
            return ComplexityReport {
                score: 100,
                ..Default::default()
            };
        }
        if stripped.chars().count() <= 4 {
            return ComplexityReport {
                score: 98,
                ..Default::default()
            };
        }

        let mut issues: Vec<QualityIssue> = Vec::new();
        let mut penalty = 0.0f64;

        let mut add = |feature: &str, p: f64, issue: Option<QualityIssue>| {
            if p != 0.0 {
                penalty += p * self.weight(feature);
            }
            if let Some(i) = issue {
                issues.push(i);
            }
        };

        let (p, i) = Self::check_length(stripped);
        add("length_chars", p, i);
        let (p, i) = Self::check_tag_density(stripped);
        add("tag_density", p, i);
        let (p, i) = Self::check_multi_printf(stripped);
        add("multi_printf", p, i);

        let (ff_penalty, ff_found) = Self::check_false_friends(stripped, &lang);
        let ff_issue = if ff_found.is_empty() {
            None
        } else {
            Some(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "FALSE_FRIENDS".into(),
                message: "Contains potential false-friend terms".into(),
                detail: ff_found
                    .iter()
                    .take(4)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
            })
        };
        add("false_friends", ff_penalty, ff_issue);

        if lang == "english" || lang == "en" {
            let (p, i) = Self::check_idioms(stripped);
            add("idioms", p, i);
        }

        let (p, i) = self.check_pronoun_ambiguity(stripped, &lang);
        add("ambiguous_pronoun", p, i);
        let (p, i) = Self::check_mixed_script(stripped, &lang);
        add("mixed_script", p, i);
        let (p, i) = Self::check_weird_format(stripped);
        add("weird_format", p, i);
        let (p, i) = self.check_multi_sentence(stripped);
        add("multi_sentence", p, i);

        let score = (100.0 - penalty).clamp(0.0, 100.0) as i32;
        let suggest_review = score < 60 || issues.iter().any(|i| i.severity == SEVERITY_ERROR);
        ComplexityReport {
            score,
            issues,
            suggest_review,
        }
    }

    fn active_features(&self, text: &str, lang: &str) -> Vec<(String, bool)> {
        let printf_count = printf_re().find_iter(text).filter_map(Result::ok).count();
        let sentence_count = Self::sentence_count(text);
        vec![
            ("length_chars".into(), text.chars().count() > 200),
            ("tag_density".into(), Self::tag_density_ratio(text) > 0.25),
            ("multi_printf".into(), printf_count >= 2),
            (
                "false_friends".into(),
                !Self::check_false_friends(text, lang).1.is_empty(),
            ),
            (
                "idioms".into(),
                (lang == "english" || lang == "en") && idiom_re().is_match(text).unwrap_or(false),
            ),
            (
                "ambiguous_pronoun".into(),
                Self::has_pronoun_ambiguity(text, lang),
            ),
            (
                "mixed_script".into(),
                has_unusual_script(text)
                    || control_re().is_match(text).unwrap_or(false)
                    || ((lang == "english" || lang == "en")
                        && has_cyrillic(text)
                        && has_latin(text)),
            ),
            (
                "weird_format".into(),
                repeated_char_re().is_match(text).unwrap_or(false),
            ),
            ("multi_sentence".into(), sentence_count > 2),
        ]
    }

    fn check_length(text: &str) -> (f64, Option<QualityIssue>) {
        let n = text.chars().count();
        if n <= 80 {
            return (0.0, None);
        }
        if n <= 200 {
            return (5.0, None);
        }
        if n <= 500 {
            return (
                12.0,
                Some(QualityIssue {
                    severity: SEVERITY_INFO.into(),
                    code: "LONG_SOURCE".into(),
                    message: format!("Long source text ({n} chars) — AI may drift near the end"),
                    detail: String::new(),
                }),
            );
        }
        (
            22.0,
            Some(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "VERY_LONG_SOURCE".into(),
                message: format!(
                    "Very long source text ({n} chars) — AI may truncate or lose tags"
                ),
                detail: String::new(),
            }),
        )
    }

    fn tag_density_ratio(text: &str) -> f64 {
        let tag_chars: usize = tag_re()
            .find_iter(text)
            .filter_map(Result::ok)
            .map(|m| m.as_str().chars().count())
            .sum();
        tag_chars as f64 / text.chars().count().max(1) as f64
    }

    fn check_tag_density(text: &str) -> (f64, Option<QualityIssue>) {
        let ratio = Self::tag_density_ratio(text);
        let count = tag_re().find_iter(text).filter_map(Result::ok).count();
        if count == 0 {
            return (0.0, None);
        }
        if ratio < 0.20 && count <= 3 {
            return (0.0, None);
        }
        if ratio < 0.35 && count <= 6 {
            return (
                8.0,
                Some(QualityIssue {
                    severity: SEVERITY_INFO.into(),
                    code: "MODERATE_TAG_DENSITY".into(),
                    message: format!(
                        "Moderate tag density ({count} tags, {:.0}%) — verify tags survive",
                        ratio * 100.0
                    ),
                    detail: String::new(),
                }),
            );
        }
        (
            18.0,
            Some(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "HIGH_TAG_DENSITY".into(),
                message: format!(
                    "High tag density ({count} tags, {:.0}%) — AI likely to drop or corrupt tags",
                    ratio * 100.0
                ),
                detail: String::new(),
            }),
        )
    }

    fn check_multi_printf(text: &str) -> (f64, Option<QualityIssue>) {
        let count = printf_re().find_iter(text).filter_map(Result::ok).count();
        if count < 2 {
            return (0.0, None);
        }
        (
            10.0,
            Some(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "MULTIPLE_FORMAT_VARS".into(),
                message: format!(
                    "Multiple format variables ({count}) — AI may reorder or drop them"
                ),
                detail: String::new(),
            }),
        )
    }

    fn check_false_friends(text: &str, lang: &str) -> (f64, Vec<String>) {
        let lower = text.to_lowercase();
        let table: &[(&str, &str)] = if lang == "english" || lang == "en" {
            EN_UK_FALSE_FRIENDS
        } else if lang == "russian" || lang == "ru" {
            RU_UK_FALSE_FRIENDS
        } else {
            &[]
        };
        let mut found: Vec<String> = Vec::new();
        for (word, _) in table {
            // Word-boundary match without requiring fancy lookbehind.
            let pattern = &lower;
            if contains_word(pattern, word) {
                found.push((*word).to_string());
            }
        }
        if found.is_empty() {
            return (0.0, Vec::new());
        }
        ((found.len() as f64 * 5.0).min(15.0), found)
    }

    fn check_idioms(text: &str) -> (f64, Option<QualityIssue>) {
        let Ok(Some(m)) = idiom_re().find(text) else {
            return (0.0, None);
        };
        (
            15.0,
            Some(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "IDIOMATIC_EXPRESSION".into(),
                message: format!(
                    "Contains English idiom: \"{}\" -- literal translation will be wrong",
                    m.as_str()
                ),
                detail: String::new(),
            }),
        )
    }

    fn has_pronoun_ambiguity(text: &str, lang: &str) -> bool {
        if !(lang == "english" || lang == "en") {
            return false;
        }
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.len() < 2 || words.len() > 15 {
            return false;
        }
        if pronoun_re().find_iter(text).filter_map(Result::ok).count() == 0 {
            return false;
        }
        // Only flag when no capitalised proper noun anchors the pronoun.
        let has_anchor = words.iter().any(|w| {
            let mut chars = w.chars();
            chars
                .next()
                .map(|c| {
                    c.is_uppercase()
                        && w.chars().count() > 2
                        && !w.chars().all(|c| !c.is_lowercase())
                })
                .unwrap_or(false)
        });
        !has_anchor
    }

    fn check_pronoun_ambiguity(&self, text: &str, lang: &str) -> (f64, Option<QualityIssue>) {
        if !Self::has_pronoun_ambiguity(text, lang) {
            return (0.0, None);
        }
        let mut pronouns: Vec<String> = Vec::new();
        for m in pronoun_re().find_iter(text).filter_map(Result::ok) {
            let p = m.as_str().to_lowercase();
            if !pronouns.contains(&p) {
                pronouns.push(p);
            }
        }
        (
            8.0,
            Some(QualityIssue {
                severity: SEVERITY_INFO.into(),
                code: "AMBIGUOUS_PRONOUN".into(),
                message: format!(
                    "Short string uses pronoun(s) {} without a named antecedent — AI may guess the wrong gender form",
                    pronouns.join(", ")
                ),
                detail: String::new(),
            }),
        )
    }

    fn check_mixed_script(text: &str, lang: &str) -> (f64, Option<QualityIssue>) {
        let latin = has_latin(text);
        let cyrillic = has_cyrillic(text);

        if let Ok(Some(ctrl)) = control_re().find(text) {
            let cp = ctrl.as_str().chars().next().map(|c| c as u32).unwrap_or(0);
            return (
                15.0,
                Some(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "CONTROL_CHARS".into(),
                    message: format!(
                        "Contains control character U+{cp:04X} — AI may silently drop it"
                    ),
                    detail: String::new(),
                }),
            );
        }

        if (lang == "english" || lang == "en") && cyrillic && latin {
            return (
                10.0,
                Some(QualityIssue {
                    severity: SEVERITY_INFO.into(),
                    code: "MIXED_SCRIPT".into(),
                    message: "English source contains Cyrillic — verify intentional (brand name, proper noun?)".into(),
                    detail: String::new(),
                }),
            );
        }

        if has_unusual_script(text) {
            return (
                12.0,
                Some(QualityIssue {
                    severity: SEVERITY_INFO.into(),
                    code: "UNUSUAL_SCRIPT".into(),
                    message: "Contains characters from an unusual Unicode block".into(),
                    detail: String::new(),
                }),
            );
        }
        (0.0, None)
    }

    fn check_weird_format(text: &str) -> (f64, Option<QualityIssue>) {
        let Ok(Some(m)) = repeated_char_re().find(text) else {
            return (0.0, None);
        };
        let snippet: String = m.as_str().chars().take(12).collect();
        (
            10.0,
            Some(QualityIssue {
                severity: SEVERITY_INFO.into(),
                code: "REPEATED_CHARS".into(),
                message: format!("Contains 5+ identical consecutive characters: \"{snippet}\""),
                detail: String::new(),
            }),
        )
    }

    fn sentence_count(text: &str) -> usize {
        sentence_re()
            .find_iter(text)
            .filter_map(Result::ok)
            .count()
            .max(1)
    }

    fn check_multi_sentence(&self, text: &str) -> (f64, Option<QualityIssue>) {
        let n = Self::sentence_count(text);
        if n <= 2 {
            return (0.0, None);
        }
        if n <= 4 {
            return (
                5.0,
                Some(QualityIssue {
                    severity: SEVERITY_INFO.into(),
                    code: "MULTI_SENTENCE".into(),
                    message: format!(
                        "Multi-sentence string ({n} sentences) — more surface area for errors"
                    ),
                    detail: String::new(),
                }),
            );
        }
        (
            12.0,
            Some(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "MANY_SENTENCES".into(),
                message: format!("Long multi-sentence string ({n} sentences)"),
                detail: String::new(),
            }),
        )
    }

    fn load_weights(&mut self, path: &Path) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(data) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        if let Some(weights) = data.get("weights").and_then(|w| w.as_object()) {
            for (key, value) in weights {
                if let Some(v) = value.as_f64() {
                    if self.weights.contains_key(key) {
                        self.weights
                            .insert(key.clone(), v.clamp(MIN_WEIGHT, MAX_WEIGHT));
                    }
                }
            }
        }
        if let Some(counts) = data.get("correction_counts").and_then(|c| c.as_object()) {
            for (key, value) in counts {
                if let Some(v) = value.as_u64() {
                    if self.correction_counts.contains_key(key) {
                        self.correction_counts.insert(key.clone(), v as u32);
                    }
                }
            }
        }
    }

    fn save_weights(&self) {
        let Some(path) = &self.weights_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let data = serde_json::json!({
            "weights": self.weights,
            "correction_counts": self.correction_counts,
        });
        let Ok(json) = serde_json::to_string_pretty(&data) else {
            return;
        };
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

/// Whole-word, case-insensitive containment without regex escaping surprises.
fn contains_word(haystack: &str, needle: &str) -> bool {
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let before_ok = abs == 0
            || !haystack[..abs]
                .chars()
                .next_back()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        let after = abs + needle.len();
        let after_ok = after >= haystack.len()
            || !haystack[after..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}
