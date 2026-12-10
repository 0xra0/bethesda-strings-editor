//! Port of `bethesda_strings/txt_handler.py` — Starfield interface TXT
//! translation files.
//!
//! Format: UTF-16 LE with BOM, one entry per line: `$KEY<TAB>VALUE<CRLF>`
//! Lines not starting with '$' are preserved verbatim (comments, blanks).

use crate::error::Result;
use std::io::Read;
use std::path::Path;

/// A single translatable entry from a Starfield interface TXT file.
#[derive(Debug, Clone, Default)]
pub struct TxtStringEntry {
    /// e.g. "$ABORT"
    pub key: String,
    /// current text value (source language)
    pub text: String,
    pub line_number: usize,
}

impl TxtStringEntry {
    pub fn id(&self) -> &str {
        &self.key
    }

    pub fn get_string(&self) -> &str {
        &self.text
    }

    pub fn set_string(&mut self, text: String) {
        self.text = text;
    }
}

/// One preserved original line (blank lines, comment lines). Entry lines hold
/// an index into `strings` — the Python original shared the same object, so a
/// translation edited through `strings` is what gets written back.
#[derive(Debug, Clone)]
enum Line {
    Entry(usize),
    Raw(String),
}

/// Starfield interface TXT translation file (translate_en.txt, …).
#[derive(Default)]
pub struct TxtStringFile {
    pub strings: Vec<TxtStringEntry>,
    /// preserves the original file order for lossless round-trip save.
    lines: Vec<Line>,
}

impl TxtStringFile {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn encoding() -> &'static str {
        "utf-16"
    }

    /// Parse a UTF-16 TXT file into entries.
    pub fn load(&mut self, path: &Path) -> Result<()> {
        let bytes = std::fs::read(path)?;
        let text = Self::decode_txt_bytes(&bytes);
        self.load_from_str(&text);
        Ok(())
    }

    /// Decode raw TXT bytes: try UTF-16 (BOM-aware) first, fall back to UTF-8.
    pub fn decode_txt_bytes(bytes: &[u8]) -> String {
        if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
            let (cow, _used, _had_errors) = encoding_rs::UTF_16LE.decode(bytes);
            cow.into_owned()
        } else {
            String::from_utf8_lossy(bytes).into_owned()
        }
    }

    fn load_from_str(&mut self, content: &str) {
        self.strings.clear();
        self.lines.clear();

        for (lineno, line) in content.lines().enumerate() {
            let lineno = lineno + 1;
            let stripped = line.trim_start_matches('\u{FEFF}');
            if stripped.starts_with('$') && stripped.contains('\t') {
                let (key, value) = match stripped.find('\t') {
                    Some(i) => (&stripped[..i], &stripped[i + 1..]),
                    None => (stripped, ""),
                };
                let entry = TxtStringEntry {
                    key: key.to_string(),
                    text: value.trim_end_matches(['\r', '\n']).to_string(),
                    line_number: lineno,
                };
                self.strings.push(entry);
                self.lines.push(Line::Entry(self.strings.len() - 1));
            } else {
                // Preserve blank lines / comment lines verbatim
                self.lines.push(Line::Raw(line.to_string()));
            }
        }
    }

    /// Write the file back to disk in UTF-16 LE format with BOM.
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut text = String::from("\u{FEFF}");
        for item in &self.lines {
            match item {
                Line::Entry(i) => {
                    let e = &self.strings[*i];
                    text.push_str(&e.key);
                    text.push('\t');
                    text.push_str(&e.text);
                    text.push_str("\r\n");
                }
                Line::Raw(raw) => {
                    let raw = raw.trim_end_matches(['\r', '\n']);
                    text.push_str(raw);
                    text.push_str("\r\n");
                }
            }
        }
        let (encoded, _used, _had) = encoding_rs::UTF_16LE.encode(&text);
        std::fs::write(path, encoded.as_ref())?;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// Return true if `path` looks like a Starfield interface TXT file.
    pub fn is_starfield_txt(path: &Path) -> bool {
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase() != "txt")
            .unwrap_or(true)
        {
            return false;
        }
        let Ok(mut f) = std::fs::File::open(path) else {
            return false;
        };
        let mut bytes = Vec::new();
        if f.read_to_end(&mut bytes).is_err() {
            return false;
        }
        let text = Self::decode_txt_bytes(&bytes);
        for line in text.lines() {
            let line = line.trim_start_matches('\u{FEFF}').trim();
            if line.is_empty() {
                continue;
            }
            return line.starts_with('$') && line.contains('\t');
        }
        false
    }
}
