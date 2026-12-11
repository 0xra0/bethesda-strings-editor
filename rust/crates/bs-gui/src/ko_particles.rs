//! Port of `gui/ko_particle_checker.py` — deterministic Korean particle (조사)
//! agreement.
//!
//! Particle allomorphs are selected by the **받침** (final consonant) of the
//! syllable they attach to. Hangul syllables decompose arithmetically —
//! `(c - 0xAC00) % 28` is the final-consonant index, `0` meaning none — so the
//! correct particle is *computed*, never guessed. Two checks are exposed:
//!
//! * [`check_placeholder_particles`] — sound, no dictionary: a single-form
//!   particle right after a **value placeholder** is always a latent bug, since
//!   the substituted noun is unknown and the engine does no particle resolution.
//!   Korean convention is the both-form (`<Alias=Player>은(는)`).
//! * [`check_batchim_particles`] — sound only for a narrow subset, because there
//!   is no POS tagger: `가`/`과`/`로` are productive Sino-Korean noun suffixes
//!   (`모험가`, `효과`, `반응로`), `-는` is also the adnominal verb ending, and
//!   only 은/는 + 을/를 on a known multi-syllable stem has no homograph.
//!
//! Silence when the word list is absent: a checker that guesses is worse than
//! none, because the auto-fixer acts on what it reports.

/// U+AC00 (가) — first precomposed Hangul syllable.
const HANGUL_FIRST: u32 = 0xAC00;
/// U+D7A3 (힣) — last precomposed Hangul syllable.
const HANGUL_LAST: u32 = 0xD7A3;
/// 0 = no final consonant, 1..27 = ㄱ..ㅎ.
const JONGSEONG_COUNT: u32 = 28;
/// ㄹ
const JONGSEONG_RIEUL: u32 = 8;
/// Verb stems are almost always one syllable or vowel-final, so the topic
/// particle needs a longer consonant-final stem before it is judged.
const MIN_BATCHIM_STEM_SYLLABLES: usize = 2;

/// True if `ch` is a precomposed Hangul syllable block (U+AC00–U+D7A3).
pub fn is_hangul_syllable(ch: char) -> bool {
    let cp = ch as u32;
    (HANGUL_FIRST..=HANGUL_LAST).contains(&cp)
}

/// Final-consonant index: 0 = none, 1–27 = ㄱ…ㅎ. `None` if not Hangul.
pub fn jongseong_index(ch: char) -> Option<u32> {
    if !is_hangul_syllable(ch) {
        return None;
    }
    Some((ch as u32 - HANGUL_FIRST) % JONGSEONG_COUNT)
}

/// True if the Hangul syllable ends in a consonant.
pub fn has_batchim(ch: char) -> bool {
    jongseong_index(ch).map(|i| i > 0).unwrap_or(false)
}

/// True if the Hangul syllable ends in ㄹ — the (으)로 exception.
pub fn has_rieul_batchim(ch: char) -> bool {
    jongseong_index(ch) == Some(JONGSEONG_RIEUL)
}

/// One 조사 allomorph pair and the both-form written after a placeholder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParticlePair {
    /// form after a 받침
    pub consonant: &'static str,
    /// form after a vowel
    pub vowel: &'static str,
    /// convention when the preceding noun is unknown
    pub both_form: &'static str,
    /// human label
    pub role: &'static str,
    /// (으)로 is the odd one out: a ㄹ 받침 takes the vowel form 로.
    pub rieul_takes_vowel_form: bool,
}

impl ParticlePair {
    /// The correct allomorph when this pair attaches to `syllable`.
    pub fn expected_after(&self, syllable: char) -> &'static str {
        if !has_batchim(syllable) {
            return self.vowel;
        }
        if self.rieul_takes_vowel_form && has_rieul_batchim(syllable) {
            return self.vowel;
        }
        self.consonant
    }
}

