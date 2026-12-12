//! Per-language word-frequency checkers — the port of `_word_checker_base.py`
//! and the ten thin `*_word_checker.py` wrappers around it.
//!
//! Python needs one module per language because each imports its own data
//! file at module scope; Rust needs one parameterized backend instead.
//! [`dict_name_for_lang`] maps the locale codes `quality_checker.py`'s
//! `_LATIN_CHECKER_MAP` keys on (plus `ru`, which Python reaches through the
//! Russian-leak path rather than the coverage map) to the frequency-list
//! file names `scripts/download_lang_dicts.py` downloads into `data/`.
//!
//! The backend is lazy and thread-safe, exactly like the Python
//! `WordChecker`: the first caller loads the file once behind a `Mutex`, a
//! failed load is remembered so a missing `data/` file never turns into a
//! retry storm, and [`WordChecker::is_loaded`] gates every caller the way
//! `dict_loaded()` does. Guessing is worse than silence here, because a
//! coverage report is shown as a defect — `word_in` therefore returns
//! `None`, never `Some(false)`, when no dictionary is available.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::quality::{QualityIssue, SEVERITY_WARNING};

/// Map a target-language code or name to its `data/` frequency-list file.
/// `None` for languages with no bundled list — `en` reaches the English
/// list through the leak path, not the coverage map (see `quality.rs`).
pub fn dict_name_for_lang(lang: &str) -> Option<&'static str> {
    Some(match lang.to_lowercase().as_str() {
        "de" | "de_de" | "german" => "german_words.txt",
        "es" | "es_es" | "spanish" => "spanish_words.txt",
        "fr" | "fr_fr" | "french" => "french_words.txt",
        "it" | "it_it" | "italian" => "italian_words.txt",
        "pl" | "pl_pl" | "polish" => "polish_words.txt",
        "pt" | "ptbr" | "pt_br" | "portuguese" => "portuguese_words.txt",
        "ru" | "ru_ru" | "russian" => "russian_words.txt",
        "uk" | "uk_ua" | "ukrainian" => "ukrainian_words.txt",
        "ko" | "ko_kr" | "korean" => "korean_words.txt",
        _ => return None,
    })
}

/// The display name `quality_checker.py`'s `_LATIN_CHECKER_MAP` carries,
/// for issue messages ("Low German vocabulary coverage …").
pub fn display_name_for_lang(lang: &str) -> Option<&'static str> {
    Some(match lang.to_lowercase().as_str() {
        "de" | "de_de" | "german" => "German",
        "es" | "es_es" | "spanish" => "Spanish",
        "fr" | "fr_fr" | "french" => "French",
        "it" | "it_it" | "italian" => "Italian",
        "pl" | "pl_pl" | "polish" => "Polish",
        "pt" | "ptbr" | "pt_br" | "portuguese" => "Portuguese",
        "ru" | "ru_ru" | "russian" => "Russian",
        "uk" | "uk_ua" | "ukrainian" => "Ukrainian",
        "ko" | "ko_kr" | "korean" => "Korean",
        _ => return None,
    })
}

/// Characters stripped from a token before lookup — mirrors the Python
/// `token.strip(".,!?-:;«»\"'()[]{}…—–")` in every consumer. Spaces are
/// deliberately **not** in the set: Python leaves them on, so a whitespace
/// token is "in no dictionary" (`Some(false)`), not "no dictionary".
const PUNCT: &str = ".,!?-:;«»\"'()[]{}…—–";

/// Minimum token length both Python checks filter on.
const MIN_TOKEN_LEN: usize = 4;

/// Minimum dictionary word length the loader accepts (Python
/// `WordChecker.__init__`'s `min_word_len=3`).
const MIN_DICT_WORD_LEN: usize = 3;

/// Minimum sample size both Python checks require before trusting a
/// coverage estimate.
pub const MIN_SAMPLE: usize = 8;

/// Coverage below which a sample is reported — Python's `coverage < 0.25`
/// (Ukrainian) and `< 0.25` (Latin) tails are the same constant.
pub const LOW_COVERAGE: f32 = 0.25;

