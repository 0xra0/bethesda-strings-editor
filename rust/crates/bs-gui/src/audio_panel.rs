//! Audio preview panel — port of `gui/audio_preview_panel.py`.
//!
//! Plays the original game voice clip for a FormID (Wwise `.wem` decoded from
//! the `*Voices*.ba2` archives through `vgmstream-cli`) and a synthesized TTS
//! read-out of the translation side by side, so the translation's timing can be
//! compared against the original line before shipping it.
//!
//! Playback uses `rodio`; synthesis is `tts_engine`; the voice index is
//! `bs_core::wwise_voice::VoiceIndex` built on a background thread (scanning a
//! full Data folder takes seconds and must not touch the UI thread).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Long-running audio pieces shared between the UI thread and workers.
#[derive(Default)]
pub struct AudioEngine {
    /// rodio requires the OutputStream to outlive the Sink; created lazily on
    /// first playback.
    stream: Option<(rodio::OutputStream, rodio::OutputStreamHandle)>,
    sink: Option<rodio::Sink>,
}

impl AudioEngine {
    fn ensure_stream(&mut self) -> Result<(), String> {
        if self.stream.is_none() {
            let (stream, handle) =
                rodio::OutputStream::try_default().map_err(|e| crate::trf!("no audio output: {e}", e = e))?;
            self.stream = Some((stream, handle));
        }
        Ok(())
    }

    /// Play a WAV file, stopping whatever is playing.
    pub fn play(&mut self, path: &std::path::Path) -> Result<(), String> {
        self.ensure_stream()?;
        self.stop();
        let file =
            std::fs::File::open(path).map_err(|e| crate::trf!("open {arg0}: {e}", arg0 = path.display(), e = e))?;
        let source = rodio::Decoder::new(std::io::BufReader::new(file))
            .map_err(|e| crate::trf!("decode {arg0}: {e}", arg0 = path.display(), e = e))?;
        let (_, handle) = self.stream.as_ref().unwrap();
        let sink = rodio::Sink::try_new(handle).map_err(|e| crate::trf!("audio sink: {e}", e = e))?;
        sink.append(source);
        sink.play();
        self.sink = Some(sink);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(sink) = &self.sink {
            sink.stop();
        }
        self.sink = None;
    }

    pub fn is_playing(&self) -> bool {
        self.sink.as_ref().map(|s| !s.empty()).unwrap_or(false)
    }
}

/// Per-panel UI state.
#[derive(Default)]
pub struct AudioPanel {
    pub open: bool,
    /// Game Data folder the voice archives live in.
    pub data_dir: Option<PathBuf>,
    /// FormID as typed (hex, without the `0x`).
    pub form_id_text: String,
    /// Voice types found for the FormID.
    pub voice_types: Vec<String>,
    pub selected_voice: usize,
    /// Path of the decoded original clip (a cached WAV).
    pub original_wav: Option<PathBuf>,
    /// TTS synthesis result for the current translation.
    pub tts_wav: Option<PathBuf>,
    pub tts_duration: f32,
    pub tts_engine: Option<String>,
    /// Status line for the panel.
    pub status: Option<String>,
    pub busy: bool,
}

/// Shared handles the background workers write into.
#[derive(Default)]
pub struct AudioSlots {
    index: Arc<Mutex<Option<bs_core::wwise_voice::VoiceIndex>>>,
    voice_types: Arc<Mutex<Option<Vec<String>>>>,
    original_wav: Arc<Mutex<Option<Result<PathBuf, String>>>>,
    tts: TtsSlot,
    building: Arc<AtomicBool>,
}

/// One background TTS synthesis result: (wav path, duration seconds, voice).
pub type TtsResult = Result<(PathBuf, f32, String), String>;
pub type TtsSlot = Arc<Mutex<Option<TtsResult>>>;

/// What the panel needs from the app to do its work.
pub struct AudioContext {
    pub translation: String,
    pub target_lang: String,
    pub tts_cache_dir: PathBuf,
    /// Piper executable (empty = look for `piper` on PATH).
    pub piper_binary: String,
    /// Piper `.onnx` voice. Piper is skipped entirely when this is empty, since
    /// `synthesize` needs both a binary and a voice to attempt it.
    pub piper_model: String,
    /// eSpeak-NG executable, voice code, speed and the explicit engine choice.
    pub espeak_binary: String,
    pub espeak_voice: String,
    pub espeak_speed: u32,
    pub tts_engine: String,
}

impl AudioPanel {
    /// Kick off the VoiceIndex build in the background.
    pub fn request_index(&mut self, slots: &AudioSlots) {
        let Some(data_dir) = self.data_dir.clone() else {
            return;
        };
        if slots.building.swap(true, Ordering::Relaxed) {
            return; // a build is already running
        }
        self.status = Some(crate::trfp!("Scanning {} for voice archives… (this can take a while)", data_dir.display()));
        let index_slot = slots.index.clone();
        let building = slots.building.clone();
        std::thread::spawn(move || {
            let mut index = bs_core::wwise_voice::VoiceIndex::new(&data_dir);
            let count = index.build();
            let _ = count;
            if let Ok(mut guard) = index_slot.lock() {
                *guard = Some(index);
            }
            building.store(false, Ordering::Relaxed);
        });
    }

