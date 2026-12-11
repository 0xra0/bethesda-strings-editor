//! Tests for the glossary manager port (`gui/glossary.py`).

use bs_gui::glossary::{Glossary, GlossaryEntry, GlossaryManager};
use std::path::Path;

fn entry(source: &str, target: &str) -> GlossaryEntry {
    let mut e = GlossaryEntry::new(source, target);
    e.category = "Test".into();
    e
}

fn temp_glossary(terms: &[(&str, &str)]) -> Glossary {
    let mut g = Glossary::new(None, "Test");
    for (s, t) in terms {
        g.add_entry(entry(s, t));
    }
    g
}

#[test]
fn crud_and_order() {
    let mut g = temp_glossary(&[("Starborn", "Зоряний")]);
    let e2 = entry("Constellation", "Сузір'я");
    let id2 = e2.id.clone();
    g.add_entry(e2);
    assert_eq!(g.len(), 2);
    // Insertion order preserved.
    let names: Vec<&str> = g.entries().iter().map(|e| e.source_term.as_str()).collect();
    assert_eq!(names, ["Starborn", "Constellation"]);

    g.update_entry({
        let mut e = entry("Starborn", "Зоряні");
        e.id = g.entries()[0].id.clone();
        e
    });
    assert_eq!(g.entries()[0].target_term, "Зоряні");

    g.remove_entry(&id2);
    assert_eq!(g.len(), 1);

    g.clear();
    assert!(g.is_empty());
}

#[test]
fn search_and_categories() {
    let g = temp_glossary(&[("Starborn", "Зоряний"), ("Vanguard", "Авангард")]);
    assert_eq!(g.search("").len(), 2);
    assert_eq!(g.search("зОРя".len().to_string().as_str()).len(), 0);
    // case-insensitive across source and target
    assert_eq!(g.search("starborn").len(), 1);
    assert_eq!(g.search("авангард").len(), 1);
    assert!(g.categories().contains(&"Test".to_string()));
    assert_eq!(g.filter_by_category("Test").len(), 2);
    assert_eq!(g.filter_by_category("Other").len(), 0);
}

#[test]
fn find_terms_word_boundaries() {
    let g = temp_glossary(&[("AI", "ШІ"), ("Crimson Fleet", "Багровий флот")]);
    let hits = g.find_terms_in_text("The AI patrols MAIL ships of the Crimson Fleet.");
    // "AI" must not match inside "MAIL".
    let terms: Vec<&str> = hits
        .iter()
        .filter_map(|h| g.get_entry(&h.2).map(|e| e.source_term.as_str()))
        .collect();
    assert!(terms.contains(&"AI"));
    assert!(terms.contains(&"Crimson Fleet"));
    assert_eq!(terms.len(), 2);
}

#[test]
fn longer_term_shadows_shorter() {
    let g = temp_glossary(&[("Fleet", "Флот"), ("Crimson Fleet", "Багровий флот")]);
    let hits = g.find_terms_in_text("Join the Crimson Fleet today.");
    let terms: Vec<&str> = hits
        .iter()
        .filter_map(|h| g.get_entry(&h.2).map(|e| e.source_term.as_str()))
        .collect();
    assert!(terms.contains(&"Crimson Fleet"));
    assert!(
        !terms.contains(&"Fleet"),
        "shorter sub-match must be shadowed"
    );
}

#[test]
fn json_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("glossary.json");

    let g = temp_glossary(&[("Starborn", "Зоряний")]);
    g.save_json(Some(&path)).unwrap();

    let g2 = Glossary::new(Some(path.clone()), "Roundtrip");
    assert_eq!(g2.len(), 1);
    assert_eq!(g2.entries()[0].target_term, "Зоряний");
    assert_eq!(g2.path.as_deref(), Some(path.as_path()));
    assert_eq!(g2.label, "Roundtrip");
}

#[test]
fn csv_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("glossary.csv");

    let g = temp_glossary(&[("Starborn", "Зоряний"), ("Comma, Term", "Ціль, з комою")]);
    g.export_csv(&path).unwrap();

    let mut g2 = Glossary::new(None, "CSV");
    let count = g2.import_csv(&path).unwrap();
    assert_eq!(count, 2);
    assert_eq!(g2.entries()[0].source_term, "Starborn");
    // Quoted field with a comma round-trips.
    assert!(g2.entries().iter().any(|e| e.source_term == "Comma, Term"));
}

