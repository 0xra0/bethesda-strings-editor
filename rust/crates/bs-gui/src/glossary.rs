//! Port of `gui/glossary.py` — glossary entries, JSON/CSV/TBX I/O, chunked
//! term search, prompt snippets, and the merged global+project manager.
//!
//! Project entries take precedence over global ones for the same source term.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use fancy_regex::Regex;

/// Regex chunk size for term search (terms per compiled pattern).
const CHUNK_SIZE: usize = 500;
/// Word-boundary guards that also exclude Cyrillic (so "AI" can't match
/// inside "MAIL", and " Nova" can't match inside "Нова").
const WORD_BL: &str = "(?<![A-Za-zА-Яа-яІіЄєЇї])";
const WORD_BR: &str = "(?![A-Za-zА-Яа-яІіЄєЇї])";

static ID_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Generate a pseudo-unique id (uuid4 stand-in).
fn new_id() -> String {
    let n = ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(0);
    format!(
        "{:08x}-{:04x}-4{:03x}-8000-{:012x}",
        nanos,
        (n >> 16) as u16,
        n & 0xFFF,
        n
    )
}

/// One glossary term.
#[derive(Debug, Clone, PartialEq)]
pub struct GlossaryEntry {
    pub source_term: String,
    pub target_term: String,
    pub category: String,
    pub definition: String,
    pub examples: Vec<String>,
    pub notes: String,
    pub id: String,
}

impl GlossaryEntry {
    pub fn new(source_term: &str, target_term: &str) -> Self {
        Self {
            source_term: source_term.to_string(),
            target_term: target_term.to_string(),
            category: String::new(),
            definition: String::new(),
            examples: Vec::new(),
            notes: String::new(),
            id: new_id(),
        }
    }
}

/// A hit: (start, end, entry id) into the searched text. The caller resolves
/// ids against the glossary so entries never have to be cloned per hit.
pub type TermHit = (usize, usize, String);

/// A single glossary — global or per-project. Entries are keyed by id so CRUD
/// is O(1). The search index (chunked regexes) is rebuilt after load/import,
/// never per search call.
#[derive(Default)]
pub struct Glossary {
    pub label: String,
    pub path: Option<PathBuf>,
    entries: HashMap<String, GlossaryEntry>,
    /// Insertion order for stable iteration (mirrors Python dict order).
    order: Vec<String>,
    /// Compiled chunk patterns (lowercased terms).
    search_chunks: Vec<Regex>,
    /// lowercased term → entry id.
    term_lookup: HashMap<String, String>,
}

impl Glossary {
    pub fn new(path: Option<PathBuf>, label: &str) -> Self {
        let mut g = Self {
            label: label.to_string(),
            path,
            ..Default::default()
        };
        if let Some(p) = g.path.clone() {
            if p.exists() {
                if let Err(e) = g.load_json(&p) {
                    eprintln!("Failed to load glossary from {p:?}: {e}");
                }
            }
        }
        g
    }

