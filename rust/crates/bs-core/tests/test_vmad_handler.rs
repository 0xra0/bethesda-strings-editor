//! Port of `tests/test_vmad_handler.py` — VMAD parse/classify/byte-splice +
//! ESP-level scan/apply round-trips including compressed records and records
//! inside GRUPs. Synthetic buffers only.

use bs_core::esp_handler::{apply_vmad_translations, scan_vmad, EspFile};
use bs_core::vmad_handler as v;
use std::collections::HashMap;

// ── Synthetic VMAD / record builders ─────────────────────────────────────────

fn wstr(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = (b.len() as u16).to_le_bytes().to_vec();
    out.extend_from_slice(b);
    out
}

const T_OBJECT: u8 = 1;
const T_STRING: u8 = 2;
const T_INT32: u8 = 3;
const T_FLOAT: u8 = 4;
const T_BOOL: u8 = 5;
const T_ARR_OBJECT: u8 = 11;
const T_ARR_STRING: u8 = 12;
const T_ARR_INT32: u8 = 13;

fn value(ptype: u8, v: &PropValue) -> Vec<u8> {
    match ptype {
        T_OBJECT => vec![0u8; 8],
        T_STRING => wstr(v.as_str()),
        T_INT32 => (v.as_int() as i32).to_le_bytes().to_vec(),
        T_FLOAT => (v.as_float() as f32).to_le_bytes().to_vec(),
        T_BOOL => vec![if v.as_bool() { 1 } else { 0 }],
        T_ARR_OBJECT => {
            let n = v.as_list().len() as u32;
            let mut out = n.to_le_bytes().to_vec();
            for _ in 0..n {
                out.extend_from_slice(&[0u8; 8]);
            }
            out
        }
        T_ARR_STRING => {
            let list = v.as_list();
            let mut out = (list.len() as u32).to_le_bytes().to_vec();
            for s in list {
                out.extend_from_slice(&wstr(s));
            }
            out
        }
        T_ARR_INT32 => {
            let list = v.as_int_list();
            let mut out = (list.len() as u32).to_le_bytes().to_vec();
            for i in list {
                out.extend_from_slice(&(*i as i32).to_le_bytes());
            }
            out
        }
        _ => panic!("unsupported test type {ptype}"),
    }
}

/// Test value payload for a property.
enum PropValue<'a> {
    Str(&'a str),
    Int(i64),
    Float(f64),
    Bool(bool),
    List(Vec<&'a str>),
    IntList(Vec<i64>),
}

impl<'a> PropValue<'a> {
    fn as_str(&self) -> &'a str {
        match self {
            PropValue::Str(s) => s,
            _ => panic!("not a string"),
        }
    }
    fn as_int(&self) -> i64 {
        match self {
            PropValue::Int(i) => *i,
            _ => panic!("not an int"),
        }
    }
    fn as_float(&self) -> f64 {
        match self {
            PropValue::Float(f) => *f,
            _ => panic!("not a float"),
        }
    }
    fn as_bool(&self) -> bool {
        match self {
            PropValue::Bool(b) => *b,
            _ => panic!("not a bool"),
        }
    }
    fn as_list(&self) -> &[&'a str] {
        match self {
            PropValue::List(l) => l,
            _ => panic!("not a list"),
        }
    }
    fn as_int_list(&self) -> &[i64] {
        match self {
            PropValue::IntList(l) => l,
            _ => panic!("not an int list"),
        }
    }
}

/// (script name, [(property name, type, value)])
type ScriptSpec<'a> = [(&'a str, &'a [(&'a str, u8, PropValue<'a>)])];

fn build_vmad(
    scripts: &ScriptSpec<'_>,
    version: i16,
    object_format: i16,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&object_format.to_le_bytes());
    out.extend_from_slice(&(scripts.len() as u16).to_le_bytes());
    for (sname, props) in scripts {
        out.extend_from_slice(&wstr(sname));
        if version >= 4 {
            out.push(0); // script status
        }
        out.extend_from_slice(&(props.len() as u16).to_le_bytes());
        for (pname, ptype, value_) in *props {
            out.extend_from_slice(&wstr(pname));
            out.push(*ptype);
            if version >= 4 {
                out.push(0); // property status
            }
            out.extend_from_slice(&value(*ptype, value_));
        }
    }
    out
}

fn field(sig: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = sig.to_vec();
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn record(sig: &[u8], form_id: u32, fields: &[u8], flags: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(sig);
    out.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&form_id.to_le_bytes());
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(fields);
    out
}

