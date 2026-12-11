//! Ports of `tests/test_uk_register_prompt.py`, `tests/test_prompt_editor.py`
//! and `tests/test_player_gender.py` essentials — pure `to_system_prompt()`
//! tests, no Qt, no network.

use bs_gui::prompts::{
    build_dials_prompt, default_style_rule, effective_style_rule, get_player_gender,
    get_prompt_customizations, is_gendered_target, player_gender_directive, set_player_gender,
    set_prompt_customizations, Dials, TranslationRequest,
};
use std::collections::HashMap;

/// The prompt customizations are process-global module state (exactly like the
/// Python original), so every test takes this lock to run serially.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn req(src: &str, tgt: &str) -> TranslationRequest {
    TranslationRequest {
        source_lang: src.into(),
        target_lang: tgt.into(),
        ..Default::default()
    }
}

fn reset_customizations() {
    set_prompt_customizations(HashMap::new(), String::new(), Dials::default());
    set_player_gender("");
}

// ── ти/ви register rule ─────────────────────────────────────────────────────

#[test]
fn uk_register_rule_present_en_uk() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let prompt = req("en", "uk").to_system_prompt();
    assert!(
        prompt.contains("ти/ви"),
        "Ukrainian prompt must teach the ти/ви register rule"
    );
    assert!(prompt.contains("твій/ваш"));
}

#[test]
fn uk_register_rule_present_ru_uk() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let prompt = req("ru", "uk").to_system_prompt();
    assert!(prompt.contains("ти/ви"));
    // The ru→uk pair also carries the letter-mapping note.
    assert!(prompt.contains("ы→и"));
}

#[test]
fn register_rule_does_not_leak_into_other_targets() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let prompt = req("en", "de").to_system_prompt();
    assert!(!prompt.contains("ти/ви"));
    let prompt = req("en", "pl").to_system_prompt();
    assert!(!prompt.contains("ти/ви"));
}

// ── style rules ─────────────────────────────────────────────────────────────

#[test]
fn default_style_rules_per_language() {
    let _guard = LOCK.lock().unwrap();
    assert!(default_style_rule("uk").contains("Ukrainian"));
    assert!(default_style_rule("de").contains("Hochdeutsch"));
    assert!(default_style_rule("ko").contains("받침"));
    // Unknown language gets the generic fallback naming the language.
    assert!(default_style_rule("cs").contains("Czech"));
}

#[test]
fn style_override_replaces_rule_1() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let mut overrides = HashMap::new();
    overrides.insert("uk".to_string(), "Custom rule: keep it short.".to_string());
    set_prompt_customizations(overrides, String::new(), Dials::default());

    assert_eq!(effective_style_rule("uk"), "Custom rule: keep it short.");
    let prompt = req("en", "uk").to_system_prompt();
    assert!(prompt.contains("Custom rule: keep it short."));
    assert!(
        !prompt.contains("ти/ви"),
        "override replaces the built-in rule"
    );
    // Other languages keep their default.
    assert!(effective_style_rule("de").contains("Hochdeutsch"));
    reset_customizations();
}

#[test]
fn blank_override_falls_back_to_builtin() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let mut overrides = HashMap::new();
    overrides.insert("uk".to_string(), "   ".to_string());
    set_prompt_customizations(overrides, String::new(), Dials::default());
    assert!(effective_style_rule("uk").contains("Ukrainian"));
    reset_customizations();
}

#[test]
fn addendum_appends_at_the_end() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    set_prompt_customizations(
        HashMap::new(),
        "Always uppercase brand names.".to_string(),
        Dials::default(),
    );
    let prompt = req("en", "uk").to_system_prompt();
    assert!(prompt.contains("Always uppercase brand names."));
    assert!(
        prompt.trim_end().ends_with("Always uppercase brand names."),
        "addendum must be the last block"
    );
    reset_customizations();
}

