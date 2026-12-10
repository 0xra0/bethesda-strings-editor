//! Port of key tests from `tests/test_encoding_detection.py`,
//! plus round-trip tests for `strings_file`, `ba2_handler`, `txt_handler` and
//! `triplet`.

use bs_core::encoding::EncodingConverter;
use bs_core::strings_file::BethesdaStringFile;
use bs_core::triplet::TripletReference;
use std::io::Write as _;

// ── encoding detection ───────────────────────────────────────────────────────

#[test]
fn empty_bytes_returns_utf8() {
    let (enc, conf, _m) = EncodingConverter::detect_encoding(b"");
    assert_eq!(enc, "utf-8");
    assert!((conf - 1.0).abs() < 1e-6);
}

#[test]
fn utf8_bom_detected() {
    let (enc, conf, m) = EncodingConverter::detect_encoding(b"\xef\xbb\xbfHello");
    assert_eq!(enc, "utf-8-sig");
    assert_eq!(m, "UTF-8 BOM");
    assert_eq!(conf, 1.0);
}

#[test]
fn utf16_le_bom_detected() {
    let (enc, _, m) = EncodingConverter::detect_encoding(b"\xff\xfe\x00\x00");
    assert_eq!(enc, "utf-16-le");
    assert_eq!(m, "UTF-16 LE BOM");
}

#[test]
fn ascii_only_returns_utf8_high_confidence() {
    let (enc, conf, _) = EncodingConverter::detect_encoding(b"Plain English text");
    assert_eq!(enc, "utf-8");
    assert!(conf >= 0.9);
}

#[test]
fn valid_utf8_cyrillic_detected() {
    let text = "Привіт, світ! Це тестовий рядок українською мовою.";
    let (enc, conf, _) = EncodingConverter::detect_encoding(text.as_bytes());
    assert_eq!(enc, "utf-8");
    assert!(conf >= 0.85);
}

#[test]
fn cp1251_cyrillic_detected() {
    // "Привет мир" encoded in windows-1251
    let bytes: Vec<u8> = vec![0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2, 0x20, 0xEC, 0xE8, 0xF0];
    let (enc, conf, _) = EncodingConverter::detect_encoding(&bytes);
    assert_eq!(enc, "windows-1251");
    assert!(conf > 0.5);
}

#[test]
fn cp1251_ukrainian_detected() {
    // "Привіт" in windows-1251 (і = 0xB3)
    let bytes: Vec<u8> = vec![0xCF, 0xF0, 0xE8, 0xE2, 0xB3, 0xF2];
    let (enc, _, _) = EncodingConverter::detect_encoding(&bytes);
    assert_eq!(enc, "windows-1251");
}

#[test]
fn utf8_english_text() {
    let (enc, _, _) = EncodingConverter::detect_encoding("Hello, world!".as_bytes());
    assert_eq!(enc, "utf-8");
}

#[test]
fn mostly_ascii_english_with_few_cp1252_bytes_returns_utf8() {
    // A large English strings file that is essentially ASCII/UTF-8 but has a
    // handful of stray CP1252 bytes (< 1 % of the sample).
    let mut bytes = b"Hello world! This is a typical English game string. ".repeat(500);
    bytes.extend_from_slice(b"It\x92s a \x91great\x92 day");
    let (enc, _, _) = EncodingConverter::detect_encoding(&bytes);
    assert_eq!(enc, "utf-8");
}

#[test]
fn confidence_is_float_between_0_and_1() {
    for sample in [
        &b""[..],
        b"ASCII",
        "Привіт".as_bytes(),
        &[0xCF, 0xF0, 0xE8, 0xE2][..],
    ] {
        let (_, conf, _) = EncodingConverter::detect_encoding(sample);
        assert!((0.0..=1.0).contains(&conf));
    }
}

#[test]
fn method_is_nonempty_string() {
    let (_, _, method) = EncodingConverter::detect_encoding(b"test");
    assert!(!method.is_empty());
}

#[test]
fn locale_encodings() {
    let (p, s) = EncodingConverter::get_encodings_for_locale("uk");
    assert_eq!(p, "utf-8");
    assert_eq!(s.as_deref(), Some("windows-1251"));
    let (_, s2) = EncodingConverter::get_encodings_for_locale("uk_UA");
    assert_eq!(s2.as_deref(), Some("windows-1251"));
    let (_, s3) = EncodingConverter::get_encodings_for_locale("Ukrainian");
    assert_eq!(s3.as_deref(), Some("windows-1251"));
    let (_, s4) = EncodingConverter::get_encodings_for_locale("pl");
    assert_eq!(s4.as_deref(), Some("windows-1250"));
    let (_, s5) = EncodingConverter::get_encodings_for_locale("ja");
    assert_eq!(s5, None);
    // Unknown locale falls back to windows-1252.
    let (_, s6) = EncodingConverter::get_encodings_for_locale("xx");
    assert_eq!(s6.as_deref(), Some("windows-1252"));
}

