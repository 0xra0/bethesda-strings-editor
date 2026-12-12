//! Port of `gui/nexusmods_client.py` — NexusMods REST v1 + GraphQL v2 search,
//! mod-file listing (with OLD_VERSION/ARCHIVED filtering), and download links.
//!
//! The response **shaping** is pure and unit-tested; the HTTP calls are thin
//! wrappers so a network failure never changes the parsing rules.

use serde::{Deserialize, Serialize};
use std::path::Path;

const GRAPHQL_URL: &str = "https://api.nexusmods.com/v2/graphql";
const API_BASE: &str = "https://api.nexusmods.com/v1";
const UA: &str = "bethesda-strings-editor";
const TIMEOUT_SECS: u64 = 20;

/// Localisation files the editor opens directly.
pub const STRINGS_EXTS: &[&str] = &[".strings", ".dlstrings", ".ilstrings"];
/// Plugin files the editor opens directly.
pub const PLUGIN_EXTS: &[&str] = &[".esp", ".esm", ".esl"];
/// Archives that may contain strings or plugin files.
pub const CONTAINER_EXTS: &[&str] = &[".ba2", ".zip", ".7z", ".rar"];

/// File categories that must never be offered for download.
const HIDE_CATEGORY_IDS: &[i64] = &[4, 7];
const HIDE_CATEGORY_NAMES: &[&str] = &["OLD_VERSION", "ARCHIVED"];

/// A search hit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NexusSearchResult {
    pub mod_id: i64,
    pub name: String,
    pub author: String,
    pub summary: String,
    pub game_id: i64,
    pub category: String,
    pub downloads: i64,
    pub endorsements: i64,
    /// unix timestamp
    pub updated_ts: i64,
    pub picture_url: String,
}

/// One downloadable file of a mod.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NexusModFile {
    pub file_id: i64,
    pub name: String,
    pub file_name: String,
    pub version: String,
    pub size_kb: i64,
    pub category: String,
    pub description: String,
    pub uploaded_ts: i64,
}

fn extension_of(file_name: &str) -> String {
    Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default()
}

impl NexusModFile {
    pub fn is_strings(&self) -> bool {
        STRINGS_EXTS.contains(&extension_of(&self.file_name).as_str())
    }

    pub fn is_plugin(&self) -> bool {
        PLUGIN_EXTS.contains(&extension_of(&self.file_name).as_str())
    }

    pub fn is_container(&self) -> bool {
        CONTAINER_EXTS.contains(&extension_of(&self.file_name).as_str())
    }

    /// Heuristic: does this file look like a translation/localisation?
    pub fn likely_translation(&self) -> bool {
        let low = format!("{}{}{}", self.file_name, self.name, self.description).to_lowercase();
        [
            "translat",
            "strings",
            "locali",
            ".strings",
            ".dlstrings",
            ".ilstrings",
        ]
        .iter()
        .any(|k| low.contains(k))
    }
}

#[derive(Debug)]
pub struct NexusModsError(pub String);

impl std::fmt::Display for NexusModsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for NexusModsError {}

/// Build the GraphQL search document for a game domain and query.
///
/// `nameStemmed: MATCHES` is a stemmed full-text match, which is what makes a
/// multi-word query work at all.
pub fn build_graphql_search(game_domain: &str, query: &str) -> String {
    let safe = query.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r#"{{
  mods(
    filter: {{
      gameDomainName: [{{ value: "{game_domain}", op: EQUALS }}]
      nameStemmed: [{{ value: "{safe}", op: MATCHES }}]
    }}
    sort: [{{ endorsements: {{ direction: DESC }} }}]
    count: 30
  ) {{
    nodes {{
      modId gameId name summary author
      downloads endorsements updatedAt thumbnailUrl
    }}
  }}
}}"#
    )
}

