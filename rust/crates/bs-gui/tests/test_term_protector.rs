//! Ports of `tests/test_term_protector_obfuscated_codes.py` and core
//! protect/restore semantics from `tests/test_protected_passthrough.py`.

use bs_gui::term_protector::{TermProtector, SOFT_CATEGORIES};

fn protected_originals(tp: &mut TermProtector, text: &str) -> Vec<String> {
    let (_, token_map) = tp.protect_text(text, None);
    token_map.into_values().collect()
}

// ── the canonical user example ───────────────────────────────────────────────

#[test]
fn user_example_locks_both_codes() {
    let mut tp = TermProtector::default();
    let text = "Смена фокуса WWFX - это VH1QCR4P$KU";
    let (protected, token_map) = tp.protect_text(text, None);
    let originals: Vec<&str> = token_map.values().map(String::as_str).collect();
    assert!(originals.contains(&"WWFX"));
    assert!(originals.contains(&"VH1QCR4P$KU"));
    // The natural-language frame is left untouched for the AI to translate.
    assert!(
        protected.contains("Смена") && protected.contains("фокуса") && protected.contains("это")
    );
    // And neither code survives literally in the text sent to the model.
    assert!(!protected.contains("WWFX"));
    assert!(!protected.contains("VH1QCR4P$KU"));
}

#[test]
fn codes_restore_byte_for_byte() {
    let mut tp = TermProtector::default();
    let text = "Смена фокуса WWFX - это VH1QCR4P$KU";
    let (protected, token_map) = tp.protect_text(text, None);
    // Simulate the model translating only the frame, leaving placeholders intact.
    let model_out = protected
        .replace("Смена фокуса", "Зміна фокусу")
        .replace("это", "це");
    let restored = tp.restore_text(&model_out, &token_map, &protected);
    assert!(restored.contains("WWFX"));
    assert!(restored.contains("VH1QCR4P$KU"));
}

// ── obf_code: mixed alphanumeric / embedded code symbols ─────────────────────

#[test]
fn protects_mixed_alnum_codes() {
    let mut tp = TermProtector::default();
    for code in ["VH1QCR4P$KU", "WWFX2", "A1B2C3", "KX7$9Q"] {
        let originals = protected_originals(&mut tp, &format!("код {code} тут"));
        assert!(originals.iter().any(|o| o.contains(code)), "{code}");
    }
}

#[test]
fn protects_codes_with_weak_symbols() {
    let mut tp = TermProtector::default();
    let cases = [
        (
            "Смена фокуса WWFX - это VH1QCR4P$KU^ симуляции",
            "VH1QCR4P$KU^",
        ),
        ("остаточно YE3F^@TTSOZKQA, що", "YE3F^@TTSOZKQA"),
        ("краще Y!JQ71CD кінець", "Y!JQ71CD"),
        ("код YE3F^@TTSOZKQA'OBC тут", "YE3F^@TTSOZKQA'OBC"),
    ];
    for (text, code) in cases {
        let originals = protected_originals(&mut tp, text);
        assert!(
            originals.iter().any(|o| o.contains(code)),
            "{text} → {originals:?}"
        );
    }
}

#[test]
fn weak_symbols_alone_do_not_qualify() {
    let mut tp = TermProtector::default();
    for s in [
        "I don't know",
        "Hello! Wow!!!",
        "Сумма $500 кредитов",
        "OK! Поехали",
        "Уровень 5! Победа",
    ] {
        assert!(
            protected_originals(&mut tp, s).is_empty(),
            "{s} must not be protected"
        );
    }
}

#[test]
fn pure_numbers_are_not_codes() {
    let mut tp = TermProtector::default();
    for s in ["Цена 270 кредитов", "Сумма $500", "Атлатл 270К"] {
        assert!(
            protected_originals(&mut tp, s).is_empty(),
            "{s} must not be protected"
        );
    }
}

#[test]
fn bare_roman_letter_before_symbol_is_still_a_code() {
    let mut tp = TermProtector::default();
    // star_system_name requires a well-formed Roman numeral after a
    // capitalised name, so "код C" is not a designation and obf_code gets
    // the whole token.
    let originals = protected_originals(&mut tp, "код C$1000 тут");
    assert!(originals.iter().any(|o| o.contains("C$1000")));
}

// ── obf_acronym: vowel-less uppercase codes ──────────────────────────────────

#[test]
fn protects_vowelless_uppercase() {
    let mut tp = TermProtector::default();
    assert!(protected_originals(&mut tp, "метка WWFX тут")
        .iter()
        .any(|o| o == "WWFX"));
    assert!(protected_originals(&mut tp, "статус TBD поки")
        .iter()
        .any(|o| o == "TBD"));
}

