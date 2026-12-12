//! Port of the core checks from `gui/quality_checker.py`.
//!
//! A deliberately portable subset: tags (missing/extra), empty/untranslated,
//! encoding failure, length ratio, newlines, source-language leak (Russian
//! characters in Ukrainian output), repetition artifacts, whitespace frame,
//! URL and number preservation, spurious quotes and unmatched brackets, and
//! leaked protected-term placeholders (`[[TK_…]]`).

use regex::Regex;

pub const SEVERITY_ERROR: &str = "error";
pub const SEVERITY_WARNING: &str = "warning";
pub const SEVERITY_INFO: &str = "info";

/// Below this many letters the Cyrillic-coverage ratio is noise, not evidence:
/// a one-word label next to markup would otherwise look untranslated. Mirrors
/// the Python checker's "sample too small for reliable coverage estimate".
const COVERAGE_MIN_LETTERS: usize = 12;

/// Remove markup from `text` before a language measure, so tag and placeholder
/// content cannot be mistaken for untranslated prose.
///
/// Handles Bethesda tags (`<Alias=Player>`), bracket codes (`[Attack]`),
/// brace variables (`{0}`), printf verbs (`%s`) and any surviving protected-term
/// placeholder.
pub fn strip_markup(text: &str) -> String {
    use std::sync::OnceLock;
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"<[^>]*>|\[[^\]]*\]|\{[^}]*\}|%[-+0#]*\d*(?:\.\d+)?[sdfoxXciuFeEgGp%]").unwrap()
    });
    re.replace_all(text, " ").to_string()
}

/// True when the source addresses or describes the player.
///
/// These are the gender-sensitive lines: English `you`/`your` and the engine's
/// player placeholders carry no grammatical gender, but most gendered targets
/// (Ukrainian, Polish, German, …) must inflect. Port of
/// `gui/player_gender.is_player_referring`.
pub fn is_player_referring(text: &str) -> bool {
    if text.contains("<Alias=Player>") || text.contains("[PLYR]") {
        return true;
    }
    let lower = text.to_lowercase();
    for word in lower.split(|c: char| !(c.is_alphanumeric() || c == '\'')) {
        let word = word.trim_matches('\'');
        if matches!(
            word,
            "you" | "your" | "yours" | "you're" | "you'll" | "you've" | "yourself" | "yourselves"
        ) {
            return true;
        }
    }
    false
}

/// Codes fixable by mechanical text manipulation (no AI needed).
pub const AUTOFIX_CODES: &[&str] = &[
    "LEADING_WHITESPACE_REMOVED",
    "TRAILING_WHITESPACE_MISMATCH",
    "MISSING_NEWLINES",
    "NEWLINE_COUNT_MISMATCH",
    "SOURCE_LANGUAGE_LEAK",
    "SPURIOUS_QUOTES",
    "ENCODING_ERROR",
    "EXTRA_TAG",
    "MISSING_TAG",
    "CASE_MISMATCH",
    "AI_ARTIFACT",
    "REPETITIVE_CONTENT",
    "EMPTY_TRANSLATION",
    "TRANSLATION_TRUNCATED",
    "UNCLOSED_GUILLEMET",
    "UNMATCHED_BRACKET",
    "SUSPICIOUSLY_LONG",
    "KO_PARTICLE_MISMATCH",
    "KO_PARTICLE_PLACEHOLDER",
    "LINE_PREFIX_DROPPED",
];

/// Codes that require AI retranslation to properly fix.
/// Find a leaked `[[TK_…]]` placeholder (or a truncated fragment of one).
///
/// Requires the `[[TK_` / `[[TK:` shape so ordinary bracket codes such as
/// `[TKB]` or `[Attack]` are never reported.
pub fn find_leaked_token(text: &str) -> Option<String> {
    if !text.contains("TK_") && !text.contains("TK:") {
        return None;
    }
    let re = Regex::new(r"\[\[?TK[:_][0-9a-zA-Z_]*\]?\]?").ok()?;
    re.find(text).map(|m| m.as_str().to_string())
}

pub const RETRANSLATE_CODES: &[&str] = &[
    "PLACEHOLDER_LEAK",
    "EMPTY_TRANSLATION",
    "UNTRANSLATED",
    "SUSPICIOUSLY_SHORT",
    "SUSPICIOUSLY_LONG",
    "REPETITIVE_CONTENT",
    "ENGLISH_LEAK",
    "MISSING_NUMBER",
    "MISSING_URL",
    "GLOSSARY_MISMATCH",
    "LOW_UKRAINIAN_COVERAGE",
    "LOW_TARGET_COVERAGE",
    "LOW_SCRIPT_COVERAGE",
    "SENTENCE_COUNT_MISMATCH",
    "SPELL_ERROR",
    "TRANSLATION_TRUNCATED",
    "SIZE_TAG_RESTRUCTURED",
    "LINE_PREFIX_DROPPED",
    "UI_OVERFLOW",
];

/// Turn a row's issues into the retry hint passed to fix-mode prompts.
/// Python's `QualityChecker.build_retry_hint` does the same: the model gets a
/// short, unambiguous list and is told to change nothing else.
pub fn build_retry_hint(issues: &[QualityIssue]) -> String {
    if issues.is_empty() {
        return String::new();
    }
    let mut lines = vec!["Fix only these detected issues; preserve everything else:".to_string()];
    for issue in issues {
        lines.push(format!("- {}: {}", issue.code, issue.message));
        if !issue.detail.trim().is_empty() {
            lines.push(format!("  {}", issue.detail.trim()));
        }
    }
    lines.join("\n")
}