/// Candidates for `data/<filename>`, probed in order. `data/` beside the
/// working directory serves a source checkout run from the repo root;
/// `../data/` serves one run from `rust/`; the `CARGO_MANIFEST_DIR` path
/// serves `cargo test`, whose working directory is the crate dir
/// (`crates/bs-gui`, so `../../..` is the repo root) and which must find
/// the lists or the coverage tests would silently skip instead of testing;
/// the executable-relative path serves a packaged build, which ships
/// `data/` next to the binary. A candidate that does not exist is simply
/// not a hit — the compile-time path costs nothing at runtime.
fn paths_for(filename: &str) -> Vec<PathBuf> {
    let mut paths = vec![
        Path::new("data").join(filename),
        Path::new("..").join("data").join(filename),
    ];
    if let Ok(dir) = std::env::var("CARGO_MANIFEST_DIR") {
        paths.push(
            Path::new(&dir)
                .join("..")
                .join("..")
                .join("..")
                .join("data")
                .join(filename),
        );
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("data").join(filename));
        }
    }
    paths
}

/// Load a word list — `"word"` or `"word count"` per line, both handled.
/// `None` when no candidate file exists or every candidate is empty.
fn load_words(filename: &str) -> Option<HashSet<String>> {
    for path in paths_for(filename) {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let words: HashSet<String> = text
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .map(|w| w.to_lowercase())
            .filter(|w| w.chars().count() >= MIN_DICT_WORD_LEN)
            .filter(|w| w.chars().all(|c| c.is_alphabetic()))
            .collect();
        if !words.is_empty() {
            return Some(words);
        }
    }
    None
}

/// Lazy load state — `NotAttempted` until the first probe, `Failed` when no
/// list was found (remembered, so a missing `data/` file never turns into
/// a retry storm — Python's `_failed`), `Loaded` with the parsed set.
enum LoadState {
    NotAttempted,
    Failed,
    Loaded(HashSet<String>),
}

/// Thread-safe lazy-loaded word list for one language — the port of
/// `gui/_word_checker_base.WordChecker`.
pub struct WordChecker {
    filename: &'static str,
    lang: &'static str,
    state: Mutex<LoadState>,
}

impl WordChecker {
    fn new(filename: &'static str, lang: &'static str) -> WordChecker {
        WordChecker {
            filename,
            lang,
            state: Mutex::new(LoadState::NotAttempted),
        }
    }

    /// One checker per language file, shared by every caller — the
    /// module-level `_checker = _WC(...)` singleton of each Python wrapper,
    /// so `de` and `german` resolve to the same loaded list.
    pub fn shared(lang: &str) -> Option<&'static WordChecker> {
        static SHARED: OnceLock<Mutex<std::collections::HashMap<&'static str, &'static WordChecker>>> =
            OnceLock::new();
        let filename = dict_name_for_lang(lang)?;
        let map: &'static Mutex<std::collections::HashMap<&'static str, &'static WordChecker>> =
            SHARED.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
        let mut guard = map.lock().ok()?;
        // Heap-allocate and leak each checker, so the map owns only a
        // &'static pointer: a later insert can rehash the map without ever
        // invalidating a &'static WordChecker handed out earlier. Reuse the
        // existing entry — a second insert would drop a loaded dict.
        Some(*guard.entry(filename).or_insert_with(|| {
            let leaked: &'static WordChecker = Box::leak(Box::new(WordChecker::new(
                filename,
                display_name_for_lang(lang).unwrap_or(filename),
            )));
            leaked
        }))
    }

    /// Run `f` with the loaded set, holding the lock for the duration —
    /// the guard never escapes, so `&HashSet` can be handed to `f` safely.
    /// `None` when the load failed or is impossible.
    fn with_dict<R>(&self, f: impl FnOnce(&HashSet<String>) -> R) -> Option<R> {
        let mut state = self.state.lock().ok()?;
        if matches!(&*state, LoadState::NotAttempted) {
            *state = match load_words(self.filename) {
                Some(words) => LoadState::Loaded(words),
                None => LoadState::Failed,
            };
        }
        match &*state {
            LoadState::Loaded(words) => Some(f(words)),
            LoadState::Failed | LoadState::NotAttempted => None,
        }
    }

    /// The display name of this checker's language.
    pub fn lang(&self) -> &'static str {
        self.lang
    }

    /// `dict_loaded()` — True when the list was found and parsed.
    pub fn is_loaded(&self) -> bool {
        self.with_dict(|_| ()).is_some()
    }

    /// `word_in(word)` — `None` when the dict is unavailable, so callers
    /// never treat "no dictionary" as "not a word". Punctuation is
    /// stripped and the token lowercased first; an empty result (Python's
    /// falsy check) is `None` too.
    pub fn word_in(&self, word: &str) -> Option<bool> {
        // Outer None: no dictionary. Inner None: empty after stripping —
        // Python's falsy check. Both flatten to the caller's None.
        self.with_dict(|dict| {
            let cleaned = word.trim_matches(|c| PUNCT.contains(c)).to_lowercase();
            if cleaned.is_empty() {
                None
            } else {
                Some(dict.contains(&cleaned))
            }
        })
        .flatten()
    }

    /// `text_has_words(text, threshold)` — at least `threshold` recognised
    /// words. Skips the same tokens the Python base class skips: tokens
    /// shorter than 4 chars, non-alphabetic tokens, and anything starting
    /// with an uppercase char (proper nouns and ALL-CAPS both fall under
    /// Python's `raw[0].isupper() or raw.isupper()`).
    pub fn text_has_words(&self, text: &str, threshold: usize) -> bool {
        if text.is_empty() {
            return false;
        }
        self.with_dict(|dict| {
            let mut hits = 0;
            for token in text.split_whitespace() {
                let raw = token.trim_matches(|c| PUNCT.contains(c));
                if raw.chars().count() < MIN_TOKEN_LEN {
                    continue;
                }
                if !raw.chars().all(|c| c.is_alphabetic()) {
                    continue;
                }
                if raw.chars().next().is_some_and(|c| c.is_uppercase()) {
                    continue;
                }
                if dict.contains(&raw.to_lowercase()) {
                    hits += 1;
                    if hits >= threshold {
                        return true;
                    }
                }
            }
            false
        })
        .unwrap_or(false)
    }
}

