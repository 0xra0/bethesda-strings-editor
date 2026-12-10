//! Port of `bethesda_strings/vmad_handler.py` — parser / safe editor for
//! VMAD (Papyrus script attachment) subrecords.
//!
//! VMAD wstring layout: `uint16 length` followed by `length` bytes (NOT
//! null-terminated). Property/script *names* are wstrings too but are never
//! collected — translating them would break the script binding.

/// reads like display text — safe to edit
pub const RISK_TRANSLATABLE: &str = "translatable";
/// ambiguous — translator should verify
pub const RISK_REVIEW: &str = "review";
/// identifier / path / empty — do NOT edit
pub const RISK_LOCKED: &str = "locked";

/// Resource extensions that mark a value as a file/asset path (never text).
const RESOURCE_EXTS: &[&str] = &[
    "swf", "dds", "nif", "wav", "xwm", "fuz", "wem", "lip", "hkx", "seq", "psc", "pex", "esp",
    "esm", "esl", "ba2", "txt", "json", "ini", "bgsm", "bgem", "mat", "tga", "png", "dlstrings",
    "ilstrings", "strings",
];

/// Property-name fragments that imply the value is an identifier / resource.
const NAME_LOCK_HINTS: &[&str] = &[
    "path", "file", "event", "keyword", "sound", "model", "script", "func", "form", "anim",
    "node", "graph", "marker", "editorid", "edid", "ref", "global", "quest", "stage", "alias",
    "actorvalue", "av", "perk", "spell",
];
/// Property-name fragments that imply the value is shown to the player.
const NAME_TEXT_HINTS: &[&str] = &[
    "text", "name", "title", "message", "msg", "label", "desc", "caption", "tooltip", "header",
    "button", "display", "greeting", "line", "prompt", "note", "subtitle", "string",
];