/// Parse the GraphQL search response.
pub fn parse_graphql_search(
    body: &serde_json::Value,
    fallback_game_id: i64,
) -> Result<Vec<NexusSearchResult>, NexusModsError> {
    if let Some(errors) = body.get("errors") {
        if let Some(arr) = errors.as_array() {
            let messages: Vec<String> = arr
                .iter()
                .map(|e| {
                    e.get("message")
                        .and_then(|m| m.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect();
            return Err(NexusModsError(format!(
                "GraphQL error: {}",
                messages.join("; ")
            )));
        }
    }
    let nodes = body
        .get("data")
        .and_then(|d| d.get("mods"))
        .and_then(|m| m.get("nodes"))
        .and_then(|n| n.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(nodes
        .iter()
        .map(|item| NexusSearchResult {
            mod_id: int_field(item, "modId"),
            name: str_field(item, "name"),
            author: str_field(item, "author"),
            summary: str_field(item, "summary"),
            game_id: {
                let id = int_field(item, "gameId");
                if id == 0 {
                    fallback_game_id
                } else {
                    id
                }
            },
            category: String::new(),
            downloads: int_field(item, "downloads"),
            endorsements: int_field(item, "endorsements"),
            updated_ts: parse_iso_timestamp(&str_field(item, "updatedAt")),
            picture_url: str_field(item, "thumbnailUrl"),
        })
        .collect())
}

/// Parse the legacy Elasticsearch search response.
pub fn parse_search_response(
    body: &serde_json::Value,
    fallback_game_id: i64,
) -> Vec<NexusSearchResult> {
    let results = body
        .get("results")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();
    results
        .iter()
        .map(|item| NexusSearchResult {
            mod_id: int_field(item, "mod_id"),
            name: str_field(item, "name"),
            author: str_field(item, "username"),
            summary: str_field(item, "description"),
            game_id: {
                let id = int_field(item, "game_id");
                if id == 0 {
                    fallback_game_id
                } else {
                    id
                }
            },
            category: str_field(item, "category_name"),
            downloads: int_field(item, "downloads"),
            endorsements: int_field(item, "endorsements"),
            updated_ts: int_field(item, "updated_at"),
            picture_url: str_field(item, "thumbnail_url"),
        })
        .collect()
}

/// Parse a mod's file list, hiding OLD_VERSION/ARCHIVED entries.
///
/// Sorting puts likely translation files first, then newest upload first, so the
/// thing a translator wants is at the top of the list.
pub fn parse_mod_files(body: &serde_json::Value) -> Vec<NexusModFile> {
    let files = body
        .get("files")
        .and_then(|f| f.as_array())
        .cloned()
        .unwrap_or_default();

    let mut out: Vec<NexusModFile> = files
        .iter()
        .filter(|f| {
            let cat_name = str_field(f, "category_name")
                .to_uppercase()
                .replace(' ', "_");
            let cat_id = int_field(f, "category_id");
            !HIDE_CATEGORY_NAMES.contains(&cat_name.as_str())
                && !HIDE_CATEGORY_IDS.contains(&cat_id)
        })
        .map(|f| NexusModFile {
            file_id: int_field(f, "file_id"),
            name: str_field(f, "name"),
            file_name: str_field(f, "file_name"),
            version: str_field(f, "version"),
            size_kb: int_field(f, "size_kb"),
            category: str_field(f, "category_name"),
            description: str_field(f, "description"),
            uploaded_ts: int_field(f, "uploaded_timestamp"),
        })
        .collect();

    out.sort_by(|a, b| {
        // likely_translation first (false sorts after true), then newest first.
        a.likely_translation()
            .cmp(&b.likely_translation())
            .reverse()
            .then(b.uploaded_ts.cmp(&a.uploaded_ts))
    });
    out
}

/// Public mod page URL for a game domain + mod id.
pub fn mod_page_url(game_domain: &str, mod_id: i64) -> String {
    format!("https://www.nexusmods.com/{game_domain}/mods/{mod_id}")
}

fn str_field(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn int_field(value: &serde_json::Value, key: &str) -> i64 {
    match value.get(key) {
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(serde_json::Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

/// Parse an ISO-8601 timestamp (`2026-01-31T12:00:00Z`) to unix seconds.
pub fn parse_iso_timestamp(text: &str) -> i64 {
    if text.len() < 19 {
        return 0;
    }
    let parse =
        |range: std::ops::Range<usize>| -> Option<i64> { text.get(range)?.parse::<i64>().ok() };
    let (Some(year), Some(month), Some(day)) = (parse(0..4), parse(5..7), parse(8..10)) else {
        return 0;
    };
    let (Some(hour), Some(minute), Some(second)) = (parse(11..13), parse(14..16), parse(17..19))
    else {
        return 0;
    };
    days_from_civil(year, month as u32, day as u32) * 86_400 + hour * 3600 + minute * 60 + second
}

/// Howard Hinnant's days-from-civil.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

// ── Client ────────────────────────────────────────────────────────────────────

pub struct NexusClient {
    api_key: String,
    agent: ureq::Agent,
}

impl NexusClient {
    pub fn new(api_key: &str) -> Result<Self, NexusModsError> {
        if api_key.is_empty() {
            return Err(NexusModsError(
                "NexusMods API key is not configured.".into(),
            ));
        }
        Ok(Self {
            api_key: api_key.to_string(),
            agent: ureq::AgentBuilder::new()
                .timeout(std::time::Duration::from_secs(TIMEOUT_SECS))
                .user_agent(UA)
                .build(),
        })
    }

    /// Search a game's mods. Prefers the GraphQL API (same host as every other
    /// call, so a DNS problem with `search.nexusmods.com` can't affect it).
    pub fn search(
        &self,
        query: &str,
        game_id: i64,
        game_domain: &str,
    ) -> Result<Vec<NexusSearchResult>, NexusModsError> {
        if !game_domain.is_empty() {
            let gql = build_graphql_search(game_domain, query);
            let response = self
                .agent
                .post(GRAPHQL_URL)
                .set("apikey", &self.api_key)
                .set("Accept", "application/json")
                .send_json(serde_json::json!({ "query": gql }));
            match response {
                Ok(resp) => {
                    let body: serde_json::Value = resp
                        .into_json()
                        .map_err(|e| NexusModsError(format!("GraphQL decode failed: {e}")))?;
                    return parse_graphql_search(&body, game_id);
                }
                Err(e) => {
                    // Fall through to the legacy endpoint, exactly like Python.
                    eprintln!("GraphQL search failed ({e}); falling back");
                }
            }
        }

        let response = self
            .agent
            .get("https://search.nexusmods.com/mods")
            .query("terms", query)
            .query("game_id", &game_id.to_string())
            .query("blocked_tags", "")
            .query("blocked_authors", "")
            .query("include_adult", "0")
            .set("apikey", &self.api_key)
            .set("Accept", "application/json")
            .call()
            .map_err(|e| NexusModsError(crate::trf!("Search request failed: {e}", e = e)))?;
        let body: serde_json::Value = response
            .into_json()
            .map_err(|e| NexusModsError(crate::trf!("Search decode failed: {e}", e = e)))?;
        Ok(parse_search_response(&body, game_id))
    }

    /// Full mod info (raw JSON).
    pub fn get_mod(
        &self,
        game_domain: &str,
        mod_id: i64,
    ) -> Result<serde_json::Value, NexusModsError> {
        let url = format!("{API_BASE}/games/{game_domain}/mods/{mod_id}.json");
        self.get_json(&url)
    }

    /// A mod's downloadable files, newest likely-translation first.
    pub fn mod_files(
        &self,
        game_domain: &str,
        mod_id: i64,
    ) -> Result<Vec<NexusModFile>, NexusModsError> {
        let url = format!("{API_BASE}/games/{game_domain}/mods/{mod_id}/files.json");
        let body = self.get_json(&url)?;
        Ok(parse_mod_files(&body))
    }

    /// The numeric game id for a domain (the REST API wants one in some calls).
    pub fn game_numeric_id(&self, game_domain: &str) -> Result<i64, NexusModsError> {
        let url = format!("{API_BASE}/games/{game_domain}.json");
        let body = self.get_json(&url)?;
        Ok(int_field(&body, "id"))
    }

    /// Download link for a file. Premium accounts get a direct CDN URL; free
    /// accounts need the browser-cookie flow, which this port reports rather
    /// than guessing at.
    pub fn download_url(
        &self,
        game_domain: &str,
        mod_id: i64,
        file_id: i64,
    ) -> Result<String, NexusModsError> {
        let url = format!(
            "{API_BASE}/games/{game_domain}/mods/{mod_id}/files/{file_id}/download_link.json"
        );
        let body = self.get_json(&url)?;
        body.as_array()
            .and_then(|arr| arr.first())
            .and_then(|first| first.get("URI").or_else(|| first.get("uri")))
            .and_then(|u| u.as_str())
            .map(str::to_string)
            .ok_or_else(|| {
                NexusModsError(
                    "No download link returned. Free accounts need a browser session; \
                     sign in with NexusMods SSO, or use a premium API key."
                        .into(),
                )
            })
    }

    fn get_json(&self, url: &str) -> Result<serde_json::Value, NexusModsError> {
        self.agent
            .get(url)
            .set("apikey", &self.api_key)
            .set("Accept", "application/json")
            .call()
            .map_err(|e| NexusModsError(crate::trf!("Request failed: {e}", e = e)))?
            .into_json()
            .map_err(|e| NexusModsError(crate::trf!("Decode failed: {e}", e = e)))
    }
}