#[test]
fn ukrainian_validation() {
    let (ok, issues) = EncodingConverter::validate_ukrainian_text("Привіт");
    assert!(ok);
    assert!(issues.is_empty());
    let (ok2, issues2) = EncodingConverter::validate_ukrainian_text("ПрЫвет Ёлка");
    assert!(!ok2);
    assert!(issues2.len() >= 2);
}

// ── strings_file round-trip ──────────────────────────────────────────────────

fn build_lp_strings_file(entries: &[(u32, &str)]) -> Vec<u8> {
    // length-prefixed (.dlstrings/.ilstrings) format
    let mut data: Vec<u8> = Vec::new();
    let mut directory: Vec<(u32, u32)> = Vec::new();
    for (id, text) in entries {
        let rel = data.len() as u32;
        directory.push((*id, rel));
        let len = text.len() as u32 + 1; // incl. null
        data.extend_from_slice(&len.to_le_bytes());
        data.extend_from_slice(text.as_bytes());
        data.push(0);
    }
    let mut out = Vec::new();
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    for (id, rel) in directory {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&rel.to_le_bytes());
    }
    out.extend_from_slice(&data);
    out
}

fn build_strings_file(entries: &[(u32, &str)]) -> Vec<u8> {
    let mut data: Vec<u8> = Vec::new();
    let mut directory: Vec<(u32, u32)> = Vec::new();
    let count = entries.len() as u32;
    for (id, text) in entries {
        let rel = data.len() as u32;
        directory.push((*id, rel));
        data.extend_from_slice(text.as_bytes());
        data.push(0);
    }
    let mut out = Vec::new();
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    for (id, rel) in directory {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&rel.to_le_bytes());
    }
    out.extend_from_slice(&data);
    out
}

#[test]
fn strings_parse_and_edit_round_trip() {
    let buf = build_strings_file(&[(1, "Hello"), (2, "World")]);
    let mut f = BethesdaStringFile::from_buffer(buf, Some("strings")).unwrap();
    assert_eq!(f.len(), 2);
    assert_eq!(f.get_string_by_id(1, "utf-8"), "Hello");
    assert_eq!(f.get_string_by_id(2, "utf-8"), "World");
    assert_eq!(
        f.get_string_by_id(99, "utf-8"),
        "<Error: Unknown lstring ID 00000063>"
    );

    // Edit and re-serialize
    if let Some(s) = f.strings.iter_mut().find(|s| s.id == 1) {
        s.set_string("Привіт", "utf-8");
    }
    let bytes = f.get_bytes();
    let f2 = BethesdaStringFile::from_buffer(bytes, Some("strings")).unwrap();
    assert_eq!(f2.get_string_by_id(1, "utf-8"), "Привіт");
    assert_eq!(f2.get_string_by_id(2, "utf-8"), "World");
}

#[test]
fn strings_dlstrings_length_prefix_round_trip() {
    // .dlstrings entries are 4-byte length-prefixed
    let mut data: Vec<u8> = Vec::new();
    let text = b"Description here";
    let entry_len = text.len() as u32 + 1; // incl. null
    data.extend_from_slice(&entry_len.to_le_bytes());
    data.extend_from_slice(text);
    data.push(0);

    let mut out = Vec::new();
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&42u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&data);

    let f = BethesdaStringFile::from_buffer(out, Some("dlstrings")).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!(f.strings[0].id, 42);
    assert_eq!(f.strings[0].get_string("utf-8"), "Description here");
}

#[test]
fn strings_identical_entries_share_one_data_block() {
    // Two identical strings must dedupe to one data entry on rebuild.
    let buf = build_strings_file(&[(1, "Same"), (2, "Same"), (3, "Other")]);
    let mut f = BethesdaStringFile::from_buffer(buf, Some("strings")).unwrap();
    let bytes = f.get_bytes();
    // header(8) + 3 dir entries(24) + "Same\0" + "Other\0" = 8+24+10 = 42
    assert_eq!(bytes.len(), 8 + 3 * 8 + 5 + 6);
}

// ── ba2 handler ──────────────────────────────────────────────────────────────

fn zlib_deflate(data: &[u8]) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    let mut e = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

