//! Port of `bethesda_strings/esp_handler.py` — parser for Bethesda ESP/ESM
//! plugin files (Starfield format).
//!
//! Extracts translatable strings from non-localized plugins (text stored
//! directly in field buffers). Localized plugins contain 4-byte string IDs;
//! for those, use [`BethesdaStringFile`](bs_core::BethesdaStringFile) with the
//! companion `.strings` files instead.

use crate::error::{Error, Result};
use crate::vmad_handler;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::Path;

/// Field/record definitions (Starfield _recorddefs.txt).
/// Each entry: (field_sig, record_sig, list_index, ignored, proc_id)
const FIELD_DEFS: &[(&str, &str, u8, bool, u8)] = &[
    // Wildcard — any record
    ("FULL", "*", 0, false, 0),
    ("DESC", "*", 1, false, 0),
    // Explicit ignores (override the wildcard)
    ("FULL", "IMAD", 0, true, 0),
    // GMST — only DATA fields whose EDID starts with 's'
    ("DATA", "GMST", 0, false, 1),
    // Specific field+record pairs
    ("DNAM", "MGEF", 0, false, 0),
    ("NAM1", "INFO", 2, false, 0),
    ("SHRT", "NPC_", 0, false, 0),
    ("CNAM", "QUST", 1, false, 0),
    ("CNAM", "BOOK", 1, false, 0),
    ("TNAM", "WOOP", 0, false, 0),
    ("NNAM", "QUST", 0, false, 0),
    ("NNAM", "MESG", 0, false, 0),
    ("ITXT", "MESG", 0, false, 0),
    ("RDMP", "REGN", 0, false, 0),
    ("RNAM", "ACTI", 0, false, 0),
    ("RNAM", "FLOR", 0, false, 0),
    ("RNAM", "INFO", 0, false, 0),
    ("BPTN", "BPTD", 0, false, 0),
    ("MNAM", "FACT", 0, false, 0),
    ("FNAM", "FACT", 0, false, 0),
    ("DESC", "LSCR", 0, false, 0),
    ("ONAM", "AMMO", 0, false, 0),
    ("ONAM", "LVLI", 0, false, 0),
    ("ANAM", "AVIF", 0, false, 0),
    ("WNAM", "INNR", 0, false, 0),
    ("FMRN", "RACE", 0, false, 0),
    ("BTXT", "TERM", 0, false, 0),
    ("ITXT", "TERM", 0, false, 0),
    ("RNAM", "TERM", 0, false, 0),
    ("UNAM", "TERM", 0, false, 0),
    ("WNAM", "TERM", 0, false, 0),
    ("DNAM", "ALCH", 0, false, 0),
    ("ONAM", "DOOR", 0, false, 0),
    ("TTGP", "RACE", 0, false, 0),
    ("MPPN", "RACE", 0, false, 0),
    ("NAM0", "TERM", 0, false, 0),
    ("SNAM", "RACE", 0, false, 0),
    ("NNAM", "ENTM", 0, false, 0),
    ("HNAM", "COBJ", 0, false, 0),
    ("SNAM", "CNCY", 0, false, 0),
    ("ONAM", "LVLN", 0, false, 0),
    ("NNAM", "COEN", 0, false, 0),
    ("LSST", "LSCR", 0, false, 0),
    ("BTXT", "TMLM", 0, false, 0),
    ("UNAM", "TMLM", 0, false, 0),
    ("ITXT", "TMLM", 0, false, 0),
    ("INAM", "TMLM", 0, false, 0),
    ("ISTX", "TMLM", 0, false, 0),
    ("LNAM", "NPC_", 0, false, 0),
    ("HULL", "GBFM", 0, false, 0),
    ("QMDP", "QUST", 0, false, 0),
    ("QMDT", "QUST", 0, false, 0),
    ("QMDS", "QUST", 0, false, 0),
    ("ENAM", "BOOK", 0, false, 0),
    ("FNAM", "BOOK", 0, false, 0),
    ("WABB", "WEAP", 0, false, 0),
    ("UNAM", "REFR", 0, false, 0),
    ("FDSL", "RACE", 0, false, 0),
    // Added from TES5Edit wbDefinitionsSF1 audit
    ("ATTX", "ACTI", 0, false, 0),
    ("ATTX", "FURN", 0, false, 0),
    ("ATTX", "FLOR", 0, false, 0),
    ("ATTX", "TERM", 0, false, 0),
    ("CNAM", "DOOR", 0, false, 0),
    ("NNAM", "KEYM", 0, false, 0),
    ("NNAM", "MISC", 0, false, 0),
    ("EPF2", "PERK", 0, false, 0),
    ("LNAM", "INGR", 0, false, 0),
    ("SHRT", "INGR", 0, false, 0),
    // GameplayOption records — Settings menu option titles & category groups
    ("NNAM", "GPOF", 0, false, 0),
    ("NNAM", "GPOG", 0, false, 0),
];

// Records whose data we never parse (raw pass-through)
const SKIP_RECORDS: &[&[u8; 4]] = &[b"NAVM", b"NAVI", b"NOCM", b"RFGP"];

const FLAG_COMPRESSED: u32 = 0x0004_0000;
const FLAG_LOCALIZED: u32 = 0x0000_0080;

// Records that override scene/camera/dialogue staging — dangerous in a
// localization plugin
const DANGEROUS_RECORD_SIGS: &[&str] = &["DIAL", "SCEN", "INFO"];

