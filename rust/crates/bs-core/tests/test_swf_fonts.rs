//! Tests for the SWF primitives and font checker ports, using the real
//! Starfield font faces committed under `data/fonts/` (same facts the Python
//! tests pin: RF_35_M covers Cyrillic, NB_Architekt does not, semibold is
//! wider than regular, advances are sane EM fractions).

use bs_core::font_checker::{parse_definefont2, parse_ttf_glyphs, FontChecker};
use bs_core::swf::{decompress_swf, iter_tags, read_rect, skip_matrix, stage_size, TWIPS};

// Relative to this crate's manifest dir: rust/crates/bs-core → repo/data/fonts.
// An absolute developer path here silently passed on one machine and failed
// every other OS in CI.
const FONTS_DIR: &str = "../../../data/fonts";

fn font_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(FONTS_DIR)
        .join(name)
}

// ── SWF primitives (hand-built bytes) ────────────────────────────────────────

#[test]
fn decompress_swf_rejects_lzma_and_short() {
    assert!(decompress_swf(b"short").is_none());
    assert!(decompress_swf(b"ZWS\x00\x00\x00\x00rest").is_none());
    // FWS passes through
    let fws = b"FWS\x06\x00\x00\x00body-bytes";
    assert_eq!(decompress_swf(fws).unwrap(), fws.to_vec());
}

#[test]
fn decompress_swf_cws_round_trip() {
    use flate2::write::ZlibEncoder;
    use std::io::Write as _;
    let body = b"deflated-payload-here";
    let mut e = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(body).unwrap();
    let compressed = e.finish().unwrap();
    let mut swf = b"CWS\x06\x00\x00\x00\x00".to_vec(); // 8-byte header
    swf.extend_from_slice(&compressed);
    let out = decompress_swf(&swf).unwrap();
    assert_eq!(&out[8..], body);
}

#[test]
fn read_rect_decodes_twips() {
    // NBits=15 signed, values 0, 2000 (100px), 0, 8000 (400px)
    // Build bit string manually: 5-bit nbits=15, then 4×15 bits.
    let mut bits = String::new();
    bits.push_str(&format!("{:05b}", 15));
    for v in [0i32, 2000, 0, 8000] {
        // 15-bit two's complement
        let uv = (v as u32) & 0x7FFF;
        bits.push_str(&format!("{:015b}", uv));
    }
    assert_eq!(bits.len(), 65);
    // pad to byte boundary
    while !bits.len().is_multiple_of(8) {
        bits.push('0');
    }
    let mut bytes = Vec::new();
    for i in (0..bits.len()).step_by(8) {
        bytes.push(u8::from_str_radix(&bits[i..i + 8], 2).unwrap());
    }
    let ((xmin, xmax, ymin, ymax), next) = read_rect(&bytes, 0);
    assert_eq!((xmin, xmax, ymin, ymax), (0, 2000, 0, 8000));
    assert_eq!(next, bytes.len());
    // twips → px: 2000/20 = 100px
    assert_eq!(xmax as f32 / TWIPS, 100.0);
}

#[test]
fn skip_matrix_basic() {
    // No scale, no rotate, translate with 0 extra bits: 1+5 bits = 6 bits → 1 byte
    let bytes = [0b0000_0000u8];
    assert_eq!(skip_matrix(&bytes, 0), 1);
}

#[test]
fn stage_size_and_iter_tags_on_synthetic_fws() {
    // Build a minimal FWS: header 8 bytes + RECT (stage) + framerate/count + tags
    let mut bits = String::new();
    bits.push_str(&format!("{:05b}", 15));
    for v in [0i32, 2000, 0, 8000] {
        bits.push_str(&format!("{:015b}", (v as u32) & 0x7FFF));
    }
    while !bits.len().is_multiple_of(8) {
        bits.push('0');
    }
    let mut bytes: Vec<u8> = Vec::new();
    bytes.extend_from_slice(b"FWS");
    bytes.extend_from_slice(&[6, 0, 0, 0, 0]); // version + file length (ignored)
    for i in (0..bits.len()).step_by(8) {
        bytes.push(u8::from_str_radix(&bits[i..i + 8], 2).unwrap());
    }
    bytes.extend_from_slice(&[0, 0, 0, 1]); // framerate 0, frame count 1
    // A DefineFont2 tag with a 2-byte body (record = (48<<6)|2, LE)
    let record = (48u16 << 6) | 2;
    bytes.extend_from_slice(&record.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    // End tag
    bytes.extend_from_slice(&[0, 0]);

    let (w, h) = stage_size(&bytes);
    assert_eq!((w, h), (100.0, 400.0));
    let tags = iter_tags(&bytes, 0);
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].tag_type, 48);
}