/// Translation too short / too long thresholds (character ratios).
pub const SUSPICIOUSLY_SHORT_RATIO: f32 = 0.20;
pub const SUSPICIOUSLY_LONG_RATIO: f32 = 4.0;
pub const UI_OVERFLOW_RATIO: f32 = 1.40;
pub const UI_OVERFLOW_MIN_ORIG: usize = 20;
/// Above this length ratio a translation is reported as notably longer than its
/// source (INFO only — no automated fix, and suppressed for interface TXT).
pub const LENGTH_INCREASE_RATIO: f32 = 2.5;

#[derive(Debug, Clone, Default)]
pub struct QualityIssue {
    pub severity: String,
    pub code: String,
    pub message: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct QualityReport {
    pub row_index: usize,
    pub string_id: String,
    pub issues: Vec<QualityIssue>,
}

impl QualityReport {
    pub fn has_issues(&self) -> bool {
        !self.issues.is_empty()
    }

    pub fn worst_severity(&self) -> &'static str {
        if self.issues.iter().any(|i| i.severity == SEVERITY_ERROR) {
            SEVERITY_ERROR
        } else if self.issues.iter().any(|i| i.severity == SEVERITY_WARNING) {
            SEVERITY_WARNING
        } else {
            SEVERITY_INFO
        }
    }

    pub fn codes(&self) -> Vec<&str> {
        self.issues
            .iter()
            .map(|i| match i.code.as_str() {
                "MISSING_TAG" => "MISSING_TAG",
                "EXTRA_TAG" => "EXTRA_TAG",
                "EMPTY_TRANSLATION" => "EMPTY_TRANSLATION",
                "UNTRANSLATED" => "UNTRANSLATED",
                "ENCODING_ERROR" => "ENCODING_ERROR",
                "SUSPICIOUSLY_SHORT" => "SUSPICIOUSLY_SHORT",
                "SUSPICIOUSLY_LONG" => "SUSPICIOUSLY_LONG",
                "MISSING_NEWLINES" => "MISSING_NEWLINES",
                "NEWLINE_COUNT_MISMATCH" => "NEWLINE_COUNT_MISMATCH",
                "SOURCE_LANGUAGE_LEAK" => "SOURCE_LANGUAGE_LEAK",
                "REPETITIVE_CONTENT" => "REPETITIVE_CONTENT",
                "MISSING_URL" => "MISSING_URL",
                "MISSING_NUMBER" => "MISSING_NUMBER",
                "LEADING_WHITESPACE_REMOVED" => "LEADING_WHITESPACE_REMOVED",
                "TRAILING_WHITESPACE_MISMATCH" => "TRAILING_WHITESPACE_MISMATCH",
                "SPURIOUS_QUOTES" => "SPURIOUS_QUOTES",
                "UNCLOSED_GUILLEMET" => "UNCLOSED_GUILLEMET",
                "UNMATCHED_BRACKET" => "UNMATCHED_BRACKET",
                "AI_ARTIFACT" => "AI_ARTIFACT",
                "UI_OVERFLOW" => "UI_OVERFLOW",
                _ => "OTHER",
            })
            .collect()
    }
}

/// Extract game tags (`<Alias=…>`, `<mag>`, `[PLYR]`, `%s`) with counts.
fn extract_tags(text: &str) -> std::collections::HashMap<String, usize> {
    let mut counts = std::collections::HashMap::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &text[i..];
        if rest.starts_with('<') {
            if let Some(end_rel) = rest.find('>') {
                let tag = &rest[..=end_rel];
                if tag.len() > 2 && !tag[1..].starts_with(char::is_numeric) {
                    *counts.entry(tag.to_string()).or_insert(0) += 1;
                    i += end_rel + 1;
                    continue;
                }
            }
        } else if rest.starts_with('[') {
            if let Some(end_rel) = rest.find(']') {
                let tag = &rest[..=end_rel];
                if tag.len() > 2
                    && tag[1..end_rel]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    *counts.entry(tag.to_string()).or_insert(0) += 1;
                    i += end_rel + 1;
                    continue;
                }
            }
        } else if rest.starts_with("%s") || rest.starts_with("%d") || rest.starts_with("%f") {
            *counts.entry(rest[..2].to_string()).or_insert(0) += 1;
            i += 2;
            continue;
        }
        // advance one char (UTF-8 aware)
        let ch_len = text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        i += ch_len;
    }
    counts
}

fn count_cyrillic(s: &str) -> usize {
    s.chars()
        .filter(|&c| ('\u{0400}'..='\u{04FF}').contains(&c))
        .count()
}

/// Characters that exist in Russian but not in Ukrainian.
const RUSSIAN_ONLY: &[char] = &['ё', 'Ё', 'ы', 'Ы', 'э', 'Э', 'ъ', 'Ъ'];

/// Repeating-fragment artifact detector (AI repetition).
fn is_repetitive(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 12 {
        return None;
    }
    // Detect immediate 4-word sequences repeated 3+ times.
    for w in 1..=6 {
        if words.len() < w * 3 {
            continue;
        }
        for start in 0..words.len() - w * 3 + 1 {
            let seg = &words[start..start + w];
            let seg2 = &words[start + w..start + w * 2];
            let seg3 = &words[start + w * 2..start + w * 3];
            if seg == seg2 && seg == seg3 {
                return Some(seg.join(" "));
            }
        }
    }
    None
}

/// AI artifacts like "Here is the translation:" or `<translation>`.
fn find_ai_artifact(text: &str) -> Option<&'static str> {
    let lower = text.trim_start().to_lowercase();
    [
        "here is the translation",
        "here's the translation",
        "the translation is:",
        "translation:",
        "<translation>",
        "</translation>",
        "[translation]",
        "переклад:",
    ]
    .into_iter()
    .find(|marker| lower.starts_with(marker) || lower.contains(marker))
}

