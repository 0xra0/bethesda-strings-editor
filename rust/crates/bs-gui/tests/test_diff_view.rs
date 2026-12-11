//! Ports of `tests/test_diff_viewer.py` semantics — lossless scripts, change
//! detection, and side-by-side pairing.

use bs_gui::diff_view::{apply_ops, change_counts, diff, side_by_side, DiffOp, Granularity};

#[test]
fn identical_text_is_all_equal() {
    let ops = diff("Hello there", "Hello there", Granularity::Word);
    assert_eq!(ops, vec![DiffOp::Equal("Hello there".into())]);
    assert_eq!(change_counts(&ops), (0, 0));
}

#[test]
fn word_insert_detected() {
    let ops = diff("The ship", "The large ship", Granularity::Word);
    let (left, right) = apply_ops(&ops);
    assert_eq!(left, "The ship", "script must be lossless on the left");
    assert_eq!(
        right, "The large ship",
        "script must be lossless on the right"
    );
    assert!(ops
        .iter()
        .any(|o| matches!(o, DiffOp::Insert(t) if t.contains("large"))));
}

#[test]
fn word_delete_detected() {
    let ops = diff("The very large ship", "The large ship", Granularity::Word);
    let (left, right) = apply_ops(&ops);
    assert_eq!(left, "The very large ship");
    assert_eq!(right, "The large ship");
    assert!(ops
        .iter()
        .any(|o| matches!(o, DiffOp::Delete(t) if t.contains("very"))));
}

#[test]
fn translation_change_is_visible() {
    let ops = diff(
        "To Ukrainian:\nHello",
        "До української:\nПривіт",
        Granularity::Word,
    );
    let (_, right) = apply_ops(&ops);
    assert_eq!(right, "До української:\nПривіт");
    let (changed_left, changed_right) = change_counts(&ops);
    assert!(changed_left > 0 && changed_right > 0);
}

#[test]
fn char_granularity_within_a_word() {
    let ops = diff("color", "colour", Granularity::Char);
    let (left, right) = apply_ops(&ops);
    assert_eq!(left, "color");
    assert_eq!(right, "colour");
}

#[test]
fn empty_sides() {
    let ops = diff("", "Hello", Granularity::Word);
    let (left, right) = apply_ops(&ops);
    assert_eq!(left, "");
    assert_eq!(right, "Hello");

    let ops = diff("Hello", "", Granularity::Word);
    let (left, right) = apply_ops(&ops);
    assert_eq!(left, "Hello");
    assert_eq!(right, "");
}

#[test]
fn side_by_side_pairs_lines() {
    let lines = side_by_side("one\ntwo\nthree", "one\nTWO\nthree");
    assert_eq!(lines.len(), 3);
    assert!(!lines[0].changed);
    assert!(lines[1].changed);
    assert_eq!(lines[1].left, "two");
    assert_eq!(lines[1].right, "TWO");
    assert!(!lines[2].changed);
}

#[test]
fn side_by_side_handles_uneven_lengths() {
    let lines = side_by_side("a\nb", "a");
    assert_eq!(lines.len(), 2);
    assert!(lines[1].changed);
    assert_eq!(lines[1].right, "");
}

#[test]
fn lossless_over_many_cases() {
    for (a, b) in [
        ("abc", "abd"),
        ("a b c", "a c"),
        ("", ""),
        ("Ω≈ç√", "Ω≈ç"),
        ("line1\nline2", "line1\nlineX"),
        ("%s items", "%s предметів"),
    ] {
        for gran in [Granularity::Word, Granularity::Char] {
            let ops = diff(a, b, gran);
            let (left, right) = apply_ops(&ops);
            assert_eq!(left, a, "{a:?} vs {b:?} ({gran:?})");
            assert_eq!(right, b, "{a:?} vs {b:?} ({gran:?})");
        }
    }
}
