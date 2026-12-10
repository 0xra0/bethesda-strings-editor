//! Port of `bethesda_strings/wwise_voice.py` — maps a Starfield dialogue
//! **FormID → original voice clip** packed inside `*Voices*.ba2` archives.
//!
//! Starfield ships voice as Wwise `.wem` (RIFF/WAVE, Vorbis tag `0xFFFF`) at
//! `sound/voice/<plugin>.esm/<voicetype>/<8hex-formid>.wem` — *not* `.fuz` like
//! Skyrim/FO4. One FormID maps to several voice types, so `find()` returns a
//! list. `ffmpeg` cannot decode `.wem`; `get_wav()` shells out to
//! `vgmstream-cli` and caches the decoded WAV.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::ba2_handler::Ba2File;

/// Filenames with no `_lang` suffix are the English base-game voices.
pub const DEFAULT_LANGUAGE: &str = "en";

/// One playable voice line located inside a voice archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceClip {
    pub form_id: u32,
    pub voice_type: String,
    pub archive_name: String,
    pub internal_name: String,
    pub archive_index: usize,
}

/// Classify a voice BA2 by filename.
///
/// Returns `None` when the file is not a recognizable voice archive (so it can
/// be skipped without opening it — important for huge texture archives). A voice
/// archive with no `_xx` suffix (`Voices01`/`Voices02`/`VoicesPatch`) is the
/// English base game and reports `"en"`.
pub fn classify_archive_language(filename: &str) -> Option<String> {
    let name = Path::new(filename)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| filename.to_string());
    let lower = name.to_lowercase();

    let idx = lower.rfind("voices")?;
    let rest = &lower[idx + "voices".len()..];
    // Skip an optional digit/"patch" run, then require `(_lang)?.ba2` at the end.
    let mut rest = rest;
    while rest
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false)
    {
        rest = &rest[1..];
    }
    if let Some(after) = rest.strip_prefix("patch") {
        rest = after;
    }
    if !rest.ends_with(".ba2") {
        return None;
    }
    let stem = &rest[..rest.len() - 4];
    if stem.is_empty() {
        return Some(DEFAULT_LANGUAGE.to_string());
    }
    let lang = stem.strip_prefix('_')?;
    if !(2..=3).contains(&lang.len()) || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some(lang.to_string())
}

/// Parse the FormID from a `…/<8hex>.wem` internal archive path.
pub fn form_id_from_name(internal_name: &str) -> Option<u32> {
    let lower = internal_name.to_lowercase();
    let stem = lower.strip_suffix(".wem")?;
    let start = stem.len().saturating_sub(8);
    let candidate = &stem[start..];
    if candidate.len() != 8 || !candidate.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(candidate, 16).ok()
}

/// Return the voice-type folder name from an internal archive path.
pub fn voice_type_from_name(internal_name: &str) -> String {
    let normalized = internal_name.replace('\\', "/");
    let mut parts: Vec<&str> = normalized.split('/').collect();
    parts.pop(); // the file itself
    parts.pop().unwrap_or("").to_string()
}

/// Index of FormID → voice clips across a game `Data` directory.
///
/// Scanning opens every matching voice archive and reads its name table, which
/// for the base game is ~160k entries and takes a few seconds.
pub struct VoiceIndex {
    data_dir: PathBuf,
    language: String,
    vgmstream_binary: String,
    cache_dir: PathBuf,
    archives: Mutex<Vec<Ba2File>>,
    archive_names: Mutex<Vec<String>>,
    map: HashMap<u32, Vec<VoiceClip>>,
    built: Mutex<bool>,
}

