//! Port of `bethesda_strings/core.py` — parsing/serializing Bethesda
//! `.strings`, `.dlstrings` and `.ilstrings` files.

use crate::encoding::{decode_lossy, EncodingConverter};
use crate::error::{Error, Result};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

/// Format a record/string ID for display or export.
///
/// Numeric IDs render as zero-padded uppercase hex. Non-numeric IDs render
/// verbatim — Starfield interface TXT files key strings by plain-string
/// names, which have no hex representation.
pub fn format_string_id(string_id: &str, width: usize, prefix: &str) -> String {
    if let Ok(n) = string_id.parse::<u32>() {
        format!("{prefix}{n:0width$X}")
    } else {
        string_id.to_string()
    }
}

/// Represents a single string entry from a Bethesda string file.
#[derive(Debug, Clone, Default)]
pub struct StringDataObject {
    /// String ID used by game files
    pub id: u32,
    /// Absolute file offset of directory entry
    pub address: usize,
    /// Offset from start of string data section
    pub relative_offset: u32,
    /// Absolute file offset of string data
    pub absolute_offset: usize,
    /// Position of null terminator
    pub null_point: usize,
    /// Length of string (excluding length prefix for dl/ilstrings)
    pub length: i64,
    /// Raw bytes of the string (with encoding)
    pub string_array: Vec<u8>,
    /// True for .dlstrings/.ilstrings
    pub has_length_prefix: bool,
}

impl StringDataObject {
    /// Decode the string array to a Rust string.
    pub fn get_string(&self, encoding: &str) -> String {
        let mut data: &[u8] = &self.string_array;
        // Skip 4-byte length prefix for dlstrings/ilstrings if present
        if self.has_length_prefix && data.len() >= 4 {
            data = &data[4..];
        }
        // Remove null terminator
        if let Some((&0, _)) = data.split_last() {
            data = &data[..data.len() - 1];
        }
        decode_lossy(data, encoding)
    }

    /// Encode a Rust string and update string_array.
    pub fn set_string(&mut self, text: &str, encoding: &str) {
        let mut encoded = crate::encoding::encode(text, encoding);
        encoded.push(0); // Add null terminator
        if self.has_length_prefix {
            // Prepend 4-byte little-endian length (including null)
            let length = encoded.len() as u32;
            let mut arr = Vec::with_capacity(4 + encoded.len());
            arr.extend_from_slice(&length.to_le_bytes());
            arr.extend_from_slice(&encoded);
            self.length = length as i64;
            self.string_array = arr;
        } else {
            self.length = encoded.len() as i64 - 1; // Exclude null terminator
            self.string_array = encoded;
        }
        // null_point is an absolute file offset; it is recalculated by rebuild().
    }
}

/// Main class for reading and writing Bethesda string files.
///
/// Supports `.strings`, `.dlstrings`, and `.ilstrings` formats.
#[derive(Debug, Clone, Default)]
pub struct BethesdaStringFile {
    pub file_extension: String,
    pub strings: Vec<StringDataObject>,
    header_count: u32,
    header_data_size: u32,
    raw_buffer: Option<Vec<u8>>,

    /// Encoding state — set by detect_encoding() or set_encoding().
    pub encoding: String,
    pub encoding_confidence: f32,
    pub encoding_source: String,
    pub encoding_method: String,
}

pub const HEADER_SIZE: usize = 8;
pub const DIRECTORY_ENTRY_SIZE: usize = 8;

impl BethesdaStringFile {
    /// Initialize from raw bytes (extension must be supplied separately when
    /// it cannot be derived from a path).
    pub fn from_buffer(buffer: Vec<u8>, file_extension: Option<&str>) -> Result<Self> {
        let mut this = Self {
            file_extension: file_extension
                .unwrap_or("")
                .trim_start_matches('.')
                .to_lowercase(),
            ..Default::default()
        };
        this.raw_buffer = Some(buffer);
        this.parse()?;
        this.detect_encoding();
        Ok(this)
    }

    /// Load a string file from disk.
    pub fn load(file_path: &Path) -> Result<Self> {
        let ext = file_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let mut buf = Vec::new();
        std::fs::File::open(file_path)?.read_to_end(&mut buf)?;
        Self::from_buffer(buf, Some(&ext))
    }

    /// Write the modified string file to disk, preserving the detected/set
    /// encoding.
    pub fn save(&mut self, file_path: &Path) -> Result<()> {
        self.rebuild();
        let Some(buf) = &self.raw_buffer else {
            return Ok(());
        };
        std::fs::File::create(file_path)?.write_all(buf)?;
        Ok(())
    }

