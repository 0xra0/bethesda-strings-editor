//! Tests for the AI quality-check prompt + VERDICT parser.

use bs_gui::quality::{ai_qc_prompt, parse_ai_verdict, AI_QC_SYSTEM_PROMPT};

#[test]
fn prompt_matches_the_trained_shape() {
    let prompt = ai_qc_prompt("Hello", "Привіт");
    assert!(prompt.starts_with("Check this Ukrainian translation:\n\nSource (English):\nHello"));
    assert!(prompt.contains("Translation (Ukrainian):\nПривіт"));
}

#[test]
fn system_prompt_lists_every_code() {
    for code in [
        "MISSING_TAG",
        "EXTRA_TAG",
        "SOURCE_LANGUAGE_LEAK",
        "ENGLISH_LEAK",
        "UNTRANSLATED",
        "EMPTY_TRANSLATION",
        "SUSPICIOUSLY_SHORT",
        "SUSPICIOUSLY_LONG",
        "AI_ARTIFACT",
        "REPETITIVE_CONTENT",
        "MISSING_NEWLINES",
        "NEWLINE_COUNT_MISMATCH",
        "MISSING_NUMBER",
        "LOW_UKRAINIAN_COVERAGE",
        "CASE_MISMATCH",
        "TRANSLATION_TRUNCATED",
    ] {
        assert!(AI_QC_SYSTEM_PROMPT.contains(code), "{code} missing");
    }
}

#[test]
fn good_verdict_yields_no_issues() {
    assert!(parse_ai_verdict("VERDICT: GOOD").is_empty());
    assert!(parse_ai_verdict("Reasoning…\nVERDICT: GOOD").is_empty());
}

#[test]
fn empty_or_unparseable_response_is_silent() {
    assert!(parse_ai_verdict("").is_empty());
    assert!(parse_ai_verdict("no verdict here").is_empty());
    assert!(parse_ai_verdict("VERDICT: SOMETHING_ELSE").is_empty());
}

#[test]
fn issues_parsed_with_codes_severity_and_details() {
    let response = "\
Thinking about it… VERDICT: GOOD (ignore this early guess)

VERDICT: ISSUES_FOUND
CODES: MISSING_TAG, CASE_MISMATCH
SEVERITY: error
DETAILS:
- [MISSING_TAG] <mag> was dropped
- [CASE_MISMATCH] starts lowercase
ACTION: RETRANSLATE";
    let issues = parse_ai_verdict(response);
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0].code, "MISSING_TAG");
    assert_eq!(issues[0].severity, "error");
    assert!(issues[0].message.contains("<mag> was dropped"));
    assert_eq!(issues[1].code, "CASE_MISMATCH");
}

#[test]
fn last_verdict_wins_over_chain_of_thought() {
    // The model guessed GOOD mid-reasoning, then concluded ISSUES_FOUND.
    let response = "Maybe VERDICT: GOOD\nBut actually:\nVERDICT: ISSUES_FOUND\nCODES: UNTRANSLATED\nSEVERITY: warning";
    let issues = parse_ai_verdict(response);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].code, "UNTRANSLATED");
}

#[test]
fn code_without_detail_still_reports() {
    let response =
        "VERDICT: ISSUES_FOUND\nCODES: ENGLISH_LEAK\nSEVERITY: warning\nDETAILS:\nACTION: AUTOFIX";
    let issues = parse_ai_verdict(response);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].message, "[AI] ENGLISH_LEAK");
}

#[test]
fn unknown_severity_defaults_to_warning() {
    let response = "VERDICT: ISSUES_FOUND\nCODES: MISSING_NUMBER\nSEVERITY: catastrophic";
    let issues = parse_ai_verdict(response);
    assert_eq!(issues[0].severity, "warning");
}

#[test]
fn info_and_error_severities_honoured() {
    let info = parse_ai_verdict("VERDICT: ISSUES_FOUND\nCODES: X\nSEVERITY: info");
    assert_eq!(info[0].severity, "info");
    let err = parse_ai_verdict("VERDICT: ISSUES_FOUND\nCODES: X\nSEVERITY: error");
    assert_eq!(err[0].severity, "error");
}
