//! Tests for `nexusmods_browser` + `nexusmods_upload` pure helpers.

use bs_gui::nexusmods_browser::{fmt_count, fmt_date, fmt_size, GAMES};

#[test]
fn games_table_matches_the_python_dict() {
    // (name, domain, id) rows — pinned so a typo in a domain slug fails here
    assert_eq!(GAMES.len(), 6);
    assert_eq!(GAMES[0], ("Starfield", "starfield", 4853));
    assert_eq!(
        GAMES[1],
        ("Skyrim Special Edition", "skyrimspecialedition", 1704)
    );
    assert_eq!(GAMES[2], ("Skyrim (Legendary Edition)", "skyrim", 110));
    assert_eq!(GAMES[3], ("Fallout 4", "fallout4", 1151));
    assert_eq!(GAMES[4], ("Fallout: New Vegas", "falloutnv", 130));
    assert_eq!(GAMES[5], ("Oblivion", "oblivion", 101));
}

#[test]
fn counts_use_the_k_suffix_like_python() {
    assert_eq!(fmt_count(0), "0");
    assert_eq!(fmt_count(999), "999");
    assert_eq!(fmt_count(1000), "1.0k");
    assert_eq!(fmt_count(1234), "1.2k");
    assert_eq!(fmt_count(12_345), "12.3k");
}

#[test]
fn thousands_get_separators() {
    assert_eq!(bs_gui::nexusmods_browser::comma(0), "0");
    assert_eq!(bs_gui::nexusmods_browser::comma(7), "7");
    assert_eq!(bs_gui::nexusmods_browser::comma(999), "999");
    assert_eq!(bs_gui::nexusmods_browser::comma(1000), "1,000");
    assert_eq!(bs_gui::nexusmods_browser::comma(1_234_567), "1,234,567");
    assert_eq!(bs_gui::nexusmods_browser::comma(-12_345), "-12,345");
}

#[test]
fn sizes_switch_to_mb_over_1024kb() {
    assert_eq!(fmt_size(0), "0 KB");
    assert_eq!(fmt_size(800), "800 KB");
    assert_eq!(fmt_size(1025), "1.0 MB");
    assert_eq!(fmt_size(2560), "2.5 MB");
}

#[test]
fn dates_render_as_utc_iso_and_unset_is_a_dash() {
    assert_eq!(fmt_date(0), "—");
    assert_eq!(fmt_date(-5), "—");
    // 2024-03-15 12:00:00 UTC = 1710504000
    assert_eq!(fmt_date(1_710_504_000), "2024-03-15");
    // 1970-01-01
    assert_eq!(fmt_date(43_200), "1970-01-01");
    // 2000-02-29 leap day: 951782400 (951868800 would be 2000-03-01)
    assert_eq!(fmt_date(951_782_400), "2000-02-29");
    assert_eq!(fmt_date(951_868_800), "2000-03-01");
}

#[test]
fn zip_extraction_pulls_only_wanted_extensions() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("bundle.zip");
    let file = std::fs::File::create(&zip_path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    zip.start_file(
        "mytranslation_de.strings",
        zip::write::FileOptions::default(),
    )
    .unwrap();
    zip.write_all(b"\x00\x00\x00\x00hi").unwrap();
    zip.start_file("readme.txt", zip::write::FileOptions::default())
        .unwrap();
    zip.write_all(b"not wanted").unwrap();
    zip.start_file("sub/plugin.esp", zip::write::FileOptions::default())
        .unwrap();
    zip.write_all(b"TES4").unwrap();
    drop(zip);

    let out = dir.path().join("out");
    let strings = bs_gui::nexusmods_browser::extract_archive_for_test(
        &zip_path,
        &out,
        bs_gui::nexusmods::STRINGS_EXTS,
    );
    assert_eq!(
        strings.len(),
        1,
        "only the .strings member matches: {strings:?}"
    );
    assert!(strings[0].ends_with("mytranslation_de.strings"));

    let plugins = bs_gui::nexusmods_browser::extract_archive_for_test(
        &zip_path,
        &out,
        bs_gui::nexusmods::PLUGIN_EXTS,
    );
    assert_eq!(plugins.len(), 1);
    assert!(plugins[0].ends_with("plugin.esp"));
}

#[test]
fn upload_xml_lists_parts_in_order() {
    let xml = bs_gui::nexusmods_upload::complete_multipart_xml(&[(2, "etag-b"), (1, "etag-a")]);
    assert!(xml.starts_with("<CompleteMultipartUpload>"));
    assert!(xml.contains("<Part><PartNumber>2</PartNumber><ETag>etag-b</ETag></Part>"));
    assert!(xml.contains("<Part><PartNumber>1</PartNumber><ETag>etag-a</ETag></Part>"));
    assert!(xml.ends_with("</CompleteMultipartUpload>"));
    // part order must follow the caller's list — the uploader sorts first
    let idx_2 = xml.find("PartNumber>2").unwrap();
    let idx_1 = xml.find("PartNumber>1").unwrap();
    assert!(idx_2 < idx_1);
}

#[test]
fn uploader_progress_slot_starts_at_zero() {
    let uploader = bs_gui::nexusmods_upload::NexusModsUploader::new("key");
    assert_eq!(
        uploader
            .progress_bytes
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
}
