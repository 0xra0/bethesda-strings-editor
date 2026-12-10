//! Plugin validator: hand-built plugin bytes for every check — localized flag,
//! DIAL/SCEN/INFO overrides, ONAM count, masters, and the flag patcher.

use bs_core::plugin_validator::*;

/// A 24-byte TES4 record header (flags at offset 8, like every record) plus the
/// header's own field data.
fn header(flags: u32, tes4_data: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(b"TES4");
    data.extend_from_slice(&(tes4_data.len() as u32).to_le_bytes()); // 4..8
    data.extend_from_slice(&flags.to_le_bytes());                    // 8..12
    data.extend_from_slice(&0u32.to_le_bytes());                     // form id 12..16
    data.extend_from_slice(&0u16.to_le_bytes());                     // version 16..18
    data.extend_from_slice(&0u16.to_le_bytes());                     // unknown 18..20
    data.extend_from_slice(&0u16.to_le_bytes());                     // unknown 20..22
    data.extend_from_slice(&0u16.to_le_bytes());                     // unknown 22..24
    data.extend_from_slice(tes4_data);
    data
}

fn field(sig: &str, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(sig.as_bytes());
    f.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    f.extend_from_slice(payload);
    f
}

/// A full 24-byte record header (sig, size, flags, form id, 8 bytes of
/// version/unknown) around the field data.
fn record(sig: &str, fields: &[u8]) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend_from_slice(sig.as_bytes());
    r.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    r.extend_from_slice(&0u32.to_le_bytes()); // flags
    r.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // form id
    r.extend_from_slice(&0u16.to_le_bytes()); // version
    r.extend_from_slice(&0u16.to_le_bytes()); // unknown
    r.extend_from_slice(&0u16.to_le_bytes()); // unknown
    r.extend_from_slice(&0u16.to_le_bytes()); // unknown
    r.extend_from_slice(fields);
    r
}

/// A full 24-byte GRUP header (magic, size, label, group type, 8 more bytes)
/// around the child records.
fn grup(label: &str, body: &[u8]) -> Vec<u8> {
    let mut g = Vec::new();
    g.extend_from_slice(b"GRUP");
    g.extend_from_slice(&((24 + body.len()) as u32).to_le_bytes());
    g.extend_from_slice(label.as_bytes());
    g.extend_from_slice(&0u32.to_le_bytes()); // group type
    g.extend_from_slice(&0u32.to_le_bytes()); // timestamp/version
    g.extend_from_slice(&0u32.to_le_bytes()); // unknown
    g.extend_from_slice(body);
    g
}

#[test]
fn missing_localized_flag_is_an_error() {
    let data = header(0x0001, b"");
    let result = validate_plugin_bytes(&data, "t.esm").unwrap();
    assert!(!result.is_localized);
    let issue = result
        .issues
        .iter()
        .find(|i| i.code == "NO_LOCALIZED_FLAG")
        .expect("missing flag is reported");
    assert_eq!(issue.severity, SEVERITY_ERROR);
    assert!(result.has_errors());
}

#[test]
fn localized_flag_set_and_masters_listed_is_clean() {
    let mut tes4 = field("MAST", b"Starfield.esm\0");
    tes4.extend_from_slice(&field("DATA", &[0, 0, 0, 0]));
    let data = header(0x0081, &tes4); // 0x80 localized + 0x01 esm
    let result = validate_plugin_bytes(&data, "t.esm").unwrap();
    assert!(result.is_localized);
    assert_eq!(result.masters, vec!["Starfield.esm"]);
    assert!(
        !result.has_errors(),
        "{:?}",
        result.issues.iter().map(|i| &i.code).collect::<Vec<_>>()
    );
    // the MASTERS info is present, NO_MASTERS is not
    assert!(result.issues.iter().any(|i| i.code == "MASTERS"));
    assert!(!result.issues.iter().any(|i| i.code == "NO_MASTERS"));
    assert!(!result.issues.iter().any(|i| i.code == "MISSING_STARFIELD_ESM"));
}

