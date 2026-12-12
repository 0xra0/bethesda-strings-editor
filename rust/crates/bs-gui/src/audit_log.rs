//! Port of `gui/audit_log.py` — append-only JSON-lines security log.
//!
//! Records security-relevant events (file operations, translation batches,
//! settings changes) and **never** the text being translated: only metadata such
//! as the path, the entry count and the model name.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::poison;

/// Rotate at 5 MB.
const MAX_BYTES: u64 = 5 * 1024 * 1024;

/// Thread-safe, append-only JSON-lines log.
pub struct AuditLog {
    path: Mutex<Option<PathBuf>>,
    enabled: Mutex<bool>,
}

impl Default for AuditLog {
    fn default() -> Self {
        Self {
            path: Mutex::new(None),
            enabled: Mutex::new(true),
        }
    }
}

fn now_iso8601() -> String {
    // Seconds since the epoch → ISO-8601 UTC without pulling in chrono.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}+00:00")
}

/// Howard Hinnant's civil-from-days algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

impl AuditLog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Point the log at a file and enable/disable it.
    pub fn configure(&self, path: Option<PathBuf>, enabled: bool) {
        *poison::lock(&self.path) = path;
        *poison::lock(&self.enabled) = enabled;
    }

    /// Append one event. Failures are swallowed: auditing must never break a
    /// translation.
    fn write(&self, event: &str, mut fields: serde_json::Map<String, serde_json::Value>) {
        if !*poison::lock(&self.enabled) {
            return;
        }
        let Some(path) = poison::lock(&self.path).clone() else {
            return;
        };

        fields.insert("ts".into(), serde_json::Value::String(now_iso8601()));
        fields.insert("pid".into(), serde_json::Value::from(std::process::id()));
        fields.insert("event".into(), serde_json::Value::String(event.into()));
        let mut record = serde_json::Map::new();
        // Deterministic key order: ts, pid, event, then the payload.
        for key in ["ts", "pid", "event"] {
            if let Some(v) = fields.remove(key) {
                record.insert(key.to_string(), v);
            }
        }
        for (k, v) in fields {
            record.insert(k, v);
        }

        let Ok(line) = serde_json::to_string(&serde_json::Value::Object(record)) else {
            return;
        };

        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Rotate before appending.
        if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) >= MAX_BYTES {
            let rotated = path.with_extension("1.jsonl");
            let _ = std::fs::rename(&path, rotated);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{line}");
        }
    }

    // ── Event helpers ──────────────────────────────────────────────────────

    pub fn app_start(&self, version: &str) {
        let mut f = serde_json::Map::new();
        f.insert("version".into(), serde_json::Value::String(version.into()));
        self.write("APP_START", f);
    }

    pub fn app_close(&self) {
        self.write("APP_CLOSE", serde_json::Map::new());
    }

    pub fn file_opened(&self, path: &Path, fmt: &str, string_count: usize) {
        let mut f = serde_json::Map::new();
        f.insert(
            "path".into(),
            serde_json::Value::String(path.display().to_string()),
        );
        f.insert("format".into(), serde_json::Value::String(fmt.into()));
        f.insert("strings".into(), serde_json::Value::from(string_count));
        self.write("FILE_OPEN", f);
    }

    pub fn file_saved(&self, path: &Path, fmt: &str, string_count: usize) {
        let mut f = serde_json::Map::new();
        f.insert(
            "path".into(),
            serde_json::Value::String(path.display().to_string()),
        );
        f.insert("format".into(), serde_json::Value::String(fmt.into()));
        f.insert("strings".into(), serde_json::Value::from(string_count));
        self.write("FILE_SAVE", f);
    }

    pub fn translation_start(
        &self,
        model: &str,
        count: usize,
        source_lang: &str,
        target_lang: &str,
    ) {
        let mut f = serde_json::Map::new();
        f.insert("model".into(), serde_json::Value::String(model.into()));
        f.insert("count".into(), serde_json::Value::from(count));
        f.insert(
            "source".into(),
            serde_json::Value::String(source_lang.into()),
        );
        f.insert(
            "target".into(),
            serde_json::Value::String(target_lang.into()),
        );
        self.write("TRANSLATION_START", f);
    }

    pub fn translation_complete(&self, total: usize, translated: usize, errors: usize) {
        let mut f = serde_json::Map::new();
        f.insert("total".into(), serde_json::Value::from(total));
        f.insert("translated".into(), serde_json::Value::from(translated));
        f.insert("errors".into(), serde_json::Value::from(errors));
        self.write("TRANSLATION_COMPLETE", f);
    }

    /// Log which settings keys changed — key names only, never values.
    pub fn settings_changed(&self, keys: &[String]) {
        let mut f = serde_json::Map::new();
        f.insert(
            "keys".into(),
            serde_json::Value::Array(
                keys.iter()
                    .map(|k| serde_json::Value::String(k.clone()))
                    .collect(),
            ),
        );
        self.write("SETTINGS_CHANGE", f);
    }

    pub fn cache_cleared(&self, entries_removed: usize) {
        let mut f = serde_json::Map::new();
        f.insert("removed".into(), serde_json::Value::from(entries_removed));
        self.write("CACHE_CLEAR", f);
    }

    pub fn export_performed(&self, fmt: &str, path: &Path) {
        let mut f = serde_json::Map::new();
        f.insert("format".into(), serde_json::Value::String(fmt.into()));
        f.insert(
            "path".into(),
            serde_json::Value::String(path.display().to_string()),
        );
        self.write("EXPORT", f);
    }

    pub fn security_event(&self, description: &str) {
        let mut f = serde_json::Map::new();
        f.insert(
            "description".into(),
            serde_json::Value::String(description.into()),
        );
        self.write("SECURITY", f);
    }
}