    pub fn entries(&self) -> Vec<&GlossaryEntry> {
        self.order
            .iter()
            .filter_map(|id| self.entries.get(id))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Compile chunked regex patterns from current entries.
    pub fn rebuild_search_index(&mut self) {
        if self.entries.is_empty() {
            self.search_chunks.clear();
            self.term_lookup.clear();
            return;
        }

        // Longest terms first so a longer match shadows an overlapping shorter one.
        let mut pairs: Vec<(String, String)> = self
            .entries()
            .into_iter()
            .filter(|e| !e.source_term.trim().is_empty())
            .map(|e| (e.source_term.trim().to_string(), e.id.clone()))
            .collect();
        pairs.sort_by_key(|p| std::cmp::Reverse(p.0.chars().count()));

        self.term_lookup = pairs
            .iter()
            .map(|(t, id)| (t.to_lowercase(), id.clone()))
            .collect();

        let terms_lower: Vec<String> = pairs.iter().map(|(t, _)| t.to_lowercase()).collect();
        self.search_chunks.clear();
        for chunk in terms_lower.chunks(CHUNK_SIZE) {
            let alternation = chunk
                .iter()
                .map(|t| regex::escape(t))
                .collect::<Vec<_>>()
                .join("|");
            let pat = crate::trf!("{WORD_BL}(?:{alternation}){WORD_BR}", WORD_BL = WORD_BL, alternation = alternation, WORD_BR = WORD_BR);
            if let Ok(re) = Regex::new(&pat) {
                self.search_chunks.push(re);
            }
        }
    }

    pub fn add_entry(&mut self, entry: GlossaryEntry) {
        if !self.order.contains(&entry.id) {
            self.order.push(entry.id.clone());
        }
        self.entries.insert(entry.id.clone(), entry);
        self.rebuild_search_index();
    }

    pub fn update_entry(&mut self, entry: GlossaryEntry) {
        self.add_entry(entry);
    }

    pub fn remove_entry(&mut self, entry_id: &str) {
        self.entries.remove(entry_id);
        self.order.retain(|id| id != entry_id);
        self.rebuild_search_index();
    }

    pub fn get_entry(&self, entry_id: &str) -> Option<&GlossaryEntry> {
        self.entries.get(entry_id)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.search_chunks.clear();
        self.term_lookup.clear();
    }

    /// Case-insensitive search across source/target/category/definition.
    pub fn search(&self, query: &str) -> Vec<&GlossaryEntry> {
        if query.is_empty() {
            return self.entries();
        }
        let q = query.to_lowercase();
        self.entries()
            .into_iter()
            .filter(|e| {
                e.source_term.to_lowercase().contains(&q)
                    || e.target_term.to_lowercase().contains(&q)
                    || e.category.to_lowercase().contains(&q)
                    || e.definition.to_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn filter_by_category(&self, category: &str) -> Vec<&GlossaryEntry> {
        if category.is_empty() {
            return self.entries();
        }
        self.entries()
            .into_iter()
            .filter(|e| e.category == category)
            .collect()
    }

    pub fn categories(&self) -> Vec<String> {
        let mut cats: Vec<String> = self
            .entries()
            .into_iter()
            .filter(|e| !e.category.is_empty())
            .map(|e| e.category.clone())
            .collect();
        cats.sort();
        cats.dedup();
        cats
    }

    /// Return (start, end, entry_id) for each glossary term found in *text*.
    ///
    /// Word-boundary lookbehind/lookahead ensures "AI" doesn't match inside
    /// "MAIL". Overlapping spans are skipped (longer terms shadow shorter
    /// sub-matches).
    pub fn find_terms_in_text(&self, text: &str) -> Vec<TermHit> {
        if text.is_empty() || self.search_chunks.is_empty() {
            return Vec::new();
        }
        let text_lower = text.to_lowercase();
        let mut results: Vec<TermHit> = Vec::new();
        let mut covered: Vec<(usize, usize)> = Vec::new();

        for chunk in &self.search_chunks {
            // fancy-regex find_iter over char indices: map to char-index space
            // so callers can slice the original text by chars.
            let char_indices: Vec<(usize, char)> = text_lower.char_indices().collect();
            let byte_to_char = |b: usize| -> usize {
                char_indices
                    .binary_search_by(|(bi, _)| bi.cmp(&b))
                    .unwrap_or_else(|ins| ins)
            };
            let mut iter = chunk.find_iter(&text_lower);
            while let Some(Ok(m)) = iter.next() {
                let s = byte_to_char(m.start());
                let e = byte_to_char(m.end());
                if covered
                    .iter()
                    .any(|&(cs, ce)| cs <= s && s < ce || cs < e && e <= ce)
                {
                    continue;
                }
                let matched = m.as_str();
                if let Some(id) = self.term_lookup.get(matched) {
                    covered.push((s, e));
                    results.push((s, e, id.clone()));
                }
            }
        }

        results.sort_by_key(|(s, _, _)| *s);
        results
    }

    // ── JSON ───────────────────────────────────────────────────────────────────

    pub fn load_json(&mut self, path: &Path) -> Result<usize, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let data: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        self.clear();
        if let Some(items) = data.get("entries").and_then(|e| e.as_array()) {
            for item in items {
                let entry = GlossaryEntry {
                    source_term: item
                        .get("source_term")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    target_term: item
                        .get("target_term")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    category: item
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    definition: item
                        .get("definition")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    examples: item
                        .get("examples")
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    notes: item
                        .get("notes")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    id: item
                        .get("id")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(new_id),
                };
                if !entry.source_term.is_empty() {
                    let id = entry.id.clone();
                    self.order.push(id.clone());
                    self.entries.insert(id, entry);
                }
            }
        }
        self.rebuild_search_index();
        Ok(self.entries.len())
    }

    pub fn save_json(&self, path: Option<&Path>) -> Result<(), String> {
        let Some(target) = path.or(self.path.as_deref()) else {
            return Ok(());
        };
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let entries: Vec<serde_json::Value> = self
            .entries()
            .into_iter()
            .map(|e| {
                serde_json::json!({
                    "source_term": e.source_term,
                    "target_term": e.target_term,
                    "category": e.category,
                    "definition": e.definition,
                    "examples": e.examples,
                    "notes": e.notes,
                    "id": e.id,
                })
            })
            .collect();
        let data = serde_json::json!({ "entries": entries });
        let pretty = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
        std::fs::write(target, pretty).map_err(|e| e.to_string())
    }

    // ── CSV ────────────────────────────────────────────────────────────────────

    /// Parse one CSV record line honoring double quotes and embedded commas.
    fn parse_csv_line(line: &str) -> Vec<String> {
        let mut fields = Vec::new();
        let mut cur = String::new();
        let mut in_quotes = false;
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if in_quotes {
                if c == '"' {
                    if chars.peek() == Some(&'"') {
                        cur.push('"');
                        chars.next();
                    } else {
                        in_quotes = false;
                    }
                } else {
                    cur.push(c);
                }
            } else if c == '"' {
                in_quotes = true;
            } else if c == ',' {
                fields.push(cur.clone());
                cur.clear();
            } else {
                cur.push(c);
            }
        }
        fields.push(cur);
        fields
    }

    fn csv_quote(value: &str) -> String {
        if value.contains(',') || value.contains('"') || value.contains('\n') {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value.to_string()
        }
    }

    /// Import entries from CSV (BOM-tolerant); returns the count imported.
    pub fn import_csv(&mut self, path: &Path) -> Result<usize, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let text = text.trim_start_matches('\u{FEFF}');
        let mut lines = text.lines();
        let Some(header_line) = lines.next() else {
            return Ok(0);
        };
        let header: Vec<String> = Self::parse_csv_line(header_line)
            .into_iter()
            .map(|h| h.trim().to_lowercase())
            .collect();
        let pick = |row: &[String], keys: &[&str]| -> String {
            for key in keys {
                if let Some(i) = header.iter().position(|h| h == *key) {
                    if let Some(v) = row.get(i) {
                        return v.trim().to_string();
                    }
                }
            }
            String::new()
        };

        let mut count = 0usize;
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let row = Self::parse_csv_line(line);
            let source = pick(&row, &["source_term", "source"]);
            if source.is_empty() {
                continue;
            }
            let target = pick(&row, &["target_term", "target"]);
            let raw_ex = pick(&row, &["examples"]);
            let entry = GlossaryEntry {
                source_term: source,
                target_term: target,
                category: pick(&row, &["category"]),
                definition: pick(&row, &["definition"]),
                examples: raw_ex
                    .split('|')
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .map(str::to_string)
                    .collect(),
                notes: pick(&row, &["notes"]),
                id: new_id(),
            };
            self.order.push(entry.id.clone());
            self.entries.insert(entry.id.clone(), entry);
            count += 1;
        }
        self.rebuild_search_index();
        Ok(count)
    }

