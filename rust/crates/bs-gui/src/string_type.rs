//! Port of `gui/string_type_detector.py` — classify a localization string
//! into a content type (for display icons / filtering).

/// Content types a localization string can fall into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StringType {
    /// speech / conversation
    Dialogue,
    /// objective / mission text
    Quest,
    /// long document / lore book
    Book,
    /// note / letter / journal entry
    Note,
    /// in-game computer terminal text
    Terminal,
    /// interface label / button / menu item
    Ui,
    /// technical string with format markers
    System,
    /// unclassified
    Unknown,
}

impl StringType {
    /// Human-readable display name (mirrors `_DISPLAY`).
    pub fn display(&self) -> &'static str {
        match self {
            StringType::Dialogue => "Dialogue",
            StringType::Quest => "Quest",
            StringType::Book => "Book",
            StringType::Note => "Note",
            StringType::Terminal => "Terminal",
            StringType::Ui => "Interface",
            StringType::System => "System",
            StringType::Unknown => "Unclassified",
        }
    }

    /// Icon glyph for the table (stands in for the Phosphor SVG icons).
    pub fn glyph(&self) -> &'static str {
        match self {
            StringType::Dialogue => "💬",
            StringType::Quest => "⚑",
            StringType::Book => "📖",
            StringType::Note => "📝",
            StringType::Terminal => "🖥",
            StringType::Ui => "🔘",
            StringType::System => "⚙",
            StringType::Unknown => "?",
        }
    }
}

/// Imperative verbs that usually open quest objectives.
const QUEST_STARTERS: &[&str] = &[
    "Find",
    "Retrieve",
    "Investigate",
    "Explore",
    "Defeat",
    "Survive",
    "Collect",
    "Reach",
    "Locate",
    "Search",
    "Kill",
    "Destroy",
    "Protect",
    "Escort",
    "Steal",
    "Hack",
    "Repair",
    "Build",
    "Craft",
    "Complete",
    "Talk to",
    "Speak with",
    "Report",
    "Return",
    "Deliver",
    "Activate",
    "Disable",
    "Access",
    "Follow",
    "Clear",
    "Scan",
    "Use",
    "Dock",
    "Board",
    "Land",
    "Eliminate",
    "Rescue",
    "Sabotage",
    "Acquire",
];

/// Contractions that mark conversational speech.
const CONTRACTIONS: &[&str] = &[
    "I've",
    "I'm",
    "I'll",
    "I'd",
    "you've",
    "you're",
    "you'll",
    "don't",
    "can't",
    "won't",
    "isn't",
    "wasn't",
    "weren't",
    "haven't",
    "hadn't",
    "wouldn't",
    "couldn't",
    "shouldn't",
    "that's",
    "it's",
    "what's",
    "there's",
    "here's",
    "let's",
];

fn has_format_marker(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("<alias=")
        || lower.contains("<globalvalue=")
        || lower.contains("[plyr]")
        || has_printf(text)
        || has_numeric_placeholder(text)
        || lower.contains("<font")
        || lower.contains("<color")
}

/// `%s` / `%d` / `%2$s` printf-style specifiers.
fn has_printf(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_digit()) {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'$' {
                j += 1;
            }
            if j < bytes.len() && matches!(bytes[j], b's' | b'd' | b'f') {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// `{N}` placeholders.
fn has_numeric_placeholder(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(close) = text[i..].find('}') {
                let inner = &text[i + 1..i + close];
                if !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit()) {
                    return true;
                }
                i += close;
            }
        }
        i += 1;
    }
    false
}

fn has_br_tag(text: &str) -> bool {
    let lower = text.to_lowercase();
    // <br> or <br/>
    if let Some(pos) = lower.find("<br") {
        let after = &lower[pos + 3..];
        let after = after.trim_start_matches(['/', ' ']);
        return after.starts_with('>');
    }
    false
}

fn starts_with_quest_verb(stripped: &str) -> bool {
    let lower = stripped.to_lowercase();
    QUEST_STARTERS
        .iter()
        .any(|v| lower.starts_with(&v.to_lowercase()))
}

fn has_contraction(stripped: &str) -> bool {
    // Word-boundary match, case-insensitive.
    let lower = stripped.to_lowercase();
    CONTRACTIONS.iter().any(|c| {
        let c = c.to_lowercase();
        find_word(&lower, &c)
    })
}

fn find_word(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let before_ok = abs == 0
            || !haystack[..abs]
                .chars()
                .next_back()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        let after = abs + needle.len();
        let after_ok = after >= haystack.len()
            || !haystack[after..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn ends_with_interjection(stripped: &str) -> bool {
    stripped.ends_with('?')
        || stripped.ends_with('!')
        || stripped.ends_with("?\"")
        || stripped.ends_with("!\"")
}

/// Classify a localization string into a content type.
///
/// `file_ext` is the lowercase extension without dot (`"strings"`,
/// `"dlstrings"`, `"ilstrings"`).
pub fn classify(text: &str, file_ext: &str) -> StringType {
    if text.is_empty() {
        return StringType::Ui;
    }

    let stripped = text.trim();
    let length = stripped.chars().count();

    // 1. System — game markup / format specifiers
    if has_format_marker(text) {
        return StringType::System;
    }

    // 2. Terminal — HTML line-breaks / in-game computer screens
    if has_br_tag(text) {
        return StringType::Terminal;
    }

    // 3. Book — long, multi-paragraph narrative
    if length > 350 && (text.contains("\n\n") || text.matches('\n').count() >= 3) {
        return StringType::Book;
    }

    // 4. Note — medium multi-line text (letter, journal)
    if (100 < length) && (length <= 900) && text.contains('\n') {
        return StringType::Note;
    }

    // 5. UI — very short label with no sentence-ending punctuation
    if length <= 40 && !stripped.contains(['.', '?', '!']) {
        return StringType::Ui;
    }
    if length <= 20 {
        return StringType::Ui;
    }

    // 6. Quest — starts with an imperative action verb
    if starts_with_quest_verb(stripped) {
        return StringType::Quest;
    }

    // 7. Book — plain long text without newlines
    if length > 600 {
        return StringType::Book;
    }

    // 8. File-extension hint for borderline cases
    if file_ext == "dlstrings" {
        return StringType::Dialogue;
    }
    if file_ext == "ilstrings" {
        return StringType::Ui;
    }

    // 9. Dialogue — contractions / speech / interrogative
    if has_contraction(stripped) {
        return StringType::Dialogue;
    }
    if ends_with_interjection(stripped) && length < 300 {
        return StringType::Dialogue;
    }

    StringType::Unknown
}