    /// Serialize to bytes without writing to disk (used when saving into a BA2).
    pub fn get_bytes(&mut self) -> Vec<u8> {
        self.rebuild();
        self.raw_buffer.clone().unwrap_or_default()
    }

    /// Manually override the detected encoding.
    pub fn set_encoding(&mut self, encoding: &str) {
        self.encoding = encoding.to_string();
        self.encoding_source = "manual".to_string();
        self.encoding_confidence = 1.0;
        self.encoding_method = format!("manually set to {encoding}");
    }

    /// Return `(encoding, confidence, source, method)` for display purposes.
    pub fn encoding_info(&self) -> (&str, f32, &str, &str) {
        (
            &self.encoding,
            self.encoding_confidence,
            &self.encoding_source,
            &self.encoding_method,
        )
    }

    fn detect_encoding(&mut self) {
        if self.encoding_source == "manual" {
            return;
        }
        if self.strings.is_empty() {
            self.encoding_source = "default".to_string();
            self.encoding_method = "default (no strings)".to_string();
            return;
        }

        // Collect raw text bytes from each string (strip length prefix + null).
        const MAX_SAMPLE: usize = 65536;
        let mut sample: Vec<u8> = Vec::new();
        for s in &self.strings {
            let mut data: &[u8] = &s.string_array;
            if s.has_length_prefix && data.len() >= 4 {
                data = &data[4..];
            }
            if let Some((&0, prefix)) = data.split_last() {
                data = prefix;
            }
            sample.extend_from_slice(data);
            if sample.len() >= MAX_SAMPLE {
                break;
            }
        }

        let (enc, conf, method) = EncodingConverter::detect_encoding(&sample);
        self.encoding = enc;
        self.encoding_confidence = conf;
        self.encoding_source = "detected".to_string();
        self.encoding_method = method;
    }

    fn parse(&mut self) -> Result<()> {
        let buf = self.raw_buffer.as_deref().ok_or(Error::InvalidStringFile)?;
        if buf.len() < HEADER_SIZE {
            return Err(Error::InvalidStringFile);
        }

        // Parse header
        let entry_count = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let data_size = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        self.header_count = entry_count;
        self.header_data_size = data_size;

        let directory_start = HEADER_SIZE;
        let data_start = directory_start + (entry_count as usize * DIRECTORY_ENTRY_SIZE);

        let has_length_prefix =
            self.file_extension == "dlstrings" || self.file_extension == "ilstrings";

        // Parse directory entries
        let mut strings = Vec::with_capacity(entry_count as usize);
        for i in 0..entry_count as usize {
            let entry_offset = directory_start + (i * DIRECTORY_ENTRY_SIZE);
            if entry_offset + DIRECTORY_ENTRY_SIZE > buf.len() {
                break;
            }
            let string_id = u32::from_le_bytes([
                buf[entry_offset],
                buf[entry_offset + 1],
                buf[entry_offset + 2],
                buf[entry_offset + 3],
            ]);
            let rel_offset = u32::from_le_bytes([
                buf[entry_offset + 4],
                buf[entry_offset + 5],
                buf[entry_offset + 6],
                buf[entry_offset + 7],
            ]);

            let abs_offset = data_start + rel_offset as usize;

            let (null_point, string_array): (usize, Vec<u8>) = if has_length_prefix {
                if abs_offset + 4 > buf.len() {
                    continue;
                }
                let str_length = u32::from_le_bytes([
                    buf[abs_offset],
                    buf[abs_offset + 1],
                    buf[abs_offset + 2],
                    buf[abs_offset + 3],
                ]) as usize;
                let np = abs_offset + 4 + str_length.saturating_sub(1);
                (np, buf[abs_offset..abs_offset + 4 + str_length].to_vec())
            } else {
                // Find null terminator for .strings files
                let mut np = abs_offset;
                if abs_offset >= buf.len() {
                    continue;
                }
                while np < buf.len() && buf[np] != 0 {
                    np += 1;
                }
                if np >= buf.len() {
                    continue;
                }
                (np, buf[abs_offset..np + 1].to_vec())
            };

            strings.push(StringDataObject {
                id: string_id,
                address: entry_offset,
                relative_offset: rel_offset,
                absolute_offset: abs_offset,
                null_point,
                length: string_array.len() as i64 - (if has_length_prefix { 4 } else { 1 }),
                string_array,
                has_length_prefix,
            });
        }
        self.strings = strings;
        Ok(())
    }

