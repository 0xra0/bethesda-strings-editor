//! Ports of `tests/test_wwise_voice.py` — pure-function tests (no game files).

use bs_core::wwise_voice::{
    classify_archive_language, form_id_from_name, voice_type_from_name, VoiceIndex,
};

#[test]
fn classify_base_game_english() {
    for name in [
        "Starfield - Voices01.ba2",
        "Starfield - Voices02.ba2",
        "Starfield - VoicesPatch.ba2",
    ] {
        assert_eq!(classify_archive_language(name).as_deref(), Some("en"), "{name}");
    }
}

#[test]
fn classify_explicit_language_suffix() {
    assert_eq!(classify_archive_language("SFBGS003 - Voices_en.ba2").as_deref(), Some("en"));
    assert_eq!(classify_archive_language("SFBGS003 - Voices_de.ba2").as_deref(), Some("de"));
    assert_eq!(classify_archive_language("SFBGS003 - Voices_es.ba2").as_deref(), Some("es"));
    assert_eq!(classify_archive_language("SFBGS003 - Voices_fr.ba2").as_deref(), Some("fr"));
    assert_eq!(classify_archive_language("SFBGS00D - Voices_ja.ba2").as_deref(), Some("ja"));
    assert_eq!(
        classify_archive_language("ShatteredSpace - Voices_en.ba2").as_deref(),
        Some("en")
    );
}

#[test]
fn classify_is_case_insensitive() {
    assert_eq!(classify_archive_language("STARFIELD - VOICES01.BA2").as_deref(), Some("en"));
}

#[test]
fn classify_non_voice_archives_is_none() {
    for name in [
        "Starfield - Textures01.ba2",
        "Starfield - Misc.ba2",
        "Starfield - Meshes01.ba2",
        "Starfield.esm",
        "readme.txt",
    ] {
        assert_eq!(classify_archive_language(name), None, "{name}");
    }
}

#[test]
fn classify_handles_full_paths() {
    assert_eq!(
        classify_archive_language("/games/Data/Starfield - Voices02.ba2").as_deref(),
        Some("en")
    );
    assert_eq!(
        classify_archive_language("C:\\Data\\SFBGS003 - Voices_de.ba2").as_deref(),
        Some("de")
    );
}

#[test]
fn form_id_parsed_from_internal_name() {
    let name = "sound/voice/starfield.esm/crimsonfleetfemale03/00458e38.wem";
    assert_eq!(form_id_from_name(name), Some(0x0045_8E38));
}

#[test]
fn form_id_uppercase_hex() {
    assert_eq!(form_id_from_name("a/b/000ABCDE.wem"), Some(0x000A_BCDE));
}

#[test]
fn form_id_none_for_non_formid_names() {
    // Expression clips are named by emotion, not FormID — must not match.
    assert_eq!(
        form_id_from_name("sound/voice/starfield.esm/humanfemaleexpressions/afraid.wem"),
        None
    );
}

#[test]
fn form_id_none_for_non_wem() {
    assert_eq!(
        form_id_from_name("sound/voice/starfield.esm/x/00458e38.fuz"),
        None
    );
}

#[test]
fn voice_type_extracted() {
    let name = "sound/voice/starfield.esm/crimsonfleetfemale03/00458e38.wem";
    assert_eq!(voice_type_from_name(name), "crimsonfleetfemale03");
}

#[test]
fn voice_type_backslash_paths() {
    let name = "sound\\voice\\starfield.esm\\spacertype01\\00ea450b.wem";
    assert_eq!(voice_type_from_name(name), "spacertype01");
}

#[test]
fn voice_type_empty_when_no_folder() {
    assert_eq!(voice_type_from_name("00458e38.wem"), "");
}

#[test]
fn index_missing_dir_builds_empty() {
    let mut index = VoiceIndex::new("/nonexistent/voice/dir");
    assert_eq!(index.build(), 0);
    assert!(index.is_built());
    assert_eq!(index.count(), 0);
    assert!(index.find(0x0045_8E38).is_empty());
}

#[test]
fn index_empty_dir_builds_empty() {
    let dir = tempfile::tempdir().unwrap();
    let mut index = VoiceIndex::new(dir.path());
    assert_eq!(index.build(), 0);
    assert_eq!(index.archive_count(), 0);
    assert_eq!(index.language(), "en");
}
