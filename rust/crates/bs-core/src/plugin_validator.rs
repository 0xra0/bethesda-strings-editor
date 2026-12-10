//! Port of the plugin validator from `bethesda_strings/esp_handler.py`
//! (`validate_plugin` / `patch_localized_flag`), with the checks derived from
//! xEdit (wbDefinitionsSF1 + wbImplementation).
//!
//! Scans an ESP/ESM for issues that cause NPC dialogue camera bugs:
//! missing Localized flag, stray DIAL/SCEN/INFO records, ONAM overrides, and
//! master-dependency problems.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

pub const SEVERITY_ERROR: &str = "error";
pub const SEVERITY_WARNING: &str = "warning";
pub const SEVERITY_INFO: &str = "info";

const FLAG_COMPRESSED: u32 = 0x0004_0000;
const FLAG_LOCALIZED: u32 = 0x0000_0080;

/// Records that override scene/camera/dialogue staging — dangerous in a
/// localization plugin.
const DANGEROUS_RECORD_SIGS: &[&str] = &["DIAL", "SCEN", "INFO"];

#[derive(Debug, Clone, Serialize)]
pub struct ValidationIssue {
    pub severity: String,
    pub code: String,
    pub message: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct PluginValidationResult {
    pub plugin_name: String,
    pub is_localized: bool,
    pub is_compressed: bool,
    pub masters: Vec<String>,
    pub record_counts: BTreeMap<String, usize>,
    pub onam_count: usize,
    pub issues: Vec<ValidationIssue>,
}

impl PluginValidationResult {
    pub fn has_errors(&self) -> bool {
        self.issues.iter().any(|i| i.severity == SEVERITY_ERROR)
    }
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        SEVERITY_ERROR => 0,
        SEVERITY_WARNING => 1,
        _ => 2,
    }
}

/// Scan an ESP/ESM file and return a `PluginValidationResult`.
pub fn validate_plugin(path: &Path) -> Result<PluginValidationResult, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    validate_plugin_bytes(&data, &path.file_name().unwrap_or_default().to_string_lossy())
}

