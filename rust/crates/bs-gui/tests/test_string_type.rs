//! Tests for the string-type classifier port.

use bs_gui::string_type::{classify, StringType};

#[test]
fn empty_is_ui() {
    assert_eq!(classify("", "strings"), StringType::Ui);
}

#[test]
fn format_markers_are_system() {
    for text in [
        "<Alias=Player> ready",
        "<GlobalValue=Q_Target> reached",
        "[PLYR] takes damage",
        "Level %d reached",
        "{5} items",
        "<font size=\"18\">x</font>",
    ] {
        assert_eq!(classify(text, "strings"), StringType::System, "{text}");
    }
}

#[test]
fn br_tags_are_terminal() {
    assert_eq!(
        classify("Line one<br>Line two", "strings"),
        StringType::Terminal
    );
    assert_eq!(
        classify("Line one<br/>Line two", "strings"),
        StringType::Terminal
    );
}

#[test]
fn long_multiparagraph_is_book() {
    let text = format!("{}\n\n{}", "word ".repeat(80), "word ".repeat(80));
    assert_eq!(classify(&text, "strings"), StringType::Book);
}

#[test]
fn medium_multiline_is_note() {
    let text = format!("{}\n{}", "word ".repeat(30), "more words here\nand more");
    assert_eq!(classify(&text, "strings"), StringType::Note);
}

#[test]
fn short_labels_are_ui() {
    for text in ["Continue", "Отмена", "Settings", "AP", "Ship Parts"] {
        assert_eq!(classify(text, "strings"), StringType::Ui, "{text}");
    }
}

#[test]
fn imperative_starters_are_quest() {
    // Long enough to escape the UI gate (>40 chars).
    let text = "Retrieve the experimental prototype from the abandoned research station";
    assert_eq!(classify(text, "strings"), StringType::Quest);
}

#[test]
fn contractions_are_dialogue() {
    let text = "I've been meaning to tell you something important about the colony";
    assert_eq!(classify(text, "strings"), StringType::Dialogue);
}

#[test]
fn interrogative_is_dialogue() {
    let text = "Are you absolutely certain that this is the right course of action here?";
    assert_eq!(classify(text, "strings"), StringType::Dialogue);
}

#[test]
fn file_extension_hint_for_borderline() {
    // 41..100 chars, no punctuation/contractions → borderline.
    let text = "Standard magnetic charge coil assembly for industrial use required";
    assert_eq!(classify(text, "dlstrings"), StringType::Dialogue);
    assert_eq!(classify(text, "ilstrings"), StringType::Ui);
}

#[test]
fn display_names_and_glyphs() {
    assert_eq!(StringType::Dialogue.display(), "Dialogue");
    assert_eq!(StringType::Ui.display(), "Interface");
    assert!(!StringType::Ui.glyph().is_empty());
}