// ── DefineFont2 advance table (hand-built tag bytes) ─────────────────────────

fn build_definefont2_body(upem: u32, has_layout: bool) -> Vec<u8> {
    // FontID(2) + flags(1) + lang(1) + name_len(1) + name + numGlyphs(2)
    // + offsets (2 each) + codeTableOffset + code table (1 byte codes)
    // + layout (ascent/descent/leading = 6 bytes) + advance table (2 per glyph)
    let name = b"TestFont";
    let glyphs: [u8; 3] = [0x41, 0x42, 0x43]; // A B C
    let num_glyphs = glyphs.len() as u16;

    let mut body = Vec::new();
    body.extend_from_slice(&7u16.to_le_bytes()); // FontID
    body.push(if has_layout { 0x80 } else { 0x00 }); // flags: hasLayout, short offsets/codes
    body.push(0); // language
    body.push(name.len() as u8);
    body.extend_from_slice(name);
    body.extend_from_slice(&num_glyphs.to_le_bytes());
    // OffsetTable: offsets from start of offset table
    let offset_table_start = body.len();
    // Glyph shapes live after the OffsetTable (which includes the
    // CodeTableOffset field itself), i.e. at numGlyphs*2 + 2.
    for i in 0..glyphs.len() {
        body.extend_from_slice(&((glyphs.len() as u16) * 2 + 2 + (i as u16) * 2).to_le_bytes());
    }
    // CodeTableOffset: after offsets + codeTableOffset field + all shapes
    let code_table_offset = (glyphs.len() as u16) * 2 + 2 + (glyphs.len() as u16) * 2;
    body.extend_from_slice(&code_table_offset.to_le_bytes());
    // Glyph shapes (2 bytes each)
    for _ in 0..glyphs.len() {
        body.extend_from_slice(&[0, 0]);
    }
    // Code table
    body.extend_from_slice(&glyphs);
    // Layout
    if has_layout {
        body.extend_from_slice(&800i16.to_le_bytes()); // ascent
        body.extend_from_slice(&200i16.to_le_bytes()); // descent
        body.extend_from_slice(&50i16.to_le_bytes()); // leading
        for adv in [500i16, 600, -1] {
            body.extend_from_slice(&adv.to_le_bytes());
        }
    }
    let _ = (offset_table_start, upem); // shapes follow the offset table
    body
}

#[test]
fn font2_advance_table_extracts_em_fractions() {
    // DefineFont2: EM 1024
    let body = build_definefont2_body(1024, true);
    let (name, codes, advances) = parse_definefont2(&body, 1024.0);
    assert_eq!(name, "TestFont");
    assert_eq!(codes, [0x41, 0x42, 0x43].into_iter().collect());
    assert_eq!(advances[&0x41], 500.0 / 1024.0);
    assert_eq!(advances[&0x42], 600.0 / 1024.0);
    assert!(!advances.contains_key(&0x43)); // negative advance skipped
}

#[test]
fn font3_em_square_is_20x_font2() {
    // Reading a DefineFont3 body with the Font2 constant is a silent 20× error.
    let body = build_definefont2_body(20480, true);
    let (_, _, advances3) = parse_definefont2(&body, 20480.0);
    let (_, _, advances2) = parse_definefont2(&body, 1024.0);
    assert_eq!(advances3[&0x41], 500.0 / 20480.0);
    assert_eq!(advances2[&0x41], 500.0 / 1024.0);
    assert_eq!(advances2[&0x41] / advances3[&0x41], 20.0);
}

#[test]
fn font_without_layout_has_no_invented_widths() {
    let body = build_definefont2_body(1024, false);
    let (_, codes, advances) = parse_definefont2(&body, 1024.0);
    assert_eq!(codes.len(), 3);
    assert!(advances.is_empty(), "no HasLayout → no advance table");
}

// ── real Starfield TTFs ──────────────────────────────────────────────────────