/// Resource-path safety filter. Some fields that look textual actually hold
/// asset paths (e.g. DOOR/CNAM is an animation/marker resource, not
/// "Alternate Text") — translating them silently breaks the mod.
const ASSET_EXTS: &[&str] = &[
    ".nif", ".dds", ".hkx", ".hkb", ".wav", ".xwm", ".lip", ".fuz", ".wem", ".bgsm", ".bgem",
    ".mat", ".psc", ".pex", ".swf", ".tga", ".png", ".cdx", ".esp", ".esm", ".esl", ".ba2",
    ".seq", ".bto", ".btr", ".mesh",
];

/// True when `text` is an asset path rather than translatable display text.
pub fn looks_like_resource_path(text: &str) -> bool {
    let s = text.trim();
    if s.is_empty() || s.len() > 260 {
        return false;
    }
    // A backslash almost never appears in display text but is the norm in paths.
    if s.contains('\\') {
        return true;
    }
    // A single token (no spaces) ending in a known asset extension.
    if !s.contains(' ') {
        let low = s.to_lowercase();
        if ASSET_EXTS.iter().any(|ext| low.ends_with(ext)) {
            return true;
        }
    }
    false
}

/// Decode a non-localized field occurrence, or return None if it doesn't count.
///
/// This is the single source of truth for "does this occurrence count", and it
/// MUST be applied identically by extraction (`parse_record`) and write-back
/// (`patch_fields`). One record can repeat the same field signature many
/// times — a WEAP's FULL appears once for the weapon's own name and again for
/// every OBTE/OBTF modification-grade label — and both sides line entries up
/// purely by "the Nth occurrence of this signature in this record".
pub fn field_translatable_text(fdata: &[u8], encoding: &str) -> Option<String> {
    let raw: &[u8] = match fdata.iter().rposition(|&b| b != 0) {
        Some(last) => &fdata[..=last],
        None => &[],
    };
    if raw.is_empty() {
        return None;
    }
    let text = crate::encoding::decode_lossy(raw, encoding);
    // Skip asset paths that masquerade as text (translating them breaks
    // animations/meshes — e.g. DOOR/CNAM is a resource path, not "text").
    if looks_like_resource_path(&text) {
        return None;
    }
    Some(text)
}

/// Synthetic context notes for field/record pairs the model tends to
/// mishandle, applied only when the record carries no real NLDT developer
/// note. QUST/FULL utility quest names in particular get "expanded" into
/// invented content.
fn synthetic_context(field_sig: &str, rec_sig: &str) -> &'static str {
    match (field_sig, rec_sig) {
        ("FULL", "QUST") =>
            "This is a quest title shown in the quest log. Translate it as a short, \
             literal title — do not invent, expand, describe, or add any content that \
             is not in the source.",
        _ => "",
    }
}

/// Return (list_index, proc_id) if this field+record is translatable, else None.
pub fn field_list_index(field_sig: &str, rec_sig: &str) -> Option<(u8, u8)> {
    for (fsig, rsig, _li, ign, _proc_id) in FIELD_DEFS {
        if *ign && *fsig == field_sig && *rsig == rec_sig {
            return None;
        }
    }
    for (fsig, rsig, li, ign, proc_id) in FIELD_DEFS {
        if *ign {
            continue;
        }
        if *fsig == field_sig && *rsig == rec_sig {
            return Some((*li, *proc_id));
        }
    }
    for (fsig, rsig, li, ign, proc_id) in FIELD_DEFS {
        if *ign || *rsig != "*" {
            continue;
        }
        if *fsig == field_sig {
            return Some((*li, *proc_id));
        }
    }
    None
}

/// A single translatable string extracted from an ESP/ESM plugin.
#[derive(Debug, Clone, Default)]
pub struct EspStringEntry {
    /// 32-bit FormID
    pub form_id: u32,
    /// Editor ID (empty if record has none)
    pub edid: String,
    /// Record type, e.g. "ACTI"
    pub record_sig: String,
    /// Field type, e.g. "FULL"
    pub field_sig: String,
    /// 0 / 1 / 2 (string type hint; informational for non-localized)
    pub list_index: u8,
    /// String ID (localized plugins only; 0 otherwise)
    pub string_id: u32,
    /// Source text as decoded from the ESP
    pub original: String,
    pub translation: String,
    /// Starfield NLDT field: developer context note explaining variables/usage
    pub context_note: String,
    /// Internal bookkeeping — raw field bytes for localized entries
    pub raw: Vec<u8>,
}

/// Read and write Bethesda ESP/ESM plugin files (Starfield format).
#[derive(Default)]
pub struct EspFile {
    pub strings: Vec<EspStringEntry>,
    pub is_localized: bool,
    pub plugin_name: String,
    pub data: Vec<u8>,
}

impl EspFile {
    /// Parse an ESP/ESM file and populate `strings`.
    pub fn load(&mut self, path: &Path, encoding: &str) -> Result<()> {
        self.plugin_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        self.data = std::fs::read(path)?;
        self.strings.clear();
        self.parse(encoding);
        Ok(())
    }

    pub fn parse(&mut self, encoding: &str) {
        let data = std::mem::take(&mut self.data);
        self.parse_impl(&data, encoding);
        self.data = data;
    }

