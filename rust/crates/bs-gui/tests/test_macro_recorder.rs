//! Tests for the macro recorder (regex replace + set status, replay + JSON).

use bs_gui::macro_recorder::{MacroField, MacroRecorder, MacroRow, MacroStatus, MacroStep};

fn row(src: &str, tgt: &str, status: MacroStatus) -> MacroRow {
    MacroRow {
        source: src.into(),
        translation: tgt.into(),
        status,
    }
}

#[test]
fn regex_replaces_in_translation() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace(
        "colour",
        "color",
        MacroField::Translated,
        false,
    ));
    let mut r = row("x", "the colour is red", MacroStatus::Translated);
    assert!(macro_.apply_to_row(&mut r));
    assert_eq!(r.translation, "the color is red");
}

#[test]
fn regex_ignore_case() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace(
        "STARBORN",
        "Зоряний",
        MacroField::Translated,
        true,
    ));
    let mut r = row("x", "the Starborn arrived", MacroStatus::Translated);
    macro_.apply_to_row(&mut r);
    assert_eq!(r.translation, "the Зоряний arrived");
}

#[test]
fn regex_on_source_field() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace(
        "^UC ",
        "",
        MacroField::Source,
        false,
    ));
    let mut r = row("UC Security", "Безпека", MacroStatus::Translated);
    macro_.apply_to_row(&mut r);
    assert_eq!(r.source, "Security");
    assert_eq!(r.translation, "Безпека", "the other field is untouched");
}

#[test]
fn no_match_is_not_a_change() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace(
        "zzz",
        "y",
        MacroField::Translated,
        false,
    ));
    let mut r = row("x", "hello", MacroStatus::Translated);
    assert!(!macro_.apply_to_row(&mut r));
    assert_eq!(r.translation, "hello");
}

#[test]
fn invalid_regex_is_skipped_not_fatal() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace(
        "([unclosed",
        "x",
        MacroField::Translated,
        false,
    ));
    let mut r = row("x", "hello", MacroStatus::Translated);
    assert!(!macro_.apply_to_row(&mut r));
    assert_eq!(r.translation, "hello");
}

#[test]
fn set_status_pending_clears_text() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::SetStatus {
        status: MacroStatus::Pending,
    });
    let mut r = row("src", "translated text", MacroStatus::Translated);
    assert!(macro_.apply_to_row(&mut r));
    assert_eq!(r.status, MacroStatus::Pending);
    assert_eq!(r.translation, "", "moving to pending clears the text");
    assert_eq!(r.source, "src", "the source is never touched");
}

#[test]
fn set_status_approved_keeps_text() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::SetStatus {
        status: MacroStatus::Approved,
    });
    let mut r = row("src", "text", MacroStatus::Translated);
    macro_.apply_to_row(&mut r);
    assert_eq!(r.status, MacroStatus::Approved);
    assert_eq!(r.translation, "text");
}

#[test]
fn replay_counts_modified_rows_only() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace(
        "a",
        "b",
        MacroField::Translated,
        false,
    ));
    let mut r0 = row("s0", "aaa", MacroStatus::Translated);
    let mut r1 = row("s1", "zzz", MacroStatus::Translated);
    let mut r2 = row("s2", "cat", MacroStatus::Translated);
    {
        let mut refs: Vec<&mut MacroRow> = vec![&mut r0, &mut r1, &mut r2];
        let modified = macro_.replay_on_rows(&mut refs, &[0, 1, 2]);
        assert_eq!(modified, 2, "row 1 has no match");
    }
    assert_eq!(r0.translation, "bbb");
    assert_eq!(r1.translation, "zzz");
    assert_eq!(r2.translation, "cbt");
}

#[test]
fn count_matches_is_a_dry_run() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::SetStatus {
        status: MacroStatus::Approved,
    });
    let rows = vec![
        row("s0", "t0", MacroStatus::Translated),
        row("s1", "t1", MacroStatus::Approved), // already approved
    ];
    assert_eq!(macro_.count_matches(&rows, &[0, 1]), 1);
    // Nothing was mutated.
    assert_eq!(rows[0].status, MacroStatus::Translated);
}

#[test]
fn multi_step_macro_applies_in_order() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace(
        "dr.",
        "Dr.",
        MacroField::Translated,
        false,
    ));
    macro_.push(MacroStep::SetStatus {
        status: MacroStatus::Approved,
    });
    let mut r = row("s", "dr. smith", MacroStatus::Translated);
    macro_.apply_to_row(&mut r);
    assert_eq!(r.translation, "Dr. smith");
    assert_eq!(r.status, MacroStatus::Approved);
}

#[test]
fn json_round_trip() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::regex_replace("a", "b", MacroField::Source, true));
    macro_.push(MacroStep::SetStatus {
        status: MacroStatus::Pending,
    });
    let json = macro_.to_json();
    let restored = MacroRecorder::from_json(&json).expect("valid JSON");
    assert_eq!(restored.steps().len(), 2);
    assert_eq!(restored.steps()[0], macro_.steps()[0]);
    assert_eq!(
        restored.steps()[1],
        MacroStep::SetStatus {
            status: MacroStatus::Pending
        }
    );
}

#[test]
fn description_reads_naturally() {
    let step = MacroStep::regex_replace("a", "b", MacroField::Source, true);
    assert_eq!(
        step.description(),
        "Replace /a/ → 'b' in Source (ignore case)"
    );
    assert_eq!(
        MacroStep::SetStatus {
            status: MacroStatus::Translated
        }
        .description(),
        "Set status → translated"
    );
}

#[test]
fn clear_resets_steps() {
    let mut macro_ = MacroRecorder::new();
    macro_.push(MacroStep::SetStatus {
        status: MacroStatus::Approved,
    });
    macro_.clear();
    assert!(macro_.steps().is_empty());
}