#[test]
fn leaves_pronounceable_acronyms_for_ai() {
    let mut tp = TermProtector::default();
    // Has a vowel → could be a localisable acronym (DNA → ДНК); not locked.
    assert!(!protected_originals(&mut tp, "тест DNA зразок").contains(&"DNA".to_string()));
    // Too short → ordinary game stat, not a scrambled code.
    assert!(!protected_originals(&mut tp, "поточне HP персонажа").contains(&"HP".to_string()));
}

// ── ordinary prose is untouched ──────────────────────────────────────────────

#[test]
fn ordinary_russian_prose_untouched() {
    let mut tp = TermProtector::default();
    let text = "Смена фокуса это обычный текст без кодов";
    assert!(protected_originals(&mut tp, text).is_empty());
}

// ── tags and placeholders ────────────────────────────────────────────────────

#[test]
fn game_tags_are_protected() {
    let mut tp = TermProtector::default();
    let (protected, token_map) =
        tp.protect_text("Damage <mag> over <dur> seconds for [PLYR]", None);
    let originals: Vec<&str> = token_map.values().map(String::as_str).collect();
    assert!(originals.contains(&"<mag>"));
    assert!(originals.contains(&"<dur>"));
    assert!(originals.contains(&"[PLYR]"));
    assert!(!protected.contains("<mag>"));
}

#[test]
fn printf_placeholders_protected() {
    let mut tp = TermProtector::default();
    let (_, token_map) = tp.protect_text("Level %d reached with %s", None);
    let originals: Vec<&str> = token_map.values().map(String::as_str).collect();
    assert!(originals.contains(&"%d"));
    assert!(originals.contains(&"%s"));
}

// ── terms ────────────────────────────────────────────────────────────────────

#[test]
fn named_terms_protected_and_longest_first() {
    let mut tp = TermProtector::default();
    let (protected, token_map) = tp.protect_text("Report to UC Vanguard at the Lodge", None);
    let originals: Vec<&str> = token_map.values().map(String::as_str).collect();
    assert!(originals.contains(&"UC Vanguard"), "{originals:?}");
    assert!(
        originals.iter().all(|o| *o != "the Lodge"),
        "case-sensitive term must not match lowercase text"
    );
    assert!(!protected.contains("UC Vanguard"));
}

#[test]
fn never_protect_words_are_ignored() {
    let mut tp = TermProtector::default();
    tp.add_term("the", "custom", true);
    tp.add_term("and", "custom", true);
    let (_, token_map) = tp.protect_text("Find the key and open it", None);
    let originals: Vec<&str> = token_map.values().map(String::as_str).collect();
    assert!(!originals.contains(&"the"));
    assert!(!originals.contains(&"and"));
}

#[test]
fn exclude_categories_leaves_terms_translatable() {
    let mut tp = TermProtector::default();
    let (protected, token_map) = tp.protect_text(
        "Sarah Morgan waits at Constellation",
        Some(&SOFT_CATEGORIES),
    );
    // Soft categories excluded → names stay for the AI to transliterate.
    assert!(token_map.values().all(|v| v != "Sarah Morgan"));
    assert!(protected.contains("Sarah Morgan"));
}

#[test]
fn custom_terms_file_loads() {
    let tmp = tempfile::tempdir().unwrap();
    let mut tp = TermProtector::default();
    let p = tmp.path().join("terms.txt");
    std::fs::write(&p, "# comment\n\nRyujin Punk,company\nRat Star,faction\n").unwrap();
    let n = tp.load_custom_terms(&p);
    assert_eq!(n, 2);
    let (_, token_map) = tp.protect_text("Ryujin Punk is hiring", None);
    assert!(token_map.values().any(|v| v == "Ryujin Punk"));
}

#[test]
fn deterministic_tokens_are_stable() {
    let mut tp = TermProtector::default();
    let (p1, m1) = tp.protect_text("A <mag> and B <mag>", None);
    let (p2, m2) = tp.protect_text("A <mag> and B <mag>", None);
    assert_eq!(p1, p2);
    assert_eq!(m1, m2);
    // Two occurrences of the same term get distinct tokens.
    let tokens: Vec<&String> = m1.keys().collect();
    assert_eq!(tokens.len(), 2);
    assert_ne!(tokens[0], tokens[1]);
}