fn is_ident_shaped(v: &str) -> bool {
    let mut chars = v.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn has_camel_boundary(v: &str) -> bool {
    let bytes = v.as_bytes();
    for i in 0..bytes.len().saturating_sub(1) {
        if bytes[i].is_ascii_lowercase() && bytes[i + 1].is_ascii_uppercase() {
            return true;
        }
    }
    false
}

/// Decide whether a script-property string is safe display text.
///
/// Returns `(risk, reason)`.
pub fn classify_string_property(prop_name: &str, value: &str) -> (&'static str, String) {
    let name = prop_name.to_lowercase();
    let v = value;

    if v.trim().is_empty() {
        return (RISK_LOCKED, "Empty value — not display text.".into());
    }

    // Hard resource / path markers always win.
    if v.contains('/') || v.contains('\\') {
        return (
            RISK_LOCKED,
            "Contains a path separator — looks like a resource path.".into(),
        );
    }
    if let Some(dot) = v.rfind('.') {
        let ext = v[dot + 1..].to_lowercase();
        if RESOURCE_EXTS.contains(&ext.as_str()) {
            return (RISK_LOCKED, format!("Ends in .{ext} — looks like a file / asset name."));
        }
    }

    let name_text = NAME_TEXT_HINTS.iter().any(|h| name.contains(h));
    let name_lock = NAME_LOCK_HINTS.iter().any(|h| name.contains(h));

    if name_text && !name_lock {
        return (RISK_TRANSLATABLE, "Property name marks it as display text.".into());
    }
    if name_lock && !name_text {
        return (
            RISK_LOCKED,
            "Property name marks it as an identifier / resource.".into(),
        );
    }

    let has_space = v.trim().contains(' ');
    if has_space {
        return (RISK_TRANSLATABLE, "Reads like display text (multiple words).".into());
    }

    // Single token: identifier-shaped values are locked.
    if is_ident_shaped(v) && (v.contains('_') || !v.chars().any(|c| c.is_lowercase()) || has_camel_boundary(v))
    {
        return (
            RISK_LOCKED,
            "Looks like a script identifier (single token, no spaces).".into(),
        );
    }

    (
        RISK_REVIEW,
        "Single word — verify it is shown to the player before editing.".into(),
    )
}

/// A single string-typed property value extracted from a VMAD buffer.
#[derive(Debug, Clone, Default)]
pub struct VmadString {
    pub script_name: String,
    pub prop_name: String,
    /// -1 for a scalar String property; >=0 for array element
    pub array_index: i32,
    pub value: String,
    /// RISK_* constant
    pub risk: String,
    pub reason: String,
    /// offset of the uint16 length prefix
    pub len_pos: usize,
    /// offset of the first character byte
    pub value_start: usize,
    /// offset just past the last character byte
    pub value_end: usize,
}

/// Result of parsing a VMAD field buffer.
#[derive(Debug, Clone, Default)]
pub struct VmadInfo {
    pub version: i16,
    pub object_format: i16,
    pub script_names: Vec<String>,
    pub strings: Vec<VmadString>,
    /// False if an unknown type / truncation stopped the walk
    pub fully_parsed: bool,
}

// Property type codes (Papyrus VMAD property union).
const T_OBJECT: u8 = 1;
const T_STRING: u8 = 2;
const T_INT32: u8 = 3;
const T_FLOAT: u8 = 4;
const T_BOOL: u8 = 5;
const T_ARR_OBJECT: u8 = 11;
const T_ARR_STRING: u8 = 12;
const T_ARR_INT32: u8 = 13;
const T_ARR_FLOAT: u8 = 14;
const T_ARR_BOOL: u8 = 15;

const OBJECT_SIZE: usize = 8; // both objectFormat 1 and 2 encode an Object in 8 bytes

/// Parse a VMAD field buffer and extract every string-property value.
///
/// `data` is the raw field payload (the bytes after the 6-byte field header).
/// Never fails: malformed input yields `fully_parsed = false` with whatever
/// was decoded before the problem.
pub fn parse_vmad(data: &[u8], encoding: &str) -> VmadInfo {
    let mut info = VmadInfo::default();
    let n = data.len();
    if n < 6 {
        return info;
    }

    let rd_u16 = |pos: usize| -> Option<u16> {
        if pos + 2 > n {
            None
        } else {
            Some(u16::from_le_bytes([data[pos], data[pos + 1]]))
        }
    };
    let rd_u32 = |pos: usize| -> Option<u32> {
        if pos + 4 > n {
            None
        } else {
            Some(u32::from_le_bytes([
                data[pos],
                data[pos + 1],
                data[pos + 2],
                data[pos + 3],
            ]))
        }
    };
    let rd_i16 = |pos: usize| -> Option<i16> {
        rd_u16(pos).map(|v| v as i16)
    };

    let version = match rd_i16(0) {
        Some(v) => v,
        None => return info,
    };
    let object_format = match rd_i16(2) {
        Some(v) => v,
        None => return info,
    };
    let script_count = match rd_u16(4) {
        Some(v) => v,
        None => return info,
    };
    info.version = version;
    info.object_format = object_format;
    let has_status = version >= 4;

    let read_wstr_span = |pos: usize| -> Option<(String, usize, usize, usize, usize)> {
        // (text, len_pos, value_start, value_end, next_pos)
        if pos + 2 > n {
            return None;
        }
        let length = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        let value_start = pos + 2;
        let value_end = value_start + length;
        if value_end > n {
            return None;
        }
        let text = crate::encoding::decode_lossy(&data[value_start..value_end], encoding);
        Some((text, pos, value_start, value_end, value_end))
    };

    let mut pos = 6usize;
    let mut ok = true;

    'outer: for _ in 0..script_count {
        // script name
        let (name, next) = match read_wstr_span(pos) {
            Some(v) => (v.0, v.4),
            None => {
                ok = false;
                break 'outer;
            }
        };
        info.script_names.push(name.clone());
        pos = next;
        if has_status {
            if pos + 1 > n {
                ok = false;
                break 'outer;
            }
            pos += 1;
        }
        let prop_count = match rd_u16(pos) {
            Some(v) => v,
            None => {
                ok = false;
                break 'outer;
            }
        };
        pos += 2;
        for _ in 0..prop_count {
            let (pname, next) = match read_wstr_span(pos) {
                Some(v) => (v.0, v.4),
                None => {
                    ok = false;
                    break 'outer;
                }
            };
            pos = next;
            if pos >= n {
                ok = false;
                break 'outer;
            }
            let ptype = data[pos];
            pos += 1;
            if has_status {
                if pos + 1 > n {
                    ok = false;
                    break 'outer;
                }
                pos += 1;
            }
            // consume one property value, collecting string values
            match ptype {
                T_OBJECT => {
                    if pos + OBJECT_SIZE > n {
                        ok = false;
                        break 'outer;
                    }
                    pos += OBJECT_SIZE;
                }
                T_INT32 | T_FLOAT => {
                    if pos + 4 > n {
                        ok = false;
                        break 'outer;
                    }
                    pos += 4;
                }
                T_BOOL => {
                    if pos + 1 > n {
                        ok = false;
                        break 'outer;
                    }
                    pos += 1;
                }
                T_STRING => {
                    let (text, len_pos, vstart, vend, next) = match read_wstr_span(pos) {
                        Some(v) => v,
                        None => {
                            ok = false;
                            break 'outer;
                        }
                    };
                    let (risk, reason) =
                        classify_string_property(&pname, &text);
                    info.strings.push(VmadString {
                        script_name: name.clone(),
                        prop_name: pname.clone(),
                        array_index: -1,
                        value: text,
                        risk: risk.to_string(),
                        reason,
                        len_pos,
                        value_start: vstart,
                        value_end: vend,
                    });
                    pos = next;
                }
                T_ARR_STRING => {
                    let count = match rd_u32(pos) {
                        Some(v) => v,
                        None => {
                            ok = false;
                            break 'outer;
                        }
                    };
                    pos += 4;
                    for i in 0..count {
                        let (text, len_pos, vstart, vend, next) = match read_wstr_span(pos) {
                            Some(v) => v,
                            None => {
                                ok = false;
                                break 'outer;
                            }
                        };
                        let (risk, reason) = classify_string_property(&pname, &text);
                        info.strings.push(VmadString {
                            script_name: name.clone(),
                            prop_name: pname.clone(),
                            array_index: i as i32,
                            value: text,
                            risk: risk.to_string(),
                            reason,
                            len_pos,
                            value_start: vstart,
                            value_end: vend,
                        });
                        pos = next;
                    }
                }
                T_ARR_OBJECT => {
                    let count = match rd_u32(pos) {
                        Some(v) => v,
                        None => {
                            ok = false;
                            break 'outer;
                        }
                    };
                    pos += 4;
                    if pos + count as usize * OBJECT_SIZE > n {
                        ok = false;
                        break 'outer;
                    }
                    pos += count as usize * OBJECT_SIZE;
                }
                T_ARR_INT32 | T_ARR_FLOAT => {
                    let count = match rd_u32(pos) {
                        Some(v) => v,
                        None => {
                            ok = false;
                            break 'outer;
                        }
                    };
                    pos += 4;
                    if pos + count as usize * 4 > n {
                        ok = false;
                        break 'outer;
                    }
                    pos += count as usize * 4;
                }
                T_ARR_BOOL => {
                    let count = match rd_u32(pos) {
                        Some(v) => v,
                        None => {
                            ok = false;
                            break 'outer;
                        }
                    };
                    pos += 4;
                    if pos + count as usize > n {
                        ok = false;
                        break 'outer;
                    }
                    pos += count as usize;
                }
                _ => {
                    // Unknown property type — we can no longer locate the
                    // next field reliably.
                    ok = false;
                    break 'outer;
                }
            }
        }
    }

    info.fully_parsed = ok;
    info
}

