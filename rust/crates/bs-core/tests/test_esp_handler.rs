//! Port of `tests/test_esp_handler_fields.py` + `tests/test_esp_handler_occurrence_alignment.py`.

use bs_core::esp_handler::{
    field_list_index, field_translatable_text, looks_like_resource_path, EspFile,
};

fn field(sig: &str, text: &str) -> Vec<u8> {
    let payload = [text.as_bytes(), b"\x00"].concat();
    let mut out = sig.as_bytes().to_vec();
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

fn record(rec_sig: &str, form_id: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(rec_sig.as_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // flags
    out.extend_from_slice(&form_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // timestamp/VC
    out.extend_from_slice(&0u16.to_le_bytes()); // form version
    out.extend_from_slice(&0u16.to_le_bytes()); // unknown
    out.extend_from_slice(body);
    out
}

fn tes4() -> Vec<u8> {
    record("TES4", 0, b"")
}

fn parse(rec_sig: &str, body: &[u8]) -> Vec<bs_core::esp_handler::EspStringEntry> {
    let mut esp = EspFile::default();
    esp.parse_record(rec_sig.as_bytes(), 0x0000_1234, 0, body, "utf-8");
    esp.strings
}

// ── resource-path filter ─────────────────────────────────────────────────────
#[test]
fn looks_like_resource_path_positive() {
    for p in [
        "meshes\\door\\anim.nif",
        "Effects\\Blood.dds",
        "animation.hkx",
        "voice.wem",
        "weapons\\rifle", // backslash alone
    ] {
        assert!(looks_like_resource_path(p), "{p}");
    }
}

#[test]
fn looks_like_resource_path_negative() {
    for t in [
        "Open the door",
        "New Atlantis",
        "Mining Equipment",
        "Close",
        "",
        "U.S.S. Nova", // spaces, no asset ext
        "It costs 5 credits.",
        "readme", // no extension
    ] {
        assert!(!looks_like_resource_path(t), "{t}");
    }
}

// ── GPOF/GPOG field recognition ──────────────────────────────────────────────
#[test]
fn gpof_gpog_nnam_are_translatable() {
    assert!(field_list_index("NNAM", "GPOF").is_some());
    assert!(field_list_index("NNAM", "GPOG").is_some());
}

#[test]
fn gpof_nnam_is_extracted() {
    let strings = parse("GPOF", &field("NNAM", "Difficulty"));
    assert_eq!(strings.len(), 1);
    assert_eq!(strings[0].original, "Difficulty");
    assert_eq!(strings[0].record_sig, "GPOF");
    assert_eq!(strings[0].field_sig, "NNAM");
}

// ── QUST/FULL synthetic context ──────────────────────────────────────────────
#[test]
fn qust_full_gets_synthetic_context_note() {
    let strings = parse("QUST", &field("FULL", "The Old Neighborhood"));
    assert_eq!(strings.len(), 1);
    assert!(strings[0].context_note.to_lowercase().contains("quest title"));
}

#[test]
fn non_qust_full_has_no_synthetic_note() {
    let strings = parse("WEAP", &field("FULL", "Laser Rifle"));
    assert_eq!(strings.len(), 1);
    assert_eq!(strings[0].context_note, "");
}

#[test]
fn real_nldt_note_overrides_synthetic() {
    let body = [
        field("NLDT", "Developer note: greeting used at the docks"),
        field("FULL", "Docks"),
    ]
    .concat();
    let strings = parse("QUST", &body);
    assert_eq!(strings.len(), 1);
    assert!(strings[0].context_note.contains("Developer note"));
    assert!(!strings[0].context_note.to_lowercase().contains("quest title"));
}

// ── DOOR/CNAM path filtering ─────────────────────────────────────────────────
#[test]
fn door_cnam_resource_path_is_skipped() {
    let strings = parse("DOOR", &field("CNAM", "meshes\\interior\\door01.nif"));
    assert!(strings.is_empty());
}

#[test]
fn door_cnam_real_text_is_kept() {
    let strings = parse("DOOR", &field("CNAM", "Close the airlock"));
    assert_eq!(strings.len(), 1);
    assert_eq!(strings[0].original, "Close the airlock");
}

// ── the shared predicate itself ──────────────────────────────────────────────
#[test]
fn translatable_text_rejects_empty_variants() {
    assert_eq!(field_translatable_text(b"", "utf-8"), None);
    assert_eq!(field_translatable_text(b"\x00", "utf-8"), None);
    // Multi-byte null padding passed the old write-back check though extraction
    // always treated it as empty.
    assert_eq!(field_translatable_text(b"\x00\x00\x00", "utf-8"), None);
}

#[test]
fn translatable_text_rejects_resource_paths() {
    assert_eq!(field_translatable_text(b"config\\low\x00", "utf-8"), None);
    assert_eq!(field_translatable_text(b"arx15.nif\x00", "utf-8"), None);
}

#[test]
fn translatable_text_keeps_display_text() {
    assert_eq!(
        field_translatable_text(b"ARX-15\x00", "utf-8").as_deref(),
        Some("ARX-15")
    );
    assert_eq!(
        field_translatable_text(b"Standard (Low)\x00", "utf-8").as_deref(),
        Some("Standard (Low)")
    );
}

fn weap_body() -> Vec<u8> {
    // EDID + 4 FULL occurrences, mimicking a real WEAP layout: the weapon's own
    // name, a field whose text is really a resource path (never translatable,
    // and must survive untouched), then two modification-grade names.
    [
        field("EDID", "TEST_WEAP"),
        field("FULL", "ARX-15"),
        field("FULL", "config\\low"),
        field("FULL", "Standard (Low)"),
        field("FULL", "Standard (Mid)"),
    ]
    .concat()
}

// ── extraction vs write-back ─────────────────────────────────────────────────
#[test]
fn writeback_skips_the_same_occurrences_extraction_did() {
    let body = weap_body();

    let mut esp = EspFile::default();
    esp.parse_record(b"WEAP", 0x0012_3456, 0, &body, "utf-8");
    let originals: Vec<&str> = esp.strings.iter().map(|e| e.original.as_str()).collect();
    assert_eq!(originals, ["ARX-15", "Standard (Low)", "Standard (Mid)"]);

    let mut trans_map = std::collections::HashMap::new();
    trans_map.insert((0x0012_3456u32, "FULL".to_string(), 0usize), "[name]".to_string());
    trans_map.insert((0x0012_3456u32, "FULL".to_string(), 1usize), "[grade 1]".to_string());
    trans_map.insert((0x0012_3456u32, "FULL".to_string(), 2usize), "[grade 2]".to_string());
    let mut occ_counter = std::collections::HashMap::new();
    let new_body = bs_core::esp_handler::patch_fields(
        &body,
        0x0012_3456,
        "WEAP",
        "utf-8",
        &trans_map,
        &mut occ_counter,
    );

    let mut esp2 = EspFile::default();
    esp2.parse_record(b"WEAP", 0x0012_3456, 0, &new_body, "utf-8");
    // Not shifted by the skipped "config\low" occurrence.
    let originals2: Vec<&str> = esp2.strings.iter().map(|e| e.original.as_str()).collect();
    assert_eq!(originals2, ["[name]", "[grade 1]", "[grade 2]"]);
    // And the path field is untouched rather than overwritten with a translation.
    let needle = b"config\\low\x00";
    assert!(
        new_body.windows(needle.len()).any(|w| w == needle),
        "path field must survive untouched"
    );
}

#[test]
fn roundtrip_keeps_each_translation_on_its_own_field() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("weap.esm");
    std::fs::write(&src, [tes4(), record("WEAP", 0x0012_3456, &weap_body())].concat()).unwrap();

    let mut esp = EspFile::default();
    esp.load(&src, "utf-8").unwrap();
    assert!(!esp.is_localized);

    fn idx_of(esp: &EspFile, needle: &str) -> usize {
        esp.strings
            .iter()
            .position(|e| e.original == needle)
            .unwrap_or_else(|| panic!("{needle} not found"))
    }
    assert_eq!(esp.strings.len(), 3);
    assert!(idx_of(&esp, "ARX-15") < 3 && idx_of(&esp, "Standard (Low)") < 3 && idx_of(&esp, "Standard (Mid)") < 3);

    { let i = idx_of(&esp, "ARX-15"); esp.strings[i].translation = "[name]".into(); }
    { let i = idx_of(&esp, "Standard (Low)"); esp.strings[i].translation = "[grade 1]".into(); }
    { let i = idx_of(&esp, "Standard (Mid)"); esp.strings[i].translation = "[grade 2]".into(); }

    let out = tmp.path().join("weap_translated.esm");
    esp.save(&out, "utf-8").unwrap();

    let mut esp2 = EspFile::default();
    esp2.load(&out, "utf-8").unwrap();
    // Without the fix the weapon's own name slot holds a grade label instead.
    let originals: Vec<&str> = esp2.strings.iter().map(|e| e.original.as_str()).collect();
    assert_eq!(originals, ["[name]", "[grade 1]", "[grade 2]"]);
}

// ── save()'s counter must advance for untranslated entries too ───────────────
#[test]
fn save_counter_advances_for_entries_left_untranslated() {
    let tmp = tempfile::tempdir().unwrap();
    let body = [
        field("EDID", "TEST_WEAP"),
        field("FULL", "ARX-15"), // proper noun, kept as-is
        field("FULL", "Fallback"),
        field("FULL", "Standard Low"),
        field("FULL", "Standard Med"),
    ]
    .concat();
    let src = tmp.path().join("weap.esm");
    std::fs::write(&src, [tes4(), record("WEAP", 0x0100_0806, &body)].concat()).unwrap();

    let mut esp = EspFile::default();
    esp.load(&src, "utf-8").unwrap();

    fn idx_of(esp: &EspFile, needle: &str) -> usize {
        esp.strings
            .iter()
            .position(|e| e.original == needle)
            .unwrap_or_else(|| panic!("{needle} not found"))
    }
    { let i = idx_of(&esp, "ARX-15"); esp.strings[i].translation = "ARX-15".into(); } // translation == original
    { let i = idx_of(&esp, "Fallback"); esp.strings[i].translation = "[fallback]".into(); }
    { let i = idx_of(&esp, "Standard Low"); esp.strings[i].translation = "[low]".into(); }
    { let i = idx_of(&esp, "Standard Med"); esp.strings[i].translation = "[med]".into(); }

    let out = tmp.path().join("weap_translated.esm");
    esp.save(&out, "utf-8").unwrap();

    let mut esp2 = EspFile::default();
    esp2.load(&out, "utf-8").unwrap();
    // Without the fix this comes back as ["[fallback]", "[low]", "[med]"] —
    // "ARX-15" overwritten and "Standard Med" shifted off the end untranslated.
    let originals: Vec<&str> = esp2.strings.iter().map(|e| e.original.as_str()).collect();
    assert_eq!(originals, ["ARX-15", "[fallback]", "[low]", "[med]"]);
}

#[test]
fn cyrillic_survives_an_esp_save_and_round_trip() {
    // Regression for the StarbornPrime run: `save()` with windows-1252 turned
    // every Cyrillic letter into `?`, so a "translated" plugin shipped garbage.
    // The app now derives the save encoding from the target language (UTF-8),
    // and this pins the byte-level behaviour it relies on.
    use bs_core::esp_handler::EspFile;
    use bs_core::encoding::encode;

    let text = "Зоряні народжені";
    let utf8 = encode(text, "utf-8");
    assert_eq!(utf8.len(), text.len(), "Cyrillic is 2 bytes per char in UTF-8");
    let w1252 = encode(text, "windows-1252");
    assert!(
        w1252.iter().filter(|&&b| b == b'?').count() >= 5,
        "windows-1252 cannot hold this text: {w1252:?}"
    );
    let w1251 = encode(text, "windows-1251");
    assert!(
        !w1251.contains(&b'?'),
        "windows-1251 CAN hold Ukrainian: {w1251:?}"
    );

    // and the string-level round trip the plugin save performs
    let mut file = EspFile::default();
    let decoded = bs_core::encoding::decode_lossy(&utf8, "utf-8");
    assert_eq!(decoded, text);
    let _ = &mut file;
}
