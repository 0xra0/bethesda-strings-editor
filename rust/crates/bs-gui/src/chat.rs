//! Port of the *logic* half of `gui/claude_chat_panel.py`: the chat transcript
//! model, the "Use as Translation" code-block extraction, and the system prompt.
//!
//! The extraction reads the **stored history**, never the rendered transcript:
//! the panel rewrites every fence into a formatted block before display, so the
//! rendered text contains no backticks at all and scanning it could only ever
//! report "no code block found" — while the button's enable check ran against
//! the raw reply and lit up anyway.

use serde::{Deserialize, Serialize};

/// One chat turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// "user" or "assistant"
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn user(content: &str) -> Self {
        Self {
            role: "user".into(),
            content: content.into(),
        }
    }

    pub fn assistant(content: &str) -> Self {
        Self {
            role: "assistant".into(),
            content: content.into(),
        }
    }
}

/// System prompt for the chat assistant.
pub const CHAT_SYSTEM_PROMPT: &str = "\
You are a localization consultant for Bethesda Starfield translations. \
Help the translator choose the best wording for a game string: explain nuance, \
register and terminology, and when you propose a final translation put it in a \
fenced code block so it can be applied with one click.";

/// Extract every fenced block from one message, in order.
///
/// A fence is ``` optionally followed by a language tag on the same line, then
/// the body, then a closing fence.
pub fn code_blocks(content: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut rest = content;
    while let Some(open) = rest.find("```") {
        let after_open = &rest[open + 3..];
        // The language tag runs to the end of the line (if any).
        let body_start = match after_open.find('\n') {
            Some(nl) => {
                // A fence may also close on the same line (` ```text``` `).
                if let Some(close) = after_open[..nl].find("```") {
                    let inner = after_open[..close].trim();
                    blocks.push(inner.to_string());
                    rest = &after_open[close + 3..];
                    continue;
                }
                nl + 1
            }
            None => {
                // No newline at all: the body is whatever precedes the closing
                // fence (or nothing).
                match after_open.find("```") {
                    Some(close) => {
                        blocks.push(after_open[..close].trim().to_string());
                        rest = &after_open[close + 3..];
                        continue;
                    }
                    None => break,
                }
            }
        };
        let body = &after_open[body_start..];
        let Some(close) = body.find("```") else { break };
        // Trim one trailing newline, as the regex's `\n?` does.
        let mut inner = &body[..close];
        if let Some(stripped) = inner.strip_suffix('\n') {
            inner = stripped;
        }
        blocks.push(inner.trim().to_string());
        rest = &body[close + 3..];
    }
    blocks
}

/// Return the last fenced block the assistant sent, or "" if there is none.
pub fn last_code_block(history: &[ChatMessage]) -> String {
    for message in history.iter().rev() {
        if message.role != "assistant" {
            continue;
        }
        let blocks = code_blocks(&message.content);
        if let Some(last) = blocks.last() {
            return last.trim().to_string();
        }
    }
    String::new()
}

/// Context line describing the string under discussion, prepended to the first
/// user turn so the assistant sees what it is talking about.
pub fn context_prompt(
    source: &str,
    translation: &str,
    target_lang: &str,
    source_lang: &str,
) -> String {
    let target = crate::prompts::lang_display(target_lang);
    let source_name = crate::prompts::lang_display(source_lang);
    if translation.trim().is_empty() {
        format!(
            "Here is a {source_name} game string that needs a {target} translation:\n\n\
             {source}\n\nSuggest the best {target} translation and explain the choices briefly."
        )
    } else {
        format!(
            "Here is a {source_name} game string and its current {target} translation:\n\n\
             Source: {source}\nTranslation: {translation}\n\n\
             Review it and, if it can be improved, give the better {target} version."
        )
    }
}

/// Flatten the transcript into the (role, text) pairs the API/CLI clients take.
pub fn to_client_messages(history: &[ChatMessage]) -> Vec<(String, String)> {
    history
        .iter()
        .map(|m| (m.role.clone(), m.content.clone()))
        .collect()
}