/// The port of `QualityChecker._check_latin_coverage` — warn when a
/// translation has low target-language vocabulary coverage, indicating
/// untranslated or wrong-language output. Fires only when the word list is
/// loaded and the sample is ≥ [`MIN_SAMPLE`] tokens.
///
/// `uk` is handled by `quality.rs`'s own Ukrainian-coverage check (it has
/// Ukrainian-exclusive characters as a definitive signal, which the generic
/// path must not double-report); every other listed language goes here.
///
/// The token filter differs from [`WordChecker::text_has_words`] in one
/// deliberate way, mirroring Python: capitalized proper nouns **stay in the
/// sample** (only `raw.isupper()` is skipped), because a proper noun the
/// dictionary misses is exactly the false signal this check reports on —
/// Python's `word_is_X(w) is True` counts them as unrecognized.
impl WordChecker {
    /// Compute the [`LOW_TARGET_COVERAGE`] issue for `translated` against
    /// this checker's dictionary — `None` means "no issue" *or* "cannot
    /// judge" (sample below [`MIN_SAMPLE`]); the caller treats both as pass,
    /// because a coverage report is shown as a defect and guessing is worse
    /// than silence. The dictionary is locked once for the whole sample —
    /// a per-word `word_in` probe would re-lock for every token.
    ///
    /// The token filter mirrors Python's `_check_latin_coverage` and
    /// deliberately differs from [`WordChecker::text_has_words`]: only
    /// `raw.isupper()` is skipped here, so **capitalized proper nouns stay
    /// in the sample** — a proper noun the dictionary misses is exactly the
    /// false signal this check reports on.
    fn coverage_issue(&self, translated: &str) -> Option<QualityIssue> {
        self.with_dict(|dict| {
            let sample: Vec<String> = translated
                .split_whitespace()
                .map(|token| token.trim_matches(|c| PUNCT.contains(c)))
                .filter(|raw| raw.chars().count() >= MIN_TOKEN_LEN)
                .filter(|raw| raw.chars().all(|c| c.is_alphabetic()))
                .filter(|raw| !raw.chars().all(|c| c.is_uppercase()))
                .map(|raw| raw.to_lowercase())
                .collect();
            if sample.len() < MIN_SAMPLE {
                return None; // sample too small for a reliable estimate
            }
            let recognized = sample.iter().filter(|w| dict.contains(*w)).count();
            let coverage = recognized as f32 / sample.len() as f32;
            if coverage >= LOW_COVERAGE {
                return None;
            }
            Some(QualityIssue {
                severity: SEVERITY_WARNING.to_string(),
                code: "LOW_TARGET_COVERAGE".into(),
                message: format!(
                    "Low {} vocabulary coverage ({}/{} words recognized, {:.0}%) — \
                     may be untranslated or wrong language",
                    self.lang,
                    recognized,
                    sample.len(),
                    coverage * 100.0,
                ),
                detail: String::new(),
            })
        })
        .flatten()
    }
}