#[test]
fn csv_accepts_bom_and_alias_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("g.csv");
    std::fs::write(&path, "\u{FEFF}Source,Target\nStarborn,Зоряний\n").unwrap();
    let mut g = Glossary::new(None, "CSV");
    assert_eq!(g.import_csv(&path).unwrap(), 1);
    assert_eq!(g.entries()[0].target_term, "Зоряний");
}

#[test]
fn tbx_import() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("g.tbx");
    std::fs::write(
        &path,
        r#"<?xml version="1.0"?>
<tbx>
  <termEntry>
    <langSec xml:lang="en"><term>Starborn</term></langSec>
    <langSec xml:lang="uk"><term>Зоряний</term></langSec>
  </termEntry>
  <termEntry>
    <langSec xml:lang="en"><term>Settled Systems</term></langSec>
    <langSec xml:lang="uk"><term>Освоєні Системи</term></langSec>
  </termEntry>
</tbx>"#,
    )
    .unwrap();
    let mut g = Glossary::new(None, "TBX");
    assert_eq!(g.import_tbx(&path).unwrap(), 2);
    assert_eq!(g.entries()[0].source_term, "Starborn");
    assert_eq!(g.entries()[1].target_term, "Освоєні Системи");

    // Export → reimport round-trips.
    let out = dir.path().join("out.tbx");
    g.export_tbx(&out).unwrap();
    let mut g2 = Glossary::new(None, "TBX2");
    assert_eq!(g2.import_tbx(&out).unwrap(), 2);
}

#[test]
fn manager_project_shadows_global() {
    let dir = tempfile::tempdir().unwrap();
    let config_dir = dir.path().join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let mut mgr = GlossaryManager::new(&config_dir);

    mgr.global_glossary
        .add_entry(entry("Settled Systems", "Глобальний переклад"));
    // Simulate a loaded project glossary.
    let mut project = Glossary::new(None, "proj");
    project.add_entry(entry("Settled Systems", "Проєктний переклад"));
    mgr.project_glossary = Some(project);

    let snippet = mgr.build_prompt_snippet("Welcome to the Settled Systems.");
    assert!(
        snippet.contains("Проєктний переклад"),
        "project entry shadows global: {snippet}"
    );
    assert!(!snippet.contains("Глобальний переклад"));
}

#[test]
fn validate_translation_reports_missing_terms() {
    let dir = tempfile::tempdir().unwrap();
    let mut mgr = GlossaryManager::new(dir.path());
    mgr.global_glossary.add_entry(entry("Starborn", "Зоряний"));
    mgr.global_glossary.add_entry(entry("Vanguard", "Авангард"));

    // "Зоряний" present, "Авангард" missing → one issue.
    let issues = mgr.validate_translation(
        "The Starborn and the Vanguard clash.",
        "Зоряний і хтось інший.",
    );
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].source_term, "Vanguard");

    // Fully compliant translation → no issues.
    let issues = mgr.validate_translation(
        "The Starborn and the Vanguard clash.",
        "Зоряний і Авангард стикаються.",
    );
    assert!(issues.is_empty());

    // Terms without a target are never checked.
    mgr.global_glossary.add_entry(entry("NoTarget", ""));
    let issues = mgr.validate_translation("NoTarget appears.", "щось інше");
    assert!(issues.is_empty());
}

#[test]
fn prompt_snippet_format_and_empty() {
    let dir = tempfile::tempdir().unwrap();
    let mut mgr = GlossaryManager::new(dir.path());
    assert_eq!(mgr.build_prompt_snippet("nothing matches here"), "");

    mgr.global_glossary.add_entry(entry("Starborn", "Зоряний"));
    let snippet = mgr.build_prompt_snippet("A Starborn arrives.");
    assert_eq!(snippet, "  Starborn → Зоряний");
}

#[test]
fn project_glossary_path_derivation() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("starfield_en.strings");
    let mut mgr = GlossaryManager::new(dir.path());
    let proj = mgr.load_project_glossary(&source);
    assert_eq!(
        proj.path.as_deref(),
        Some(Path::new(
            dir.path().join("starfield_en.glossary.json").as_os_str()
        ))
    );
    assert_eq!(proj.label, "starfield_en.strings");
    mgr.clear_project_glossary();
    assert!(mgr.project_glossary.is_none());
}

#[test]
fn all_entries_tagged_by_scope() {
    let dir = tempfile::tempdir().unwrap();
    let mut mgr = GlossaryManager::new(dir.path());
    mgr.global_glossary.add_entry(entry("Global", "Г"));
    let mut project = Glossary::new(None, "proj");
    project.add_entry(entry("Project", "П"));
    mgr.project_glossary = Some(project);

    let all = mgr.all_entries();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].0, "global");
    assert_eq!(all[1].0, "project");
}
