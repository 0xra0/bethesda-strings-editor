//! Port of `bethesda_strings/character_profiles.py` — character persona
//! profiles that adapt the AI's register per string.
//!
//! Two persistence layers, exactly as the Python app:
//! * profiles → `<config>/character_profiles.json` (built-ins are embedded and
//!   survive user resets; their addendum stays editable);
//! * assignments → `<config>/profile_assignments/<hash>.json`, a per-file map of
//!   string ID → profile id, so game files are never modified.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One persona configuration that customises the AI system prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterProfile {
    pub profile_id: String,
    pub name: String,
    pub description: String,
    pub color: String,
    /// `None` = inherit the worker default.
    pub temperature: Option<f32>,
    pub system_addendum: String,
    /// "casual" | "neutral" | "formal"
    pub formality: String,
    pub allow_contractions: bool,
    pub custom_instructions: Vec<String>,
    pub is_builtin: bool,
}

impl Default for CharacterProfile {
    fn default() -> Self {
        Self {
            profile_id: String::new(),
            name: "New Profile".into(),
            description: String::new(),
            color: "#808080".into(),
            temperature: None,
            system_addendum: String::new(),
            formality: "neutral".into(),
            allow_contractions: true,
            custom_instructions: Vec::new(),
            is_builtin: false,
        }
    }
}

impl CharacterProfile {
    /// Build a system_addendum from the structured fields (the editor's
    /// "Regenerate" button uses exactly this).
    pub fn generate_addendum(&self) -> String {
        let register = match self.formality.as_str() {
            "casual" => "casual, informal",
            "formal" => "formal, professional",
            other => other,
        };
        let contractions = if self.allow_contractions {
            "Contractions are natural and expected."
        } else {
            "Avoid contractions — use full forms."
        };
        let mut lines = vec![
            crate::trf!("Character: {arg0} ({register} register)", arg0 = self.name, register = register),
            contractions.to_string(),
        ];
        lines.extend(self.custom_instructions.iter().cloned());
        lines.join("\n")
    }

    /// The directive injected into the system prompt. Empty when the profile
    /// has nothing to say, so an empty profile never adds a stray header.
    pub fn prompt_directive(&self) -> String {
        self.system_addendum.trim().to_string()
    }
}

#[allow(clippy::too_many_arguments)] // mirrors the Python signature
fn builtin(
    pid: &str,
    name: &str,
    description: &str,
    color: &str,
    temperature: Option<f32>,
    formality: &str,
    allow_contractions: bool,
    addendum: &str,
) -> CharacterProfile {
    CharacterProfile {
        profile_id: pid.into(),
        name: name.into(),
        description: description.into(),
        color: color.into(),
        temperature,
        system_addendum: addendum.into(),
        formality: formality.into(),
        allow_contractions,
        custom_instructions: Vec::new(),
        is_builtin: true,
    }
}

/// The seven built-in personas, verbatim from the Python module.
pub fn builtin_profiles() -> Vec<CharacterProfile> {
    vec![
        builtin(
            "builtin-freestar-ranger",
            "Freestar Ranger",
            "Casual frontier/western-sci-fi tone",
            "#E07820",
            Some(0.25),
            "casual",
            true,
            "Character: Freestar Ranger (casual frontier, western-sci-fi register)\n\
             Use informal, down-to-earth language. Contractions are natural (I'm, we'll, can't). \
             Short, punchy sentences. Avoid bureaucratic or overly formal vocabulary. \
             Dry wit and plain-spoken directness fit this character.",
        ),
        builtin(
            "builtin-sysdef-officer",
            "SysDef Officer",
            "Formal military / law enforcement register",
            "#2060C0",
            Some(0.07),
            "formal",
            false,
            "Character: SysDef Officer (formal military register)\n\
             Use precise, professional military-style language. No contractions. \
             Complete sentences. Maintain rank-appropriate formality. \
             Prefer official terminology over colloquialisms. \
             Project authority and discipline in every line.",
        ),
        builtin(
            "builtin-crimson-fleet",
            "Crimson Fleet Pirate",
            "Rough, threatening, crude register",
            "#C02020",
            Some(0.30),
            "casual",
            true,
            "Character: Crimson Fleet pirate (rough, threatening register)\n\
             Use crude, direct, intimidating language. Short aggressive sentences. \
             Threats and menace are appropriate to the character. \
             Contractions and rough grammar are fine. \
             Avoid anything polished or overly formal.",
        ),
        builtin(
            "builtin-house-varuun",
            "House Va'ruun Zealot",
            "Formal religious / fanatical register",
            "#7030A0",
            Some(0.15),
            "formal",
            false,
            "Character: House Va'ruun zealot (formal religious register)\n\
             Use reverent, poetic, and formal language. \
             References to the Great Serpent and faith are tone-appropriate. \
             Elaborate sentence structures are welcome. No colloquialisms. \
             Convey fanatical devotion and cosmic awe through word choice.",
        ),
        builtin(
            "builtin-uc-civilian",
            "UC Civilian",
            "Neutral contemporary speech",
            "#208060",
            Some(0.15),
            "neutral",
            true,
            "Character: United Colonies civilian (neutral, contemporary register)\n\
             Standard modern speech — neither stiff nor overly casual. \
             Natural contractions are fine. Everyday vocabulary. \
             City-dweller, urban tone rather than frontier.",
        ),
        builtin(
            "builtin-robot",
            "Robot / Automaton",
            "Technical, systematic, no contractions",
            "#606060",
            Some(0.05),
            "formal",
            false,
            "Character: Robot or automated system (technical, precise register)\n\
             No contractions. Precise, systematic language. \
             Avoid metaphor and ambiguity. Technical vocabulary is appropriate. \
             Machine-like clarity and logical sentence structure.",
        ),
        builtin(
            "builtin-narrator",
            "Narrator / Item Text",
            "Neutral descriptive text for items, logs, and narration",
            "#505050",
            None,
            "neutral",
            false,
            "Register: Narration or item description (neutral, literary)\n\
             Clear, professional descriptive language. \
             Third person preferred where appropriate. \
             Well-constructed sentences. Balanced formality.",
        ),
    ]
}