/// The port of `QualityChecker._check_latin_coverage` — warns when a
/// translation has low target-language vocabulary coverage, indicating
/// untranslated or wrong-language output. `uk` is handled by `quality.rs`'s
/// dedicated Ukrainian-coverage check (it has Ukrainian-exclusive characters
/// as a definitive signal, which the generic path must not double-report).
pub fn check_coverage(translated: &str, target_lang: &str) -> Option<QualityIssue> {
    let lang = target_lang.to_lowercase();
    if lang.starts_with("uk") || lang == "ukrainian" {
        return None; // quality.rs's dedicated check owns Ukrainian
    }
    WordChecker::shared(&lang)?.coverage_issue(translated)
}

/// The port of `gui/ru_word_checker.text_has_russian_words` — True when the
/// text carries at least `threshold` recognised Russian words. Used by
/// `quality.rs` to flag Cyrillic leaked into a non-Russian target.
pub fn text_has_russian_words(text: &str, threshold: usize) -> bool {
    match WordChecker::shared("ru") {
        Some(c) => c.text_has_words(text, threshold),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wc_with_words(words: &[&str]) -> WordChecker {
        WordChecker::new(
            "test_words.txt",
            "Test",
        )
        .with_test_dict(words)
    }

    fn wc_without_dict() -> WordChecker {
        WordChecker::new("definitely-missing-words.txt", "Test")
    }

    impl WordChecker {
        /// Test-only: seed the dict directly, bypassing the file probe.
        fn with_test_dict(self, words: &[&str]) -> WordChecker {
            let set: HashSet<String> = words.iter().map(|w| w.to_lowercase()).collect();
            *crate::poison::lock(&self.state) = LoadState::Loaded(set);
            self
        }
    }

    #[test]
    fn dict_name_covers_the_python_checker_map() {
        assert_eq!(dict_name_for_lang("de"), Some("german_words.txt"));
        assert_eq!(dict_name_for_lang("german"), Some("german_words.txt"));
        assert_eq!(dict_name_for_lang("ptbr"), Some("portuguese_words.txt"));
        assert_eq!(dict_name_for_lang("ru_ru"), Some("russian_words.txt"));
        assert_eq!(dict_name_for_lang("fr_fr"), Some("french_words.txt"));
        assert_eq!(dict_name_for_lang("en"), None);
        assert_eq!(dict_name_for_lang("zz"), None);
    }

    #[test]
    fn word_in_is_none_without_a_dictionary() {
        let wc = wc_without_dict();
        assert_eq!(wc.word_in("Haus"), None);
        assert!(!wc.is_loaded());
        assert!(!wc.text_has_words("Haus und Baum", 2));
    }

    #[test]
    fn word_in_normalises_punct_and_case() {
        let wc = wc_with_words(&["haus", "baum", "und"]);
        assert_eq!(wc.word_in("Haus"), Some(true));
        assert_eq!(wc.word_in("\"Haus,\""), Some(true));
        assert_eq!(wc.word_in("…Haus…"), Some(true));
        assert_eq!(wc.word_in("Häuser"), Some(false));
        assert_eq!(wc.word_in("123"), Some(false));
        // Spaces are not in PUNCT — Python leaves them on, so a whitespace
        // token is "in no dictionary", not "no dictionary".
        assert_eq!(wc.word_in("   "), Some(false));
        assert_eq!(wc.word_in(""), None);
    }

    #[test]
    fn text_has_words_skips_proper_nouns_caps_short_and_punct() {
        let wc = wc_with_words(&["haus", "baum", "und", "wald", "sehr"]);
        // Lowercase prose: haus, baum, wald, sehr count (und/gut are < 4).
        assert!(wc.text_has_words("haus baum und wald sehr gut", 4));
        // Proper nouns, ALL-CAPS and short tokens are all skipped — only
        // "baum und" survive as candidates and "baum" alone hits once.
        assert!(!wc.text_has_words("Haus HAUS a, Baum und", 4));
        assert!(!wc.text_has_words("", 1));
    }

    #[test]
    fn shared_returns_one_checker_per_language() {
        let a = WordChecker::shared("de").unwrap() as *const WordChecker;
        let b = WordChecker::shared("german").unwrap() as *const WordChecker;
        assert_eq!(a, b, "de and german share one loaded list");
        let c = WordChecker::shared("fr").unwrap() as *const WordChecker;
        assert_ne!(a, c, "a different language gets its own checker");
    }

    #[test]
    fn coverage_flags_unrecognized_language_output() {
        // Seeded dict: none of the English content words are in it, so the
        // sample recognizes 0/9 = 0% < 25% — flagged. "The" is kept in the
        // sample by the filter (only ALL-CAPS is skipped, Python-faithful),
        // but at 3 chars it never survives MIN_TOKEN_LEN anyway.
        let wc = wc_with_words(&["haus", "baum", "wald", "sehr", "und", "heute", "immer"]);
        let english = "The player has found a very strong weapon inside the castle today";
        let issue = wc.coverage_issue(english).expect("0/9 recognized must flag");
        assert_eq!(issue.severity, SEVERITY_WARNING);
        assert_eq!(issue.code, "LOW_TARGET_COVERAGE");
        assert!(issue.message.contains("Test")); // the seeded checker's name
        assert!(issue.message.contains("untranslated or wrong language"));
    }

    #[test]
    fn coverage_passes_when_recognition_is_high() {
        // Sample: spieler, eine, sehr, starke, waffe, alten, burg, gefunden
        // (der/hat/in are < 4 chars) — 7/8 = 87% ≥ 25% → pass. "Der" and
        // "Burg" are capitalized but stay in the sample (Python-faithful).
        let wc = wc_with_words(&[
            "spieler", "starke", "waffe", "alten", "gefunden", "eine", "sehr",
        ]);
        let german = "Der Spieler hat eine sehr starke Waffe in der alten Burg gefunden";
        assert!(wc.coverage_issue(german).is_none());
    }

    #[test]
    fn coverage_needs_eight_tokens() {
        // Seven valid candidates — below MIN_SAMPLE regardless of the dict,
        // so no judgement is made (guessing is worse than silence).
        let wc = wc_with_words(&["baum", "wald"]);
        let english = "Haus player has found a very strong weapon";
        assert!(wc.coverage_issue(english).is_none());
    }

    #[test]
    fn coverage_skips_all_caps_game_codes() {
        // Seeded with two words: "Haus wald" are the only non-ALL-CAPS
        // tokens — sample 2 < 8 → no judgement. Without the ALL-CAPS skip
        // the seven game codes would pad the sample to 9 with 2/9 = 22%
        // coverage — a false LOW_TARGET_COVERAGE flag on what is really a
        // two-word sample padded with game codes.
        let wc = wc_with_words(&["haus", "wald"]);
        let text = "Haus wald NAME QUEST ITEM FLAG MODE TEXT USER";
        assert!(wc.coverage_issue(text).is_none());
    }

    #[test]
    fn shared_german_integration_smoke() {
        // Integration against the real data/german_words.txt — a full 50k
        // subtitle list whose tail leaks English loanwords ("the 1",
        // "technology 62"). Python's loader adds every line too, so both
        // implementations share that weakness, and no Python test pins
        // LOW_TARGET_COVERAGE against it. Real German prose passes
        // regardless — loanwords can only raise recognized coverage, never
        // lower it — while for English text the outcome depends on the
        // tail, so only the smoke property is asserted: the probe answers
        // without panicking.
        let wc = WordChecker::shared("de").unwrap();
        if !wc.is_loaded() {
            return; // word lists are optional data — skip when absent
        }
        let german = "Der Spieler hat eine sehr starke Waffe in der alten Burg gefunden";
        assert!(wc.coverage_issue(german).is_none());
        let _ = wc.coverage_issue(
            "The player has found a very strong weapon inside the old castle today",
        );
    }

    #[test]
    fn coverage_delegates_ukrainian_to_quality_rs() {
        // The dedicated Ukrainian check owns uk — the generic path must
        // never double-report it, dict loaded or not.
        assert!(check_coverage("ganz beliebiges sample hier", "uk").is_none());
        assert!(check_coverage("ganz beliebiges sample hier", "ukrainian").is_none());
    }

    #[test]
    fn russian_helper_is_threaded_through_the_shared_checker() {
        // Smoke check: the helper answers through the same backend without
        // panicking, whatever the state of data/russian_words.txt.
        let _ = text_has_russian_words("дом лес вода", 2);
    }
}
