//! Port of `gui/spell_checker.py` — multi-backend spelling checks for a
//! translated string.
//!
//! Backends are probed in order and the first that works wins:
//! 1. `hunspell -a` (external binary — what Linux and the packaged builds have),
//! 2. `aspell -a`,
//! 3. none: [`is_available`] returns false and no word is ever flagged. Guessing
//!    is worse than silence here, because a spell report is shown as a defect.
//!
//! The candidate filter is the load-bearing part and is what keeps the false
//! positive rate near zero in game text: ALL-CAPS codes, capitalised proper
//! nouns, short words, words with digits, and anything that appears verbatim in
//! the source are all skipped.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Which external checker is usable for a language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    Hunspell { binary: PathBuf, dict: String },
    Aspell { binary: PathBuf, dict: String },
    None,
}

/// Map a locale code to the dictionary name hunspell/aspell expect.
pub fn dict_name_for_lang(lang: &str) -> Option<&'static str> {
    Some(match lang.to_lowercase().as_str() {
        "uk" | "uk_ua" | "ukrainian" => "uk_UA",
        "de" | "de_de" | "german" => "de_DE",
        "es" | "es_es" | "spanish" => "es_ES",
        "fr" | "fr_fr" | "french" => "fr_FR",
        "it" | "it_it" | "italian" => "it_IT",
        "pl" | "pl_pl" | "polish" => "pl_PL",
        "cs" | "cs_cz" | "czech" => "cs_CZ",
        "pt" | "ptbr" | "pt_br" | "portuguese" => "pt_BR",
        "ru" | "ru_ru" | "russian" => "ru_RU",
        "en" | "en_us" | "english" => "en_US",
        _ => return None,
    })
}

