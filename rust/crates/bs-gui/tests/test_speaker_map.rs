//! Port of `tests/test_speaker_map.py` — voice-type → speaker parser (pure).

use bs_gui::speaker_map::{
    describe_voice_type, describe_voice_types, CAT_ANNOUNCER, CAT_CREATURE, CAT_CROWD,
    CAT_EXPRESSIONS, CAT_GENERIC, CAT_NAMED, CAT_PLAYER, CAT_ROBOT, CAT_TEST, CAT_UNKNOWN,
};

// ── curated named NPCs ─────────────────────────────────────────────────────

#[test]
fn named_curated() {
    for (vt, name, gender) in [
        ("npcfsarahmorgan", "Sarah Morgan", "female"),
        ("npcmsamcoe", "Sam Coe", "male"),
        ("npcmbarrett", "Barrett", "male"),
        ("npcfandreja", "Andreja", "female"),
        ("npcmwalterstroud", "Walter Stroud", "male"),
        ("npcmmarcoschen", "Marcos Chen", "male"),
        ("npcfimogenesalzo", "Imogene Salzo", "female"),
    ] {
        let info = describe_voice_type(vt);
        assert!(info.is_named, "{vt}");
        assert_eq!(info.category, CAT_NAMED, "{vt}");
        assert_eq!(info.display_name, name, "{vt}");
        assert_eq!(info.gender, gender, "{vt}");
    }
}

#[test]
fn named_gender_neutral_x() {
    let info = describe_voice_type("npcxsivan");
    assert_eq!(info.gender, "neutral");
    assert_eq!(info.category, CAT_NAMED);
    assert!(info.is_named);
}

#[test]
fn named_no_gender_letter() {
    let info = describe_voice_type("npccoopercarr");
    assert!(info.is_named);
    assert_eq!(info.display_name, "Cooper Carr");
    assert_eq!(info.gender, "");
}

#[test]
fn named_starting_with_gender_letter_is_not_mis_split() {
    let info = describe_voice_type("npcfrankrenick");
    assert_eq!(info.display_name, "Frank Renick");
    assert!(info.is_named);
}

#[test]
fn named_fallback_title_cases_unknown() {
    let info = describe_voice_type("npcfzzzunknownperson");
    assert!(info.is_named);
    assert_eq!(info.category, CAT_NAMED);
    assert_eq!(info.gender, "female");
    assert!(info.display_name.starts_with('Z'));
}

// ── generic faction + gender + variant ─────────────────────────────────────

#[test]
fn generic_faction_gender_number() {
    let info = describe_voice_type("crimsonfleetfemale03");
    assert!(!info.is_named);
    assert_eq!(info.category, CAT_GENERIC);
    assert_eq!(info.faction, "Crimson Fleet");
    assert_eq!(info.gender, "female");
    assert!(info.display_name.contains("Female 03"), "{}", info.display_name);
}

#[test]
fn generic_plain_faction() {
    let info = describe_voice_type("genericmale05");
    assert_eq!(info.faction, "Generic citizen");
    assert_eq!(info.gender, "male");
    assert_eq!(info.category, CAT_GENERIC);
}

#[test]
fn generic_ucsecurity() {
    let info = describe_voice_type("ucsecuritymale03");
    assert_eq!(info.faction, "UC Security");
    assert_eq!(info.gender, "male");
}

#[test]
fn generic_varuun_apostrophe() {
    let info = describe_voice_type("varuunzealotmale02");
    assert_eq!(info.faction, "Va'ruun Zealot");
    assert_eq!(info.gender, "male");
}

#[test]
fn generic_accent_descriptor() {
    let info = describe_voice_type("genericfemaleaccent_french");
    assert_eq!(info.gender, "female");
    assert!(info.display_name.contains("French"));
    assert!(info.display_name.to_lowercase().contains("accent"));
}

#[test]
fn generic_child_descriptor() {
    let info = describe_voice_type("genericmalechild");
    assert_eq!(info.gender, "male");
    assert!(info.display_name.to_lowercase().contains("child"));
}

#[test]
fn generic_old_descriptor() {
    let info = describe_voice_type("genericmaleold");
    assert!(info.display_name.contains("Elderly"));
}

#[test]
fn generic_youngadult_descriptor() {
    let info = describe_voice_type("genericfemaleyoungadult");
    assert!(info.display_name.contains("Young adult"));
}

#[test]
fn generic_nonbinary_is_neutral() {
    let info = describe_voice_type("genericnonbinary01");
    assert_eq!(info.gender, "neutral");
    assert_eq!(info.category, CAT_GENERIC);
}

#[test]
fn generic_strips_leading_scene_code() {
    let info = describe_voice_type("ms01_genericfemale02");
    assert_eq!(info.faction, "Generic citizen");
    assert_eq!(info.gender, "female");
}

// ── crowd ───────────────────────────────────────────────────────────────────