/// Configuration for the checker.
#[derive(Clone)]
pub struct QualityChecker {
    /// target language code, e.g. "uk" (drives leak checks)
    pub target_language: String,
    /// source language code, e.g. "en"
    pub source_language: String,
    /// Prescribed terminology: when present, a glossary term in the source whose
    /// mandated target form is missing from the translation is an issue.
    pub glossary: Option<std::sync::Arc<std::sync::Mutex<crate::glossary::GlossaryManager>>>,
    /// True when the strings being checked are short UI labels (interface TXT).
    /// Short labels expand far more than prose ("OK" → "Гаразд"), so the
    /// `LENGTH_INCREASE` info flag is suppressed here or it would fire on most
    /// rows and train the user to ignore QC output.
    pub ui_strings: bool,
}

impl Default for QualityChecker {
    fn default() -> Self {
        Self {
            target_language: "uk".into(),
            source_language: "en".into(),
            glossary: None,
            ui_strings: false,
        }
    }
}

impl QualityChecker {
    /// Run all checks on one row. Returns a report (possibly empty).
    pub fn check(
        &self,
        row_index: usize,
        string_id: &str,
        original: &str,
        translated: &str,
    ) -> QualityReport {
        let mut report = QualityReport {
            row_index,
            string_id: string_id.to_string(),
            issues: Vec::new(),
        };
        let tgt = self.target_language.to_lowercase();
        let src = self.source_language.to_lowercase();

        // ── leaked placeholder token ──
        // The term protector swaps protected terms for `[[TK_…]]` tokens and
        // puts them back afterwards. A token that reaches the file is fatal:
        // the game shows `[[TK_513192_0]]` where a ship name belongs. Nothing
        // else catches it — the shape is neither a tag nor a number — so it is
        // checked first and retranslates rather than auto-fixing, because only
        // a fresh translation can recover a term the protector lost.
        if let Some(leaked) = find_leaked_token(translated) {
            report.issues.push(QualityIssue {
                code: "PLACEHOLDER_LEAK".to_string(),
                severity: "error".to_string(),
                message: crate::trf!("Protected-term placeholder leaked into the translation: {leaked}", leaked = leaked),
                detail: "Only a fresh translation can recover the term the \
                    protector lost; there is nothing to auto-fix."
                    .to_string(),
            });
        }

        // ── empty translation ──
        if translated.trim().is_empty() {
            if !original.trim().is_empty() {
                // Non-Cyrillic source with empty translation may not need one,
                // but flag it for the reviewer either way.
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "EMPTY_TRANSLATION".into(),
                    message: "Translation is empty".into(),
                    detail: String::new(),
                });
            }
            return report;
        }

        // ── untranslated (identical to source and source has letters) ──
        if translated == original && original.chars().any(char::is_alphabetic) {
            report.issues.push(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "UNTRANSLATED".into(),
                message: "Translation is identical to the source".into(),
                detail: String::new(),
            });
        }

        // ── tags ──
        let orig_tags = extract_tags(original);
        let trans_tags = extract_tags(translated);
        for (tag, orig_count) in &orig_tags {
            let trans_count = trans_tags.get(tag).copied().unwrap_or(0);
            if trans_count < *orig_count {
                let short = orig_count - trans_count;
                report.issues.push(QualityIssue {
                    severity: SEVERITY_ERROR.into(),
                    code: "MISSING_TAG".into(),
                    message: if short > 1 {
                        crate::trf!("Game tag missing from translation ({short}× short)", short = short)
                    } else {
                        "Game tag missing from translation".into()
                    },
                    detail: tag.clone(),
                });
            }
        }
        for (tag, trans_count) in &trans_tags {
            let orig_count = orig_tags.get(tag).copied().unwrap_or(0);
            if *trans_count > orig_count {
                let extra = trans_count - orig_count;
                report.issues.push(QualityIssue {
                    severity: SEVERITY_ERROR.into(),
                    code: "EXTRA_TAG".into(),
                    message: if extra > 1 {
                        crate::trf!("Extra game tag in translation not present in original ({extra}× extra)", extra = extra)
                    } else {
                        "Extra game tag in translation not present in original".into()
                    },
                    detail: tag.clone(),
                });
            }
        }

        // ── Korean particles (조사) ──
        if KOREAN_TARGETS.contains(&tgt.as_str()) {
            for issue in crate::ko_particles::check_particles(translated, korean_word_list()) {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: if issue.kind == "placeholder" {
                        "KO_PARTICLE_PLACEHOLDER".into()
                    } else {
                        "KO_PARTICLE_MISMATCH".into()
                    },
                    message: issue.message(),
                    detail: format!("{}{}", issue.context, issue.found),
                });
            }
        }

        // ── Ukrainian gender agreement ──
        if tgt == "uk" {
            let rows = vec![(0u32, translated.to_string())];
            for mismatch in
                crate::gender_checker::check_gender_agreement(&rows, ukrainian_word_list())
            {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "GENDER_MISMATCH".into(),
                    message: mismatch.message(),
                    detail: mismatch.pattern.clone(),
                });
            }
        }

        // ── glossary mismatch (prescribed terminology) ──
        if let Some(glossary) = &self.glossary {
            let issues = glossary
                .lock()
                .map(|g| g.validate_translation(original, translated))
                .unwrap_or_default();
            for entry in issues {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "GLOSSARY_MISMATCH".into(),
                    message: crate::trfp!("Glossary term \"{}\" should be \"{}\"", entry.source_term, entry.target_term),
                    detail: format!("{} → {}", entry.source_term, entry.target_term),
                });
            }
        }

        // ── encoding failure ──
        if translated.contains('\u{FFFD}') {
            report.issues.push(QualityIssue {
                severity: SEVERITY_ERROR.into(),
                code: "ENCODING_ERROR".into(),
                message: "Replacement character found — text was not encoded/decoded correctly"
                    .into(),
                detail: String::new(),
            });
        }

        // ── length ratio ──
        let orig_len = original.trim().chars().count();
        let trans_len = translated.trim().chars().count();
        if orig_len >= 4 {
            let ratio = trans_len as f32 / orig_len.max(1) as f32;
            if ratio < SUSPICIOUSLY_SHORT_RATIO {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "SUSPICIOUSLY_SHORT".into(),
                    message: format!(
                        "Translation much shorter than source ({:.0}%)",
                        ratio * 100.0
                    ),
                    detail: String::new(),
                });
            } else if ratio > SUSPICIOUSLY_LONG_RATIO {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "SUSPICIOUSLY_LONG".into(),
                    message: format!(
                        "Translation much longer than source ({:.0}%)",
                        ratio * 100.0
                    ),
                    detail: String::new(),
                });
            }
            if orig_len >= UI_OVERFLOW_MIN_ORIG && ratio > UI_OVERFLOW_RATIO {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_INFO.into(),
                    code: "UI_OVERFLOW".into(),
                    message: format!(
                        "Translation may not fit UI boxes ({:.0}% of source length)",
                        ratio * 100.0
                    ),
                    detail: String::new(),
                });
            } else if ratio > LENGTH_INCREASE_RATIO && !self.ui_strings {
                // Below the UI-overflow band a longer translation is normal
                // localization practice (Ukrainian and German run ~20–30 %
                // longer than English), so this is INFO and carries no fix.
                // Suppressed for interface TXT: short labels routinely pass
                // 2.5× ("OK" → "Гаразд") and would flag most rows.
                report.issues.push(QualityIssue {
                    severity: SEVERITY_INFO.into(),
                    code: "LENGTH_INCREASE".into(),
                    message: format!(
                        "Translation is notably longer than original ({:.2}×)",
                        ratio
                    ),
                    detail: String::new(),
                });
            }
        }

        // ── newlines ──
        let orig_nl = original.matches('\n').count();
        let trans_nl = translated.matches('\n').count();
        if trans_nl < orig_nl {
            report.issues.push(QualityIssue {
                severity: SEVERITY_ERROR.into(),
                code: "MISSING_NEWLINES".into(),
                message: crate::trf!("Source has {orig_nl} line break(s), translation has {trans_nl}", orig_nl = orig_nl, trans_nl = trans_nl),
                detail: String::new(),
            });
        } else if trans_nl != orig_nl {
            report.issues.push(QualityIssue {
                severity: SEVERITY_INFO.into(),
                code: "NEWLINE_COUNT_MISMATCH".into(),
                message: crate::trf!("Line break count differs (source {orig_nl}, translation {trans_nl})", orig_nl = orig_nl, trans_nl = trans_nl),
                detail: String::new(),
            });
        }

        // ── source-language leak ──
        if src != tgt {
            // Russian characters in Ukrainian output.
            if tgt == "uk" {
                let leaked: Vec<char> = translated
                    .chars()
                    .filter(|c| RUSSIAN_ONLY.contains(c))
                    .collect();
                if !leaked.is_empty() {
                    report.issues.push(QualityIssue {
                        severity: SEVERITY_ERROR.into(),
                        code: "SOURCE_LANGUAGE_LEAK".into(),
                        message:
                            "Russian characters that do not exist in Ukrainian found in translation"
                                .into(),
                        detail: leaked.into_iter().collect(),
                    });
                }
            }
        }

        // ── repetition artifact ──
        if let Some(frag) = is_repetitive(translated) {
            report.issues.push(QualityIssue {
                severity: SEVERITY_ERROR.into(),
                code: "REPETITIVE_CONTENT".into(),
                message: "AI repetition artifact detected".into(),
                detail: frag,
            });
        }

        // ── AI artifacts ──
        if let Some(marker) = find_ai_artifact(translated) {
            report.issues.push(QualityIssue {
                severity: SEVERITY_ERROR.into(),
                code: "AI_ARTIFACT".into(),
                message: "AI output artifact found in translation".into(),
                detail: marker.to_string(),
            });
        }

        // ── whitespace frame ──
        if !original.is_empty() && !translated.is_empty() {
            let orig_leading_ws = original.chars().take_while(|c| c.is_whitespace()).count() > 0;
            let trans_leading_ws = translated.chars().take_while(|c| c.is_whitespace()).count() > 0;
            if orig_leading_ws && !trans_leading_ws {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "LEADING_WHITESPACE_REMOVED".into(),
                    message: "Leading whitespace of the source was removed".into(),
                    detail: String::new(),
                });
            }
            let orig_t = original.trim_end_matches(['\n', '\r', ' ']).len() != original.len();
            let trans_t = translated.trim_end_matches(['\n', '\r', ' ']).len() != translated.len();
            if orig_t && !trans_t {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "TRAILING_WHITESPACE_MISMATCH".into(),
                    message: "Trailing whitespace of the source was removed".into(),
                    detail: String::new(),
                });
            }
        }

        // ── spurious quotes / guillemets / brackets ──
        let orig_quotes = original.matches('«').count();
        let trans_quotes = translated.matches('«').count();
        if trans_quotes > orig_quotes && orig_quotes == 0 {
            report.issues.push(QualityIssue {
                severity: SEVERITY_INFO.into(),
                code: "SPURIOUS_QUOTES".into(),
                message: "Translation adds «guillemets» not present in the source".into(),
                detail: String::new(),
            });
        }
        if translated.matches('«').count() > translated.matches('»').count() {
            report.issues.push(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "UNCLOSED_GUILLEMET".into(),
                message: "Opening « without matching closing »".into(),
                detail: String::new(),
            });
        }
        let orig_open = original.matches('[').count();
        let trans_open = translated.matches('[').count();
        let trans_close = translated.matches(']').count();
        if orig_open > 0 && trans_open == 0 && trans_close > 0 {
            report.issues.push(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "UNMATCHED_BRACKET".into(),
                message: "Closing ] present but opening [ was dropped".into(),
                detail: String::new(),
            });
        }

        // ── URL preservation ──
        let urls_in = |s: &str| -> usize {
            s.split_whitespace()
                .filter(|w| {
                    w.starts_with("http://")
                        || w.starts_with("https://")
                        || w.contains(".com/")
                        || w.contains(".org/")
                })
                .count()
        };
        let orig_urls = urls_in(original);
        let trans_urls = urls_in(translated);
        if orig_urls > 0 && trans_urls < orig_urls {
            report.issues.push(QualityIssue {
                severity: SEVERITY_ERROR.into(),
                code: "MISSING_URL".into(),
                message: "URL from the source is missing in translation".into(),
                detail: String::new(),
            });
        }

        // ── number preservation ──
        let nums_in = |s: &str| -> Vec<String> {
            s.split(|c: char| !c.is_ascii_digit())
                .filter(|t| !t.is_empty())
                .map(String::from)
                .collect()
        };
        let orig_nums = nums_in(original);
        let trans_nums = nums_in(translated);
        let missing: Vec<&String> = orig_nums
            .iter()
            .filter(|n| !trans_nums.contains(n))
            .collect();
        if !missing.is_empty() {
            report.issues.push(QualityIssue {
                severity: SEVERITY_ERROR.into(),
                code: "MISSING_NUMBER".into(),
                message: "Number from the source is missing in translation".into(),
                detail: missing
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            });
        }

        // ── Ukrainian coverage ──
        if tgt == "uk" {
            // Measure the *prose*, not the markup. `Призначити <Alias…>` is a
            // complete translation whose tag is 28 Latin letters, and counting
            // those letters made every short label followed by a placeholder
            // read as untranslated. A sample that is too small after stripping
            // (Python returns early for the same reason) says nothing either
            // way, so it is not reported.
            let prose = strip_markup(translated);
            let cyr = count_cyrillic(&prose);
            let alpha = prose.chars().filter(|c| c.is_alphabetic()).count();
            if alpha >= COVERAGE_MIN_LETTERS && (cyr as f32 / alpha as f32) < 0.5 {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "LOW_UKRAINIAN_COVERAGE".into(),
                    message: "Less than half the letters are Cyrillic — text may be untranslated"
                        .into(),
                    detail: String::new(),
                });
            }
        }

        // ── line-prefix dropped ("- Costs" → "Costs") ──
        // A header line whose leading "- " is dropped still reads fine but
        // breaks the list layout the source deliberately drew.
        let src_trimmed = original.trim_start();
        if src_trimmed.starts_with("- ")
            && !translated.trim_start().starts_with('-')
            && !translated.trim().is_empty()
        {
            report.issues.push(QualityIssue {
                severity: SEVERITY_INFO.into(),
                code: "LINE_PREFIX_DROPPED".into(),
                message: "Leading \"- \" of the source line was dropped".into(),
                detail: String::new(),
            });
        }

        // ── <size> spacer restructured ──
        // `<size=N%>…</size>` is a layout spacer. Moving content outside the
        // wrapper changes the drawn size, so the count of <size> tags must not
        // change even though they are formatting tags.
        let orig_size = original.matches("<size=").count();
        let trans_size = translated.matches("<size=").count();
        if orig_size != trans_size {
            report.issues.push(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "SIZE_TAG_RESTRUCTURED".into(),
                message: format!(
                    "<size> spacer count changed (source {orig_size}, translation {trans_size})"
                ),
                detail: String::new(),
            });
        }

        // ── sentence count ──
        // A dropped or hallucinated sentence is invisible to tag/length checks
        // on long prose.
        let count_sentences = |s: &str| -> usize {
            s.chars()
                .filter(|c| matches!(c, '.' | '!' | '?' | '…'))
                .count()
        };
        let orig_sent = count_sentences(original.trim());
        let trans_sent = count_sentences(translated.trim());
        if orig_sent >= 2 && (trans_sent as i64 - orig_sent as i64).abs() >= 1 {
            report.issues.push(QualityIssue {
                severity: SEVERITY_WARNING.into(),
                code: "SENTENCE_COUNT_MISMATCH".into(),
                message: crate::trf!("Sentence count differs (source {orig_sent}, translation {trans_sent})", orig_sent = orig_sent, trans_sent = trans_sent),
                detail: String::new(),
            });
        }

        // ── script coverage for non-Latin targets ──
        // Ukrainian/Russian already get the dedicated Cyrillic checks above;
        // this covers the other non-Latin scripts the app supports, where
        // Latin prose means the model answered in English.
        let script: Option<fn(char) -> bool> = match tgt.as_str() {
            "ko" => Some(|c: char| ('\u{AC00}'..='\u{D7A3}').contains(&c)),
            "ja" => Some(|c: char| {
                ('\u{3040}'..='\u{30FF}').contains(&c) || ('\u{4E00}'..='\u{9FFF}').contains(&c)
            }),
            "zhhans" | "zhhant" => Some(|c: char| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
            _ => None,
        };
        if let Some(in_script) = script {
            let prose = strip_markup(translated);
            let total_letters = prose.chars().filter(|c| c.is_alphabetic()).count();
            let script_letters = prose.chars().filter(|c| in_script(*c)).count();
            if total_letters >= COVERAGE_MIN_LETTERS
                && (script_letters as f32 / total_letters as f32) < 0.5
            {
                report.issues.push(QualityIssue {
                    severity: SEVERITY_WARNING.into(),
                    code: "LOW_SCRIPT_COVERAGE".into(),
                    message: "Less than half the letters use the target script — text may be untranslated".into(),
                    detail: String::new(),
                });
            }
        }

        report
    }

    /// Run checks on every row. Returns only reports that have at least one issue.
    pub fn check_all(
        &self,
        rows: &[(String, String, String)], // (id, original, translated)
    ) -> Vec<QualityReport> {
        rows.iter()
            .enumerate()
            .map(|(i, (id, orig, trans))| self.check(i, id, orig, trans))
            .filter(|r| r.has_issues())
            .collect()
    }

    /// Mechanically repair fixable issues in `translated`.
    ///
    /// Returns (fixed_text, applied_fix_descriptions).
    pub fn auto_fix(
        &self,
        original: &str,
        translated: &str,
        report: &QualityReport,
    ) -> (String, Vec<String>) {
        if !report.has_issues() {
            return (translated.to_string(), Vec::new());
        }
        let mut text = translated.to_string();
        let mut applied: Vec<String> = Vec::new();
        let codes: Vec<&str> = report.codes();

        if codes.contains(&"EMPTY_TRANSLATION") && text.is_empty() && count_cyrillic(original) == 0
        {
            text = original.to_string();
            applied.push("copied original (non-Cyrillic source)".into());
        }

        if codes.contains(&"AI_ARTIFACT") {
            let lower = text.to_lowercase();
            for marker in [
                "here is the translation:",
                "here's the translation:",
                "the translation is:",
                "translation:",
                "<translation>",
                "</translation>",
            ] {
                if let Some(pos) = lower.find(marker) {
                    text = text[pos + marker.len()..].trim().to_string();
                    applied.push("stripped AI artifact".into());
                    break;
                }
            }
        }

        if codes.contains(&"LINE_PREFIX_DROPPED")
            && original.trim_start().starts_with("- ")
            && !text.trim_start().starts_with('-')
        {
            text = format!("- {}", text.trim_start());
            applied.push("restored the leading \"- \"".into());
        }

        if codes.contains(&"LEADING_WHITESPACE_REMOVED") && !text.starts_with(char::is_whitespace) {
            let orig_ws: String = original.chars().take_while(|c| c.is_whitespace()).collect();
            if !orig_ws.is_empty() {
                text = crate::trf!("{orig_ws}{text}", orig_ws = orig_ws, text = text);
                applied.push("restored leading whitespace".into());
            }
        }

        if codes.contains(&"MISSING_NEWLINES") {
            let orig_nl = original.matches('\n').count();
            let trans_nl = text.matches('\n').count();
            if trans_nl < orig_nl {
                // Append the missing newlines at the end (conservative).
                for _ in 0..(orig_nl - trans_nl) {
                    text.push('\n');
                }
                applied.push("restored missing line breaks".into());
            }
        }

        if codes.contains(&"MISSING_TAG") {
            // Re-insert dropped game tags at fractional positions, mirroring
            // `_restore_dropped_tags` in ollama_worker.py: the tag's relative
            // position in the source decides where it lands in the output.
            let orig_tags = extract_tags(original);
            let trans_tags = extract_tags(&text);
            let total_chars = text.chars().count().max(1) as f32;
            let mut new_text = text.clone();
            let mut any = false;
            for (tag, orig_count) in &orig_tags {
                let missing = orig_count.saturating_sub(trans_tags.get(tag).copied().unwrap_or(0));
                for _ in 0..missing {
                    // Find the tag's relative position in the source.
                    let frac = source_tag_fraction(original, tag);
                    let insert_pos = ((frac * total_chars) as usize).min(new_text.chars().count());
                    let (head, tail): (String, String) = {
                        let mut head = String::new();
                        let mut tail = String::new();
                        for (i, c) in new_text.chars().enumerate() {
                            if i < insert_pos {
                                head.push(c);
                            } else {
                                tail.push(c);
                            }
                        }
                        (head, tail)
                    };
                    let trimmed_head = head.trim_end();
                    let sep = if trimmed_head.is_empty() { "" } else { " " };
                    new_text = crate::trf!("{trimmed_head}{sep}{tag}{tail}", trimmed_head = trimmed_head, sep = sep, tag = tag, tail = tail);
                    any = true;
                }
            }
            if any {
                text = new_text;
                applied.push("re-inserted dropped game tags".into());
            }
        }

        if codes.contains(&"SPURIOUS_QUOTES")
            && text.matches('«').count() > original.matches('«').count()
        {
            text = text.replace(['«', '»'], "");
            applied.push("removed spurious guillemets".into());
        }

        if codes.contains(&"SOURCE_LANGUAGE_LEAK") && self.target_language == "uk" {
            for &c in RUSSIAN_ONLY {
                let replacement = match c {
                    'ё' => "е",
                    'Ё' => "Е",
                    'ы' => "и",
                    'Ы' => "И",
                    'э' => "е",
                    'Э' => "Е",
                    'ъ' | 'Ъ' => "",
                    _ => continue,
                };
                text = text.replace(c, replacement);
            }
            applied.push("replaced Russian-only characters".into());
        }

        (text, applied)
    }
}