    fn parse_impl(&mut self, data: &[u8], encoding: &str) {
        let size = data.len();

        if size < 24 || &data[0..4] != b"TES4" {
            return; // Python raises ValueError; load() surfaces it via read guard
        }

        let tes4_data_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let tes4_flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        self.is_localized = tes4_flags & FLAG_LOCALIZED != 0;

        let mut pos = 24 + tes4_data_size; // skip TES4 body

        // Stack of grup_end_position so we know where each GRUP ends
        let mut grup_stack: Vec<usize> = Vec::new();

        while pos < size {
            // Pop expired groups
            while let Some(&top) = grup_stack.last() {
                if pos >= top {
                    grup_stack.pop();
                } else {
                    break;
                }
            }

            if pos + 8 > size {
                break;
            }

            let sig = &data[pos..pos + 4];
            let dsize =
                u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                    as usize;

            if sig == b"GRUP" {
                if pos + 24 > size {
                    break;
                }
                grup_stack.push(pos + dsize); // dsize = total GRUP size incl. header
                pos += 24;
            } else if skip_record(sig) {
                pos += 24 + dsize;
            } else {
                let rec_end = pos + 24 + dsize;
                if rec_end > size {
                    break;
                }
                let flags = u32::from_le_bytes([
                    data[pos + 8],
                    data[pos + 9],
                    data[pos + 10],
                    data[pos + 11],
                ]);
                let form_id = u32::from_le_bytes([
                    data[pos + 12],
                    data[pos + 13],
                    data[pos + 14],
                    data[pos + 15],
                ]);
                let body = data[pos + 24..rec_end].to_vec();
                self.parse_record(sig, form_id, flags, &body, encoding);
                pos = rec_end;
            }
        }
    }

    pub fn parse_record(
        &mut self,
        rec_sig: &[u8],
        form_id: u32,
        flags: u32,
        body: &[u8],
        encoding: &str,
    ) {
        let mut body: Vec<u8> = body.to_vec();
        if flags & FLAG_COMPRESSED != 0 {
            if body.len() < 4 {
                return;
            }
            let decompressed_size =
                u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
            if decompressed_size == 0 {
                return;
            }
            match inflate(&body[4..]) {
                Some(d) => body = d,
                None => return,
            }
        }

        let rec_str = String::from_utf8_lossy(rec_sig).into_owned();
        let mut edid = String::new();
        let mut next_size = 0usize;
        let mut pos = 0usize;
        let start_idx = self.strings.len();
        let mut context_note = String::new();

        while pos < body.len() {
            if pos + 6 > body.len() {
                break;
            }

            let fsig = body[pos..pos + 4].to_vec();
            let fsize = u16::from_le_bytes([body[pos + 4], body[pos + 5]]) as usize;
            pos += 6;

            let actual = if next_size != 0 { next_size } else { fsize };
            next_size = 0;

            if pos + actual > body.len() {
                break;
            }

            let fdata = body[pos..pos + actual].to_vec();
            pos += actual;

            if fsig == b"XXXX" {
                if fdata.len() >= 4 {
                    next_size = u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]) as usize;
                }
                continue;
            }

            if fsig == b"EDID" && !fdata.is_empty() {
                edid = String::from_utf8_lossy(trim_nul(&fdata)).into_owned();
                continue;
            }

            if fsig == b"NLDT" && !fdata.is_empty() {
                let raw = trim_nul(&fdata);
                if !raw.is_empty() {
                    context_note = crate::encoding::decode_lossy(raw, encoding);
                }
                continue;
            }

            let fsig_str = String::from_utf8_lossy(&fsig).into_owned();
            let result = field_list_index(&fsig_str, &rec_str);
            let Some((list_index, proc_id)) = result else {
                continue;
            };

            // proc1: GMST DATA only if EDID starts with 's'
            if proc_id == 1 && !edid.starts_with('s') {
                continue;
            }

            if self.is_localized {
                if fdata.len() == 4 {
                    let string_id =
                        u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]);
                    self.strings.push(EspStringEntry {
                        form_id,
                        edid: edid.clone(),
                        record_sig: rec_str.clone(),
                        field_sig: fsig_str.clone(),
                        list_index,
                        string_id,
                        original: format!("[StringID:{string_id:08X}]"),
                        raw: fdata,
                        ..Default::default()
                    });
                }
                continue;
            }

            // Non-localized: null-terminated text. Must use the same
            // occurrence-counting predicate as patch_fields().
            let Some(text) = field_translatable_text(&fdata, encoding) else {
                continue;
            };

            self.strings.push(EspStringEntry {
                form_id,
                edid: edid.clone(),
                record_sig: rec_str.clone(),
                field_sig: fsig_str.clone(),
                list_index,
                string_id: 0,
                original: text,
                raw: fdata,
                context_note: synthetic_context(&fsig_str, &rec_str).to_string(),
                ..Default::default()
            });
        }

        // Attach NLDT context note to all entries added by this record
        if !context_note.is_empty() {
            for entry in &mut self.strings[start_idx..] {
                entry.context_note = context_note.clone();
            }
        }
    }

    /// Write a translated copy of the ESP/ESM file.
    ///
    /// For non-localized plugins, translatable fields are re-encoded with the
    /// provided `encoding` and GRUP/record sizes are recomputed. Localized
    /// plugins cannot be saved this way — save the companion `.strings` files
    /// instead.
    pub fn save(&self, path: &Path, encoding: &str) -> Result<()> {
        if self.is_localized {
            return Err(Error::Unsupported(
                "Localized plugins store text in separate .strings files — \
                 save those via BethesdaStringFile instead."
                    .into(),
            ));
        }

        // Build translation map: (form_id, field_sig, occurrence) → translated text
        //
        // `occ` must advance for every entry in self.strings, not only the
        // ones that changed — an entry left untranslated (translation ==
        // original — common for proper nouns kept as-is) would otherwise
        // desync this index from patch_fields' own counter.
        let mut trans_map: HashMap<(u32, String, usize), String> = HashMap::new();
        let mut occ: HashMap<(u32, String), usize> = HashMap::new();
        let mut translated_form_ids: HashSet<u32> = HashSet::new();
        for entry in &self.strings {
            let key2 = (entry.form_id, entry.field_sig.clone());
            let idx = occ.entry(key2).or_insert(0);
            let i = *idx;
            *idx += 1;
            if !entry.translation.is_empty() && entry.translation != entry.original {
                trans_map.insert((entry.form_id, entry.field_sig.clone(), i), entry.translation.clone());
                translated_form_ids.insert(entry.form_id);
            }
        }

        let mut out: Vec<u8> = Vec::with_capacity(self.data.len() + 4096);
        let mut occ_counter: HashMap<(u32, String), usize> = HashMap::new();
        write_chunks(
            &self.data,
            0,
            self.data.len(),
            &mut out,
            encoding,
            &trans_map,
            &mut occ_counter,
            &translated_form_ids,
        );
        std::fs::File::create(path)?.write_all(&out)?;
        Ok(())
    }
}

