//! Port of `bethesda_strings/swf.py` — low-level SWF container primitives.
//!
//! Shared by `font_checker` (glyphs + advance widths) and `swf_widgets` (UI
//! widget bounds). Everything is in **twips** (`TWIPS = 20`, i.e. 1/20 px) and
//! returned raw so nobody double-divides. Nothing fails hard on malformed
//! input — game files get truncated, re-packed and modded, and a scan must
//! degrade rather than crash.

/// SWF's fixed-point unit: 20 twips == 1 pixel.
pub const TWIPS: f32 = 20.0;

// Tag types we care about (SWF spec numbering).
pub const TAG_END: u16 = 0;
pub const TAG_DEFINE_EDIT_TEXT: u16 = 37;
pub const TAG_DEFINE_SPRITE: u16 = 39;
pub const TAG_PLACE_OBJECT2: u16 = 26;
pub const TAG_PLACE_OBJECT3: u16 = 70;
pub const TAG_EXPORT_ASSETS: u16 = 56;
pub const TAG_DEFINE_FONT2: u16 = 48;
pub const TAG_DEFINE_FONT3: u16 = 75;
pub const TAG_SYMBOL_CLASS: u16 = 76;

/// Return the uncompressed SWF body, or None if it cannot be read.
///
/// `FWS` is already plain; `CWS` is zlib-compressed after the 8-byte header.
/// `ZWS` (LZMA) is not supported — Bethesda does not ship it, and guessing
/// would be worse than saying so.
pub fn decompress_swf(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() < 8 {
        return None;
    }
    let sig = &raw[..3];
    if sig == b"FWS" {
        return Some(raw.to_vec());
    }
    if sig == b"CWS" {
        let mut body = Vec::new();
        let mut dec = flate2::read::ZlibDecoder::new(&raw[8..]);
        use std::io::Read;
        dec.read_to_end(&mut body).ok()?;
        let mut result = raw[..8].to_vec();
        result.extend_from_slice(&body);
        return Some(result);
    }
    None
}

/// Read one bit from a bit-packed stream at byte `pos`, bit `bit` (MSB first).
fn read_bit(data: &[u8], byte_pos: usize, bit_pos: usize) -> u32 {
    let (byte, bit) = (byte_pos + bit_pos / 8, bit_pos % 8);
    if byte >= data.len() {
        return 0;
    }
    ((data[byte] >> (7 - bit)) & 1) as u32
}

fn read_bits(data: &[u8], byte_pos: usize, bit_pos: usize, nbits: usize) -> u32 {
    let mut v = 0u32;
    for i in 0..nbits {
        v = (v << 1) | read_bit(data, byte_pos, bit_pos + i);
    }
    v
}

fn signed_bits(data: &[u8], byte_pos: usize, bit_pos: usize, nbits: usize) -> i32 {
    if nbits == 0 {
        return 0;
    }
    let v = read_bits(data, byte_pos, bit_pos, nbits);
    if nbits < 32 && (v & (1 << (nbits - 1))) != 0 {
        v as i32 - (1i32 << nbits)
    } else {
        v as i32
    }
}

/// Byte length of a bit-packed RECT starting at `pos`.
/// Returns the position just past the RECT.
pub fn skip_rect(data: &[u8], pos: usize) -> usize {
    if pos >= data.len() {
        return pos;
    }
    let nbits = ((data[pos] >> 3) & 0x1F) as usize;
    pos + (5 + 4 * nbits).div_ceil(8)
}

/// Read a RECT → `((xmin, xmax, ymin, ymax)` in twips, new_pos).
///
/// RECT packs four signed values of a shared, self-describing bit width, so it
/// has to be decoded bit-by-bit rather than with struct.
pub fn read_rect(data: &[u8], pos: usize) -> ((i32, i32, i32, i32), usize) {
    if pos >= data.len() {
        return ((0, 0, 0, 0), pos);
    }
    let nbits = ((data[pos] >> 3) & 0x1F) as usize;
    let nbytes = (5 + 4 * nbits).div_ceil(8);
    if pos + nbytes > data.len() {
        return ((0, 0, 0, 0), pos + nbytes);
    }
    let x_min = signed_bits(data, pos, 5, nbits);
    let x_max = signed_bits(data, pos, 5 + nbits, nbits);
    let y_min = signed_bits(data, pos, 5 + 2 * nbits, nbits);
    let y_max = signed_bits(data, pos, 5 + 3 * nbits, nbits);
    ((x_min, x_max, y_min, y_max), pos + nbytes)
}

/// Return the byte position just past a bit-packed MATRIX.
pub fn skip_matrix(data: &[u8], pos: usize) -> usize {
    let mut bit = 0usize;
    let has = |bit: usize| read_bit(data, pos, bit) == 1;
    // scale, then rotate/skew — each optional
    for _ in 0..2 {
        if has(bit) {
            bit += 1;
            let nb = read_bits(data, pos, bit, 5) as usize;
            bit += 5 + 2 * nb;
        } else {
            bit += 1;
        }
    }
    // translate — always present
    let nb = read_bits(data, pos, bit, 5) as usize;
    bit += 5 + 2 * nb;
    pos + bit.div_ceil(8)
}

/// Read a null-terminated string → `(text, position after the terminator)`.
pub fn read_cstring(data: &[u8], pos: usize) -> (String, usize) {
    match data[pos..].iter().position(|&b| b == 0) {
        Some(rel) => (
            String::from_utf8_lossy(&data[pos..pos + rel]).into_owned(),
            pos + rel + 1,
        ),
        None => (
            String::from_utf8_lossy(&data[pos..]).into_owned(),
            data.len(),
        ),
    }
}

/// One tag in a SWF tag stream.
#[derive(Debug, Clone)]
pub struct SwfTag {
    pub tag_type: u16,
    pub body: Vec<u8>,
}

/// Yield `(tag_type, body)` for each tag in a SWF tag stream.
///
/// With `start == 0` the SWF file header (signature, stage RECT, frame rate
/// and count) is skipped first. Pass an explicit `start` to walk a nested
/// stream — a DefineSprite body is itself a tag stream, beginning 4 bytes in.
///
/// Stops at the End tag or on a malformed length, so a truncated file yields
/// what it can instead of failing.
pub fn iter_tags(data: &[u8], start: usize) -> Vec<SwfTag> {
    let mut tags = Vec::new();
    let mut pos = start;
    if start == 0 {
        pos = skip_rect(data, 8); // 8-byte file header, then the stage RECT
        pos += 4; // FrameRate UI16 + FrameCount UI16
    }

    while pos + 2 <= data.len() {
        let record = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let tag_type = (record >> 6) & 0x3FF;
        let mut length = (record & 0x3F) as usize;
        pos += 2;
        if length == 0x3F {
            // long-form length
            if pos + 4 > data.len() {
                return tags;
            }
            length = u32::from_le_bytes([
                data[pos],
                data[pos + 1],
                data[pos + 2],
                data[pos + 3],
            ]) as usize;
            pos += 4;
        }
        if tag_type == TAG_END {
            return tags;
        }
        let end = pos + length;
        if end > data.len() {
            return tags;
        }
        tags.push(SwfTag {
            tag_type,
            body: data[pos..end].to_vec(),
        });
        pos = end;
    }
    tags
}

/// Return the SWF's stage size in pixels.
pub fn stage_size(data: &[u8]) -> (f32, f32) {
    let ((_, xmax, _, ymax), _) = read_rect(data, 8);
    (
        xmax as f32 / TWIPS,
        ymax as f32 / TWIPS,
    )
}
