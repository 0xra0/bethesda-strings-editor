//! Port of `gui/session_manager.py` + the useful half of
//! `gui/crash_recovery.py`: named work sessions with persisted filter/search
//! state, plus a rolling autosave the app can offer back after a crash.
//!
//! A session stores *what the translator was looking at* (file, filter,
//! selection) and the translations made so far, keyed by string ID — so
//! reopening a session restores an in-progress translation without touching
//! the file on disk.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// One saved session.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkSession {
    pub name: String,
    /// The file the session was working on.
    pub file_path: String,
    pub filter_text: String,
    pub filter_untranslated_only: bool,
    /// Row index that was selected (None when nothing was).
    pub selected: Option<usize>,
    /// string id (hex) → translation, only for rows that differ from source.
    pub translations: BTreeMap<String, String>,
    /// Unix seconds when the session was last written.
    pub updated_at: u64,
}

impl WorkSession {
    pub fn new(name: &str, file_path: &str) -> Self {
        Self {
            name: name.to_string(),
            file_path: file_path.to_string(),
            updated_at: now_secs(),
            ..Default::default()
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Named sessions persisted as one JSON file.
pub struct SessionStore {
    path: PathBuf,
    sessions: Vec<WorkSession>,
}

impl SessionStore {
    pub fn new(config_dir: &Path) -> Self {
        let path = config_dir.join("sessions.json");
        let sessions = Self::read(&path);
        Self { path, sessions }
    }

    fn read(path: &Path) -> Vec<WorkSession> {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<WorkSession>>(&t).ok())
            .unwrap_or_default()
    }

    pub fn list(&self) -> &[WorkSession] {
        &self.sessions
    }

    /// Insert or replace by name.
    pub fn upsert(&mut self, session: WorkSession) -> std::io::Result<()> {
        let mut session = session;
        session.updated_at = now_secs();
        match self.sessions.iter_mut().find(|s| s.name == session.name) {
            Some(existing) => *existing = session,
            None => self.sessions.push(session),
        }
        self.sessions
            .sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        self.save()
    }

    pub fn remove(&mut self, name: &str) -> std::io::Result<()> {
        self.sessions.retain(|s| s.name != name);
        self.save()
    }

    pub fn get(&self, name: &str) -> Option<&WorkSession> {
        self.sessions.iter().find(|s| s.name == name)
    }

    fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = serde_json::to_string_pretty(&self.sessions)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&self.path, json)
    }
}

/// Rolling autosave: one slot, overwritten as work proceeds, offered back at
/// startup when the previous run ended unexpectedly.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Autosave {
    pub file_path: String,
    pub translations: BTreeMap<String, String>,
    pub saved_at: u64,
    /// Set to true on a clean exit, so a leftover `false` means "crashed".
    pub clean_exit: bool,
}

pub struct AutosaveStore {
    path: PathBuf,
}

impl AutosaveStore {
    pub fn new(config_dir: &Path) -> Self {
        Self {
            path: config_dir.join("autosave.json"),
        }
    }

    pub fn load(&self) -> Option<Autosave> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// True when the last run ended without marking a clean exit.
    pub fn previous_run_crashed(&self) -> bool {
        self.load().map(|a| !a.clean_exit).unwrap_or(false)
    }

    pub fn write(&self, mut data: Autosave) -> std::io::Result<()> {
        data.saved_at = now_secs();
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json = serde_json::to_string(&data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&self.path, json)
    }

    pub fn mark_clean_exit(&self) {
        if let Some(mut data) = self.load() {
            data.clean_exit = true;
            let _ = self.write(data);
        }
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