impl VoiceIndex {
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        Self {
            data_dir: data_dir.as_ref().to_path_buf(),
            language: DEFAULT_LANGUAGE.to_string(),
            vgmstream_binary: "vgmstream-cli".into(),
            cache_dir: std::env::temp_dir().join("bse_voice_cache"),
            archives: Mutex::new(Vec::new()),
            archive_names: Mutex::new(Vec::new()),
            map: HashMap::new(),
            built: Mutex::new(false),
        }
    }

    pub fn with_language(mut self, language: &str) -> Self {
        self.language = if language.is_empty() {
            DEFAULT_LANGUAGE.to_string()
        } else {
            language.to_lowercase()
        };
        self
    }

    pub fn with_vgmstream(mut self, binary: &str) -> Self {
        if !binary.is_empty() {
            self.vgmstream_binary = binary.to_string();
        }
        self
    }

    pub fn with_cache_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.cache_dir = dir.as_ref().to_path_buf();
        self
    }

    pub fn is_built(&self) -> bool {
        *self.built.lock().unwrap()
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    /// Number of distinct FormIDs that have at least one voice clip.
    pub fn count(&self) -> usize {
        self.map.len()
    }

    pub fn archive_count(&self) -> usize {
        self.archive_names.lock().unwrap().len()
    }

    /// Scan voice archives for the target language and build the index.
    /// Idempotent — returns immediately if already built.
    pub fn build(&mut self) -> usize {
        if *self.built.lock().unwrap() {
            return self.map.len();
        }
        if !self.data_dir.is_dir() {
            *self.built.lock().unwrap() = true;
            return 0;
        }

        let mut paths: Vec<PathBuf> = std::fs::read_dir(&self.data_dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("ba2"))
                            .unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default();
        paths.sort();

        let mut archives = self.archives.lock().unwrap();
        let mut names = self.archive_names.lock().unwrap();

        for path in paths {
            let file_name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let Some(lang) = classify_archive_language(&file_name) else {
                continue;
            };
            if lang != self.language {
                continue;
            }
            let Ok(archive) = Ba2File::open(&path) else {
                continue;
            };
            let aidx = archives.len();
            for internal in archive.list_files() {
                let Some(form_id) = form_id_from_name(&internal) else {
                    continue;
                };
                self.map.entry(form_id).or_default().push(VoiceClip {
                    form_id,
                    voice_type: voice_type_from_name(&internal),
                    archive_name: file_name.clone(),
                    internal_name: internal,
                    archive_index: aidx,
                });
            }
            archives.push(archive);
            names.push(file_name);
        }

        *self.built.lock().unwrap() = true;
        self.map.len()
    }

    /// All voice clips for *form_id* (empty when none).
    pub fn find(&self, form_id: u32) -> Vec<VoiceClip> {
        self.map.get(&form_id).cloned().unwrap_or_default()
    }

    /// The distinct voice-type folders that voice *form_id*.
    pub fn voice_types(&self, form_id: u32) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for clip in self.map.get(&form_id).into_iter().flatten() {
            if !seen.contains(&clip.voice_type) {
                seen.push(clip.voice_type.clone());
            }
        }
        seen
    }

    /// Extract and decode a voice clip to a cached WAV; return its path.
    ///
    /// When *voice_type* is given the matching clip is used, otherwise the first
    /// clip for the FormID. Returns `None` if there is no clip or decoding fails.
    pub fn get_wav(&self, form_id: u32, voice_type: Option<&str>) -> Option<PathBuf> {
        let clips = self.find(form_id);
        if clips.is_empty() {
            return None;
        }
        let clip = voice_type
            .and_then(|vt| clips.iter().find(|c| c.voice_type == vt))
            .or_else(|| clips.first())?;

        let cache_name = format!(
            "{:08x}__{}.wav",
            clip.form_id,
            if clip.voice_type.is_empty() {
                "default"
            } else {
                &clip.voice_type
            }
        );
        let out_path = self.cache_dir.join(&cache_name);
        if out_path.exists()
            && std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0) > 0
        {
            return Some(out_path);
        }

        let data = {
            let mut archives = self.archives.lock().unwrap();
            archives.get_mut(clip.archive_index)?.extract(&clip.internal_name).ok()?
        };

        std::fs::create_dir_all(&self.cache_dir).ok()?;
        let tmp_wem = self
            .cache_dir
            .join(format!("{:08x}__tmp.wem", clip.form_id));
        std::fs::write(&tmp_wem, &data).ok()?;
        let ok = self.decode(&tmp_wem, &out_path);
        let _ = std::fs::remove_file(&tmp_wem);
        if !ok {
            return None;
        }
        if out_path.exists() && std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0) > 0 {
            Some(out_path)
        } else {
            None
        }
    }

    /// Run `vgmstream-cli` to decode *wem_path* into *wav_path*.
    fn decode(&self, wem_path: &Path, wav_path: &Path) -> bool {
        std::process::Command::new(&self.vgmstream_binary)
            .arg("-o")
            .arg(wav_path)
            .arg(wem_path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}