/// Strip AI output noise the deterministic pipeline also removes in Python:
/// leading "Here is the translation:" markers, surrounding quotes, and
/// trailing whitespace.
pub fn strip_ai_noise(text: &str) -> String {
    let mut t = text.trim().to_string();
    let lower = t.to_lowercase();
    for marker in [
        "here is the translation:",
        "here's the translation:",
        "the translation is:",
        "translation:",
    ] {
        if let Some(pos) = lower.find(marker) {
            t = t[pos + marker.len()..].trim().to_string();
            break;
        }
    }
    // Strip wrapping quotes the model sometimes adds.
    let strip_wrapping = |t: &str| -> Option<String> {
        let mut chars = t.chars();
        let first = chars.next()?;
        let last = t.chars().last()?;
        if t.chars().count() >= 2
            && ((first == '"' && last == '"') || (first == '\u{00AB}' && last == '\u{00BB}'))
        {
            Some(t.chars().skip(1).take(t.chars().count() - 2).collect())
        } else {
            None
        }
    };
    if let Some(stripped) = strip_wrapping(&t) {
        t = stripped;
    }
    t
}

/// Fractional position of the first occurrence of `tag` within `source`
/// (0.0 = start, 1.0 = end). Used by the tag-restoration fixer.
fn source_tag_fraction(source: &str, tag: &str) -> f32 {
    let total = source.chars().count().max(1);
    match source.find(tag) {
        Some(byte_pos) => {
            let char_pos = source[..byte_pos].chars().count();
            (char_pos as f32 / total as f32).clamp(0.0, 1.0)
        }
        None => 0.5,
    }
}

