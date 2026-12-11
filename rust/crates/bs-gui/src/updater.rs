//! Port of `gui/updater.py` — GitHub releases check + changelog parsing.
//!
//! Pure halves are unit-testable without network: `parse_version`,
//! `parse_releases`, `markdown_to_html`, `changelog_html`. The network halves
//! (`check_for_update`, `fetch_releases`) are plain `ureq` calls meant to run
//! on a background thread.

use serde_json::Value;

const GITHUB_API: &str =
    "https://api.github.com/repos/0xra0/bethesda-strings-editor/releases/latest";
const RELEASES_API: &str = "https://api.github.com/repos/0xra0/bethesda-strings-editor/releases";
pub const RELEASES_URL: &str = "https://github.com/0xra0/bethesda-strings-editor/releases";

/// `'v0.2.3'` → `(0, 2, 3)`. Non-numeric parts become 0.
pub fn parse_version(s: &str) -> Vec<u32> {
    s.trim()
        .strip_prefix('v')
        .unwrap_or(s.trim())
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

pub fn version_key(v: &[u32]) -> u128 {
    v.iter()
        .take(4)
        .fold(0u128, |acc, part| (acc << 16) | *part as u128)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Release {
    pub tag: String,
    pub name: String,
    /// `YYYY-MM-DD`
    pub date: String,
    pub body: String,
    pub url: String,
    pub prerelease: bool,
}

/// Turn the GitHub releases-list JSON into tidy dicts (newest first).
///
/// Drafts are skipped (no public changelog yet). Pure — testable with a
/// captured payload.
pub fn parse_releases(data: &[Value], limit: usize) -> Vec<Release> {
    let mut out = Vec::new();
    for rel in data {
        if !rel.is_object() || rel.get("draft").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let tag = rel
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let name = rel
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| tag.clone());
        out.push(Release {
            tag: tag.clone(),
            name,
            date: rel
                .get("published_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .take(10)
                .collect(),
            body: rel
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            url: rel
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or(RELEASES_URL)
                .to_string(),
            prerelease: rel
                .get("prerelease")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        });
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Inline markdown (links, bold, inline code) over HTML-escaped text.
pub fn markdown_inline(text: &str) -> String {
    let escaped = html_escape(text);
    // code first so its content is not further processed, then bold, then links
    let mut out = String::new();
    let mut rest = escaped.as_str();
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('`') {
            Some(end) => {
                out.push_str(&format!("<code>{}</code>", &after[..end]));
                rest = &after[end + 1..];
            }
            None => {
                out.push('`');
                rest = after;
                break;
            }
        }
    }
    out.push_str(rest);

    let mut with_bold = String::new();
    let mut rest = out.as_str();
    while let Some(start) = rest.find("**") {
        with_bold.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("**") {
            Some(end) => {
                with_bold.push_str(&format!("<b>{}</b>", &after[..end]));
                rest = &after[end + 2..];
            }
            None => {
                with_bold.push_str("**");
                rest = after;
                break;
            }
        }
    }
    with_bold.push_str(rest);

    // [text](url) — url has no spaces
    let mut with_links = String::new();
    let mut rest = with_bold.as_str();
    while let Some(open) = rest.find('[') {
        with_links.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close_bracket) = after_open.find(']') else {
            with_links.push('[');
            rest = after_open;
            continue;
        };
        let label = &after_open[..close_bracket];
        let after_bracket = &after_open[close_bracket + 1..];
        if let Some(stripped) = after_bracket.strip_prefix('(') {
            if let Some(close_paren) = stripped.find(')') {
                let url = &stripped[..close_paren];
                if !url.contains(' ') {
                    with_links.push_str(&format!("<a href=\"{url}\">{label}</a>"));
                    rest = &stripped[close_paren + 1..];
                    continue;
                }
            }
        }
        with_links.push('[');
        rest = after_open;
    }
    with_links.push_str(rest);
    with_links
}

/// Markdown release notes → simple HTML: paragraphs, `-` bullets, headings.
pub fn markdown_to_html(body: &str) -> String {
    let mut html = String::new();
    let mut in_list = false;
    let mut paragraph: Vec<&str> = Vec::new();

    let flush_list = |html: &mut String, in_list: &mut bool| {
        if *in_list {
            html.push_str("</ul>\n");
            *in_list = false;
        }
    };
    let flush_paragraph = |html: &mut String, paragraph: &mut Vec<&str>| {
        if !paragraph.is_empty() {
            html.push_str(&format!(
                "<p>{}</p>\n",
                markdown_inline(&paragraph.join(" "))
            ));
            paragraph.clear();
        }
    };

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush_list(&mut html, &mut in_list);
            flush_paragraph(&mut html, &mut paragraph);
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ").or(trimmed.strip_prefix("* ")) {
            flush_paragraph(&mut html, &mut paragraph);
            if !in_list {
                html.push_str("<ul>\n");
                in_list = true;
            }
            html.push_str(&format!("<li>{}</li>\n", markdown_inline(item)));
            continue;
        }
        if let Some((level, text)) = heading(trimmed) {
            flush_list(&mut html, &mut in_list);
            flush_paragraph(&mut html, &mut paragraph);
            html.push_str(&format!("<h{level}>{}</h{level}>\n", markdown_inline(text)));
            continue;
        }
        paragraph.push(trimmed);
    }
    flush_list(&mut html, &mut in_list);
    flush_paragraph(&mut html, &mut paragraph);
    html
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=4).contains(&hashes) && line[hashes..].starts_with(' ') {
        Some((hashes as u8, &line[hashes + 1..]))
    } else {
        None
    }
}