#[test]
fn real_ttf_metrics() {
    let rf35 = parse_ttf_glyphs(&font_path("RF_35_M.ttf"));
    assert_eq!(rf35.len(), 1);
    let rf35 = &rf35[0];
    assert!(rf35.has_metrics(), "RF_35_M ships hmtx");

    // Cyrillic coverage
    assert!(rf35.codepoints.contains(&('А' as u32))); // U+0410
    assert!(rf35.codepoints.contains(&('ї' as u32))); // Ukrainian і-cyrillic lowercase U+0457

    // Advances are sane EM fractions (0 < a < 2)
    let a = rf35.advances[&('A' as u32)];
    assert!(a > 0.0 && a < 2.0, "advance {a}");

    // proportional: 'i' narrower than 'M'
    let i_w = rf35.advances.get(&('i' as u32)).copied();
    let m_w = rf35.advances.get(&('M' as u32)).copied();
    if let (Some(iw), Some(mw)) = (i_w, m_w) {
        assert!(iw < mw, "proportional font: i {iw} < M {mw}");
    }

    // NB_Architekt has no Cyrillic
    let nb = parse_ttf_glyphs(&font_path("NB_Architekt.ttf"));
    if let Some(nb) = nb.first() {
        assert!(
            !nb.codepoints.contains(&('А' as u32)),
            "NB_Architekt is a Latin-only display face"
        );
    }

    // Semibold is wider than regular
    let sb = parse_ttf_glyphs(&font_path("RF_55_SB.ttf"));
    if let (Some(sb), Some(rf55)) = (sb.first(), parse_ttf_glyphs(&font_path("RF_55_M.ttf")).first()) {
        if let (Some(&sw), Some(&rw)) = (sb.advances.get(&('M' as u32)), rf55.advances.get(&('M' as u32))) {
            assert!(sw >= rw, "semibold M {sw} ≥ regular M {rw}");
        }
    }
}

#[test]
fn font_checker_missing_chars_and_fixes() {
    let checker = FontChecker::new();
    // No sources → built-in safe set (covers Cyrillic + ASCII).
    assert!(!checker.has_metrics());

    let missing = checker.missing_chars("Привіт, світ! OK");
    assert!(missing.is_empty(), "Cyrillic+ASCII must be safe: {missing:?}");

    let missing = checker.missing_chars("zero\u{200B}width\u{00AD}hyphen\u{2028}sep");
    assert_eq!(
        missing,
        ['\u{200B}', '\u{00AD}', '\u{2028}'],
        "always-bad characters are flagged regardless of fonts"
    );

    // Soft hyphen has a safe fix (delete)
    let fix = checker.suggest_fix('\u{00AD}');
    assert_eq!(fix.as_deref(), Some(""));
    assert!(checker.fix_is_safe('\u{00AD}'));

    // EM dash → hyphen
    assert_eq!(checker.suggest_fix('—').as_deref(), Some("-"));

    // Soft hyphen is deleted; the em dash is inside the built-in General
    // Punctuation safe range so it is NOT missing and stays.
    let fixed = checker.apply_fixes("a\u{00AD}b — c");
    assert_eq!(fixed, "ab — c");

    // Scan rows
    let rows = vec![
        ("1".to_string(), "src".to_string(), "Привіт".to_string()),
        ("2".to_string(), "src".to_string(), "bad\u{200B}text".to_string()),
    ];
    let result = checker.check_rows(&rows);
    assert_eq!(result.total_strings_scanned, 2);
    assert_eq!(result.strings_with_issues, 1);
    assert_eq!(result.issues.len(), 1);
    assert_eq!(result.issues[0].row_index, 1);
    // The zero-width space is unfixable (fix = delete, which IS safe since "" is allowed)
    let zwsp = result
        .missing_glyphs
        .iter()
        .find(|g| g.codepoint == 0x200B)
        .expect("zwsp reported");
    assert_eq!(zwsp.string_count, 1);
}

#[test]
fn fontconfig_parsing() {
    use std::io::Write as _;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("fontconfig.txt");
    let mut f = std::fs::File::create(&p).unwrap();
    writeln!(f, "fontlib \"Interface/Fonts/Starfield.ttf\"").unwrap();
    writeln!(f, "map \"$MAIN_Font\" = \"RF_35_M\" Normal").unwrap();
    writeln!(f, "map \"$EVERYWHERE_FONT\" \"RF_Accident\" Italic").unwrap(); // legacy: no '='
    drop(f);

    let (mappings, libs) = bs_core::font_checker::parse_fontconfig(&p);
    assert_eq!(libs, ["Interface/Fonts/Starfield.ttf"]);
    assert_eq!(mappings.get("$MAIN_Font").map(String::as_str), Some("RF_35_M"));
    assert_eq!(
        mappings.get("$EVERYWHERE_FONT").map(String::as_str),
        Some("RF_Accident"),
        "the '=' must be optional — older titles omit it"
    );
}