fn tes4() -> Vec<u8> {
    let hedr = {
        let mut f = b"HEDR".to_vec();
        f.extend_from_slice(&4u16.to_le_bytes());
        f.extend_from_slice(&0.96f32.to_le_bytes());
        f.extend_from_slice(&0u32.to_le_bytes());
        f.extend_from_slice(&0x800u32.to_le_bytes());
        f
    };
    record(b"TES4", 0, &hedr, 0)
}

// ── parse: extraction of string properties ───────────────────────────────────

#[test]
fn parse_extracts_scalar_string() {
    let buf = build_vmad(
        &[(
            "MyScript",
            &[
                ("ButtonText", T_STRING, PropValue::Str("Press to open")),
                ("SomeInt", T_INT32, PropValue::Int(42)),
            ],
        )],
        6,
        2,
    );
    let info = v::parse_vmad(&buf, "utf-8");
    assert!(info.fully_parsed);
    assert_eq!(info.version, 6);
    assert_eq!(info.script_names, ["MyScript"]);
    assert_eq!(info.strings.len(), 1);
    assert_eq!(info.strings[0].value, "Press to open");
    assert_eq!(info.strings[0].prop_name, "ButtonText");
    assert_eq!(info.strings[0].array_index, -1);
}

#[test]
fn parse_skips_non_string_types() {
    let buf = build_vmad(
        &[(
            "S",
            &[
                ("Obj", T_OBJECT, PropValue::List(vec![])),
                ("Flag", T_BOOL, PropValue::Bool(true)),
                ("Amount", T_FLOAT, PropValue::Float(1.5)),
                ("Refs", T_ARR_OBJECT, PropValue::List(vec!["", "", ""])),
                ("Nums", T_ARR_INT32, PropValue::IntList(vec![1, 2])),
            ],
        )],
        6,
        2,
    );
    let info = v::parse_vmad(&buf, "utf-8");
    assert!(info.fully_parsed);
    assert!(info.strings.is_empty());
}

#[test]
fn parse_array_of_strings() {
    let buf = build_vmad(
        &[(
            "S",
            &[(
                "Options",
                T_ARR_STRING,
                PropValue::List(vec!["Yes please", "No thanks", "Maybe later"]),
            )],
        )],
        6,
        2,
    );
    let info = v::parse_vmad(&buf, "utf-8");
    assert!(info.fully_parsed);
    let values: Vec<&str> = info.strings.iter().map(|s| s.value.as_str()).collect();
    assert_eq!(values, ["Yes please", "No thanks", "Maybe later"]);
    let idxs: Vec<i32> = info.strings.iter().map(|s| s.array_index).collect();
    assert_eq!(idxs, [0, 1, 2]);
}

#[test]
fn parse_version2_has_no_status_bytes() {
    let buf = build_vmad(
        &[("S", &[("Msg", T_STRING, PropValue::Str("Hello there"))])],
        2,
        2,
    );
    let info = v::parse_vmad(&buf, "utf-8");
    assert!(info.fully_parsed);
    assert_eq!(info.version, 2);
    assert_eq!(info.strings[0].value, "Hello there");
}

#[test]
fn parse_unknown_type_stops_gracefully() {
    let mut body = Vec::new();
    body.extend_from_slice(&6i16.to_le_bytes());
    body.extend_from_slice(&2i16.to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&wstr("S"));
    body.push(0);
    body.extend_from_slice(&2u16.to_le_bytes());
    body.extend_from_slice(&wstr("Good"));
    body.push(T_STRING);
    body.push(0);
    body.extend_from_slice(&wstr("Visible text"));
    body.extend_from_slice(&wstr("Bad"));
    body.push(99);
    body.push(0);
    body.extend_from_slice(&[0xDE, 0xAD]);
    let info = v::parse_vmad(&body, "utf-8");
    assert!(!info.fully_parsed);
    // The string decoded before the bad type is still captured.
    assert!(info.strings.iter().any(|s| s.value == "Visible text"));
}

#[test]
fn parse_truncated_buffer_no_crash() {
    let buf = build_vmad(
        &[("S", &[("T", T_STRING, PropValue::Str("abc"))])],
        6,
        2,
    );
    let info = v::parse_vmad(&buf[..buf.len() - 2], "utf-8");
    assert!(!info.fully_parsed);
}

#[test]
fn parse_empty() {
    let info = v::parse_vmad(b"", "utf-8");
    assert!(info.strings.is_empty());
    assert!(!info.fully_parsed);
}