#[derive(Serialize, Deserialize, Default)]
struct ProfileFile {
    #[serde(default)]
    profiles: Vec<CharacterProfile>,
}

/// Loads, persists, and provides access to [`CharacterProfile`]s.
pub struct ProfileManager {
    dir: PathBuf,
    profiles: Vec<CharacterProfile>,
}

impl Default for ProfileManager {
    fn default() -> Self {
        Self::new(&crate::settings::config_dir())
    }
}

impl ProfileManager {
    pub fn new(config_dir: &Path) -> Self {
        let mut this = Self {
            dir: config_dir.to_path_buf(),
            profiles: builtin_profiles(),
        };
        this.load();
        this
    }

    fn path(&self) -> PathBuf {
        self.dir.join("character_profiles.json")
    }

    fn load(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.path()) else {
            return;
        };
        let Ok(saved) = serde_json::from_str::<ProfileFile>(&text) else {
            return;
        };
        for raw in saved.profiles {
            if raw.profile_id.is_empty() {
                continue;
            }
            // Saved entries override the built-in of the same id (their edited
            // addendum persists); unknown ids are user-created profiles.
            match self
                .profiles
                .iter_mut()
                .find(|p| p.profile_id == raw.profile_id)
            {
                Some(slot) => *slot = raw,
                None => self.profiles.push(raw),
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let data = ProfileFile {
            profiles: self.profiles.clone(),
        };
        let json = serde_json::to_string_pretty(&data).unwrap_or_default();
        std::fs::write(self.path(), json)
    }

    /// Built-ins first (definition order), then user profiles alphabetically.
    pub fn all(&self) -> Vec<&CharacterProfile> {
        let mut out: Vec<&CharacterProfile> = Vec::new();
        for b in builtin_profiles() {
            if let Some(p) = self.profiles.iter().find(|p| p.profile_id == b.profile_id) {
                out.push(p);
            }
        }
        let mut user: Vec<&CharacterProfile> =
            self.profiles.iter().filter(|p| !p.is_builtin).collect();
        user.sort_by_key(|p| p.name.to_lowercase());
        out.extend(user);
        out
    }

    pub fn get(&self, profile_id: &str) -> Option<&CharacterProfile> {
        self.profiles.iter().find(|p| p.profile_id == profile_id)
    }

    pub fn get_mut(&mut self, profile_id: &str) -> Option<&mut CharacterProfile> {
        self.profiles
            .iter_mut()
            .find(|p| p.profile_id == profile_id)
    }

    pub fn upsert(&mut self, profile: CharacterProfile) {
        match self
            .profiles
            .iter_mut()
            .find(|p| p.profile_id == profile.profile_id)
        {
            Some(slot) => *slot = profile,
            None => self.profiles.push(profile),
        }
        let _ = self.save();
    }

    /// Built-ins cannot be deleted (Python parity).
    pub fn delete(&mut self, profile_id: &str) -> bool {
        let deletable = self
            .profiles
            .iter()
            .any(|p| p.profile_id == profile_id && !p.is_builtin);
        if !deletable {
            return false;
        }
        self.profiles.retain(|p| p.profile_id != profile_id);
        let _ = self.save();
        true
    }

    pub fn new_profile(&self) -> CharacterProfile {
        CharacterProfile {
            profile_id: format!("user-{}", short_uuid()),
            ..Default::default()
        }
    }

    pub fn duplicate(&mut self, source_id: &str) -> Option<CharacterProfile> {
        let mut copy = self.get(source_id)?.clone();
        copy.profile_id = format!("user-{}", short_uuid());
        copy.name = format!("{} (copy)", copy.name);
        copy.is_builtin = false;
        self.upsert(copy.clone());
        Some(copy)
    }
}

/// Twelve hex characters, enough to keep user profile ids unique.
fn short_uuid() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    format!("{:x}", (nanos ^ (pid << 40)) & 0xffff_ffff_ffff)
}