// ── Consistency ───────────────────────────────────────────────────────────────

/// One source string that has been translated two or more different ways.
#[derive(Debug, Clone)]
pub struct InconsistencyGroup {
    pub source: String,
    /// translation text → row indices carrying it
    pub variants: Vec<(String, Vec<usize>)>,
}

impl InconsistencyGroup {
    pub fn total_rows(&self) -> usize {
        self.variants.iter().map(|(_, rows)| rows.len()).sum()
    }

    pub fn variant_count(&self) -> usize {
        self.variants.len()
    }
}

/// Scan translated rows for the same source text rendered differently.
///
/// Only rows whose translation is non-empty and differs from the source are
/// considered (an untouched string is not "a different translation"). Groups
/// come back sorted by (variant count desc, total rows desc).
pub fn find_inconsistencies(
    rows: &[(String, String, String)], // (id, original, translated)
    max_source_len: usize,
    min_occurrences: usize,
    max_results: usize,
) -> Vec<InconsistencyGroup> {
    let mut source_map: std::collections::BTreeMap<String, Vec<(String, Vec<usize>)>> =
        std::collections::BTreeMap::new();

    for (i, (_id, original, translated)) in rows.iter().enumerate() {
        let original = original.trim();
        let translated = translated.trim();
        if original.is_empty() || translated.is_empty() {
            continue;
        }
        if original.chars().count() > max_source_len {
            continue;
        }
        if original == translated {
            continue;
        }
        let variants = source_map.entry(original.to_string()).or_default();
        match variants.iter_mut().find(|(t, _)| t == translated) {
            Some((_, rows)) => rows.push(i),
            None => variants.push((translated.to_string(), vec![i])),
        }
    }

    let mut results: Vec<InconsistencyGroup> = Vec::new();
    for (source, variants) in source_map {
        let non_empty: Vec<(String, Vec<usize>)> = variants
            .into_iter()
            .filter(|(t, _)| !t.trim().is_empty())
            .collect();
        if non_empty.len() < 2 {
            continue;
        }
        let total: usize = non_empty.iter().map(|(_, r)| r.len()).sum();
        if total < min_occurrences {
            continue;
        }
        results.push(InconsistencyGroup {
            source,
            variants: non_empty,
        });
    }

    results.sort_by(|a, b| {
        b.variant_count()
            .cmp(&a.variant_count())
            .then(b.total_rows().cmp(&a.total_rows()))
    });
    if max_results > 0 && results.len() > max_results {
        results.truncate(max_results);
    }
    results
}