    /// Export entries to CSV (BOM-prefixed, like Python's `utf-8-sig`).
    pub fn export_csv(&self, path: &Path) -> Result<(), String> {
        let mut out = String::from("\u{FEFF}");
        out.push_str("source_term,target_term,category,definition,examples,notes\n");
        for e in self.entries() {
            let row = [
                &e.source_term,
                &e.target_term,
                &e.category,
                &e.definition,
                &e.examples.join(" | "),
                &e.notes,
            ]
            .iter()
            .map(|f| Self::csv_quote(f))
            .collect::<Vec<_>>()
            .join(",");
            out.push_str(&row);
            out.push('\n');
        }
        std::fs::write(path, out).map_err(|e| e.to_string())
    }

    // ── TBX ────────────────────────────────────────────────────────────────────

    /// Import entries from TBX (TermBase eXchange) XML.
    pub fn import_tbx(&mut self, path: &Path) -> Result<usize, String> {
        let xml = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut count = 0usize;
        let mut pos = 0usize;
        while let Some(start) = xml[pos..].find("<termEntry") {
            let abs = pos + start;
            let Some(end_rel) = xml[abs..].find("</termEntry>") else {
                break;
            };
            let block = &xml[abs..abs + end_rel];
            pos = abs + end_rel + "</termEntry>".len();

            let source = extract_lang_term(block, "en");
            let target = extract_lang_term(block, "uk");
            if source.is_empty() && target.is_empty() {
                continue;
            }
            let entry = GlossaryEntry {
                source_term: source,
                target_term: target,
                category: "TBX".into(),
                definition: String::new(),
                examples: Vec::new(),
                notes: String::new(),
                id: new_id(),
            };
            self.order.push(entry.id.clone());
            self.entries.insert(entry.id.clone(), entry);
            count += 1;
        }
        self.rebuild_search_index();
        Ok(count)
    }