#[test]
fn token_preservation_rules_survive_customizations() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    set_prompt_customizations(HashMap::new(), "addendum".to_string(), Dials::default());
    let prompt = req("en", "uk").to_system_prompt();
    for needle in ["<Alias=", "[[TK_", "%s", "%d"] {
        assert!(prompt.contains(needle), "rule 2 must mention {needle}");
    }
    reset_customizations();
}

// ── dials ───────────────────────────────────────────────────────────────────

#[test]
fn dials_empty_when_default() {
    let _guard = LOCK.lock().unwrap();
    let dials = Dials::default();
    assert_eq!(build_dials_prompt(&dials), "");
}

#[test]
fn dials_single_select_renders_instruction() {
    let _guard = LOCK.lock().unwrap();
    let mut dials = Dials::default();
    dials
        .single
        .insert("style".to_string(), "narrative".to_string());
    let block = build_dials_prompt(&dials);
    assert!(block.starts_with("Translation preferences:\n"));
    assert!(block.contains("narrative, literary register"));
}

#[test]
fn dials_default_choice_renders_nothing() {
    let _guard = LOCK.lock().unwrap();
    let mut dials = Dials::default();
    dials
        .single
        .insert("style".to_string(), "natural".to_string());
    assert_eq!(build_dials_prompt(&dials), "");
}

#[test]
fn dials_multi_select_expression() {
    let _guard = LOCK.lock().unwrap();
    let mut dials = Dials::default();
    dials.multi.insert(
        "expression".to_string(),
        vec!["translate_idioms".to_string(), "adapt_jokes".to_string()],
    );
    let block = build_dials_prompt(&dials);
    assert!(block.contains("equivalent target-language idiom"));
    assert!(block.contains("Adapt humor"));
}

#[test]
fn dials_unknown_key_ignored() {
    let _guard = LOCK.lock().unwrap();
    let mut dials = Dials::default();
    dials.single.insert("bogus".to_string(), "x".to_string());
    dials
        .multi
        .insert("bogus".to_string(), vec!["y".to_string()]);
    assert_eq!(build_dials_prompt(&dials), "");
}

#[test]
fn dials_block_in_prompt_before_addendum() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let mut dials = Dials::default();
    dials
        .single
        .insert("formality".to_string(), "formal".to_string());
    set_prompt_customizations(HashMap::new(), "ADDENDUM_MARKER".to_string(), dials);
    let prompt = req("en", "uk").to_system_prompt();
    let dials_pos = prompt.find("Lean formal").unwrap();
    let addendum_pos = prompt.find("ADDENDUM_MARKER").unwrap();
    assert!(
        dials_pos < addendum_pos,
        "dials block precedes the addendum"
    );
    reset_customizations();
}

#[test]
fn dials_block_in_fix_mode() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let mut dials = Dials::default();
    dials
        .single
        .insert("rigor".to_string(), "fidelity".to_string());
    set_prompt_customizations(HashMap::new(), String::new(), dials);
    let mut fix_req = req("en", "uk");
    fix_req.fix_translation = true;
    fix_req.retry_hint = "MISSING_TAG: <mag> dropped".into();
    let prompt = fix_req.to_system_prompt();
    assert!(prompt.contains("proofreader"));
    assert!(prompt.contains("Prioritize fidelity"));
    assert!(prompt.contains("MISSING_TAG"));
    reset_customizations();
}

#[test]
fn snapshot_copy_not_shared() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let mut overrides = HashMap::new();
    overrides.insert("uk".to_string(), "Rule".to_string());
    set_prompt_customizations(overrides, "add".to_string(), Dials::default());
    let (o1, a1, _) = get_prompt_customizations();
    assert_eq!(o1.get("uk").map(String::as_str), Some("Rule"));
    assert_eq!(a1, "add");
    // Mutating the snapshot must not affect the installed state.
    let mut o2 = o1.clone();
    o2.insert("uk".to_string(), "CHANGED".to_string());
    drop(o2);
    assert_eq!(effective_style_rule("uk"), "Rule");
    reset_customizations();
}

// ── player gender ───────────────────────────────────────────────────────────