#[test]
fn ba2_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    
    let path = tmp.path().join("test.ba2");

    // Build a minimal v1 GNRL archive with one compressed strings file.
    let payload = build_strings_file(&[(7, "Inside archive")]);
    let compressed = zlib_deflate(&payload);

    let mut file_data: Vec<u8> = Vec::new();
    // header: BTDX, version 1, GNRL, count 1, names_offset placeholder
    let names_offset_pos = 16usize;
    file_data.extend_from_slice(b"BTDX");
    file_data.extend_from_slice(&1u32.to_le_bytes());
    file_data.extend_from_slice(b"GNRL");
    file_data.extend_from_slice(&1u32.to_le_bytes());
    file_data.extend_from_slice(&0u64.to_le_bytes());
    // entry record
    file_data.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes()); // file hash
    file_data.extend_from_slice(b"stri");
    file_data.extend_from_slice(&0xCAFE_BABEu32.to_le_bytes()); // dir hash
    file_data.extend_from_slice(&0u32.to_le_bytes()); // flags
    let data_offset_pos = file_data.len();
    file_data.extend_from_slice(&0u64.to_le_bytes());
    file_data.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    file_data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    file_data.extend_from_slice(&0xBAAD_F00Du32.to_le_bytes());
    // data
    let data_offset = file_data.len() as u64;
    file_data.extend_from_slice(&compressed);
    // name table
    let names_offset = file_data.len() as u64;
    let name = b"mymod_en.strings";
    file_data.extend_from_slice(&(name.len() as u16).to_le_bytes());
    file_data.extend_from_slice(name);
    // patch
    file_data[names_offset_pos..names_offset_pos + 8].copy_from_slice(&names_offset.to_le_bytes());
    file_data[data_offset_pos..data_offset_pos + 8].copy_from_slice(&data_offset.to_le_bytes());

    std::fs::write(&path, &file_data).unwrap();

    let mut ba2 = bs_core::ba2_handler::Ba2File::open(&path).unwrap();
    assert_eq!(ba2.version(), 1);
    assert_eq!(ba2.archive_type(), "GNRL");
    assert_eq!(ba2.list_strings_files(), ["mymod_en.strings"]);

    let extracted = ba2.extract("mymod_en.strings").unwrap();
    let f = BethesdaStringFile::from_buffer(extracted, Some("strings")).unwrap();
    assert_eq!(f.get_string_by_id(7, "utf-8"), "Inside archive");

    // Replace and re-save
    let new_payload = build_strings_file(&[(7, "Редаговано")]);
    let mut reps = std::collections::HashMap::new();
    reps.insert("mymod_en.strings".to_string(), new_payload.clone());
    let out = tmp.path().join("out.ba2");
    ba2.save_with_replacement(&out, &reps).unwrap();

    let mut ba2b = bs_core::ba2_handler::Ba2File::open(&out).unwrap();
    let extracted2 = ba2b.extract("mymod_en.strings").unwrap();
    let f2 = BethesdaStringFile::from_buffer(extracted2, Some("strings")).unwrap();
    assert_eq!(f2.get_string_by_id(7, "utf-8"), "Редаговано");
    let _ = std::io::sink();
}

// ── txt handler ──────────────────────────────────────────────────────────────

#[test]
fn txt_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("translate_en.txt");
    let mut content = String::from("\u{FEFF}");
    content.push_str("$GREETING\tHello there\r\n");
    content.push_str("# a comment\r\n");
    content.push_str("\r\n");
    content.push_str("$FAREWELL\tGoodbye\r\n");
    let (bytes, _, _) = encoding_rs::UTF_16LE.encode(&content);
    std::fs::write(&path, bytes.as_ref()).unwrap();

    assert!(bs_core::txt_handler::TxtStringFile::is_starfield_txt(&path));

    let mut f = bs_core::txt_handler::TxtStringFile::new();
    f.load(&path).unwrap();
    assert_eq!(f.len(), 2);
    assert_eq!(f.strings[0].key, "$GREETING");
    assert_eq!(f.strings[0].text, "Hello there");
    assert_eq!(f.strings[1].key, "$FAREWELL");

    f.strings[0].set_string("Hi again".to_string());
    let out = tmp.path().join("out.txt");
    f.save(&out).unwrap();

    let mut f2 = bs_core::txt_handler::TxtStringFile::new();
    f2.load(&out).unwrap();
    assert_eq!(f2.strings[0].text, "Hi again");
    assert_eq!(f2.strings[1].text, "Goodbye");
    // comment survived
    let reloaded = bs_core::txt_handler::TxtStringFile::decode_txt_bytes(&std::fs::read(&out).unwrap());
    assert!(reloaded.contains("# a comment"));
}

// ── triplet ──────────────────────────────────────────────────────────────────

#[test]
fn independent_id_spaces_are_kept_separate() {
    let strings = BethesdaStringFile::from_buffer(
        build_strings_file(&[(0x14FC, "UI label")]),
        Some("strings"),
    )
    .unwrap();
    let dlstrings = BethesdaStringFile::from_buffer(
        build_lp_strings_file(&[(0x14FC, "Long description")]),
        Some("dlstrings"),
    )
    .unwrap();
    let ilstrings = BethesdaStringFile::from_buffer(
        build_lp_strings_file(&[(0x14FC, "Dialogue line")]),
        Some("ilstrings"),
    )
    .unwrap();

    let mut t = TripletReference::new();
    assert_eq!(t.add_file(std::path::Path::new("a.strings"), &strings, None), 1);
    assert_eq!(t.add_file(std::path::Path::new("a.dlstrings"), &dlstrings, None), 1);
    assert_eq!(t.add_file(std::path::Path::new("a.ilstrings"), &ilstrings, None), 1);

    assert_eq!(t.lookup("strings", 0x14FC), Some("UI label"));
    assert_eq!(t.lookup("dlstrings", 0x14FC), Some("Long description"));
    assert_eq!(t.lookup("ilstrings", 0x14FC), Some("Dialogue line"));
    assert_eq!(t.lookup("strings", 0x9999), None);

    assert_eq!(t.extensions(), ["dlstrings", "ilstrings", "strings"]);
    assert_eq!(t.file_count(), 3);
    assert_eq!(t.len(), 3);
    assert!(!t.is_empty());
}