#[test]
fn crowd_category() {
    let info = describe_voice_type("genericcrowdfemale01");
    assert_eq!(info.category, CAT_CROWD);
    assert!(info.faction.starts_with("Crowd"));
    assert_eq!(info.gender, "female");
    assert!(info.display_name.contains("Female 01"));
}

#[test]
fn crowd_with_accent() {
    let info = describe_voice_type("genericcrowdfrenchfemale01");
    assert_eq!(info.category, CAT_CROWD);
    assert!(info.faction.contains("French"), "{}", info.faction);
}

// ── non-dialogue categories ─────────────────────────────────────────────────

#[test]
fn announcer_with_gender() {
    let info = describe_voice_type("announcerfthelock");
    assert_eq!(info.category, CAT_ANNOUNCER);
    assert_eq!(info.gender, "female");
}

#[test]
fn announcer_male() {
    let info = describe_voice_type("announcermstation");
    assert_eq!(info.category, CAT_ANNOUNCER);
    assert_eq!(info.gender, "male");
}

#[test]
fn creatures() {
    for vt in [
        "cr_bipeda_default",
        "crocopedea_default",
        "crterrormorph",
        "crhexapoda",
    ] {
        let info = describe_voice_type(vt);
        assert_eq!(info.category, CAT_CREATURE, "{vt}");
        assert!(!info.is_named, "{vt}");
    }
}

#[test]
fn robot() {
    assert_eq!(describe_voice_type("robotmodela").category, CAT_ROBOT);
}

#[test]
fn robot_with_name_tail() {
    let info = describe_voice_type("robotmodelavasco");
    assert_eq!(info.category, CAT_ROBOT);
    assert!(info.display_name.contains("Vasco"), "{}", info.display_name);
}

#[test]
fn player_voice() {
    let info = describe_voice_type("playervoicemale01");
    assert_eq!(info.category, CAT_PLAYER);
    assert_eq!(info.gender, "male");
}

#[test]
fn player_otherplayer() {
    assert_eq!(describe_voice_type("npcxotherplayer").category, CAT_PLAYER);
}

#[test]
fn test_and_nonrecord() {
    for vt in [
        "testvoicetype",
        "soundeffects_donotrecord",
        "_npc_nolines",
        "humanmalenovoice",
    ] {
        assert_eq!(describe_voice_type(vt).category, CAT_TEST, "{vt}");
    }
}

#[test]
fn expressions_category() {
    let info = describe_voice_type("humanfemaleexpressions");
    assert_eq!(info.category, CAT_EXPRESSIONS);
    assert_eq!(info.gender, "female");
}

// ── cut content + content packs ─────────────────────────────────────────────

#[test]
fn cut_marker() {
    let info = describe_voice_type("_cut_npcmoldguy");
    assert!(info.is_cut);
    assert_eq!(info.category, CAT_NAMED);
}

#[test]
fn content_pack_prefix_shattered_space() {
    let info = describe_voice_type("sfbgs001_npcfgracekim");
    assert_eq!(info.source, "Shattered Space");
    assert!(info.is_named);
    assert_eq!(info.gender, "female");
}

#[test]
fn content_pack_prefix_keeps_inner_parse() {
    let info = describe_voice_type("sffl_crimsonfleetmale02");
    assert_eq!(info.source, "SFFL");
    assert_eq!(info.faction, "Crimson Fleet");
    assert_eq!(info.gender, "male");
}

#[test]
fn base_game_has_no_source() {
    let info = describe_voice_type("genericmale01");
    assert_eq!(info.source, "");
    assert!(!info.is_cut);
}

// ── raw / empty ─────────────────────────────────────────────────────────────

#[test]
fn raw_preserved() {
    let raw = "npcfSarahMorgan";
    assert_eq!(describe_voice_type(raw).raw, raw);
}

#[test]
fn empty_input() {
    let info = describe_voice_type("");
    assert_eq!(info.category, CAT_UNKNOWN);
    assert_eq!(info.raw, "");
}

// ── describe_voice_types ────────────────────────────────────────────────────

#[test]
fn describe_many_dedup() {
    let out = describe_voice_types(&[
        "npcfsarahmorgan",
        "npcfsarahmorgan",
        "crimsonfleetmale01",
    ]);
    let names: Vec<&str> = out.iter().map(|i| i.display_name.as_str()).collect();
    assert_eq!(names, ["Sarah Morgan", "Crimson Fleet — Male 01"]);
}

#[test]
fn describe_many_preserves_order() {
    let out = describe_voice_types(&["genericmale01", "genericfemale01"]);
    assert_eq!(out[0].gender, "male");
    assert_eq!(out[1].gender, "female");
}

#[test]
fn describe_many_empty() {
    let empty: Vec<&str> = Vec::new();
    assert!(describe_voice_types(&empty).is_empty());
}