/// Return a new VMAD buffer with selected string values replaced.
///
/// `new_values` maps a string index (position in `VmadInfo.strings`) to its
/// new text. Only the affected wstrings (their length prefix + bytes) are
/// rewritten; every other byte of `data` is preserved exactly.
pub fn replace_strings(data: &[u8], new_values: &[(usize, String)], encoding: &str) -> Vec<u8> {
    if new_values.is_empty() {
        return data.to_vec();
    }

    let info = parse_vmad(data, encoding);
    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new(); // (len_pos, value_end, new_bytes)
    for (idx, val) in new_values {
        if *idx >= info.strings.len() {
            continue;
        }
        let s = &info.strings[*idx];
        let mut nb = crate::encoding::encode(val, encoding);
        if nb.len() > 0xFFFF {
            nb.truncate(0xFFFF);
        }
        edits.push((s.len_pos, s.value_end, nb));
    }

    if edits.is_empty() {
        return data.to_vec();
    }

    edits.sort_by_key(|(len_pos, value_end, _)| (*len_pos, *value_end));
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut prev = 0usize;
    for (len_pos, value_end, nb) in edits {
        out.extend_from_slice(&data[prev..len_pos]);
        out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        out.extend_from_slice(&nb);
        prev = value_end;
    }
    out.extend_from_slice(&data[prev..]);
    out
}

/// Return the VMAD field payload from a (decompressed) record body, or None.
///
/// Handles the `XXXX` oversize-length override used when a VMAD exceeds the
/// 16-bit field size limit.
pub fn find_vmad_field(body: &[u8]) -> Option<&[u8]> {
    let mut pos = 0usize;
    let mut next_size = 0usize;
    let n = body.len();
    while pos + 6 <= n {
        let fsig = &body[pos..pos + 4];
        let fsize = u16::from_le_bytes([body[pos + 4], body[pos + 5]]) as usize;
        pos += 6;
        let actual = if next_size != 0 { next_size } else { fsize };
        next_size = 0;
        if pos + actual > n {
            break;
        }
        let fdata = &body[pos..pos + actual];
        pos += actual;
        if fsig == b"XXXX" {
            if fdata.len() >= 4 {
                next_size = u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]) as usize;
            }
            continue;
        }
        if fsig == b"VMAD" {
            return Some(fdata);
        }
    }
    None
}