// ── risk classification ──────────────────────────────────────────────────────

#[test]
fn classify_paths_locked() {
    for (name, value) in [
        ("TexturePath", "textures/ui/foo.dds"),
        ("AnyName", "data\\meshes\\thing.nif"),
        ("Resource", "scripts/MyScript.pex"),
        ("Whatever", "ButtonClicked.swf"),
    ] {
        let (risk, _) = v::classify_string_property(name, value);
        assert_eq!(risk, v::RISK_LOCKED, "{name}={value}");
    }
}

#[test]
fn classify_identifier_names_locked() {
    for (name, value) in [
        ("EventName", "OnActivate"),
        ("KeywordEdid", "WeaponTypeLaser"),
        ("ScriptVar", "MQ101_StartStage"),
    ] {
        let (risk, _) = v::classify_string_property(name, value);
        assert_eq!(risk, v::RISK_LOCKED, "{name}={value}");
    }
}

#[test]
fn classify_empty_locked() {
    let (risk, _) = v::classify_string_property("Anything", "   ");
    assert_eq!(risk, v::RISK_LOCKED);
}

#[test]
fn classify_text_property_translatable() {
    let (risk, _) = v::classify_string_property("ButtonText", "Continue");
    assert_eq!(risk, v::RISK_TRANSLATABLE);
}

#[test]
fn classify_phrase_translatable() {
    let (risk, _) =
        v::classify_string_property("Custom01", "Welcome to the New Atlantis spaceport");
    assert_eq!(risk, v::RISK_TRANSLATABLE);
}

#[test]
fn classify_single_token_identifier_locked() {
    let (risk, _) = v::classify_string_property("Custom01", "MyEventName");
    assert_eq!(risk, v::RISK_LOCKED);
}

#[test]
fn classify_single_plain_word_review() {
    let (risk, _) = v::classify_string_property("Custom01", "metal");
    assert_eq!(risk, v::RISK_REVIEW);
}

// ── safe splice (replace_strings) ────────────────────────────────────────────

#[test]
fn replace_grows_and_round_trips() {
    let buf = build_vmad(
        &[(
            "S",
            &[
                ("A", T_STRING, PropValue::Str("old")),
                ("Keep", T_INT32, PropValue::Int(7)),
                ("B", T_STRING, PropValue::Str("second value here")),
            ],
        )],
        6,
        2,
    );
    let new = v::replace_strings(&buf, &[(0, "a much longer replacement string".to_string())], "utf-8");
    let info = v::parse_vmad(&new, "utf-8");
    assert!(info.fully_parsed);
    assert_eq!(info.strings[0].value, "a much longer replacement string");
    assert_eq!(info.strings[1].value, "second value here"); // untouched
}

#[test]
fn replace_shrinks() {
    let buf = build_vmad(
        &[("S", &[("A", T_STRING, PropValue::Str("a long original value"))])],
        6,
        2,
    );
    let new = v::replace_strings(&buf, &[(0, "hi".to_string())], "utf-8");
    let info = v::parse_vmad(&new, "utf-8");
    assert_eq!(info.strings[0].value, "hi");
    assert!(info.fully_parsed);
}

#[test]
fn replace_multiple_at_once() {
    let buf = build_vmad(
        &[(
            "S",
            &[
                ("A", T_STRING, PropValue::Str("one")),
                ("B", T_STRING, PropValue::Str("two")),
                ("C", T_STRING, PropValue::Str("three")),
            ],
        )],
        6,
        2,
    );
    let new = v::replace_strings(
        &buf,
        &[(0, "FIRST".to_string()), (2, "THIRD".to_string())],
        "utf-8",
    );
    let info = v::parse_vmad(&new, "utf-8");
    let values: Vec<&str> = info.strings.iter().map(|s| s.value.as_str()).collect();
    assert_eq!(values, ["FIRST", "two", "THIRD"]);
}

#[test]
fn replace_preserves_trailing_bytes() {
    let buf = build_vmad(&[("S", &[("A", T_STRING, PropValue::Str("abc"))])], 6, 2);
    let tail: &[u8] = b"\xca\xfe\xba\xbe fragment-like trailing data";
    let mut with_tail = buf.clone();
    with_tail.extend_from_slice(tail);
    let edited = v::replace_strings(&with_tail, &[(0, "xyz".to_string())], "utf-8");
    assert!(edited.ends_with(tail));
}