fn which(program: &str) -> Option<PathBuf> {
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Detect the best available backend for a language.
pub fn detect_backend(lang: &str) -> Backend {
    let Some(dict) = dict_name_for_lang(lang) else {
        return Backend::None;
    };
    if let Some(binary) = which("hunspell") {
        return Backend::Hunspell {
            binary,
            dict: dict.to_string(),
        };
    }
    if let Some(binary) = which("aspell") {
        return Backend::Aspell {
            binary,
            dict: dict.to_string(),
        };
    }
    Backend::None
}

/// True when a dictionary-backed checker can run for `lang`.
pub fn is_available(lang: &str) -> bool {
    detect_backend(lang) != Backend::None
}

/// Characters trimmed from a token's edges before checking.
fn trim_punct(word: &str) -> &str {
    word.trim_matches(|c: char| {
        matches!(
            c,
            '.' | ','
                | ';'
                | ':'
                | '!'
                | '?'
                | '"'
                | '\''
                | '('
                | ')'
                | '['
                | ']'
                | '«'
                | '»'
                | '…'
                | '—'
                | '–'
                | '-'
                | 'ʼ'
                | '`'
        )
    })
}

/// Remove markup/tags so they are not turned into words.
fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '<' {
            if let Some(close) = (i..chars.len()).find(|&j| chars[j] == '>') {
                out.push(' ');
                i = close + 1;
                continue;
            }
        }
        if chars[i] == '%' {
            // printf specifier: skip it rather than checking "%s".
            let mut j = i + 1;
            while j < chars.len()
                && (chars[j].is_ascii_digit() || "-+ #0".contains(chars[j]) || chars[j] == '.')
            {
                j += 1;
            }
            if j < chars.len() && "sdfgexXoubcpn%".contains(chars[j]) {
                out.push(' ');
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Extract lowercase words from `text` that are worth spell-checking.
///
/// Excluded: ALL-CAPS tokens (acronyms, game codes), capitalised words (proper
/// nouns — game text capitalises every NPC, location and faction, so checking
/// them is all false positives), words shorter than three characters, words with
/// digits, and words already present verbatim in the source.
pub fn candidate_words(text: &str, source_text: &str) -> Vec<String> {
    let source_words: HashSet<String> = source_text
        .split_whitespace()
        .map(|t| trim_punct(t).to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    let clean = strip_markup(text);
    let mut seen: HashSet<String> = HashSet::new();
    let mut result: Vec<String> = Vec::new();

    for token in clean.split_whitespace() {
        let word = trim_punct(token);
        let char_count = word.chars().count();
        if char_count < 3 {
            continue;
        }
        let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
        if letters.is_empty() {
            continue;
        }
        // ALL-CAPS → acronym / game code.
        if letters.iter().all(|c| c.is_uppercase()) {
            continue;
        }
        // Capitalised → proper noun or sentence start.
        if letters[0].is_uppercase() {
            continue;
        }
        if word.chars().any(|c| c.is_ascii_digit()) {
            continue;
        }
        let lower = word.to_lowercase();
        if seen.contains(&lower) || source_words.contains(&lower) {
            continue;
        }
        seen.insert(lower);
        result.push(word.to_string());
    }
    result
}

/// Check one word list against a backend, returning `(word, suggestions)`.
fn check_with_backend(backend: &Backend, words: &[String]) -> Vec<(String, Vec<String>)> {
    if words.is_empty() {
        return Vec::new();
    }
    let (binary, dict) = match backend {
        Backend::Hunspell { binary, dict } => (binary.clone(), dict.clone()),
        Backend::Aspell { binary, dict } => (binary.clone(), dict.clone()),
        Backend::None => return Vec::new(),
    };

    // Hunspell/aspell pipe mode: one word per line, each answer line starts with
    // '&' (misspelled, with suggestions) or '#' (misspelled, none) or '*'.
    let mut child = match Command::new(&binary)
        .arg("-d")
        .arg(&dict)
        .arg("-a")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return Vec::new(),
    };

    {
        use std::io::Write;
        if let Some(stdin) = child.stdin.as_mut() {
            for word in words {
                let _ = writeln!(stdin, "{word}");
            }
        }
    }

    let Ok(output) = child.wait_with_output() else {
        return Vec::new();
    };
    parse_pipe_output(&String::from_utf8_lossy(&output.stdout), words)
}

/// Parse hunspell/aspell `-a` output into `(word, suggestions)` pairs.
pub fn parse_pipe_output(stdout: &str, words: &[String]) -> Vec<(String, Vec<String>)> {
    let mut errors: Vec<(String, Vec<String>)> = Vec::new();
    // The first line is the dictionary banner; answers follow in order.
    let mut answered = 0usize;
    for line in stdout.lines() {
        // Banner lines start with '@' and are not answers.
        if line.starts_with('@') || line.is_empty() {
            continue;
        }
        let Some(word) = words.get(answered) else {
            break;
        };
        answered += 1;
        if line.starts_with('*') || line.starts_with('-') || line.starts_with('+') {
            continue; // correct
        }
        if line.starts_with('&') || line.starts_with('?') {
            // "& original count offset: sug, sug, sug"
            let suggestions = line
                .split_once(':')
                .map(|(_, rest)| {
                    rest.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            errors.push((word.clone(), suggestions));
        } else if line.starts_with('#') {
            errors.push((word.clone(), Vec::new()));
        }
    }
    errors
}

/// Spell-check `text`, excluding words that appear in `source_text`.
///
/// Returns `(misspelled_word, suggestions)` pairs. Empty when no dictionary is
/// available for the language.
pub fn check_spelling(text: &str, lang: &str, source_text: &str) -> Vec<(String, Vec<String>)> {
    let backend = detect_backend(lang);
    if backend == Backend::None {
        return Vec::new();
    }
    let candidates = candidate_words(text, source_text);
    check_with_backend(&backend, &candidates)
}

/// Convenience: a set of misspelled words only.
pub fn misspelled_words(text: &str, lang: &str, source_text: &str) -> Vec<String> {
    check_spelling(text, lang, source_text)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}
