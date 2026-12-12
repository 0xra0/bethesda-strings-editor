//! Port of `gui/tts_engine.py` — local TTS synthesis for the audio preview.
//!
//! Engines, in priority order:
//! 1. **Piper** — neural TTS (`piper` binary + a .onnx voice model). Optional.
//! 2. **eSpeak-NG** — formant synthesizer (`espeak-ng` is in every distro).
//!
//! Both write a WAV to a caller-supplied path and return a [`TtsResult`] with
//! the measured duration. `estimate_duration` is the syllable-based fallback so
//! the timing bar shows something even with no TTS installed.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Average syllables/second in voiced game dialogue (conservative — dialogue is
/// slightly slower than natural speech to aid localisation timing).
fn syllables_per_sec(lang: &str) -> f32 {
    match lang.split('-').next().unwrap_or(lang) {
        "uk" | "ru" => 4.2,
        "en" => 4.8,
        "de" => 4.0,
        "fr" | "es" => 5.0,
        "pl" => 4.5,
        "cs" => 4.3,
        _ => 4.5,
    }
}

const DEFAULT_SYLLABLES_PER_SEC: f32 = 4.5;

/// Vowels used for the syllable count: Cyrillic + Latin.
fn is_vowel(c: char) -> bool {
    matches!(
        c,
        'а' | 'е'
            | 'и'
            | 'і'
            | 'о'
            | 'у'
            | 'ю'
            | 'я'
            | 'є'
            | 'ї'
            | 'ы'
            | 'э'
            | 'ё'
            | 'a'
            | 'e'
            | 'i'
            | 'o'
            | 'u'
            | 'y'
            | 'A'
            | 'E'
            | 'I'
            | 'O'
            | 'U'
            | 'Y'
            | 'à'
            | 'é'
            | 'è'
            | 'ę'
            | 'ą'
            | 'ó'
            | 'á'
            | 'í'
            | 'ú'
            | 'č'
            | 'ř'
            | 'ž'
    )
}

/// Rough duration estimate in seconds based on syllable count.
///
/// Markup that would not be spoken ([[TK…]] tokens, tags, colour codes, brace
/// variables) is stripped first. Used as the fallback when no TTS is available,
/// and for the instant reading-time display while synthesis runs.
pub fn estimate_duration(text: &str, lang: &str) -> f32 {
    let mut stripped = String::with_capacity(text.len());
    let mut skip_tag = false;
    let mut skip_brace = false;
    let mut skip_token = false;
    for c in text.chars() {
        match c {
            '<' => {
                skip_tag = true;
                continue;
            }
            '>' if skip_tag => {
                skip_tag = false;
                continue;
            }
            '{' => {
                skip_brace = true;
                continue;
            }
            '}' if skip_brace => {
                skip_brace = false;
                continue;
            }
            '[' if !skip_token => {
                skip_token = true;
                continue;
            }
            ']' if skip_token => {
                skip_token = false;
                continue;
            }
            '#' if !skip_tag && !skip_brace && !skip_token => {
                // colour codes: skip the hex run
                continue;
            }
            _ if skip_tag || skip_brace || skip_token => continue,
            _ => stripped.push(c),
        }
    }
    let rate = if stripped.is_empty() {
        DEFAULT_SYLLABLES_PER_SEC
    } else {
        syllables_per_sec(lang)
    };
    let syllables = stripped.chars().filter(|c| is_vowel(*c)).count();
    let pauses = stripped
        .chars()
        .filter(|c| matches!(c, ',' | '.' | '—' | '…'))
        .count();
    (syllables as f32 / rate + pauses as f32 * 0.15).max(0.5)
}

/// Exact duration of a WAV file in seconds. 0.0 on any error.
pub fn wav_duration(path: &Path) -> f32 {
    let Ok(bytes) = std::fs::read(path) else {
        return 0.0;
    };
    parse_wav_duration(&bytes)
}

/// WAV duration from raw bytes (RIFF header + `data` chunk size).
pub fn parse_wav_duration(bytes: &[u8]) -> f32 {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return 0.0;
    }
    let mut byte_rate: Option<u32> = None;
    let mut data_size: Option<u32> = None;
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = pos + 8;
        if chunk_id == b"fmt " && body + 16 <= bytes.len() {
            // byte rate is at offset 8 of the fmt chunk
            byte_rate = Some(u32::from_le_bytes([
                bytes[body + 8],
                bytes[body + 9],
                bytes[body + 10],
                bytes[body + 11],
            ]));
        } else if chunk_id == b"data" {
            data_size = Some(chunk_size.min(bytes.len() - body) as u32);
        }
        pos = body + chunk_size + (chunk_size & 1);
    }
    match (byte_rate, data_size) {
        (Some(rate), Some(size)) if rate > 0 => size as f32 / rate as f32,
        _ => 0.0,
    }
}

/// Deterministic cache filename component from synthesis parameters.
pub fn cache_key(text: &str, voice: &str, engine: &str) -> String {
    let digest = sha2_bytes(&crate::trf!("{text}|{voice}|{engine}", text = text, voice = voice, engine = engine));
    digest[..24].to_string()
}

fn sha2_bytes(input: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(input.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone)]
pub struct TtsResult {
    pub audio_path: PathBuf,
    pub duration: f32,
    pub engine: &'static str,
}

/// espeak-ng voice code for an app language code.
fn espeak_voice(voice: &str) -> &str {
    match voice {
        "en-US" => "en-us",
        "en-GB" => "en-gb",
        other => other.split('-').next().unwrap_or(other),
    }
}