#[test]
fn replace_no_edits_returns_same() {
    let buf = build_vmad(&[("S", &[("A", T_STRING, PropValue::Str("abc"))])], 6, 2);
    assert_eq!(v::replace_strings(&buf, &[], "utf-8"), buf);
    assert_eq!(
        v::replace_strings(&buf, &[(99, "ignored".to_string())], "utf-8"),
        buf
    );
}

#[test]
fn replace_array_element() {
    let buf = build_vmad(
        &[(
            "S",
            &[("Opts", T_ARR_STRING, PropValue::List(vec!["x", "y", "z"]))],
        )],
        6,
        2,
    );
    let new = v::replace_strings(&buf, &[(1, "MIDDLE".to_string())], "utf-8");
    let info = v::parse_vmad(&new, "utf-8");
    let values: Vec<&str> = info.strings.iter().map(|s| s.value.as_str()).collect();
    assert_eq!(values, ["x", "MIDDLE", "z"]);
}

#[test]
fn replace_cp1251_encoding() {
    let buf = build_vmad(&[("S", &[("Msg", T_STRING, PropValue::Str("Hello"))])], 6, 2);
    let new = v::replace_strings(&buf, &[(0, "Привіт".to_string())], "cp1251");
    let info = v::parse_vmad(&new, "cp1251");
    assert_eq!(info.strings[0].value, "Привіт");
}

// ── find_vmad_field ──────────────────────────────────────────────────────────

#[test]
fn find_vmad_field() {
    let vmad = build_vmad(&[("S", &[("T", T_STRING, PropValue::Str("text"))])], 6, 2);
    let body = [
        field(b"EDID", b"MyForm\0"),
        field(b"VMAD", &vmad),
        field(b"FULL", b"Name\0"),
    ]
    .concat();
    let found = v::find_vmad_field(&body).unwrap();
    assert_eq!(found, vmad.as_slice());
}

#[test]
fn find_vmad_field_absent() {
    let body = [field(b"EDID", b"X\0"), field(b"FULL", b"Y\0")].concat();
    assert!(v::find_vmad_field(&body).is_none());
}

// ── ESP-level scan / apply round-trip ────────────────────────────────────────

fn build_esp(record_bytes: &[u8], wrap_grup: bool) -> Vec<u8> {
    let mut data = tes4();
    if wrap_grup {
        let grup_body = record_bytes;
        let mut grup = b"GRUP".to_vec();
        grup.extend_from_slice(&((24 + grup_body.len()) as u32).to_le_bytes());
        grup.extend_from_slice(b"MESG");
        grup.extend_from_slice(&0u32.to_le_bytes());
        grup.extend_from_slice(&[0u8; 8]);
        data.extend_from_slice(&grup);
        data.extend_from_slice(grup_body);
    } else {
        data.extend_from_slice(record_bytes);
    }
    data
}

fn make_record(form_id: u32, flags: u32) -> Vec<u8> {
    let vmad = build_vmad(
        &[(
            "TerminalScript",
            &[
                ("ButtonText", T_STRING, PropValue::Str("Open the door")),
                ("KeywordEdid", T_STRING, PropValue::Str("MyKeyword01")),
                ("AssetPath", T_STRING, PropValue::Str("textures/x.dds")),
            ],
        )],
        6,
        2,
    );
    let fields = [field(b"EDID", b"MyTerminal\0"), field(b"VMAD", &vmad)].concat();
    record(b"MESG", form_id, &fields, flags)
}

#[test]
fn scan_vmad_top_level_record() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("plugin.esp");
    std::fs::write(&p, build_esp(&make_record(0x1234, 0), false)).unwrap();
    let result = scan_vmad(&p, "utf-8").unwrap();
    assert_eq!(result.records_with_vmad, 1);
    assert_eq!(result.entries.len(), 3);
    let by_prop = |name: &str| {
        result
            .entries
            .iter()
            .find(|e| e.prop_name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(by_prop("ButtonText").risk, v::RISK_TRANSLATABLE);
    assert_eq!(by_prop("KeywordEdid").risk, v::RISK_LOCKED);
    assert_eq!(by_prop("AssetPath").risk, v::RISK_LOCKED);
    assert_eq!(by_prop("ButtonText").edid, "MyTerminal");
    assert_eq!(by_prop("ButtonText").form_id, 0x1234);
}

#[test]
fn scan_vmad_inside_grup() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("plugin.esp");
    std::fs::write(&p, build_esp(&make_record(0x1234, 0), true)).unwrap();
    let result = scan_vmad(&p, "utf-8").unwrap();
    assert_eq!(result.records_with_vmad, 1);
    assert_eq!(result.entries.len(), 3);
}