fn skip_record(sig: &[u8]) -> bool {
    SKIP_RECORDS.iter().any(|s| s.as_slice() == sig)
}

fn trim_nul(data: &[u8]) -> &[u8] {
    match data.iter().rposition(|&b| b != 0) {
        Some(last) => &data[..=last],
        None => &[],
    }
}

/// zlib-decompress (RFC1950). Returns None on error.
fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    let mut dec = flate2::read::ZlibDecoder::new(data);
    dec.read_to_end(&mut out).ok()?;
    Some(out)
}

/// zlib-compress (RFC1950, deflate).
pub fn deflate(data: &[u8]) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data).ok();
    enc.finish().unwrap_or_default()
}

/// Recursively copy chunks from `data[pos..end]` into `out`, patching
/// translatable fields along the way. Returns the position after the last
/// byte consumed. (Parameter list mirrors the Python `_write_chunks`.)
#[allow(clippy::too_many_arguments)]
fn write_chunks(
    data: &[u8],
    pos_in: usize,
    end: usize,
    out: &mut Vec<u8>,
    encoding: &str,
    trans_map: &HashMap<(u32, String, usize), String>,
    occ_counter: &mut HashMap<(u32, String), usize>,
    translated_form_ids: &HashSet<u32>,
) -> usize {
    let mut pos = pos_in;
    if pos == 0 {
        if data.len() < 8 {
            out.extend_from_slice(data);
            return data.len();
        }
        let tes4_body =
            u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let tes4_end = 24 + tes4_body;
        out.extend_from_slice(&data[..tes4_end]);
        pos = tes4_end;
    }

    while pos < end {
        if pos + 8 > data.len() {
            out.extend_from_slice(&data[pos..end]);
            return end;
        }

        let sig = &data[pos..pos + 4];
        let dsize =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;

        if sig == b"GRUP" {
            if pos + 24 > data.len() {
                out.extend_from_slice(&data[pos..end]);
                return end;
            }

            let grup_input_end = pos + dsize;
            let size_field_pos = out.len() + 4;
            let grup_out_start = out.len();
            out.extend_from_slice(sig); // "GRUP"
            out.extend_from_slice(&[0, 0, 0, 0]); // size placeholder
            out.extend_from_slice(&data[pos + 8..pos + 24]); // rest of GRUP header
            pos = write_chunks(
                data,
                pos + 24,
                grup_input_end,
                out,
                encoding,
                trans_map,
                occ_counter,
                translated_form_ids,
            );
            let new_size = (out.len() - grup_out_start) as u32;
            out[size_field_pos..size_field_pos + 4].copy_from_slice(&new_size.to_le_bytes());
        } else if skip_record(sig) {
            out.extend_from_slice(&data[pos..pos + 24 + dsize]);
            pos += 24 + dsize;
        } else {
            let rec_end = pos + 24 + dsize;
            if rec_end > data.len() {
                out.extend_from_slice(&data[pos..end.min(data.len())]);
                return end;
            }
            let rec_flags = u32::from_le_bytes([
                data[pos + 8],
                data[pos + 9],
                data[pos + 10],
                data[pos + 11],
            ]);
            let form_id = u32::from_le_bytes([
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            let compressed = rec_flags & FLAG_COMPRESSED != 0;
            let rec_str = String::from_utf8_lossy(sig).into_owned();

            let has_trans = !compressed && translated_form_ids.contains(&form_id);

            if !has_trans {
                out.extend_from_slice(&data[pos..rec_end]);
            } else {
                let field_buf = data[pos + 24..rec_end].to_vec();
                let new_fields =
                    patch_fields(&field_buf, form_id, &rec_str, encoding, trans_map, occ_counter);
                let mut new_header = data[pos..pos + 24].to_vec();
                new_header[4..8].copy_from_slice(&(new_fields.len() as u32).to_le_bytes());
                out.extend_from_slice(&new_header);
                out.extend_from_slice(&new_fields);
            }

            pos = rec_end;
        }
    }

    pos
}

/// Return a rebuilt field buffer with translated strings substituted.
pub fn patch_fields(
    buf: &[u8],
    form_id: u32,
    rec_sig: &str,
    encoding: &str,
    trans_map: &HashMap<(u32, String, usize), String>,
    occ_counter: &mut HashMap<(u32, String), usize>,
) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(buf.len());
    let mut pos = 0usize;
    let mut next_size = 0usize;
    let mut edid = String::new();

    while pos < buf.len() {
        if pos + 6 > buf.len() {
            out.extend_from_slice(&buf[pos..]);
            break;
        }

        let fsig = &buf[pos..pos + 4];
        let fsize = u16::from_le_bytes([buf[pos + 4], buf[pos + 5]]) as usize;
        let frame_start = pos;
        pos += 6;

        let actual = if next_size != 0 { next_size } else { fsize };
        next_size = 0;

        if pos + actual > buf.len() {
            out.extend_from_slice(&buf[frame_start..]);
            break;
        }

        let fdata = &buf[pos..pos + actual];
        pos += actual;

        if fsig == b"XXXX" {
            if fdata.len() >= 4 {
                next_size = u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]) as usize;
            }
            out.extend_from_slice(&buf[frame_start..pos]);
            continue;
        }

        if fsig == b"EDID" && !fdata.is_empty() {
            edid = String::from_utf8_lossy(trim_nul(fdata)).into_owned();
            out.extend_from_slice(&buf[frame_start..pos]);
            continue;
        }

        let fsig_str = String::from_utf8_lossy(fsig).into_owned();
        let result = field_list_index(&fsig_str, rec_sig);

        let mut replaced = false;
        if let Some((_, proc_id)) = result {
            if proc_id == 1 && !edid.starts_with('s') {
                // GMST proc: skip if EDID doesn't start with 's'
            } else if field_translatable_text(fdata, encoding).is_some() {
                // Same predicate as parse_record().
                let key2 = (form_id, fsig_str.clone());
                let idx = occ_counter.entry(key2.clone()).or_insert(0);
                let i = *idx;
                *idx += 1;
                if let Some(trans) = trans_map.get(&(form_id, fsig_str.clone(), i)) {
                    let mut new_data = crate::encoding::encode(trans, encoding);
                    new_data.push(0);
                    if new_data.len() <= 0xFFFF {
                        out.extend_from_slice(fsig);
                        out.extend_from_slice(&(new_data.len() as u16).to_le_bytes());
                        out.extend_from_slice(&new_data);
                    } else {
                        // Oversized: prepend XXXX field
                        out.extend_from_slice(b"XXXX");
                        out.extend_from_slice(&4u16.to_le_bytes());
                        out.extend_from_slice(&(new_data.len() as u32).to_le_bytes());
                        out.extend_from_slice(fsig);
                        out.extend_from_slice(&0u16.to_le_bytes());
                        out.extend_from_slice(&new_data);
                    }
                    replaced = true;
                }
            }
        }

        if !replaced {
            out.extend_from_slice(&buf[frame_start..pos]);
        }
    }

    out
}