// ── Korean word list (optional) ───────────────────────────────────────────────

/// Targets that carry Korean particles.
const KOREAN_TARGETS: &[&str] = &["ko", "ko_kr", "korean"];

/// The Korean frequency list, loaded once from `data/korean_words.txt` beside
/// the executable or in the project root. Returns `None` when absent — the
/// batchim check is then silent rather than guessing.
fn korean_word_list() -> Option<crate::ko_particles::WordListFn> {
    use std::sync::OnceLock;
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    static WORDS: OnceLock<std::collections::HashSet<String>> = OnceLock::new();

    let available = *AVAILABLE.get_or_init(|| {
        for candidate in [
            std::path::Path::new("data/korean_words.txt").to_path_buf(),
            std::path::Path::new("../data/korean_words.txt").to_path_buf(),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("data/korean_words.txt")))
                .unwrap_or_default(),
        ] {
            if candidate.exists() {
                WORDS.get_or_init(|| {
                    std::fs::read_to_string(&candidate)
                        .map(|text| {
                            text.lines()
                                .map(str::trim)
                                .filter(|l| !l.is_empty())
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default()
                });
                return true;
            }
        }
        false
    });

    if !available {
        return None;
    }
    Some(|token: &str| WORDS.get().map(|set| set.contains(token)))
}