#[test]
fn dial_scen_info_records_are_override_errors() {
    let mut body = Vec::new();
    body.extend(record("DIAL", b""));
    body.extend(record("DIAL", b""));
    body.extend(record("SCEN", b""));
    body.extend(record("INFO", b""));
    let data = header(0x0081, b"");
    let mut data = data;
    data.extend(grup("DIAL", &body));
    let result = validate_plugin_bytes(&data, "x.esp").unwrap();
    for code in ["OVERRIDE_DIAL", "OVERRIDE_SCEN", "OVERRIDE_INFO"] {
        let issue = result
            .issues
            .iter()
            .find(|i| i.code == code)
            .unwrap_or_else(|| panic!("{code} missing"));
        assert_eq!(issue.severity, SEVERITY_ERROR);
    }
    let dial = result.issues.iter().find(|i| i.code == "OVERRIDE_DIAL").unwrap();
    assert!(dial.message.contains("2 DIAL"), "{}", dial.message);
    // records inside a GRUP are counted (the walk is GRUP-aware)
    assert_eq!(result.record_counts.get("DIAL"), Some(&2));
    assert!(result.has_errors());
}

#[test]
fn onam_and_missing_starfield_checks() {
    // ONAM with two form ids, master list without Starfield.esm
    let mut tes4 = field("MAST", b"SomeMod.esm\0");
    tes4.extend_from_slice(&field("DATA", &[0, 0, 0, 0]));
    tes4.extend_from_slice(&field("ONAM", &[1, 0, 0, 0, 2, 0, 0, 0]));
    let data = header(0x0081, &tes4);
    let result = validate_plugin_bytes(&data, "x.esp").unwrap();
    assert_eq!(result.onam_count, 2);
    assert!(result.issues.iter().any(|i| i.code == "ONAM_OVERRIDES"));
    let missing = result
        .issues
        .iter()
        .find(|i| i.code == "MISSING_STARFIELD_ESM")
        .expect("starfield.esm master check");
    assert_eq!(missing.severity, SEVERITY_WARNING);

    // a plugin with no masters at all
    let bare = header(0x0081, b"");
    let result = validate_plugin_bytes(&bare, "y.esp").unwrap();
    assert!(result.issues.iter().any(|i| i.code == "NO_MASTERS"));
    assert!(!result.issues.iter().any(|i| i.code == "MISSING_STARFIELD_ESM"));
}

#[test]
fn issues_are_sorted_worst_first_and_not_a_plugin_is_an_error() {
    let mut tes4 = field("MAST", b"Starfield.esm\0");
    tes4.extend_from_slice(&field("DATA", &[0, 0, 0, 0]));
    let mut data = header(0x0001, &tes4); // not localized → error
    data.extend(record("DIAL", b"")); // → error
    let result = validate_plugin_bytes(&data, "z.esp").unwrap();
    let severities: Vec<&str> = result.issues.iter().map(|i| i.severity.as_str()).collect();
    let first_info = severities.iter().position(|s| *s == SEVERITY_INFO);
    let first_err = severities.iter().position(|s| *s == SEVERITY_ERROR);
    if let (Some(e), Some(i)) = (first_err, first_info) {
        assert!(e < i, "errors must sort before info");
    }

    assert!(validate_plugin_bytes(b"nope", "bad").is_err());
}

#[test]
fn patch_localized_flag_sets_bit_and_writes_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.esm");
    let data = header(0x0001, b"");
    std::fs::write(&path, &data).unwrap();

    let backup = patch_localized_flag(&path).unwrap();
    assert_eq!(backup, dir.path().join("p.bak"));
    let patched = std::fs::read(&path).unwrap();
    let flags = u32::from_le_bytes([patched[8], patched[9], patched[10], patched[11]]);
    assert_eq!(flags & 0x80, 0x80, "flag set");
    assert_eq!(std::fs::read(&backup).unwrap(), data, "backup holds the original");

    // patching again is refused, not double-applied
    assert!(patch_localized_flag(&path).is_err());
}