// ── Plugin validation ─────────────────────────────────────────────────────────

pub const SEVERITY_ERROR: &str = "error";
pub const SEVERITY_WARNING: &str = "warning";
pub const SEVERITY_INFO: &str = "info";

fn sev_rank(sev: &str) -> u8 {
    match sev {
        SEVERITY_ERROR => 0,
        SEVERITY_WARNING => 1,
        _ => 2,
    }
}

#[derive(Debug, Clone, Default)]
pub struct ValidationIssue {
    pub severity: String,
    pub code: String,
    pub message: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default)]
pub struct PluginValidationResult {
    pub plugin_name: String,
    pub is_localized: bool,
    pub masters: Vec<String>,
    /// record sig → count of top-level records
    pub record_counts: Vec<(String, usize)>,
    /// overridden forms listed in TES4 ONAM
    pub onam_count: usize,
    pub issues: Vec<ValidationIssue>,
}

impl PluginValidationResult {
    pub fn has_errors(&self) -> bool {
        self.issues.iter().any(|i| i.severity == SEVERITY_ERROR)
    }
}

/// Scan an ESP/ESM file and return a `PluginValidationResult`.
pub fn validate_plugin(path: &Path) -> Result<PluginValidationResult> {
    let data = std::fs::read(path)?;
    let size = data.len();

    if size < 24 || &data[0..4] != b"TES4" {
        return Err(Error::Parse("Not a valid ESP/ESM file (missing TES4 header)".into()));
    }

    let tes4_data_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let tes4_flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let is_localized = tes4_flags & FLAG_LOCALIZED != 0;

    // Parse TES4 subfields for MAST (masters) and ONAM (overridden forms)
    let mut masters: Vec<String> = Vec::new();
    let mut onam_count = 0usize;
    let mut sub_pos = 24usize;
    let sub_end = 24 + tes4_data_size;
    while sub_pos + 6 <= sub_end && sub_end <= size {
        let fsig = &data[sub_pos..sub_pos + 4];
        let fsize = u16::from_le_bytes([data[sub_pos + 4], data[sub_pos + 5]]) as usize;
        if sub_pos + 6 + fsize > size {
            break;
        }
        let fdata = &data[sub_pos + 6..sub_pos + 6 + fsize];
        sub_pos += 6 + fsize;
        if fsig == b"MAST" {
            masters.push(String::from_utf8_lossy(trim_nul(fdata)).into_owned());
        } else if fsig == b"ONAM" {
            onam_count = fdata.len() / 4;
        }
    }

    // Scan top-level record signatures
    let mut record_counts: HashMap<String, usize> = HashMap::new();
    let mut pos = 24 + tes4_data_size;
    let mut grup_stack: Vec<usize> = Vec::new();
    while pos < size {
        while let Some(&top) = grup_stack.last() {
            if pos >= top {
                grup_stack.pop();
            } else {
                break;
            }
        }
        if pos + 8 > size {
            break;
        }
        let sig = &data[pos..pos + 4];
        let dsize =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;
        if sig == b"GRUP" {
            if pos + 24 > size {
                break;
            }
            grup_stack.push(pos + dsize);
            pos += 24;
        } else {
            let sig_str = String::from_utf8_lossy(sig).into_owned();
            *record_counts.entry(sig_str).or_insert(0) += 1;
            pos += 24 + dsize;
        }
    }

    // Build issues list
    let mut issues: Vec<ValidationIssue> = Vec::new();

    // 1. Localized flag
    if !is_localized {
        issues.push(ValidationIssue {
            severity: SEVERITY_ERROR.into(),
            code: "NO_LOCALIZED_FLAG".into(),
            message: "TES4 header is missing the Localized flag (bit 7 / 0x080)".into(),
            detail: (
                "The game uses this flag to decide whether to load text from \
                 companion .strings files. Without it, string IDs in the plugin \
                 are read as raw numbers and all dialogue will be blank or broken."
            )
                .into(),
        });
    }

    // 2. Dangerous record types (DIAL / SCEN / INFO)
    for sig_str in DANGEROUS_RECORD_SIGS {
        let count = *record_counts.get(*sig_str).unwrap_or(&0);
        if count == 0 {
            continue;
        }
        let (label, content) = match *sig_str {
            "DIAL" => ("Dialog Topic", "scene staging references and camera presets"),
            "SCEN" => ("Scene", "actor positions, camera angles, and event timings"),
            "INFO" => ("Dialog Response", "per-line staging, camera, and condition data"),
            _ => unreachable!(),
        };
        issues.push(ValidationIssue {
            severity: SEVERITY_ERROR.into(),
            code: format!("OVERRIDE_{sig_str}"),
            message: format!("Plugin contains {count} {sig_str} ({label}) record(s)"),
            detail: format!(
                "{sig_str} records hold {content}. \
                 Overriding them without the full original data causes the \
                 conversation camera to enter the NPC. \
                 A localization plugin should only ship companion .strings files \
                 — remove all {sig_str} records from this plugin."
            ),
        });
    }

    // 3. ONAM overrides
    if onam_count > 0 {
        issues.push(ValidationIssue {
            severity: SEVERITY_WARNING.into(),
            code: "ONAM_OVERRIDES".into(),
            message: format!("TES4 ONAM field lists {onam_count} explicitly overridden form(s)"),
            detail: (
                "ONAM registers forms whose master-file versions this plugin overrides. \
                 xEdit (wbDefinitionsSF1) recognises DIAL, INFO and SCEN as valid ONAM \
                 candidates — their presence here usually means those records exist in \
                 the plugin body as well. Verify with the DIAL/SCEN/INFO checks above."
            )
                .into(),
        });
    }

    // 4. Master-file report (info)
    if !masters.is_empty() {
        issues.push(ValidationIssue {
            severity: SEVERITY_INFO.into(),
            code: "MASTERS".into(),
            message: format!("Plugin declares {} master file(s)", masters.len()),
            detail: masters.join("\n"),
        });
    } else {
        issues.push(ValidationIssue {
            severity: SEVERITY_WARNING.into(),
            code: "NO_MASTERS".into(),
            message: "Plugin declares no master files".into(),
            detail: (
                "A Starfield localization plugin must list Starfield.esm (and any \
                 other relevant DLC masters) so that overridden FormIDs resolve correctly."
            )
                .into(),
        });
    }

    // 5. Starfield.esm master check
    let esm_masters: Vec<&String> = masters
        .iter()
        .filter(|m| m.to_lowercase() == "starfield.esm")
        .collect();
    if !masters.is_empty() && esm_masters.is_empty() {
        issues.push(ValidationIssue {
            severity: SEVERITY_WARNING.into(),
            code: "MISSING_STARFIELD_ESM".into(),
            message: "Starfield.esm is not listed as a master".into(),
            detail: (
                "Almost all Starfield plugins should depend on Starfield.esm. \
                 Without it, FormID references will be remapped incorrectly and \
                 dialogue conditions may fail silently."
            )
                .into(),
        });
    }

    issues.sort_by_key(|a| sev_rank(&a.severity));

    let mut record_counts_sorted: Vec<(String, usize)> =
        record_counts.into_iter().collect();
    record_counts_sorted.sort();
    Ok(PluginValidationResult {
        plugin_name: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string(),
        is_localized,
        masters,
        record_counts: record_counts_sorted,
        onam_count,
        issues,
    })
}