    /// Export entries to TBX XML.
    pub fn export_tbx(&self, path: &Path) -> Result<(), String> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <tbx xmlns=\"urn:iso:std:iso:30042:ed-2\" type=\"TBX-Basic\">",
        );
        for e in self.entries() {
            out.push_str(&format!(
                "\n  <termEntry>\n    <langSec xml:lang=\"en\"><term>{}</term></langSec>\n    <langSec xml:lang=\"uk\"><term>{}</term></langSec>\n  </termEntry>",
                xml_escape(&e.source_term),
                xml_escape(&e.target_term),
            ));
        }
        out.push_str("\n</tbx>\n");
        std::fs::write(path, out).map_err(|e| e.to_string())
    }
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Extract the `<term>` text from `<langSec xml:lang="lang">…</langSec>` inside
/// a termEntry block.
fn extract_lang_term(block: &str, lang: &str) -> String {
    let mut rest = block;
    while let Some(pos) = rest.find("<langSec") {
        let after = &rest[pos..];
        let Some(close) = after.find('>') else {
            return String::new();
        };
        let attrs = &after[..close];
        let body_start = close + 1;
        let sec_close = "</langSec>";
        let Some(body_end) = after[body_start..].find(sec_close) else {
            return String::new();
        };
        let body = &after[body_start..body_start + body_end];
        let lang_attr = format!("xml:lang=\"{lang}\"");
        if attrs.to_lowercase().contains(&lang_attr.to_lowercase()) {
            // First <term>…</term> inside the language section.
            if let Some(t0) = body.find("<term>") {
                let inner = &body[t0 + "<term>".len()..];
                if let Some(t1) = inner.find("</term>") {
                    return inner[..t1].trim().to_string();
                }
            }
            return String::new();
        }
        rest = &after[1..];
    }
    String::new()
}

/// Extract text from `<tag xml:lang="lang">…</tag>` inside a block.
#[allow(dead_code)]
fn extract_tag_text(block: &str, tag: &str, lang: &str) -> String {
    let mut rest = block;
    while let Some(pos) = rest.find(&format!("<{tag}")) {
        let after = &rest[pos..];
        let Some(close) = after.find('>') else {
            return String::new();
        };
        let attrs = &after[..close];
        let body_start = close + 1;
        let tag_close = format!("</{tag}>");
        let Some(body_end) = after[body_start..].find(&tag_close) else {
            return String::new();
        };
        let body = &after[body_start..body_start + body_end];
        let lang_attr = format!("xml:lang=\"{lang}\"");
        if attrs.to_lowercase().contains(&lang_attr.to_lowercase()) {
            return body.trim().to_string();
        }
        rest = &after[1..];
    }
    String::new()
}

// ── GlossaryManager ────────────────────────────────────────────────────────────