/// Apply the Korean particle auto-fix to a translation.
pub fn fix_korean_particles(translated: &str) -> (String, Vec<String>) {
    crate::ko_particles::fix_particles(translated, korean_word_list())
}

// ── AI quality check (qcgemma4-st) ────────────────────────────────────────────

/// System prompt for the AI quality checker.
///
/// Kept identical to the Ollama model's own `SYSTEM` block, because the verdict
/// parser below is trained against exactly this output shape.
pub const AI_QC_SYSTEM_PROMPT: &str = "\
You are a quality checker for Bethesda Starfield Ukrainian game localization. \
Given a source string and its Ukrainian translation, detect quality issues.

Issue codes to detect:
  MISSING_TAG        — game format tag present in source but absent in translation
  EXTRA_TAG          — tag in translation not present in source
  SOURCE_LANGUAGE_LEAK — Russian characters (ы/э/ё/ъ) or Russian words in Ukrainian output
  ENGLISH_LEAK       — untranslated English words remaining in Ukrainian output
  UNTRANSLATED       — translation is identical to the source
  EMPTY_TRANSLATION  — translation is empty or whitespace-only
  SUSPICIOUSLY_SHORT — translation is <20% the length of the source
  SUSPICIOUSLY_LONG  — translation is >500% the length of the source
  AI_ARTIFACT        — AI commentary prefix (Note:, Translation:, Переклад:, etc.)
  REPETITIVE_CONTENT — same phrase repeated 3+ times (hallucination)
  MISSING_NEWLINES   — source has \\n but translation has none
  NEWLINE_COUNT_MISMATCH — newline count differs between source and translation
  MISSING_NUMBER     — standalone number in source absent from translation
  LOW_UKRAINIAN_COVERAGE — too few recognized Ukrainian words (<25%)
  CASE_MISMATCH      — source starts uppercase, translation starts lowercase
  TRANSLATION_TRUNCATED — translation is a cut-off prefix of the source