/// Set the Localized flag (bit 7 / 0x080) in the TES4 header of `path`.
///
/// A backup is written to `path.bak` before any modification. Returns the
/// backup path. Fails if the file is not a valid ESP/ESM or the flag is
/// already set.
pub fn patch_localized_flag(path: &Path) -> Result<std::path::PathBuf> {
    let mut data = std::fs::read(path)?;

    if data.len() < 12 || &data[0..4] != b"TES4" {
        return Err(Error::Parse("Not a valid ESP/ESM file (missing TES4 header)".into()));
    }

    let flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    if flags & FLAG_LOCALIZED != 0 {
        return Err(Error::Parse("Localized flag is already set — no change needed".into()));
    }

    let mut backup_name = path.as_os_str().to_owned();
    backup_name.push(".bak");
    let backup = std::path::PathBuf::from(backup_name);
    std::fs::File::create(&backup)?.write_all(&data)?;

    let new_flags = flags | FLAG_LOCALIZED;
    data[8..12].copy_from_slice(&new_flags.to_le_bytes());
    std::fs::File::create(path)?.write_all(&data)?;

    Ok(backup)
}

// ── VMAD (Papyrus script property) analysis ─────────────────────────────────────

/// A single string-typed script property extracted from a record's VMAD.
#[derive(Debug, Clone, Default)]
pub struct VmadStringEntry {
    pub form_id: u32,
    pub edid: String,
    pub record_sig: String,
    pub script_name: String,
    pub prop_name: String,
    /// -1 for a scalar String property; >=0 for an array element
    pub array_index: i32,
    /// vmad_handler::RISK_* constant
    pub risk: String,
    pub reason: String,
    pub original: String,
    /// index within this record's VMAD string list (write locator)
    pub vmad_index: usize,
    pub translation: String,
}

#[derive(Debug, Clone, Default)]
pub struct VmadScanResult {
    pub plugin_name: String,
    pub entries: Vec<VmadStringEntry>,
    pub records_with_vmad: usize,
    /// records whose VMAD could not be fully parsed
    pub parse_warnings: usize,
}