/// Words-per-minute for espeak-ng (`-s`). Game dialogue is read slower than the
/// espeak default of 175 WPM.
pub const DEFAULT_ESPEAK_SPEED: u32 = 130;

pub fn espeak_available(binary: &str) -> bool {
    which(binary)
}

pub fn piper_available(binary: &str) -> bool {
    which(binary)
}

/// Resolve the user's Piper settings into the argument pair `synthesize` takes.
///
/// Returns `None` when no voice model is configured. This is the rule that was
/// previously duplicated in the audio panel and the settings page: a binary
/// with no model must disable Piper entirely, because `synthesize` only tries
/// it when *both* are `Some`. Passing the binary alone made the neural engine
/// unreachable while the fallback silently took over.
///
/// An empty binary means "look for `piper` on PATH".
pub fn piper_args(binary: &str, model: &str) -> Option<(String, std::path::PathBuf)> {
    let model = model.trim();
    if model.is_empty() {
        return None;
    }
    let binary = match binary.trim() {
        "" => "piper".to_string(),
        b => b.to_string(),
    };
    Some((binary, std::path::PathBuf::from(model)))
}

fn which(binary: &str) -> bool {
    if binary.contains('/') {
        return Path::new(binary).is_file();
    }
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    for dir in path.split(':') {
        let candidate = Path::new(dir).join(binary);
        if candidate.is_file() {
            return true;
        }
    }
    false
}

/// Synthesize `text` with espeak-ng, writing a WAV to `output_path`.
pub fn synthesize_espeak(
    text: &str,
    voice: &str,
    output_path: &Path,
    binary: &str,
    speed: u32,
) -> bool {
    let Some(parent) = output_path.parent() else {
        return false;
    };
    let _ = std::fs::create_dir_all(parent);
    let result = Command::new(binary)
        .args([
            "-v",
            espeak_voice(voice),
            "-s",
            &speed.to_string(),
            "-w",
            &output_path.to_string_lossy(),
            text,
        ])
        .output();
    match result {
        Ok(output) if output.status.success() => std::fs::metadata(output_path)
            .map(|m| m.len() > 44)
            .unwrap_or(false),
        Ok(output) => {
            eprintln!(
                "espeak-ng error: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            false
        }
        Err(_) => false,
    }
}

/// Synthesize `text` with Piper, writing a WAV to `output_path`.
///
/// `model` is the .onnx voice file; Piper is only attempted when both the
/// binary and the model are present, so a missing download falls through to
/// eSpeak instead of failing the panel.
pub fn synthesize_piper(text: &str, model: &Path, output_path: &Path, binary: &str) -> bool {
    if !model.is_file() {
        return false;
    }
    let Some(parent) = output_path.parent() else {
        return false;
    };
    let _ = std::fs::create_dir_all(parent);
    use std::io::Write as _;
    let mut child = match Command::new(binary)
        .args([
            "-m",
            &model.to_string_lossy(),
            "-f",
            &output_path.to_string_lossy(),
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    // Piper reads the utterance from stdin
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = writeln!(stdin, "{text}");
    }
    let output = match child.wait_with_output() {
        Ok(o) => o,
        Err(_) => return false,
    };
    if !output.status.success() {
        eprintln!(
            "piper error: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return false;
    }
    std::fs::metadata(output_path)
        .map(|m| m.len() > 44)
        .unwrap_or(false)
}

/// Synthesize with the configured engine. `auto` prefers Piper when fully
/// configured and falls back to eSpeak-NG; an explicit engine disables the
/// other path. `None` when no permitted engine can run.
#[allow(clippy::too_many_arguments)] // engine choice + three fallback knobs
pub fn synthesize(
    text: &str,
    voice: &str,
    cache_dir: &Path,
    piper_binary: Option<&str>,
    piper_model: Option<&Path>,
    espeak_binary: &str,
    espeak_speed: u32,
    engine: &str,
) -> Option<TtsResult> {
    let want_piper = !engine.eq_ignore_ascii_case("espeak");
    let want_espeak = !engine.eq_ignore_ascii_case("piper");
    let key = cache_key(
        text,
        &piper_model
            .map(|m| m.display().to_string())
            .unwrap_or_default(),
        "piper",
    );
    if want_piper {
        if let (Some(binary), Some(model)) = (piper_binary, piper_model) {
            if piper_available(binary) {
                let output_path = cache_dir.join(crate::trf!("piper_{key}.wav", key = key));
                if synthesize_piper(text, model, &output_path, binary) {
                    return Some(TtsResult {
                        duration: wav_duration(&output_path),
                        audio_path: output_path,
                        engine: "piper",
                    });
                }
            }
        }
    }
    let espeak_key = cache_key(text, voice, "espeak");
    if want_espeak && espeak_available(espeak_binary) {
        let output_path = cache_dir.join(crate::trf!("espeak_{espeak_key}.wav", espeak_key = espeak_key));
        if synthesize_espeak(text, voice, &output_path, espeak_binary, espeak_speed) {
            return Some(TtsResult {
                duration: wav_duration(&output_path),
                audio_path: output_path,
                engine: "espeak-ng",
            });
        }
    }
    None
}

/// Timeout guard used by callers that spawn synthesis off the UI thread.
pub const SYNTHESIS_TIMEOUT: Duration = Duration::from_secs(30);