pub const TOPIC: ParticlePair = ParticlePair {
    consonant: "은",
    vowel: "는",
    both_form: "은(는)",
    role: "topic",
    rieul_takes_vowel_form: false,
};
pub const SUBJECT: ParticlePair = ParticlePair {
    consonant: "이",
    vowel: "가",
    both_form: "이(가)",
    role: "subject",
    rieul_takes_vowel_form: false,
};
pub const OBJECT: ParticlePair = ParticlePair {
    consonant: "을",
    vowel: "를",
    both_form: "을(를)",
    role: "object",
    rieul_takes_vowel_form: false,
};
/// The written convention lists the vowel form first for this pair.
pub const CONJUNCTION: ParticlePair = ParticlePair {
    consonant: "과",
    vowel: "와",
    both_form: "와(과)",
    role: "conjunction",
    rieul_takes_vowel_form: false,
};
pub const INSTRUMENTAL: ParticlePair = ParticlePair {
    consonant: "으로",
    vowel: "로",
    both_form: "(으)로",
    role: "instrumental",
    rieul_takes_vowel_form: true,
};

pub const PARTICLE_PAIRS: &[ParticlePair] = &[TOPIC, SUBJECT, OBJECT, CONJUNCTION, INSTRUMENTAL];

/// 가/과/로 double as Sino-Korean noun suffixes (`모험가`, `효과`, `반응로`), which
/// no word list enumerates — judging them produces false positives the
/// auto-fixer would bake into the translation. So only 은/는 and 을/를 are checked
/// against a stem.
pub const BATCHIM_PAIRS: &[ParticlePair] = &[TOPIC, OBJECT];

/// Every accepted both-form spelling, so an already-correct string is left alone.
const BOTH_FORMS: &[&str] = &[
    "은(는)",
    "이(가)",
    "을(를)",
    "와(과)",
    "(으)로",
    "는(은)",
    "가(이)",
    "를(을)",
    "과(와)",
    "로(으로)",
];

/// One particle defect, with the exact replacement that repairs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticleIssue {
    /// "placeholder" | "batchim"
    pub kind: &'static str,
    /// char index of the particle within the checked text
    pub start: usize,
    pub end: usize,
    /// particle as written
    pub found: String,
    /// particle as it should be written
    pub expected: String,
    /// the placeholder or stem the particle attaches to
    pub context: String,
    /// "topic", "object", …
    pub role: &'static str,
}

impl ParticleIssue {
    pub fn message(&self) -> String {
        if self.kind == "placeholder" {
            format!(
                "Korean {} particle “{}” follows the runtime placeholder “{}” — the \
                 substituted noun's 받침 is unknown, so write “{}”",
                self.role, self.found, self.context, self.expected
            )
        } else {
            format!(
                "Korean {} particle “{}” disagrees with the 받침 of “{}” — expected “{}”",
                self.role, self.found, self.context, self.expected
            )
        }
    }
}

/// Surface forms of `pairs`, longest first so `으로` wins over `로`.
fn forms_longest_first(pairs: &[ParticlePair]) -> Vec<(&'static str, ParticlePair)> {
    let mut forms: Vec<(&'static str, ParticlePair)> = Vec::new();
    for p in pairs {
        forms.push((p.consonant, *p));
        forms.push((p.vowel, *p));
    }
    forms.sort_by_key(|f| std::cmp::Reverse(f.0.chars().count()));
    forms
}

fn all_forms() -> &'static Vec<(&'static str, ParticlePair)> {
    use std::sync::OnceLock;
    static FORMS: OnceLock<Vec<(&'static str, ParticlePair)>> = OnceLock::new();
    FORMS.get_or_init(|| forms_longest_first(PARTICLE_PAIRS))
}

fn batchim_forms() -> &'static Vec<(&'static str, ParticlePair)> {
    use std::sync::OnceLock;
    static FORMS: OnceLock<Vec<(&'static str, ParticlePair)>> = OnceLock::new();
    FORMS.get_or_init(|| forms_longest_first(BATCHIM_PAIRS))
}

/// Return the both-form spelling `text` starts with, if any.
fn match_both_form(text: &str) -> Option<&'static str> {
    BOTH_FORMS.iter().find(|f| text.starts_with(*f)).copied()
}