    /// Rebuild the binary buffer from modified StringDataObjects.
    ///
    /// Updates all StringDataObject offset fields to match the new buffer
    /// layout. Identical strings share a single data entry (mirrors
    /// TES5Edit's ReuseDup).
    fn rebuild(&mut self) {
        // Always rebuild: a file constructed programmatically (a batch job, a
        // subset writer) has no raw_buffer yet and must still serialize. The
        // old guard made `save()`/`get_bytes()` silently produce nothing for
        // such files — a `Ok(())` that wrote a 0-byte file.

        // Build deduplicated data section: identical raw string_arrays share
        // an offset.
        let mut text_to_offset: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut data_bytes: Vec<u8> = Vec::new();
        let mut new_rel_offsets: Vec<u32> = Vec::with_capacity(self.strings.len());

        for s in &self.strings {
            let key = s.string_array.clone();
            if !key.is_empty() {
                if let Some(&off) = text_to_offset.get(&key) {
                    new_rel_offsets.push(off);
                    continue;
                }
            }
            let offset = data_bytes.len() as u32;
            if !key.is_empty() {
                text_to_offset.insert(key, offset);
            }
            new_rel_offsets.push(offset);
            data_bytes.extend_from_slice(&s.string_array);
        }

        // Build new buffer
        let mut new_buffer: Vec<u8> = Vec::with_capacity(HEADER_SIZE + self.strings.len() * 8 + data_bytes.len());
        new_buffer
            .extend_from_slice(&(self.strings.len() as u32).to_le_bytes());
        new_buffer.extend_from_slice(&0u32.to_le_bytes()); // placeholder

        for (i, s) in self.strings.iter().enumerate() {
            new_buffer.extend_from_slice(&s.id.to_le_bytes());
            new_buffer.extend_from_slice(&new_rel_offsets[i].to_le_bytes());
        }

        let data_start = new_buffer.len();
        new_buffer.extend_from_slice(&data_bytes);
        for (i, s) in self.strings.iter_mut().enumerate() {
            s.relative_offset = new_rel_offsets[i];
            s.absolute_offset = data_start + new_rel_offsets[i] as usize;
            if !s.string_array.is_empty() {
                s.null_point = s.absolute_offset + s.string_array.len() - 1;
            }
        }

        // Update header with actual data size
        let size_bytes = (data_bytes.len() as u32).to_le_bytes();
        new_buffer[4..8].copy_from_slice(&size_bytes);

        self.header_data_size = data_bytes.len() as u32;
        self.header_count = self.strings.len() as u32;
        self.raw_buffer = Some(new_buffer);
    }

    /// Apply filter and modification functions to strings.
    ///
    /// Returns the number of strings that were modified.
    pub fn filter_and_modify(
        &mut self,
        condition_fx: impl Fn(&StringDataObject) -> bool,
        modification_fx: impl Fn(Vec<u8>, &StringDataObject) -> Vec<u8>,
    ) -> usize {
        let mut modified_count = 0;
        for s in &mut self.strings {
            if condition_fx(s) {
                let original = s.string_array.clone();
                let mut modified = modification_fx(original.clone(), s);
                if modified != original {
                    // Update length field if needed
                    if s.has_length_prefix && modified.len() >= 4 {
                        let new_len = (modified.len() - 4) as u32;
                        modified[0..4].copy_from_slice(&new_len.to_le_bytes());
                        s.length = new_len as i64;
                    } else {
                        s.length = modified.len() as i64 - 1;
                    }
                    s.string_array = modified;
                    modified_count += 1;
                }
            }
        }
        modified_count
    }

    /// Get a string by its ID (first match wins, like the Python index).
    pub fn get_by_id(&mut self, string_id: u32) -> Option<&mut StringDataObject> {
        self.strings
            .iter_mut()
            .find(|s| s.id == string_id)
    }

    /// Return decoded string text, or a TES5Edit-style error placeholder if
    /// not found.
    pub fn get_string_by_id(&self, string_id: u32, encoding: &str) -> String {
        if let Some(obj) = self.strings.iter().find(|s| s.id == string_id) {
            return obj.get_string(encoding);
        }
        format!("<Error: Unknown lstring ID {string_id:08X}>")
    }

    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &StringDataObject> {
        self.strings.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut StringDataObject> {
        self.strings.iter_mut()
    }
}
