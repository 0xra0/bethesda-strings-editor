//! Port of `gui/log_setup.py` — logging to both stdout and `translator.log` in
//! the working directory.
//!
//! The Python app uses the `logging` module everywhere; this port is a tiny
//! global logger with the same two outputs and the same event set (file
//! operations, batches, settings changes, errors). Timestamps are UTC in
//! ISO-8601 so lines can be correlated with the audit log.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::poison;

struct Logger {
    file: Option<std::fs::File>,
    path: PathBuf,
}

static LOGGER: Mutex<Option<Logger>> = Mutex::new(None);

/// Initialise logging to stdout and `<dir>/translator.log`. Called once at
/// startup; later calls are ignored, and a failure to open the file keeps
/// stdout-only logging (logging must never take the app down).
pub fn init(dir: &std::path::Path) {
    let mut guard = poison::lock(&LOGGER);
    if guard.is_some() {
        return; // first init wins; later calls must not open a second file
    }
    let path = dir.join("translator.log");
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok();
    *guard = Some(Logger { file, path });
}

/// Log one line: `LEVEL 2026-… message`. Never panics.
pub fn log(level: &str, message: &str) {
    let stamp = timestamp();
    let line = crate::trf!("{level} {stamp} {message}", level = level, stamp = stamp, message = message);
    {
        let stdout = std::io::stdout();
        let mut lock = stdout.lock();
        let _ = writeln!(lock, "{line}");
    }
    if let Some(logger) = poison::lock(&LOGGER).as_mut() {
        if let Some(file) = logger.file.as_mut() {
            let _ = writeln!(file, "{line}");
        }
    }
}

pub fn info(message: &str) {
    log("INFO", message);
}

pub fn error(message: &str) {
    log("ERROR", message);
}

fn timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // civil-from-days (Howard Hinnant's algorithm) — no chrono dependency
    let days = secs / 86_400;
    let secs_of_day = secs % 86_400;
    let (h, m, s) = (
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60,
    );
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mth <= 2 { y + 1 } else { y };
    format!("{y:04}-{mth:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

/// Where the log file lives (for the About/help text).
pub fn log_path() -> Option<PathBuf> {
    poison::lock(&LOGGER).as_ref().map(|l| l.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The logger is a process global; parallel tests would race for it.
    static LOCK: Mutex<()> = Mutex::new(());

    /// Test-only reset so each test installs its own logger regardless of the
    /// order cargo runs them in. The caller must already hold [`LOCK`].
    fn reset(dir: &std::path::Path) {
        *poison::lock(&LOGGER) = None;
        init(dir);
    }

    #[test]
    fn log_writes_to_the_file_and_never_panics() {
        let _guard = LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        reset(dir.path());
        info("app started");
        error("synthetic error for the test");
        let text = std::fs::read_to_string(dir.path().join("translator.log")).unwrap();
        assert!(text.contains("app started"));
        assert!(text.contains("ERROR"));
        assert!(text.contains("T"), "ISO timestamp: {text}");
    }

    #[test]
    fn double_init_keeps_the_first_file() {
        let _guard = LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        // reset() first: the module's tests run in parallel threads and this
        // one asserts on the GLOBAL logger's state — without it, whichever
        // test initialises the logger first leaves init() here a no-op and
        // dir/translator.log is never created (the flake this once was).
        reset(dir.path());
        init(other.path());
        info("second init ignored");
        assert!(dir.path().join("translator.log").exists());
        assert!(!other.path().join("translator.log").exists());
    }

    #[test]
    fn timestamp_shape() {
        let t = timestamp();
        // 2026-12-09T20:15:41Z
        assert_eq!(t.len(), 20);
        assert_eq!(&t[4..5], "-");
        assert_eq!(&t[10..11], "T");
        assert!(t.ends_with('Z'));
    }
}