    /// Look up the voice types for the typed FormID.
    pub fn resolve_form_id(&mut self, slots: &AudioSlots) {
        let form_id = match u32::from_str_radix(self.form_id_text.trim(), 16) {
            Ok(id) => id,
            Err(_) => {
                self.status = Some("FormID must be hex, e.g. 00082C7A".into());
                return;
            }
        };
        let guard = slots.index.lock().unwrap();
        let Some(index) = guard.as_ref() else {
            self.status = Some("Voice index is still building…".into());
            return;
        };
        let types = index.voice_types(form_id);
        drop(guard);
        if types.is_empty() {
            self.status = Some(format!(
                "No voice clips for {form_id:08X} — check the FormID and the language folder"
            ));
            self.voice_types.clear();
            self.original_wav = None;
            return;
        }
        self.status = Some(format!("{} voice type(s) for {form_id:08X}", types.len()));
        self.voice_types = types;
        self.selected_voice = 0;
        self.load_original(slots);
    }

    /// Decode the selected original clip to a cached WAV (background).
    pub fn load_original(&mut self, slots: &AudioSlots) {
        let form_id = match u32::from_str_radix(self.form_id_text.trim(), 16) {
            Ok(id) => id,
            Err(_) => return,
        };
        let Some(voice_type) = self.voice_types.get(self.selected_voice).cloned() else {
            return;
        };
        self.status = Some("Decoding .wem clip with vgmstream-cli…".into());
        let slot = slots.original_wav.clone();
        let index_slot = slots.index.clone();
        std::thread::spawn(move || {
            let guard = index_slot.lock().unwrap();
            let result = match guard.as_ref() {
                Some(index) => index
                    .get_wav(form_id, Some(&voice_type))
                    .ok_or_else(|| "vgmstream-cli could not decode this clip".to_string()),
                None => Err("voice index not built yet".into()),
            };
            drop(guard);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(result);
            }
        });
    }

    /// Synthesize the translation with TTS (background).
    pub fn speak_translation(&mut self, slots: &AudioSlots, context: &AudioContext) {
        if context.translation.trim().is_empty() {
            self.status = Some("This row has no translation to speak.".into());
            return;
        }
        self.status = Some("Synthesizing TTS…".into());
        let slot = slots.tts.clone();
        let text = context.translation.clone();
        let lang = context.target_lang.clone();
        let cache_dir = context.tts_cache_dir.clone();
        // Only hand Piper to `synthesize` as a complete pair. Passing a binary
        // with no model (as this used to) silently disabled the neural engine,
        // because `synthesize` requires both before it tries Piper at all.
        let piper = crate::tts_engine::piper_args(&context.piper_binary, &context.piper_model);
        let espeak_binary = context.espeak_binary.clone();
        let espeak_voice = context.espeak_voice.clone();
        let espeak_speed = context.espeak_speed;
        let engine = context.tts_engine.clone();
        let voice = if espeak_voice.is_empty() { lang } else { espeak_voice };
        std::thread::spawn(move || {
            let result = crate::tts_engine::synthesize(
                &text,
                &voice,
                &cache_dir,
                piper.as_ref().map(|(b, _)| b.as_str()),
                piper.as_ref().map(|(_, m)| m.as_path()),
                &espeak_binary,
                espeak_speed,
                &engine,
            )
            .ok_or_else(|| "no TTS engine available (install espeak-ng)".to_string())
            .map(|t| (t.audio_path, t.duration, t.engine.to_string()));
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(result);
            }
        });
    }

    /// Drain the worker slots into UI state; call once per frame.
    /// `engine` is the app's shared playback engine.
    pub fn poll(&mut self, slots: &AudioSlots, engine: &mut AudioEngine) {
        if let Ok(mut guard) = slots.voice_types.lock() {
            if let Some(types) = guard.take() {
                self.voice_types = types;
            }
        }
        if let Ok(mut guard) = slots.original_wav.lock() {
            if let Some(result) = guard.take() {
                match result {
                    Ok(path) => {
                        self.original_wav = Some(path.clone());
                        self.status = Some("Original clip decoded.".into());
                        if let Err(e) = engine.play(&path) {
                            self.status = Some(format!("✗ {e}"));
                        }
                    }
                    Err(e) => self.status = Some(format!("✗ {e}")),
                }
            }
        }
        if let Ok(mut guard) = slots.tts.lock() {
            if let Some(result) = guard.take() {
                match result {
                    Ok((path, duration, engine_name)) => {
                        self.tts_wav = Some(path.clone());
                        self.tts_duration = duration;
                        self.tts_engine = Some(engine_name);
                        if let Err(e) = engine.play(&path) {
                            self.status = Some(format!("✗ {e}"));
                        }
                    }
                    Err(e) => self.status = Some(format!("✗ {e}")),
                }
            }
        }
    }

    /// The timing bar: original estimate vs synthesized duration.
    pub fn timing_ratio(&self, original_duration: f32) -> Option<f32> {
        if original_duration <= 0.0 || self.tts_duration <= 0.0 {
            return None;
        }
        Some(self.tts_duration / original_duration)
    }
}

/// Build a VoiceIndex in the background and store voice types for a FormID.
pub fn resolve_voice_types_async(data_dir: PathBuf, form_id: u32, slots: &AudioSlots) {
    let index_slot = slots.index.clone();
    let types_slot = slots.voice_types.clone();
    let building = slots.building.clone();
    if building.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        let guard = index_slot.lock().unwrap();
        let types = match guard.as_ref() {
            Some(index) => index.voice_types(form_id),
            None => {
                drop(guard);
                let mut index = bs_core::wwise_voice::VoiceIndex::new(&data_dir);
                index.build();
                let types = index.voice_types(form_id);
                if let Ok(mut slot) = index_slot.lock() {
                    *slot = Some(index);
                }
                types
            }
        };
        if let Ok(mut slot) = types_slot.lock() {
            *slot = Some(types);
        }
        building.store(false, Ordering::Relaxed);
    });
}

/// How long the audio panel waits before declaring a worker stuck.
pub const POLL_TIMEOUT: Duration = Duration::from_secs(120);