#[test]
fn apply_vmad_round_trip_top_level() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("plugin.esp");
    std::fs::write(&p, build_esp(&make_record(0x1234, 0), false)).unwrap();
    let result = scan_vmad(&p, "utf-8").unwrap();
    let target = result.entries.iter().find(|e| e.prop_name == "ButtonText").unwrap();

    let mut edits = HashMap::new();
    edits.insert((target.form_id, target.vmad_index), "Відчинити двері".to_string());
    let backup = apply_vmad_translations(&p, &edits, "cp1251", true).unwrap();
    assert!(backup.is_some_and(|b| b.exists()));

    let again = scan_vmad(&p, "cp1251").unwrap();
    let by_prop = |name: &str| {
        again
            .entries
            .iter()
            .find(|e| e.prop_name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(by_prop("ButtonText").original, "Відчинити двері");
    // Other properties untouched.
    assert_eq!(by_prop("KeywordEdid").original, "MyKeyword01");
    assert_eq!(by_prop("AssetPath").original, "textures/x.dds");
}

#[test]
fn apply_vmad_round_trip_in_grup() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("plugin.esp");
    std::fs::write(&p, build_esp(&make_record(0x1234, 0), true)).unwrap();
    let result = scan_vmad(&p, "utf-8").unwrap();
    let target = result.entries.iter().find(|e| e.prop_name == "ButtonText").unwrap();

    let mut edits = HashMap::new();
    edits.insert(
        (target.form_id, target.vmad_index),
        "Much longer translated caption".to_string(),
    );
    apply_vmad_translations(&p, &edits, "utf-8", true).unwrap();

    let again = scan_vmad(&p, "utf-8").unwrap();
    let btn = again.entries.iter().find(|e| e.prop_name == "ButtonText").unwrap();
    assert_eq!(btn.original, "Much longer translated caption");
    // The GRUP must still parse correctly after the size change → 3 entries again.
    assert_eq!(again.entries.len(), 3);
}

#[test]
fn apply_vmad_compressed_record() {
    let tmp = tempfile::tempdir().unwrap();
    let vmad = build_vmad(
        &[("S", &[("Caption", T_STRING, PropValue::Str("Original caption text"))])],
        6,
        2,
    );
    let fields = [field(b"EDID", b"C\0"), field(b"VMAD", &vmad)].concat();
    let decompressed = fields;
    let body = {
        let mut b = (decompressed.len() as u32).to_le_bytes().to_vec();
        b.extend_from_slice(&bs_core::esp_handler::deflate(&decompressed));
        b
    };
    let rec = record(b"MESG", 0x5678, &body, 0x0004_0000); // compressed flag
    let p = tmp.path().join("plugin.esp");
    std::fs::write(&p, build_esp(&rec, false)).unwrap();

    let result = scan_vmad(&p, "utf-8").unwrap();
    assert_eq!(result.entries.len(), 1);
    let target = &result.entries[0];
    assert_eq!(target.original, "Original caption text");

    let mut edits = HashMap::new();
    edits.insert((target.form_id, target.vmad_index), "New caption".to_string());
    apply_vmad_translations(&p, &edits, "utf-8", true).unwrap();
    let again = scan_vmad(&p, "utf-8").unwrap();
    assert_eq!(again.entries[0].original, "New caption");
}

#[test]
fn apply_vmad_no_matching_edits_is_noop() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("plugin.esp");
    let original = build_esp(&make_record(0x1234, 0), false);
    std::fs::write(&p, &original).unwrap();
    // Edit targets a form_id that doesn't exist → file unchanged.
    let mut edits = HashMap::new();
    edits.insert((0xDEAD_BEEFu32, 0usize), "ignored".to_string());
    apply_vmad_translations(&p, &edits, "utf-8", false).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), original);
}

// ── EspFile parses synthetic plugin (integration of load path) ───────────────

#[test]
fn esp_load_parses_synthetic_plugin() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("plugin.esp");
    std::fs::write(&p, build_esp(&make_record(0x1234, 0), false)).unwrap();
    let mut esp = EspFile::default();
    esp.load(&p, "utf-8").unwrap();
    assert!(!esp.is_localized);
    // The MESG record's FULL field is not present, but VMAD fields are not
    // string-table entries either — the EspFile scan collects only
    // field-table strings. There are none in this synthetic record.
    assert!(esp.strings.is_empty());
}