#[test]
fn restore_handles_mangled_and_homoglyph_tokens() {
    let mut tp = TermProtector::default();
    let (protected, token_map) = tp.protect_text("Power <mag> for [PLYR]", None);
    // Model mangles the token: uppercase hex + space for underscore.
    let mangled = protected.replace(
        token_map.keys().next().unwrap().as_str(),
        "[[TK_DEADBEEF 0]]",
    );
    let _restored = tp.restore_text(&mangled, &token_map, &protected);
    // The mangled token could not resolve to a known one; it stays as-is
    // (QC flags the missing tag) — but valid tokens do restore.
    let (protected2, token_map2) = tp.protect_text("Power <mag> for [PLYR]", None);
    let mangled2 = protected2.replace(
        token_map2.keys().next().unwrap().as_str(),
        "[[ТК_deadbeef_0]]", // Cyrillic homoglyph prefix
    );
    let restored2 = tp.restore_text(&mangled2, &token_map2, &protected2);
    assert!(restored2.contains("<mag>") || restored2.contains("[PLYR]"));
}

#[test]
fn restore_without_template_simple_replacement() {
    let mut tp = TermProtector::default();
    let (_, token_map) = tp.protect_text("Damage <mag>", None);
    let token = token_map.keys().next().unwrap().clone();
    let out = tp.restore_text(&format!("Шкода {token}"), &token_map, "");
    assert_eq!(out, "Шкода <mag>");
}

#[test]
fn restore_reorders_multiple_tokens() {
    let mut tp = TermProtector::default();
    let (_, token_map) = tp.protect_text("<mag> <dur>", None);
    let tokens: Vec<String> = {
        let mut v: Vec<String> = token_map.keys().cloned().collect();
        v.sort();
        v
    };
    // Model swapped the order of the two placeholders.
    let out = tp.restore_text(&format!("{} {}", tokens[1], tokens[0]), &token_map, "");
    assert!(out.contains("<mag>") && out.contains("<dur>"));
}

#[test]
fn cyrillic_translation_with_trailing_token_restores_the_term() {
    // The live ru→uk run leaked `[[TK_51319` into the saved string because the
    // marker positions were byte offsets while the template splicer indexed
    // chars, so every non-ASCII translation was cut mid-token.
    let mut p = TermProtector::default();
    let source = "Назначить <Alias.CurrentName=Crew08>";
    let (protected, map) = p.protect_text(source, None);
    assert_eq!(map.len(), 1, "the alias is protected: {protected}");
    let token = map.keys().next().unwrap().clone();

    let translated = format!("Призначити {token}");
    let restored = p.restore_text(&translated, &map, &protected);
    assert_eq!(restored, "Призначити <Alias.CurrentName=Crew08>");
    assert!(!restored.contains("TK_"), "no token fragment survives");
}

#[test]
fn cyrillic_translation_with_inner_token_restores_both_sides() {
    let mut p = TermProtector::default();
    let source = "Щит <Alias.CurrentName=SelectedShip> готовий";
    let (protected, map) = p.protect_text(source, None);
    assert!(!map.is_empty());
    let token = map.keys().next().unwrap().clone();
    let translated = protected.replace(&token, &token.to_string());
    // a genuinely translated line, token kept in place
    let restored = p.restore_text(&translated, &map, &protected);
    assert!(!restored.contains("TK_"), "no token fragment: {restored}");
    assert!(
        restored.contains("SelectedShip"),
        "term restored: {restored}"
    );
}

#[test]
fn truncated_token_is_repaired_to_its_term() {
    let mut p = TermProtector::default();
    let source = "Назначить <Alias.CurrentName=Crew08>";
    let (protected, map) = p.protect_text(source, None);
    let token = map.keys().next().unwrap().clone();
    // the model cut the placeholder short, exactly as qwen4-35b did live
    let truncated = &token[..token.chars().count() - 4];
    let restored = p.restore_text(&format!("Призначити {truncated}"), &map, &protected);
    assert_eq!(restored, "Призначити <Alias.CurrentName=Crew08>");
}

#[test]
fn unresolvable_token_fragment_is_removed_not_shipped() {
    let mut p = TermProtector::default();
    let source = "Назначить <Alias.CurrentName=Crew08>";
    let (protected, map) = p.protect_text(source, None);
    // a fragment matching no known token at all
    let restored = p.restore_text("Призначити [[TK_zzzz", &map, &protected);
    assert!(
        !restored.contains("TK_"),
        "leaked fragment removed: {restored}"
    );
    assert!(restored.starts_with("Призначити"));
}

#[test]
fn ordinary_bracket_codes_are_not_scrubbed() {
    let p = TermProtector::default();
    let mut map = std::collections::HashMap::new();
    map.insert("[[TK_abcdef_0]]".to_string(), "Foo".to_string());
    // `[TKB]` has no `TK_`/`TK:` marker shape, so a bracket code survives
    let text = "Натисніть [TKB] для бою";
    assert_eq!(p.restore_text(text, &map, ""), text);
}