impl VmadScanResult {
    pub fn translatable_count(&self) -> usize {
        self.entries.iter().filter(|e| e.risk == vmad_handler::RISK_TRANSLATABLE).count()
    }
    pub fn review_count(&self) -> usize {
        self.entries.iter().filter(|e| e.risk == vmad_handler::RISK_REVIEW).count()
    }
    pub fn locked_count(&self) -> usize {
        self.entries.iter().filter(|e| e.risk == vmad_handler::RISK_LOCKED).count()
    }
}

/// Return the (possibly decompressed) record body, or None if undecodable.
fn decompress_body(flags: u32, body: &[u8]) -> Option<Vec<u8>> {
    if flags & FLAG_COMPRESSED == 0 {
        return Some(body.to_vec());
    }
    if body.len() < 4 {
        return None;
    }
    if u32::from_le_bytes([body[0], body[1], body[2], body[3]]) == 0 {
        return None;
    }
    inflate(&body[4..])
}

/// Pull the EDID field from a (decompressed) record body, if present.
fn edid_of(body: &[u8]) -> String {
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
        if fsig == b"EDID" {
            return String::from_utf8_lossy(trim_nul(fdata)).into_owned();
        }
    }
    String::new()
}

/// Scan an ESP/ESM/ESL file and return every string-typed VMAD script property.
///
/// Works for both localized and non-localized plugins — VMAD strings live
/// inside the plugin regardless of the Localized flag.
pub fn scan_vmad(path: &Path, encoding: &str) -> Result<VmadScanResult> {
    let data = std::fs::read(path)?;
    let size = data.len();
    if size < 24 || &data[0..4] != b"TES4" {
        return Err(Error::Parse("Not a valid ESP/ESM file (missing TES4 header)".into()));
    }

    let tes4_data_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let mut entries: Vec<VmadStringEntry> = Vec::new();
    let mut records_with_vmad = 0usize;
    let mut parse_warnings = 0usize;

    let mut pos = 24 + tes4_data_size;
    let mut grup_stack: Vec<usize> = Vec::new();
    while pos < size {
        while let Some(&top) = grup_stack.last() {
            if pos >= top {
                grup_stack.pop();
            } else {
                break;
            }
        }
        if pos + 8 > size {
            break;
        }
        let sig = &data[pos..pos + 4];
        let dsize =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;
        if sig == b"GRUP" {
            if pos + 24 > size {
                break;
            }
            grup_stack.push(pos + dsize);
            pos += 24;
            continue;
        }
        if skip_record(sig) {
            pos += 24 + dsize;
            continue;
        }

        let rec_end = pos + 24 + dsize;
        if rec_end > size {
            break;
        }
        let flags = u32::from_le_bytes([data[pos + 8], data[pos + 9], data[pos + 10], data[pos + 11]]);
        let form_id =
            u32::from_le_bytes([data[pos + 12], data[pos + 13], data[pos + 14], data[pos + 15]]);
        let body = decompress_body(flags, &data[pos + 24..rec_end]);
        pos = rec_end;
        let Some(body) = body else { continue };

        let Some(vmad) = vmad_handler::find_vmad_field(&body) else {
            continue;
        };
        records_with_vmad += 1;
        let info = vmad_handler::parse_vmad(vmad, encoding);
        if !info.fully_parsed {
            parse_warnings += 1;
        }
        if info.strings.is_empty() {
            continue;
        }

        let edid = edid_of(&body);
        let rec_str = String::from_utf8_lossy(sig).into_owned();
        for (i, s) in info.strings.iter().enumerate() {
            entries.push(VmadStringEntry {
                form_id,
                edid: edid.clone(),
                record_sig: rec_str.clone(),
                script_name: s.script_name.clone(),
                prop_name: s.prop_name.clone(),
                array_index: s.array_index,
                risk: s.risk.clone(),
                reason: s.reason.clone(),
                original: s.value.clone(),
                vmad_index: i,
                translation: String::new(),
            });
        }
    }

    Ok(VmadScanResult {
        plugin_name: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string(),
        entries,
        records_with_vmad,
        parse_warnings,
    })
}

/// Write edited VMAD string properties back into an ESP/ESM file.
///
/// `edits` maps `(form_id, vmad_index)` → new text (the same locators
/// produced by [`scan_vmad`]). Only the affected VMAD fields are rebuilt;
/// record/GRUP sizes are recomputed and compressed records are re-compressed.
/// Every byte outside an edited string value is preserved exactly.
///
/// Returns the backup path (`path` + `.bak`) when `make_backup` is true, else
/// None. Does nothing and returns None if no edits apply.
pub fn apply_vmad_translations(
    path: &Path,
    edits: &HashMap<(u32, usize), String>,
    encoding: &str,
    make_backup: bool,
) -> Result<Option<std::path::PathBuf>> {
    if edits.is_empty() {
        return Ok(None);
    }

    let data = std::fs::read(path)?;
    if data.len() < 24 || &data[0..4] != b"TES4" {
        return Err(Error::Parse("Not a valid ESP/ESM file (missing TES4 header)".into()));
    }

    let form_ids: HashSet<u32> = edits.keys().map(|(fid, _)| *fid).collect();
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    vmad_rewrite(&data, 0, data.len(), &mut out, edits, &form_ids, encoding);

    let mut backup: Option<std::path::PathBuf> = None;
    if make_backup {
        let mut backup_name = path.as_os_str().to_owned();
        backup_name.push(".bak");
        let b = std::path::PathBuf::from(backup_name);
        std::fs::File::create(&b)?.write_all(&data)?;
        backup = Some(b);
    }
    std::fs::File::create(path)?.write_all(&out)?;
    Ok(backup)
}