Output for clean translation:
VERDICT: GOOD

Output for problematic translation:
VERDICT: ISSUES_FOUND
CODES: CODE1, CODE2
SEVERITY: error|warning|info
DETAILS:
- [CODE] description
ACTION: AUTOFIX|RETRANSLATE";

/// Answer budget for one AI quality check.
///
/// Larger than a translation's: the VERDICT block follows the model's reasoning,
/// and a verdict cut short parses as *no issues* — the one failure a quality
/// checker must not have.
pub const AI_QC_MAX_TOKENS: u32 = 2048;

/// Build the user turn the model was trained on.
pub fn ai_qc_prompt(source: &str, translation: &str) -> String {
    format!(
        "Check this Ukrainian translation:\n\nSource (English):\n{source}\n\n\
         Translation (Ukrainian):\n{translation}"
    )
}

/// Parse a `qcgemma4-st` VERDICT block into quality issues.
///
/// The model may emit chain-of-thought before the verdict, so the **last**
/// `VERDICT:` occurrence is used: reasoning text must never be mistaken for the
/// conclusion.
pub fn parse_ai_verdict(response: &str) -> Vec<QualityIssue> {
    if response.is_empty() {
        return Vec::new();
    }
    let Some(verdict_pos) = response.rfind("VERDICT:") else {
        return Vec::new();
    };
    let block = &response[verdict_pos..];

    if block.contains("VERDICT: GOOD") {
        return Vec::new();
    }
    if !block.contains("VERDICT: ISSUES_FOUND") {
        return Vec::new();
    }

    let severity = find_after(block, "SEVERITY:")
        .map(|s| s.trim().to_lowercase())
        .map(|s| match s.as_str() {
            "error" => SEVERITY_ERROR,
            "info" => SEVERITY_INFO,
            _ => SEVERITY_WARNING,
        })
        .unwrap_or(SEVERITY_WARNING);

    let codes: Vec<String> = find_after(block, "CODES:")
        .map(|line| {
            line.split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    // DETAILS runs until ACTION: or the end of the block.
    let details: Vec<String> = match block.find("DETAILS:") {
        Some(pos) => {
            let rest = &block[pos + "DETAILS:".len()..];
            let end = rest.find("ACTION:").unwrap_or(rest.len());
            rest[..end]
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    let trimmed = line.strip_prefix("- ")?;
                    // Drop a leading "[CODE] " marker.
                    let without_code = match trimmed.find(']') {
                        Some(close) if trimmed.starts_with('[') => trimmed[close + 1..].trim(),
                        _ => trimmed,
                    };
                    Some(without_code.to_string())
                })
                .collect()
        }
        None => Vec::new(),
    };

    codes
        .iter()
        .enumerate()
        .map(|(i, code)| {
            let detail = details.get(i).cloned().unwrap_or_default();
            QualityIssue {
                severity: severity.into(),
                code: code.clone(),
                message: if detail.is_empty() {
                    crate::trf!("[AI] {code}", code = code)
                } else {
                    crate::trf!("[AI] {detail}", detail = detail)
                },
                detail,
            }
        })
        .collect()
}

/// The rest of the line after `marker`, trimmed.
fn find_after<'a>(block: &'a str, marker: &str) -> Option<&'a str> {
    let pos = block.find(marker)?;
    let rest = &block[pos + marker.len()..];
    Some(rest.lines().next().unwrap_or(""))
}

// ── Ukrainian word list (optional) ────────────────────────────────────────────

/// The Ukrainian word list, loaded once from `data/ukrainian_words.txt` beside
/// the executable or in the project root. `None` when absent — the neuter-
/// adjective check then refuses to guess rather than flagging verbs.
fn ukrainian_word_list() -> Option<crate::gender_checker::UkWordFn> {
    use std::sync::OnceLock;
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    static WORDS: OnceLock<std::collections::HashSet<String>> = OnceLock::new();

    let available = *AVAILABLE.get_or_init(|| {
        for candidate in [
            std::path::Path::new("data/ukrainian_words.txt").to_path_buf(),
            std::path::Path::new("../data/ukrainian_words.txt").to_path_buf(),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("data/ukrainian_words.txt")))
                .unwrap_or_default(),
        ] {
            if candidate.exists() {
                WORDS.get_or_init(|| {
                    std::fs::read_to_string(&candidate)
                        .map(|text| {
                            text.lines()
                                .map(str::trim)
                                .filter(|l| !l.is_empty())
                                .map(|l| l.to_lowercase())
                                .collect()
                        })
                        .unwrap_or_default()
                });
                return true;
            }
        }
        false
    });

    if !available {
        return None;
    }
    Some(|word: &str| WORDS.get().map(|set| set.contains(&word.to_lowercase())))
}

/// Run the gender-agreement check across many rows (the dialog's entry point).
pub fn check_gender_agreement_rows(
    rows: &[(u32, String)],
) -> Vec<crate::gender_checker::GenderMismatch> {
    crate::gender_checker::check_gender_agreement(rows, ukrainian_word_list())
}