/// Manages global + per-project glossaries with merged term lookup.
pub struct GlossaryManager {
    pub global_glossary: Glossary,
    pub project_glossary: Option<Glossary>,
}

impl GlossaryManager {
    pub fn new(config_dir: &Path) -> Self {
        let global_path = config_dir.join("glossary.json");
        Self {
            global_glossary: Glossary::new(Some(global_path), "Global"),
            project_glossary: None,
        }
    }

    /// Return the per-project glossary for *source_file* (creates it if absent).
    pub fn load_project_glossary(&mut self, source_file: &Path) -> &Glossary {
        let proj_path = source_file.with_file_name(format!(
            "{}.glossary.json",
            source_file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
        self.project_glossary = Some(Glossary::new(
            Some(proj_path),
            &source_file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ));
        self.project_glossary.as_ref().unwrap()
    }

    pub fn clear_project_glossary(&mut self) {
        self.project_glossary = None;
    }

    /// Search both glossaries; project entries shadow global ones.
    pub fn find_terms_in_text(&self, text: &str) -> Vec<TermHit> {
        let mut project_sources: Vec<String> = Vec::new();
        let mut results: Vec<TermHit> = Vec::new();

        if let Some(project) = &self.project_glossary {
            for hit in project.find_terms_in_text(text) {
                if let Some(e) = project.get_entry(&hit.2) {
                    project_sources.push(e.source_term.to_lowercase());
                }
                results.push(hit);
            }
        }

        for hit in self.global_glossary.find_terms_in_text(text) {
            let shadowed = self
                .global_glossary
                .get_entry(&hit.2)
                .map(|e| project_sources.contains(&e.source_term.to_lowercase()))
                .unwrap_or(false);
            if !shadowed {
                results.push(hit);
            }
        }

        results.sort_by_key(|(s, _, _)| *s);
        results
    }

    /// Check prescribed translations: returns the offending entries whose
    /// target_term is absent from *translation* (only terms with a target).
    pub fn validate_translation(&self, source: &str, translation: &str) -> Vec<GlossaryEntry> {
        let hits = self.find_terms_in_text(source);
        let trans_lower = translation.to_lowercase();
        let mut seen: Vec<String> = Vec::new();
        let mut issues = Vec::new();

        for (_, _, id) in hits {
            let Some(entry) = self.entry_for_hit(&id) else {
                continue;
            };
            let key = entry.source_term.to_lowercase();
            if seen.contains(&key) || entry.target_term.is_empty() {
                continue;
            }
            seen.push(key);
            if !trans_lower.contains(&entry.target_term.to_lowercase()) {
                issues.push(entry.clone());
            }
        }
        issues
    }

    fn entry_for_hit(&self, id: &str) -> Option<&GlossaryEntry> {
        if let Some(p) = &self.project_glossary {
            if let Some(e) = p.get_entry(id) {
                return Some(e);
            }
        }
        self.global_glossary.get_entry(id)
    }

    /// Compact glossary lines for injection into the AI system prompt.
    /// Returns an empty string when no relevant terms are found.
    pub fn build_prompt_snippet(&self, source: &str) -> String {
        let hits = self.find_terms_in_text(source);
        if hits.is_empty() {
            return String::new();
        }
        let mut seen: Vec<(String, String)> = Vec::new();
        for (_, _, id) in hits {
            let Some(entry) = self.entry_for_hit(&id) else {
                continue;
            };
            if !seen.iter().any(|(s, _)| *s == entry.source_term) && !entry.target_term.is_empty() {
                seen.push((entry.source_term.clone(), entry.target_term.clone()));
            }
        }
        if seen.is_empty() {
            return String::new();
        }
        seen.iter()
            .map(|(src, tgt)| crate::trf!("  {src} → {tgt}", src = src, tgt = tgt))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// All entries tagged with their scope.
    pub fn all_entries(&self) -> Vec<(&'static str, &GlossaryEntry)> {
        let mut result: Vec<(&'static str, &GlossaryEntry)> = self
            .global_glossary
            .entries()
            .into_iter()
            .map(|e| ("global", e))
            .collect();
        if let Some(p) = &self.project_glossary {
            result.extend(p.entries().into_iter().map(|e| ("project", e)));
        }
        result
    }
}
