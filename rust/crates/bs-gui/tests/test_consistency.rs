//! Tests for the consistency checker (same source, different translations).

use bs_gui::quality::find_inconsistencies;

fn row(id: &str, src: &str, tgt: &str) -> (String, String, String) {
    (id.into(), src.into(), tgt.into())
}

#[test]
fn finds_conflicting_translations() {
    let rows = vec![
        row("1", "Starborn", "Зоряний"),
        row("2", "Starborn", "Зоряні"),
        row("3", "Starborn", "Зоряний"),
        row("4", "Vanguard", "Авангард"),
        row("5", "Vanguard", "Авангард"),
    ];
    let groups = find_inconsistencies(&rows, 300, 2, 500);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].source, "Starborn");
    assert_eq!(groups[0].variant_count(), 2);
    assert_eq!(groups[0].total_rows(), 3);
}

#[test]
fn identical_translations_are_not_a_group() {
    let rows = vec![
        row("1", "Starborn", "Зоряний"),
        row("2", "Starborn", "Зоряний"),
    ];
    assert!(find_inconsistencies(&rows, 300, 2, 500).is_empty());
}

#[test]
fn untranslated_rows_are_skipped() {
    let rows = vec![
        row("1", "Starborn", "Starborn"), // untouched
        row("2", "Starborn", "Зоряний"),
        row("3", "Starborn", ""), // empty
    ];
    assert!(find_inconsistencies(&rows, 300, 2, 500).is_empty());
}

#[test]
fn long_sources_excluded() {
    let long = "word ".repeat(80);
    let rows = vec![
        row("1", &long, "а"),
        row("2", &long, "б"),
    ];
    assert!(find_inconsistencies(&rows, 300, 2, 500).is_empty());
    // With a generous cap it is found.
    assert_eq!(find_inconsistencies(&rows, 1000, 2, 500).len(), 1);
}

#[test]
fn sorted_by_variant_count_then_rows() {
    let rows = vec![
        row("1", "A", "x"),
        row("2", "A", "y"),
        row("3", "B", "p"),
        row("4", "B", "q"),
        row("5", "B", "r"),
    ];
    let groups = find_inconsistencies(&rows, 300, 2, 500);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].source, "B", "three variants sorts first");
    assert_eq!(groups[1].source, "A");
}

#[test]
fn respects_max_results() {
    let mut rows = Vec::new();
    for i in 0..10 {
        rows.push(row(&format!("{i}a"), &format!("S{i}"), "one"));
        rows.push(row(&format!("{i}b"), &format!("S{i}"), "two"));
    }
    assert_eq!(find_inconsistencies(&rows, 300, 2, 3).len(), 3);
}
