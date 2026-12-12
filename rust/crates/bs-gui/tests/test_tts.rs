//! TTS engine: duration estimate, WAV parsing, cache key, availability and a
//! real espeak-ng synthesis when the binary exists (skipped otherwise).

use bs_gui::tts_engine::*;

#[test]
fn duration_estimate_is_positive_and_language_aware() {
    let uk = estimate_duration("Привіт, як справи?", "uk");
    assert!(uk >= 0.5, "{uk}");
    // more text → not shorter
    let longer = estimate_duration(
        "Це набагато довша репліка з багатьма складами, яка звучить повільно й виразно.",
        "uk",
    );
    assert!(longer > uk);
    // markup is not spoken
    let with_tags = estimate_duration("Привіт <Alias=Player> [[TK_abc123_0]] {0} #aabbcc", "uk");
    assert!(
        with_tags < longer,
        "markup stripped: {with_tags} vs {longer}"
    );
}

#[test]
fn wav_duration_parses_a_real_header() {
    // 44-byte header + 1000 bytes of data at 8000 bytes/s = 0.125 s
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&36u32.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // channels
    wav.extend_from_slice(&8000u32.to_le_bytes()); // sample rate
    wav.extend_from_slice(&8000u32.to_le_bytes()); // byte rate
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&8u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&1000u32.to_le_bytes());
    wav.extend_from_slice(&vec![0u8; 1000]);
    assert!(
        (parse_wav_duration(&wav) - 0.125).abs() < 1e-4,
        "{}",
        parse_wav_duration(&wav)
    );
    // junk is 0.0, never a panic
    assert_eq!(parse_wav_duration(b"nope"), 0.0);
    assert_eq!(parse_wav_duration(&[]), 0.0);
}

#[test]
fn cache_key_is_stable_and_scoped() {
    let a = cache_key("text", "uk", "espeak-ng");
    assert_eq!(a, cache_key("text", "uk", "espeak-ng"));
    assert_ne!(a, cache_key("text", "uk", "piper"));
    assert_ne!(a, cache_key("text ", "uk", "espeak-ng"));
    assert_eq!(a.len(), 24);
}

#[test]
fn espeak_voice_mapping() {
    // private fn, exercised through availability: check the mapping indirectly
    // via the module's behaviour with an explicit voice is covered by the
    // synthesis test below; here just pin the availability check shape.
    assert!(!espeak_available("definitely-not-a-binary"));
}

#[test]
fn synthesize_runs_espeak_when_installed() {
    if !espeak_available("espeak-ng") {
        eprintln!("espeak-ng not installed — skipping live synthesis");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let result = synthesize(
        "Щити вимкнено.",
        "uk",
        dir.path(),
        Some("piper-not-installed"),
        None,
        "espeak-ng",
        DEFAULT_ESPEAK_SPEED,
        "auto",
    );
    let result = result.expect("espeak synthesis should succeed");
    assert_eq!(result.engine, "espeak-ng");
    assert!(result.audio_path.is_file());
    // the measured duration matches the syllable-based estimate within 3×
    let estimate = estimate_duration("Щити вимкнено.", "uk");
    assert!(
        result.duration > 0.0 && result.duration < estimate * 3.0 + 1.0,
        "measured {} vs estimate {estimate}",
        result.duration
    );
}

// ── Piper argument resolution ───────────────────────────────────────────────
// These pin the contract that a binary without a model disables Piper. The
// audio panel previously passed `Some("piper"), None`, which `synthesize`
// correctly refused — so the neural engine was unreachable while eSpeak
// silently took over and nothing reported it.

#[test]
fn piper_args_requires_a_model() {
    // The regression: a binary alone must not produce a usable Piper pair.
    assert_eq!(piper_args("piper", ""), None);
    assert_eq!(piper_args("/usr/bin/piper", "   "), None);
}

#[test]
fn piper_args_falls_back_to_path_binary() {
    let (binary, model) = piper_args("", "/voices/en_US-lessac-medium.onnx")
        .expect("a model with no explicit binary should resolve");
    assert_eq!(binary, "piper", "empty binary means look on PATH");
    assert_eq!(
        model,
        std::path::PathBuf::from("/voices/en_US-lessac-medium.onnx")
    );
    // Whitespace is tolerated on both sides.
    let (binary, _) = piper_args("  ", " /voices/x.onnx ").unwrap();
    assert_eq!(binary, "piper");
}

#[test]
fn piper_args_passes_an_explicit_binary_through() {
    let (binary, model) = piper_args("/opt/piper/piper", "/voices/uk.onnx").unwrap();
    assert_eq!(binary, "/opt/piper/piper");
    assert_eq!(model, std::path::PathBuf::from("/voices/uk.onnx"));
}

#[test]
fn piper_args_result_is_usable_by_synthesize() {
    // The pair must be shaped exactly as `synthesize` consumes it: a &str binary
    // and a &Path model. If this stops compiling, the two drifted apart.
    let pair = piper_args("piper", "/voices/x.onnx").unwrap();
    let binary: &str = pair.0.as_str();
    let model: &std::path::Path = pair.1.as_path();
    assert!(!binary.is_empty());
    assert_eq!(model.extension().and_then(|e| e.to_str()), Some("onnx"));
}
