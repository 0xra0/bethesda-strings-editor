//! Ports of `tests/test_chat_apply_extraction.py` plus the chat prompt helpers.

use bs_gui::chat::{code_blocks, context_prompt, last_code_block, to_client_messages, ChatMessage};

fn assistant(content: &str) -> ChatMessage {
    ChatMessage::assistant(content)
}
fn user(content: &str) -> ChatMessage {
    ChatMessage::user(content)
}

#[test]
fn extracts_a_fenced_block() {
    let history = vec![
        user("Translate this"),
        assistant("Here is my suggestion:\n```\nПерезарядити зброю\n```"),
    ];
    assert_eq!(last_code_block(&history), "Перезарядити зброю");
}

#[test]
fn language_tag_is_not_part_of_the_suggestion() {
    let history = vec![assistant("Suggestion:\n```korean\n무기 재장전\n```")];
    assert_eq!(last_code_block(&history), "무기 재장전");
}

#[test]
fn takes_the_last_block_of_the_last_reply() {
    let history = vec![
        assistant("First idea:\n```\nOld one\n```"),
        assistant("Better:\n```\nFirst try\n```\nOr rather:\n```\nFinal answer\n```"),
    ];
    assert_eq!(last_code_block(&history), "Final answer");
}

#[test]
fn falls_back_to_an_earlier_reply() {
    // A follow-up reply with no block must not hide the suggestion above it.
    let history = vec![
        assistant("Suggestion:\n```\nПерезарядити зброю\n```"),
        assistant("Yes, that reads naturally in context."),
    ];
    assert_eq!(last_code_block(&history), "Перезарядити зброю");
}

#[test]
fn ignores_blocks_the_user_typed() {
    let history = vec![
        assistant("Suggestion:\n```\nFrom Claude\n```"),
        user("What about ```From the user```?"),
    ];
    assert_eq!(last_code_block(&history), "From Claude");
}

#[test]
fn multiline_block_keeps_its_line_breaks() {
    let history = vec![assistant("```\nLine one\nLine two\n```")];
    assert_eq!(last_code_block(&history), "Line one\nLine two");
}

#[test]
fn no_block_returns_empty() {
    let history = vec![assistant("I would leave this string untranslated.")];
    assert_eq!(last_code_block(&history), "");
}

#[test]
fn empty_history_returns_empty() {
    let empty: Vec<ChatMessage> = Vec::new();
    assert_eq!(last_code_block(&empty), "");
}

#[test]
fn code_blocks_returns_all_in_order() {
    let blocks = code_blocks("a\n```\none\n```\nb\n```uk\ntwo\n```");
    assert_eq!(blocks, ["one", "two"]);
}

#[test]
fn context_prompt_without_translation_asks_for_one() {
    let prompt = context_prompt("Reload your weapon.", "", "uk", "en");
    assert!(prompt.contains("Reload your weapon."));
    assert!(prompt.contains("Ukrainian"));
    assert!(prompt.contains("needs a Ukrainian translation"));
}

#[test]
fn context_prompt_with_translation_asks_for_a_review() {
    let prompt = context_prompt("Reload your weapon.", "Перезарядіть зброю", "uk", "en");
    assert!(prompt.contains("Source: Reload your weapon."));
    assert!(prompt.contains("Translation: Перезарядіть зброю"));
    assert!(prompt.contains("Review it"));
}

#[test]
fn client_messages_preserve_roles_and_order() {
    let history = vec![user("q1"), assistant("a1"), user("q2")];
    let messages = to_client_messages(&history);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].0, "user");
    assert_eq!(messages[1].0, "assistant");
    assert_eq!(messages[2].1, "q2");
}

// ── API key storage ────────────────────────────────────────────────────────

#[test]
fn api_key_round_trip_and_obfuscation() {
    // The on-disk form must not contain the key verbatim.
    let key = "sk-ant-secret-value-123";
    let obfuscated = {
        // Exercise the public API through a temp HOME so the real config is
        // never touched.
        let dir = tempfile::tempdir().unwrap();
        let previous = std::env::var_os("XDG_CONFIG_HOME");
        std::env::set_var("XDG_CONFIG_HOME", dir.path());
        bs_gui::settings::save_claude_api_key(key).unwrap();
        // With an OS keyring the key lives there and no file is written. On
        // headless machines the encrypted file fallback is used instead.
        let stored = std::fs::read_to_string(
            dir.path().join("bethesda-strings-editor-rs/claude-api-key"),
        )
        .ok();
        if let Some(text) = &stored {
            assert!(!text.is_empty());
            assert!(!text.contains(key), "the key must not be stored verbatim");
        }
        let loaded = bs_gui::settings::load_claude_api_key();
        assert_eq!(
            loaded.as_deref(),
            Some(key),
            "round-trip must recover the key"
        );
        match previous {
            Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
        stored.unwrap_or_default()
    };
    let _ = obfuscated;
}