/// Return (surface_form, pair) if `text` starts with one of `forms`.
fn match_particle(
    text: &str,
    forms: &[(&'static str, ParticlePair)],
) -> Option<(&'static str, ParticlePair)> {
    forms
        .iter()
        .find(|(form, _)| text.starts_with(form))
        .copied()
}

/// Split `token` into (stem, particle_form, pair), longest particle first.
fn match_particle_suffix(
    token: &str,
    forms: &[(&'static str, ParticlePair)],
) -> Option<(String, &'static str, ParticlePair)> {
    for (form, pair) in forms {
        if token.chars().count() > form.chars().count() && token.ends_with(form) {
            let stem_len = token.len() - form.len();
            return Some((token[..stem_len].to_string(), *form, *pair));
        }
    }
    None
}

/// True when `text[start..]` begins with a value placeholder; returns its end
/// index (char index) and the matched text.
fn find_placeholders(text: &str) -> Vec<(usize, usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '<' {
            // <Alias…>, <Token…>, <Global…>, <CurrentName>, <1.Prop>,
            // <mag>, <dur>, <area>, <repetitions>, <relat…>, <basename…>
            if let Some(close) = find_char(&chars, i, '>') {
                let inner: String = chars[i + 1..close].iter().collect();
                if is_value_tag(&inner) {
                    out.push((i, close + 1, format!("<{inner}>")));
                    i = close + 1;
                    continue;
                }
            }
        } else if chars[i] == '%' {
            if let Some(end) = match_printf(&chars, i) {
                out.push((i, end, chars[i..end].iter().collect()));
                i = end;
                continue;
            }
        } else if chars[i] == '{' {
            if let Some(close) = find_char(&chars, i, '}') {
                out.push((i, close + 1, chars[i..=close].iter().collect()));
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn find_char(chars: &[char], from: usize, target: char) -> Option<usize> {
    (from..chars.len()).find(|&j| chars[j] == target)
}

/// Only tokens whose *value* is substituted at run time. Formatting tags
/// (`<b>`, `<br>`, `</font>`) wrap known text and are deliberately excluded.
fn is_value_tag(inner: &str) -> bool {
    let lower = inner.to_lowercase();
    if lower.starts_with('/') {
        return false;
    }
    let name_end = lower
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(lower.len());
    let name = &lower[..name_end];
    match name {
        "alias" | "tokenalias" | "token" | "global" => true,
        "currentname" => true,
        "mag" | "dur" | "area" | "repetitions" => inner[name_end..].is_empty(),
        "relat" | "basename" => true,
        _ => {
            // <1.Prop> style numeric member references.
            let mut chars = inner.chars();
            let starts_digit = chars.next().map(|c| c.is_ascii_digit()).unwrap_or(false);
            starts_digit && inner.contains('.')
        }
    }
}

/// Match a printf conversion specifier starting at `chars[i] == '%'`.
fn match_printf(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i + 1;
    // flags
    while j < chars.len() && "-+#0 ".contains(chars[j]) {
        j += 1;
    }
    // width
    if j < chars.len() && chars[j] == '*' {
        j += 1;
    } else {
        while j < chars.len() && chars[j].is_ascii_digit() {
            j += 1;
        }
    }
    // precision
    if j < chars.len() && chars[j] == '.' {
        j += 1;
        if j < chars.len() && chars[j] == '*' {
            j += 1;
        } else {
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
        }
    }
    if j < chars.len() && "diouxXeEfFgGcsSp".contains(chars[j]) {
        Some(j + 1)
    } else {
        None
    }
}

/// Single-form particles attached to a runtime placeholder.
///
/// Exact: no dictionary, no heuristics. A particle is only recognised when a
/// non-Hangul boundary follows it, so `<Alias=X>은행` ("X Bank") is untouched.
pub fn check_placeholder_particles(text: &str) -> Vec<ParticleIssue> {
    let chars: Vec<char> = text.chars().collect();
    let mut issues: Vec<ParticleIssue> = Vec::new();
    for (start, end, placeholder) in find_placeholders(text) {
        if end >= chars.len() {
            continue;
        }
        let tail = &chars[end..];
        let tail_str: String = tail.iter().collect();
        if match_both_form(&tail_str).is_some() {
            continue;
        }
        let Some((form, pair)) = match_particle(&tail_str, all_forms()) else {
            continue;
        };
        let form_len = form.chars().count();
        // The particle syllable must not head the next word.
        if tail.len() > form_len && is_hangul_syllable(tail[form_len]) {
            continue;
        }
        issues.push(ParticleIssue {
            kind: "placeholder",
            start: end,
            end: end + form_len,
            found: form.to_string(),
            expected: pair.both_form.to_string(),
            context: placeholder,
            role: pair.role,
        });
        let _ = start;
    }
    issues
}

/// Word-list hook: `Some(true)` = in the list, `Some(false)` = not, `None` =
/// the list is unavailable (refuse to guess).
pub type WordListFn = fn(&str) -> Option<bool>;

/// Particles whose allomorph disagrees with the stem's 받침.
///
/// Silent when `word_list` is `None`.
pub fn check_batchim_particles(text: &str, word_list: Option<WordListFn>) -> Vec<ParticleIssue> {
    let Some(is_word) = word_list else {
        return Vec::new();
    };
    let chars: Vec<char> = text.chars().collect();
    let mut issues: Vec<ParticleIssue> = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if !is_hangul_syllable(chars[i]) {
            i += 1;
            continue;
        }
        let run_start = i;
        while i < chars.len() && is_hangul_syllable(chars[i]) {
            i += 1;
        }
        let token: String = chars[run_start..i].iter().collect();

        // In the dictionary ("없는", "가을") → a word, not stem+particle. None →
        // the list is missing; refuse to guess.
        if is_word(&token) != Some(false) {
            continue;
        }
        let Some((stem, form, pair)) = match_particle_suffix(&token, batchim_forms()) else {
            continue;
        };
        // Too short to rule out a verb stem ("안" + 는).
        if stem.chars().count() < MIN_BATCHIM_STEM_SYLLABLES {
            continue;
        }
        // Can't prove this is noun + particle.
        if is_word(&stem) != Some(true) {
            continue;
        }
        let Some(last) = stem.chars().last() else {
            continue;
        };
        let expected = pair.expected_after(last);
        if form == expected {
            continue;
        }
        let stem_len = stem.chars().count();
        let start = run_start + stem_len;
        issues.push(ParticleIssue {
            kind: "batchim",
            start,
            end: start + form.chars().count(),
            found: form.to_string(),
            expected: expected.to_string(),
            context: stem,
            role: pair.role,
        });
    }
    issues
}

/// All particle issues in `text`, ordered by position.
pub fn check_particles(text: &str, word_list: Option<WordListFn>) -> Vec<ParticleIssue> {
    let mut issues = check_placeholder_particles(text);
    issues.extend(check_batchim_particles(text, word_list));
    issues.sort_by_key(|i| i.start);
    issues
}

/// Rewrite every detected particle to its correct form.
///
/// Returns `(fixed_text, descriptions)`. Applied right-to-left so earlier
/// offsets stay valid as the string changes length.
pub fn fix_particles(text: &str, word_list: Option<WordListFn>) -> (String, Vec<String>) {
    let mut issues = check_particles(text, word_list);
    if issues.is_empty() {
        return (text.to_string(), Vec::new());
    }
    let mut chars: Vec<char> = text.chars().collect();
    let mut descriptions: Vec<String> = Vec::new();
    issues.sort_by_key(|i| std::cmp::Reverse(i.start));
    for issue in &issues {
        // Replace the char range [start, end) with `expected`.
        let expected_chars: Vec<char> = issue.expected.chars().collect();
        chars.splice(issue.start..issue.end, expected_chars);
        descriptions.push(format!(
            "{}{} → {}{}",
            issue.context, issue.found, issue.context, issue.expected
        ));
    }
    descriptions.reverse();
    (chars.into_iter().collect(), descriptions)
}