/// Per-file mapping of string ID → profile id.
///
/// Stored under `<config>/profile_assignments/<hash>.json` so the plugin or
/// `.strings` file itself is never touched.
#[derive(Default)]
pub struct ProfileAssignments {
    dir: PathBuf,
    file_path: Option<PathBuf>,
    data: HashMap<u32, String>,
}

impl ProfileAssignments {
    pub fn new(config_dir: &Path) -> Self {
        Self {
            dir: config_dir.join("profile_assignments"),
            file_path: None,
            data: HashMap::new(),
        }
    }

    /// Load assignments for `path`, discarding any previous state.
    pub fn load(&mut self, path: &Path) {
        self.data.clear();
        let name = format!("{:016x}", fnv1a(path.to_string_lossy().as_ref()));
        let file = self.dir.join(format!("{name}.json"));
        self.file_path = Some(file.clone());
        let Ok(text) = std::fs::read_to_string(&file) else {
            return;
        };
        let Ok(raw) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        if let Some(map) = raw.get("assignments").and_then(|v| v.as_object()) {
            for (k, v) in map {
                if let (Ok(id), Some(pid)) = (k.parse::<u32>(), v.as_str()) {
                    self.data.insert(id, pid.to_string());
                }
            }
        }
    }

    pub fn save(&self) {
        let Some(path) = &self.file_path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let assignments: HashMap<String, String> = self
            .data
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let json = serde_json::json!({ "assignments": assignments });
        let _ = std::fs::write(
            path,
            serde_json::to_string_pretty(&json).unwrap_or_default(),
        );
    }

    pub fn get(&self, string_id: u32) -> Option<&str> {
        self.data.get(&string_id).map(String::as_str)
    }

    pub fn set(&mut self, string_id: u32, profile_id: Option<&str>) {
        match profile_id {
            Some(pid) if !pid.is_empty() => {
                self.data.insert(string_id, pid.to_string());
            }
            _ => {
                self.data.remove(&string_id);
            }
        }
    }

    pub fn set_many(&mut self, string_ids: &[u32], profile_id: Option<&str>) {
        for id in string_ids {
            self.set(*id, profile_id);
        }
        self.save();
    }

    pub fn clear(&mut self) {
        self.data.clear();
        self.save();
    }

    pub fn all(&self) -> &HashMap<u32, String> {
        &self.data
    }
}

/// FNV-1a: a stable file key without pulling in another crate. The Python app
/// uses SHA-1; the only requirement here is that the same path always maps to
/// the same file name.
fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtins_are_ordered_and_marked() {
        let dir = std::env::temp_dir().join(format!("bse-profiles-{}", short_uuid()));
        let manager = ProfileManager::new(&dir);
        let all = manager.all();
        assert_eq!(all.len(), 7);
        assert_eq!(all[0].profile_id, "builtin-freestar-ranger");
        assert!(all.iter().all(|p| p.is_builtin));
    }

    #[test]
    fn addendum_generation_matches_python_shape() {
        let p = CharacterProfile {
            name: "Test".into(),
            formality: "casual".into(),
            allow_contractions: true,
            ..Default::default()
        };
        let addendum = p.generate_addendum();
        assert!(addendum.starts_with("Character: Test (casual, informal register)"));
        assert!(addendum.contains("Contractions are natural"));
    }

    #[test]
    fn builtins_cannot_be_deleted_but_users_can() {
        let dir = std::env::temp_dir().join(format!("bse-profiles-{}", short_uuid()));
        let mut manager = ProfileManager::new(&dir);
        assert!(!manager.delete("builtin-narrator"));
        let user = manager.new_profile();
        let id = user.profile_id.clone();
        manager.upsert(user);
        assert!(manager.delete(&id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn assignments_round_trip_per_file() {
        let dir = std::env::temp_dir().join(format!("bse-assign-{}", short_uuid()));
        let mut a = ProfileAssignments::new(&dir);
        a.load(Path::new("/tmp/mod_a.strings"));
        a.set(1234, Some("builtin-robot"));
        a.save();
        let mut b = ProfileAssignments::new(&dir);
        b.load(Path::new("/tmp/mod_a.strings"));
        assert_eq!(b.get(1234), Some("builtin-robot"));
        // A different file has its own map.
        let mut c = ProfileAssignments::new(&dir);
        c.load(Path::new("/tmp/mod_b.strings"));
        assert!(c.get(1234).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