pub const MAX_BODY_LINES: usize = 24;

/// Truncate a changelog body: `Some(text, truncated)` after `MAX_BODY_LINES`.
pub fn truncate_body(body: &str) -> (String, bool) {
    let mut lines = 0usize;
    let mut kept = Vec::new();
    let mut truncated = false;
    for line in body.lines() {
        lines += 1;
        if lines > MAX_BODY_LINES {
            truncated = true;
            break;
        }
        kept.push(line);
    }
    (kept.join("\n"), truncated)
}

/// The welcome screen's "What's New" markup: each release as a titled block.
pub fn changelog_html(releases: &[Release], current_version: &str) -> String {
    let cur = if current_version.is_empty() {
        None
    } else {
        Some(version_key(&parse_version(current_version)))
    };
    let mut blocks = Vec::new();
    for rel in releases {
        let is_current = cur
            .map(|c| version_key(&parse_version(&rel.tag)) == c)
            .unwrap_or(false);
        let badge = if is_current { " (installed)" } else { "" };
        let pre = if rel.prerelease { " pre-release" } else { "" };
        let date = if rel.date.is_empty() {
            String::new()
        } else {
            format!(" · {}", rel.date)
        };
        blocks.push(format!(
            "<h2>{}{badge}{pre}{date}</h2>",
            html_escape(&rel.name)
        ));
        let (text, truncated) = truncate_body(&rel.body);
        let body = markdown_to_html(&text);
        blocks.push(if body.is_empty() {
            "<p><i>No release notes.</i></p>".to_string()
        } else {
            body
        });
        if truncated {
            blocks.push(format!(
                "<p><a href=\"{}\">… read the full notes →</a></p>",
                html_escape(&rel.url)
            ));
        }
    }
    blocks.join("\n")
}

#[derive(Debug)]
pub enum UpdateError {
    /// the repo has no releases endpoint (404) — treat as "no update"
    None,
    Network(String),
}

/// Latest release info: `(tag without v, changelog body, asset urls)`.
/// Latest release info: `(tag without v, changelog body, asset (name, url, size))`.
pub type LatestRelease = (String, String, Vec<(String, String, u64)>);

pub fn fetch_latest() -> Result<Option<LatestRelease>, UpdateError> {
    let response = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build()
        .get(GITHUB_API)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "bethesda-strings-editor")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => UpdateError::None,
            other => UpdateError::Network(other.to_string()),
        })?;
    let data: Value = response
        .into_json()
        .map_err(|e| UpdateError::Network(e.to_string()))?;
    let tag = data
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let changelog = data
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mut assets = Vec::new();
    if let Some(list) = data.get("assets").and_then(Value::as_array) {
        for asset in list {
            if let (Some(name), Some(url)) = (
                asset.get("name").and_then(Value::as_str),
                asset.get("browser_download_url").and_then(Value::as_str),
            ) {
                assets.push((
                    name.to_string(),
                    url.to_string(),
                    asset.get("size").and_then(Value::as_u64).unwrap_or(0),
                ));
            }
        }
    }
    Ok(Some((
        tag.trim_start_matches('v').to_string(),
        changelog,
        assets,
    )))
}

/// `Some(new_version)` when the latest release is newer than `current`.
pub fn check_for_update(current_version: &str) -> Result<Option<LatestRelease>, UpdateError> {
    let result = fetch_latest()?;
    Ok(match result {
        Some((tag, changelog, assets)) => {
            if version_key(&parse_version(&tag)) > version_key(&parse_version(current_version)) {
                Some((tag, changelog, assets))
            } else {
                None
            }
        }
        None => None,
    })
}

/// Fetch the recent releases list (for the What's New panel).
pub fn fetch_releases(limit: usize) -> Result<Vec<Release>, String> {
    let response = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build()
        .get(RELEASES_API)
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "bethesda-strings-editor")
        .call()
        .map_err(|e| e.to_string())?;
    let data: Value = response.into_json().map_err(|e| e.to_string())?;
    Ok(parse_releases(
        data.as_array().map(Vec::as_slice).unwrap_or(&[]),
        limit,
    ))
}

use std::time::Duration;