/// Like [`validate_plugin`] but on in-memory bytes (for tests and previews).
pub fn validate_plugin_bytes(data: &[u8], name: &str) -> Result<PluginValidationResult, String> {
    let size = data.len();
    if size < 24 || &data[0..4] != b"TES4" {
        return Err("Not a valid ESP/ESM file (missing TES4 header)".into());
    }

    let tes4_data_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let tes4_flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let is_localized = tes4_flags & FLAG_LOCALIZED != 0;
    let is_compressed = tes4_flags & FLAG_COMPRESSED != 0;

    // ── TES4 subfields: MAST (masters) and ONAM (overridden forms) ──
    let mut masters: Vec<String> = Vec::new();
    let mut onam_count = 0usize;
    let mut sub_pos = 24usize;
    let sub_end = 24 + tes4_data_size;
    while sub_pos + 6 <= sub_end.min(size) {
        let fsig = &data[sub_pos..sub_pos + 4];
        let fsize = u16::from_le_bytes([data[sub_pos + 4], data[sub_pos + 5]]) as usize;
        let fstart = sub_pos + 6;
        if fstart + fsize > size {
            break;
        }
        let fdata = &data[fstart..fstart + fsize];
        sub_pos += 6 + fsize;
        match fsig {
            b"MAST" => masters.push(
                String::from_utf8_lossy(trim_nul(fdata)).to_string(),
            ),
            b"ONAM" => onam_count = fdata.len() / 4,
            _ => {}
        }
    }

    // ── Top-level record signatures (GRUP-aware) ──
    let mut record_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut pos = 24 + tes4_data_size;
    let mut grup_stack: Vec<usize> = Vec::new();
    while pos < size {
        while let Some(&end) = grup_stack.last() {
            if pos >= end {
                grup_stack.pop();
            } else {
                break;
            }
        }
        if pos + 8 > size {
            break;
        }
        let sig = &data[pos..pos + 4];
        let dsize = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
            as usize;
        if sig == b"GRUP" {
            if pos + 24 > size {
                break;
            }
            grup_stack.push(pos + dsize);
            pos += 24;
        } else {
            let sig_str = String::from_utf8_lossy(sig).to_string();
            *record_counts.entry(sig_str).or_insert(0) += 1;
            pos += 24 + dsize;
        }
    }

    // ── Issues ──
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
    for sig in DANGEROUS_RECORD_SIGS {
        let count = record_counts.get(*sig).copied().unwrap_or(0);
        if count == 0 {
            continue;
        }
        let (label, content) = match *sig {
            "DIAL" => ("Dialog Topic", "scene staging references and camera presets"),
            "SCEN" => ("Scene", "actor positions, camera angles, and event timings"),
            "INFO" => ("Dialog Response", "per-line staging, camera, and condition data"),
            _ => unreachable!(),
        };
        issues.push(ValidationIssue {
            severity: SEVERITY_ERROR.into(),
            code: format!("OVERRIDE_{sig}"),
            message: format!("Plugin contains {count} {sig} ({label}) record(s)"),
            detail: format!(
                "{sig} records hold {content}. Overriding them without the full \
                 original data causes the conversation camera to enter the NPC. \
                 A localization plugin should only ship companion .strings files — \
                 remove all {sig} records from this plugin."
            ),
        });
    }

    // 3. ONAM overrides
    if onam_count > 0 {
        issues.push(ValidationIssue {
            severity: SEVERITY_WARNING.into(),
            code: "ONAM_OVERRIDES".into(),
            message: format!(
                "TES4 ONAM field lists {onam_count} explicitly overridden form(s)"
            ),
            detail: (
                "ONAM registers forms whose master-file versions this plugin \
                 overrides. xEdit (wbDefinitionsSF1) recognises DIAL, INFO and \
                 SCEN as valid ONAM candidates — their presence here usually \
                 means those records exist in the plugin body as well. Verify \
                 with the DIAL/SCEN/INFO checks above."
            )
                .into(),
        });
    }

    // 4. Master-file report
    if masters.is_empty() {
        issues.push(ValidationIssue {
            severity: SEVERITY_WARNING.into(),
            code: "NO_MASTERS".into(),
            message: "Plugin declares no master files".into(),
            detail: (
                "A Starfield localization plugin must list Starfield.esm (and any \
                 other relevant DLC masters) so that overridden FormIDs resolve \
                 correctly."
            )
                .into(),
        });
    } else {
        issues.push(ValidationIssue {
            severity: SEVERITY_INFO.into(),
            code: "MASTERS".into(),
            message: format!("Plugin declares {} master file(s)", masters.len()),
            detail: masters.join("\n"),
        });
    }

    // 5. Starfield.esm master check
    let has_starfield = masters.iter().any(|m| m.eq_ignore_ascii_case("starfield.esm"));
    if !masters.is_empty() && !has_starfield {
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

    issues.sort_by(|a, b| {
        severity_rank(&a.severity)
            .cmp(&severity_rank(&b.severity))
            .then_with(|| a.code.cmp(&b.code))
    });

    Ok(PluginValidationResult {
        plugin_name: name.to_string(),
        is_localized,
        is_compressed,
        masters,
        record_counts,
        onam_count,
        issues,
    })
}

/// Set the Localized flag (bit 7 / 0x080) in the TES4 header of `path`.
///
/// A backup is written to `<path>.bak` before any modification; returns the
/// backup path. Errors on a non-plugin or when the flag is already set.
pub fn patch_localized_flag(path: &Path) -> Result<std::path::PathBuf, String> {
    let mut data = std::fs::read(path).map_err(|e| e.to_string())?;
    if data.len() < 12 || &data[0..4] != b"TES4" {
        return Err("Not a valid ESP/ESM file (missing TES4 header)".into());
    }
    let flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    if flags & FLAG_LOCALIZED != 0 {
        return Err("Localized flag is already set — no change needed".into());
    }
    let backup = path.with_extension("bak");
    std::fs::write(&backup, &data).map_err(|e| e.to_string())?;
    let new_flags = flags | FLAG_LOCALIZED;
    data[8..12].copy_from_slice(&new_flags.to_le_bytes());
    std::fs::write(path, &data).map_err(|e| e.to_string())?;
    Ok(backup)
}

fn trim_nul(data: &[u8]) -> &[u8] {
    match data.iter().rposition(|&b| b != 0) {
        Some(last) => &data[..=last],
        None => &[],
    }
}
