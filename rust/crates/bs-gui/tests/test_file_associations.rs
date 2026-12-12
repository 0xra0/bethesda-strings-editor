//! Tests for desktop integration (the plan as data, then a real install into a
//! temporary `$XDG_DATA_HOME`).

use bs_gui::file_associations::{
    desktop_entry_text, icon_name, install, mime_type_list, mime_types, mime_xml, plan_install,
    uninstall, EXTENSION_TYPES,
};

#[test]
fn extension_table_is_total_and_unambiguous() {
    for (ext, mime) in EXTENSION_TYPES {
        assert!(!ext.is_empty());
        assert!(mime.starts_with("application/x-bethesda-"));
    }
    let mut seen = std::collections::HashSet::new();
    for (ext, _) in EXTENSION_TYPES {
        assert!(seen.insert(*ext), "duplicate extension {ext}");
    }
}

#[test]
fn every_extension_is_covered_by_the_mime_xml() {
    let xml = mime_xml();
    for (ext, _) in EXTENSION_TYPES {
        assert!(xml.contains(&format!("*.{ext}")), "{ext} missing from XML");
    }
}

#[test]
fn icon_name_is_the_dashed_mime_type() {
    assert_eq!(
        icon_name("application/x-bethesda-strings"),
        "application-x-bethesda-strings"
    );
}

#[test]
fn mime_list_is_semicolon_terminated() {
    let list = mime_type_list();
    assert!(list.ends_with(';'));
    assert_eq!(list.matches(';').count(), mime_types().len());
}

#[test]
fn desktop_entry_has_one_exec_field_placeholder() {
    let text = desktop_entry_text("/usr/bin/bs-gui", "bethesda-strings-editor");
    assert!(text.contains("Exec=/usr/bin/bs-gui %f"));
    assert_eq!(text.matches("%f").count(), 1);
    assert!(text.contains("Icon=bethesda-strings-editor"));
    assert!(text.contains("MimeType=application/x-bethesda-strings;"));
    assert!(text.starts_with("[Desktop Entry]"));
}

#[test]
fn plan_targets_both_icon_contexts() {
    let plan = plan_install(std::path::Path::new("/home/u/.local/share"), &[48]);
    assert!(plan
        .desktop_file
        .ends_with("applications/bethesda-strings-editor.desktop"));
    assert!(plan
        .mime_file
        .ends_with("mime/packages/bethesda-strings-editor.xml"));
    assert!(!plan.icon_targets.is_empty());
    for (name, dir) in &plan.icon_targets {
        assert!(dir.to_string_lossy().contains("mimetypes"));
        assert!(!name.contains('/'), "icon name must be dashed: {name}");
    }
}

#[test]
fn install_then_uninstall_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let files = install(dir.path(), "/opt/bs-gui").expect("install");
    assert!(files
        .iter()
        .any(|f| f.ends_with("bethesda-strings-editor.desktop")));
    assert!(files
        .iter()
        .any(|f| f.ends_with("bethesda-strings-editor.xml")));

    let entry = std::fs::read_to_string(
        dir.path()
            .join("applications/bethesda-strings-editor.desktop"),
    )
    .unwrap();
    assert!(entry.contains("Exec=/opt/bs-gui %f"));

    uninstall(dir.path()).expect("uninstall");
    assert!(!dir
        .path()
        .join("applications/bethesda-strings-editor.desktop")
        .exists());
    assert!(!dir
        .path()
        .join("mime/packages/bethesda-strings-editor.xml")
        .exists());
}

// ── Windows plan (pure data, checked on Linux CI like the Python one) ───────

#[test]
fn windows_registry_plan_covers_every_extension_and_quotes_the_command() {
    use bs_gui::file_associations::{windows_command, windows_registry_plan, PROG_IDS};
    let plan = windows_registry_plan(
        &windows_command("C:\\Apps\\bs-gui.exe"),
        "C:\\Apps\\icon.ico,0",
        false,
    );
    // every ProgID gets description + DefaultIcon + open command
    for (description, prog_id, _) in PROG_IDS {
        assert!(plan
            .iter()
            .any(|(k, n, v)| k == *prog_id && n.is_empty() && v == *description));
        assert!(plan
            .iter()
            .any(|(k, _, _)| k == &format!(r"{prog_id}\DefaultIcon")));
        let command = plan
            .iter()
            .find(|(k, _, _)| k == &format!(r"{prog_id}\shell\open\command"))
            .map(|(_, _, v)| v.clone())
            .expect("open command");
        assert!(
            command.contains(r#""%1""#),
            "the %1 must be quoted: {command}"
        );
        assert!(command.contains("bs-gui.exe"));
    }
    // every extension appears under OpenWithProgids, and the default is NOT claimed
    for ext in [
        "strings",
        "dlstrings",
        "ilstrings",
        "esp",
        "esm",
        "esl",
        "ba2",
    ] {
        let key = format!(r".{ext}\OpenWithProgids");
        assert!(plan.iter().any(|(k, _, _)| *k == key), "{key} missing");
        assert!(
            !plan
                .iter()
                .any(|(k, n, _)| *k == format!(r".{ext}") && n.is_empty()),
            "default handler claimed without set_default"
        );
        assert!(
            plan.iter().all(|(k, _, _)| !k.starts_with('\\')),
            "reg.exe rejects subkeys with a leading backslash"
        );
    }
}

#[test]
fn windows_default_handler_is_only_claimed_when_asked() {
    use bs_gui::file_associations::windows_registry_plan;
    let plan = windows_registry_plan("cmd", "icon", true);
    for ext in ["strings", "esp", "ba2"] {
        assert!(
            plan.iter()
                .any(|(k, n, _)| *k == format!(r".{ext}") && n.is_empty() && true),
            ".{ext} default entry missing with set_default"
        );
    }
}

#[test]
fn windows_uninstall_removes_every_openwithprogids_value() {
    use bs_gui::file_associations::{windows_uninstall_values, PROG_IDS};
    let values = windows_uninstall_values();
    for (_, prog_id, extensions) in PROG_IDS {
        for ext in *extensions {
            assert!(
                values
                    .iter()
                    .any(|(k, v)| k == &format!(r".{ext}\OpenWithProgids") && v == prog_id),
                "{ext}/{prog_id} missing from uninstall plan"
            );
        }
    }
}