/// Recursively copy chunks, rebuilding VMAD fields of edited records.
fn vmad_rewrite(
    data: &[u8],
    pos_in: usize,
    end: usize,
    out: &mut Vec<u8>,
    edits: &HashMap<(u32, usize), String>,
    form_ids: &HashSet<u32>,
    encoding: &str,
) -> usize {
    let mut pos = pos_in;
    if pos == 0 {
        if data.len() < 8 {
            out.extend_from_slice(data);
            return data.len();
        }
        let tes4_end = 24 + u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        out.extend_from_slice(&data[..tes4_end]);
        pos = tes4_end;
    }

    while pos < end {
        if pos + 8 > data.len() {
            out.extend_from_slice(&data[pos..end]);
            return end;
        }

        let sig = &data[pos..pos + 4];
        let dsize =
            u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;

        if sig == b"GRUP" {
            if pos + 24 > data.len() {
                out.extend_from_slice(&data[pos..end]);
                return end;
            }
            let grup_input_end = pos + dsize;
            let size_field_pos = out.len() + 4;
            let grup_out_start = out.len();
            out.extend_from_slice(sig);
            out.extend_from_slice(&[0, 0, 0, 0]);
            out.extend_from_slice(&data[pos + 8..pos + 24]);
            pos = vmad_rewrite(data, pos + 24, grup_input_end, out, edits, form_ids, encoding);
            let new_size = (out.len() - grup_out_start) as u32;
            out[size_field_pos..size_field_pos + 4].copy_from_slice(&new_size.to_le_bytes());
        } else if skip_record(sig) {
            out.extend_from_slice(&data[pos..pos + 24 + dsize]);
            pos += 24 + dsize;
        } else {
            let rec_end = pos + 24 + dsize;
            if rec_end > data.len() {
                out.extend_from_slice(&data[pos..end.min(data.len())]);
                return end;
            }
            let flags =
                u32::from_le_bytes([data[pos + 8], data[pos + 9], data[pos + 10], data[pos + 11]]);
            let form_id = u32::from_le_bytes([
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);

            if !form_ids.contains(&form_id) {
                out.extend_from_slice(&data[pos..rec_end]);
                pos = rec_end;
                continue;
            }

            let raw_body = &data[pos + 24..rec_end];
            let Some(body) = decompress_body(flags, raw_body) else {
                // cannot decode — leave untouched
                out.extend_from_slice(&data[pos..rec_end]);
                pos = rec_end;
                continue;
            };

            let new_body = splice_vmad_field(&body, form_id, edits, encoding);
            if new_body == body {
                // nothing actually changed
                out.extend_from_slice(&data[pos..rec_end]);
                pos = rec_end;
                continue;
            }

            let packed = if flags & FLAG_COMPRESSED != 0 {
                let mut p = (new_body.len() as u32).to_le_bytes().to_vec();
                p.extend_from_slice(&deflate(&new_body));
                p
            } else {
                new_body
            };

            let mut new_header = data[pos..pos + 24].to_vec();
            new_header[4..8].copy_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&new_header);
            out.extend_from_slice(&packed);
            pos = rec_end;
        }
    }

    pos
}

/// Rebuild a record body with its VMAD field's edited strings replaced.
fn splice_vmad_field(
    body: &[u8],
    form_id: u32,
    edits: &HashMap<(u32, usize), String>,
    encoding: &str,
) -> Vec<u8> {
    let sub: Vec<(usize, String)> = edits
        .iter()
        .filter(|&((fid, _), _)| *fid == form_id)
        .map(|((_, idx), val)| (*idx, val.clone()))
        .collect();
    if sub.is_empty() {
        return body.to_vec();
    }

    let mut out: Vec<u8> = Vec::with_capacity(body.len());
    let mut pos = 0usize;
    let mut pending: Vec<u8> = Vec::new(); // a buffered XXXX field awaiting its owner field
    let mut next_size = 0usize;
    let n = body.len();

    while pos + 6 <= n {
        let fsig = &body[pos..pos + 4];
        let fsize = u16::from_le_bytes([body[pos + 4], body[pos + 5]]) as usize;
        let header_end = pos + 6;
        let actual = if next_size != 0 { next_size } else { fsize };
        let val_end = header_end + actual;
        if val_end > n {
            out.extend_from_slice(&pending);
            out.extend_from_slice(&body[pos..]);
            return out;
        }
        let fdata = &body[header_end..val_end];

        if fsig == b"XXXX" {
            next_size = if fdata.len() >= 4 {
                u32::from_le_bytes([fdata[0], fdata[1], fdata[2], fdata[3]]) as usize
            } else {
                0
            };
            pending = body[pos..val_end].to_vec();
            pos = val_end;
            continue;
        }

        next_size = 0;
        if fsig == b"VMAD" {
            let new_vmad = vmad_handler::replace_strings(fdata, &sub, encoding);
            if new_vmad.len() <= 0xFFFF {
                out.extend_from_slice(b"VMAD");
                out.extend_from_slice(&(new_vmad.len() as u16).to_le_bytes());
                out.extend_from_slice(&new_vmad);
            } else {
                out.extend_from_slice(b"XXXX");
                out.extend_from_slice(&4u16.to_le_bytes());
                out.extend_from_slice(&(new_vmad.len() as u32).to_le_bytes());
                out.extend_from_slice(b"VMAD");
                out.extend_from_slice(&0u16.to_le_bytes());
                out.extend_from_slice(&new_vmad);
            }
            pending.clear();
            pos = val_end;
            continue;
        }

        out.extend_from_slice(&pending);
        out.extend_from_slice(&body[pos..val_end]);
        pending.clear();
        pos = val_end;
    }

    out.extend_from_slice(&pending);
    out.extend_from_slice(&body[pos.min(n)..]);
    out
}
