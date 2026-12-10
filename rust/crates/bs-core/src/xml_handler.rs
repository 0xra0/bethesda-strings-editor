//! Port of `bethesda_strings/xml_handler.py` — xTranslator SST XML files.
//!
//! Key format details (from Pascal source):
//! - Root: `SSTXMLRessources`
//! - Entries: `Content/String` (NOT Entry, NOT Rec)
//! - List: 0=.strings 1=.dlstrings 2=.ilstrings
//! - sID: hex string, no 0x prefix, minimum 6 digits
//! - Partial: absent=translated, "1"=incompleteTrans, "2"=lockedTrans
//!
//! Matching strategy (mirrors xTranslator behaviour): match by sID first,
//! fallback to Source text.

use crate::error::{Error, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct SstEntry {
    /// sID parsed as hex, or None
    pub string_id: Option<u32>,
    /// `<Source>` text
    pub source: String,
    /// `<Dest>` text
    pub dest: String,
    /// List attribute: 0/1/2
    pub list_idx: u8,
    /// 0=translated, 1=incomplete, 2=locked
    pub partial: u8,
}

/// Result returned by `parse_sst_xml`.
#[derive(Debug, Clone, Default)]
pub struct SstParseResult {
    /// sID → dest
    pub by_id: HashMap<u32, String>,
    /// source → dest
    pub by_source: HashMap<String, String>,
    pub entries: Vec<SstEntry>,
    pub source_lang: String,
    pub dest_lang: String,
}

impl SstParseResult {
    pub fn count(&self) -> usize {
        self.entries.len()
    }
}

fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn parse_sid(sid_str: &str) -> Option<u32> {
    if sid_str.is_empty() {
        return None;
    }
    if let Ok(v) = u32::from_str_radix(sid_str.trim(), 16) {
        return Some(v);
    }
    // Try decimal as fallback (some edge cases)
    sid_str.trim().parse::<u32>().ok()
}

/// Reads and writes xTranslator SST XML files.
pub struct XmlHandler;

impl XmlHandler {
    /// Parse an SST XML file.
    pub fn parse_sst_xml(file_path: &Path) -> Result<SstParseResult> {
        let mut raw = std::fs::read(file_path)?;
        // Strip UTF-8 BOM if present
        if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
            raw = raw[3..].to_vec();
        }

        let mut reader = Reader::from_reader(raw.as_slice());
        reader.config_mut().trim_text(false);

        let mut result = SstParseResult::default();

        // Walk the document tracking path context.
        let mut path: Vec<String> = Vec::new();
        let mut in_params = false;
        let mut params_key = String::new();
        let mut in_entry = false;
        let mut entry_key = String::new();
        let mut current: Option<SstEntry> = None;
        let mut saw_content = false;

        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    match name.as_str() {
                        "SSTXMLRessources" => {}
                        "Params" => in_params = true,
                        "Source" if in_params => params_key = "Source".into(),
                        "Dest" if in_params => params_key = "Dest".into(),
                        "Content" => saw_content = true,
                        "String" | "Entry" if saw_content => {
                            in_entry = true;
                            let attrs = e.attributes();
                            let mut sid_attr = String::new();
                            let mut list_attr = "0".to_string();
                            let mut partial_attr = "0".to_string();
                            for a in attrs {
                                let a = a.map_err(|e| Error::Parse(e.to_string()))?;
                                let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
                                let val = String::from_utf8_lossy(&a.value).into_owned();
                                match key.as_str() {
                                    "sID" | "ID" | "id" => sid_attr = val,
                                    "List" => list_attr = val,
                                    "Partial" => partial_attr = val,
                                    _ => {}
                                }
                            }
                            let list_idx = list_attr.trim().parse::<u8>().unwrap_or(0);
                            let partial = partial_attr.trim().parse::<u8>().unwrap_or(0);
                            current = Some(SstEntry {
                                string_id: parse_sid(&sid_attr),
                                source: String::new(),
                                dest: String::new(),
                                list_idx,
                                partial,
                            });
                        }
                        "Source" if in_entry => entry_key = "Source".into(),
                        "Dest" if in_entry => entry_key = "Dest".into(),
                        _ => {}
                    }
                    path.push(name);
                }
                Ok(Event::End(e)) => {
                    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    match name.as_str() {
                        "Params" => in_params = false,
                        "Source" | "Dest" if in_entry => entry_key.clear(),
                        "Source" | "Dest" if in_params => params_key.clear(),
                        "String" | "Entry" if in_entry => {
                            in_entry = false;
                            if let Some(entry) = current.take() {
                                // Skip entries with no translation
                                if !entry.dest.is_empty() {
                                    if let Some(id) = entry.string_id {
                                        result.by_id.insert(id, entry.dest.clone());
                                    }
                                    // Source-text map: only store if source is
                                    // non-empty (xTranslator's primary key)
                                    if !entry.source.is_empty() {
                                        result
                                            .by_source
                                            .insert(entry.source.clone(), entry.dest.clone());
                                    }
                                    result.entries.push(entry);
                                }
                            }
                        }
                        "Content" => saw_content = false,
                        _ => {}
                    }
                    path.pop();
                }
                Ok(Event::Text(t)) => {
                    let text = normalize_newlines(
                        String::from_utf8_lossy(t.as_ref()).trim_matches('\n'),
                    );
                    if in_entry {
                        if let Some(entry) = current.as_mut() {
                            match entry_key.as_str() {
                                "Source" => entry.source.push_str(&text),
                                "Dest" => entry.dest.push_str(&text),
                                _ => {}
                            }
                        }
                    } else if in_params {
                        match params_key.as_str() {
                            "Source" => result.source_lang.push_str(&text),
                            "Dest" => result.dest_lang.push_str(&text),
                            _ => {}
                        }
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(e) => return Err(Error::Parse(format!("XML parse error: {e}"))),
            }
            buf.clear();
        }

        // Root element validation: we accept only SSTXMLRessources.
        if result.entries.is_empty()
            && result.source_lang.is_empty()
            && result.dest_lang.is_empty()
            && !saw_content
        {
            // No Content node found and no params: treat as wrong-root or empty.
            return Err(Error::Parse(
                "Not an SST XML file — expected root 'SSTXMLRessources'".into(),
            ));
        }

        Ok(result)
    }

    /// Write translations to an SST XML file in xTranslator format.
    ///
    /// Rows with no translation are **omitted**, and the count of entries
    /// actually written is returned.
    pub fn write_sst_xml(
        file_path: &Path,
        data: &[SstWriteRow],
        source_lang: &str,
        dest_lang: &str,
    ) -> Result<usize> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<SSTXMLRessources>\n  <Params>\n",
        );
        out.push_str("    <Addon></Addon>\n");
        out.push_str(&format!("    <Source>{}</Source>\n", xml_escape(source_lang)));
        out.push_str(&format!("    <Dest>{}</Dest>\n", xml_escape(dest_lang)));
        out.push_str("    <Version>2</Version>\n  </Params>\n  <Content>\n");

        let mut skipped = 0usize;
        let mut written = 0usize;
        for item in data {
            let Some(string_id) = item.id else {
                skipped += 1;
                continue;
            };
            let original = &item.original;
            let translated = &item.translated;

            // No translation → no entry. Writing <Dest></Dest> would tell the
            // game to render this string as nothing at all.
            if translated.trim().is_empty() {
                skipped += 1;
                continue;
            }

            // xTranslator uses 'String' with 6-digit hex sID.
            out.push_str(&format!(
                "    <String List=\"{}\" sID=\"{:06X}\">\n",
                item.list_idx, string_id
            ));
            out.push_str(&format!(
                "      <Source>{}</Source>\n",
                xml_escape(original)
            ));
            out.push_str(&format!("      <Dest>{}</Dest>\n", xml_escape(translated)));
            out.push_str("    </String>\n");
            written += 1;
        }

        out.push_str("  </Content>\n</SSTXMLRessources>\n");
        std::fs::write(file_path, out)?;
        if skipped > 0 {
            // Untranslated rows are omitted on purpose: an empty <Dest> would
            // tell the game to render the string as nothing at all.
            eprintln!("SST XML: {skipped} untranslated row(s) omitted");
        }
        Ok(written)
    }
}

/// One row for `write_sst_xml`.
#[derive(Debug, Clone, Default)]
pub struct SstWriteRow {
    pub id: Option<u32>,
    pub original: String,
    pub translated: String,
    pub list_idx: u8,
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