#[test]
fn player_gender_normalization() {
    let _guard = LOCK.lock().unwrap();
    set_player_gender("  MALE ");
    assert_eq!(get_player_gender(), "male");
    set_player_gender("Female");
    assert_eq!(get_player_gender(), "female");
    set_player_gender("bogus");
    assert_eq!(get_player_gender(), "");
    set_player_gender("");
    assert_eq!(get_player_gender(), "");
}

#[test]
fn gender_directive_empty_for_unset() {
    let _guard = LOCK.lock().unwrap();
    set_player_gender("");
    assert_eq!(player_gender_directive("uk"), "");
}

#[test]
fn gender_directive_empty_for_non_gendered_targets() {
    let _guard = LOCK.lock().unwrap();
    set_player_gender("male");
    for tgt in ["en", "ko", "ja", "zhhans", "", "tr"] {
        assert_eq!(
            player_gender_directive(tgt),
            "",
            "{tgt} must not be gendered"
        );
    }
    assert!(is_gendered_target("uk"));
    assert!(is_gendered_target("de"));
    assert!(!is_gendered_target("en"));
    set_player_gender("");
}

#[test]
fn gender_directive_wording() {
    let _guard = LOCK.lock().unwrap();
    set_player_gender("male");
    let d = player_gender_directive("uk");
    assert!(d.contains("masculine"));
    assert!(d.contains("inflection only"));
    set_player_gender("female");
    let d = player_gender_directive("de");
    assert!(d.contains("feminine"));
    set_player_gender("neutral");
    let d = player_gender_directive("pl");
    assert!(d.contains("gender-neutral phrasing"));
    set_player_gender("");
}

#[test]
fn gender_directive_in_prompt() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    set_player_gender("female");
    let prompt = req("en", "uk").to_system_prompt();
    assert!(prompt.contains("Player gender"));
    // Unset → absent.
    set_player_gender("");
    let prompt = req("en", "uk").to_system_prompt();
    assert!(!prompt.contains("Player gender"));
    // Set but non-gendered target → absent.
    set_player_gender("male");
    let prompt = req("en", "ko").to_system_prompt();
    assert!(!prompt.contains("Player gender"));
    set_player_gender("");
}

#[test]
fn gender_in_fix_mode_prompt() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    set_player_gender("male");
    let mut fix_req = req("en", "uk");
    fix_req.fix_translation = true;
    let prompt = fix_req.to_system_prompt();
    assert!(prompt.contains("Player gender"));
    set_player_gender("");
}

// ── fix mode ────────────────────────────────────────────────────────────────

#[test]
fn fix_mode_is_a_proofreader() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let mut fix_req = req("en", "uk");
    fix_req.fix_translation = true;
    fix_req.retry_hint = "EMPTY_TRANSLATION".into();
    let prompt = fix_req.to_system_prompt();
    assert!(prompt.contains("proofreader"));
    assert!(prompt.contains("Issues to fix"));
    assert!(
        !prompt.contains("Examples:"),
        "fix mode drops the examples block"
    );
}

// ── examples & context ──────────────────────────────────────────────────────

#[test]
fn examples_per_pair() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let prompt = req("en", "uk").to_system_prompt();
    assert!(prompt.contains("Я прямую до Нової Атлантиди"));
    let prompt = req("en", "de").to_system_prompt();
    assert!(prompt.contains("Neu-Atlantis"));
    let prompt = req("en", "ko").to_system_prompt();
    assert!(prompt.contains("뉴 애틀랜티스"));
    // Unmapped pair → no Examples block.
    let prompt = req("en", "cs").to_system_prompt();
    assert!(!prompt.contains("Examples:"));
}

#[test]
fn context_note_and_glossary_appended() {
    let _guard = LOCK.lock().unwrap();
    reset_customizations();
    let mut r = req("en", "uk");
    r.context_note = "NLDT: %s is the player name".into();
    r.glossary_snippet = "Search = Пошук".into();
    let prompt = r.to_system_prompt();
    assert!(prompt.contains("Developer context note"));
    assert!(prompt.contains("Glossary (use these exact translations)"));
    assert!(prompt.contains("Search = Пошук"));
}
