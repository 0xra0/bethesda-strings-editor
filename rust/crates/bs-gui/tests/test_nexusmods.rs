//! Tests for the NexusMods client's response shaping (no network).

use bs_gui::nexusmods::{
    build_graphql_search, mod_page_url, parse_graphql_search, parse_iso_timestamp, parse_mod_files,
    parse_search_response, NexusClient, NexusModFile,
};

fn file(name: &str, file_name: &str) -> NexusModFile {
    NexusModFile {
        name: name.into(),
        file_name: file_name.into(),
        ..Default::default()
    }
}

#[test]
fn extension_classification() {
    assert!(file("Main file", "mod.strings").is_strings());
    assert!(file("Main file", "mod.DLSTRINGS").is_strings());
    assert!(!file("Main file", "mod.esp").is_strings());

    assert!(file("Plugin", "mod.esm").is_plugin());
    assert!(file("Plugin", "mod.ESL").is_plugin());

    assert!(file("Archive", "mod.ba2").is_container());
    assert!(file("Archive", "mod.zip").is_container());
    assert!(file("Archive", "mod.7z").is_container());
    assert!(!file("Text", "readme.txt").is_container());
}

#[test]
fn likely_translation_heuristic() {
    assert!(file("Ukrainian Translation", "uk.7z").likely_translation());
    assert!(file("Localisation", "x.zip").likely_translation());
    assert!(file("Something", "strings.ba2").likely_translation());
    assert!(!file("HD Textures", "textures.7z").likely_translation());
}

#[test]
fn graphql_query_escapes_quotes_and_backslashes() {
    let gql = build_graphql_search("starfield", r#"a"b\c"#);
    assert!(gql.contains(r#"a\"b\\c"#), "{gql}");
    assert!(gql.contains(r#"gameDomainName: [{ value: "starfield", op: EQUALS }]"#));
    assert!(gql.contains("nameStemmed"));
    assert!(gql.contains("count: 30"));
}

#[test]
fn graphql_response_parsed() {
    let body = serde_json::json!({
        "data": { "mods": { "nodes": [
            {
                "modId": 1234, "gameId": 4187, "name": "Ukrainian Localization",
                "summary": "Full UK translation", "author": "translator",
                "downloads": 5000, "endorsements": 250,
                "updatedAt": "2026-01-31T12:00:00Z",
                "thumbnailUrl": "https://example.test/thumb.jpg"
            }
        ]}}
    });
    let results = parse_graphql_search(&body, 0).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].mod_id, 1234);
    assert_eq!(results[0].name, "Ukrainian Localization");
    assert_eq!(results[0].endorsements, 250);
    assert!(results[0].updated_ts > 1_700_000_000);
}

#[test]
fn graphql_errors_surface() {
    let body = serde_json::json!({ "errors": [{ "message": "bad filter" }] });
    let err = parse_graphql_search(&body, 0).unwrap_err();
    assert!(err.0.contains("bad filter"), "{err}");
}

#[test]
fn graphql_falls_back_to_the_requested_game_id() {
    let body = serde_json::json!({
        "data": { "mods": { "nodes": [{ "modId": 1, "name": "x" }] }}
    });
    let results = parse_graphql_search(&body, 4187).unwrap();
    assert_eq!(results[0].game_id, 4187);
}

#[test]
fn legacy_search_response_parsed() {
    let body = serde_json::json!({
        "results": [{
            "mod_id": 99, "name": "Strings UK", "username": "u",
            "description": "desc", "game_id": 4187, "category_name": "Translations",
            "downloads": 10, "endorsements": 2, "updated_at": 1700000000,
            "thumbnail_url": ""
        }]
    });
    let results = parse_search_response(&body, 0);
    assert_eq!(results[0].mod_id, 99);
    assert_eq!(results[0].author, "u");
    assert_eq!(results[0].category, "Translations");
}

#[test]
fn old_version_and_archived_files_hidden() {
    let body = serde_json::json!({
        "files": [
            { "file_id": 1, "name": "Main", "file_name": "a.7z", "category_id": 1, "category_name": "MAIN" },
            { "file_id": 2, "name": "Old", "file_name": "b.7z", "category_id": 4, "category_name": "OLD_VERSION" },
            { "file_id": 3, "name": "Archived", "file_name": "c.7z", "category_id": 7, "category_name": "ARCHIVED" },
            { "file_id": 4, "name": "NamedOnly", "file_name": "d.7z", "category_id": 0, "category_name": "archived" }
        ]
    });
    let files = parse_mod_files(&body);
    assert_eq!(files.len(), 1, "only the live file survives: {files:?}");
    assert_eq!(files[0].file_id, 1);
}

#[test]
fn translation_files_sort_first_then_newest() {
    let body = serde_json::json!({
        "files": [
            { "file_id": 1, "name": "HD Textures", "file_name": "tex.7z", "uploaded_timestamp": 900 },
            { "file_id": 2, "name": "Patch", "file_name": "patch.7z", "uploaded_timestamp": 950 },
            { "file_id": 3, "name": "Ukrainian Translation", "file_name": "uk.7z", "uploaded_timestamp": 100 },
            { "file_id": 4, "name": "Polish Strings", "file_name": "pl.7z", "uploaded_timestamp": 200 }
        ]
    });
    let files = parse_mod_files(&body);
    assert_eq!(files[0].file_id, 4, "newest translation first");
    assert_eq!(files[1].file_id, 3);
    assert_eq!(files[2].file_id, 2, "then non-translations, newest first");
    assert_eq!(files[3].file_id, 1);
}

#[test]
fn mod_page_url_is_canonical() {
    assert_eq!(
        mod_page_url("starfield", 1234),
        "https://www.nexusmods.com/starfield/mods/1234"
    );
}

#[test]
fn iso_timestamp_parsing() {
    // 2026-01-31T12:00:00Z
    assert_eq!(parse_iso_timestamp("2026-01-31T12:00:00Z"), 1769860800);
    assert_eq!(parse_iso_timestamp("garbage"), 0);
    assert_eq!(parse_iso_timestamp(""), 0);
}

#[test]
fn client_requires_an_api_key() {
    assert!(NexusClient::new("").is_err());
    assert!(NexusClient::new("key").is_ok());
}

// ── SSO (pure parts) ─────────────────────────────────────────────────────────

#[test]
fn sso_frame_round_trip_with_a_fixed_mask() {
    use bs_gui::nexusmods_sso::{decode_frame, encode_frame};
    let payload = br#"{"id":"abc","protocol":2}"#;
    let frame = encode_frame(payload, 0x1, Some([0xAA, 0xBB, 0xCC, 0xDD]));
    // FIN+opcode, then MASK=1|len
    assert_eq!(frame[0], 0x81);
    assert_eq!(frame[1], 0x80 | payload.len() as u8);
    let (opcode, decoded, consumed) = decode_frame(&frame).expect("full frame");
    assert_eq!(opcode, 0x1);
    assert_eq!(decoded.as_slice(), payload.as_slice());
    assert_eq!(consumed, frame.len());
}

#[test]
fn sso_frame_handles_extended_lengths_and_partial_reads() {
    use bs_gui::nexusmods_sso::{decode_frame, encode_frame};
    // 16-bit length
    let big = vec![b'x'; 300];
    let frame = encode_frame(&big, 0x1, Some([1, 2, 3, 4]));
    assert_eq!(frame[1] & 0x7F, 126);
    assert_eq!(decode_frame(&frame).unwrap().1.len(), 300);
    // truncated read yields None, not a wrong parse
    assert!(decode_frame(&frame[..5]).is_none());
    // 64-bit length
    let huge = vec![b'y'; 70_000];
    let frame64 = encode_frame(&huge, 0x1, Some([1, 2, 3, 4]));
    assert_eq!(frame64[1] & 0x7F, 127);
    assert_eq!(decode_frame(&frame64).unwrap().1.len(), 70_000);
}

#[test]
fn sso_url_carries_id_and_slug() {
    use bs_gui::nexusmods_sso::build_sso_url;
    let url = build_sso_url("uuid-1", "my-slug");
    assert_eq!(
        url,
        "https://www.nexusmods.com/sso?id=uuid-1&application=my-slug"
    );
}

#[test]
fn sso_slug_env_override_and_default() {
    use bs_gui::nexusmods_sso::{application_slug, DEFAULT_SLUG};
    std::env::remove_var("NEXUSMODS_SSO_SLUG");
    assert_eq!(
        application_slug(),
        DEFAULT_SLUG,
        "the registered slug is the default"
    );
    std::env::set_var("NEXUSMODS_SSO_SLUG", " custom-slug ");
    assert_eq!(application_slug(), "custom-slug", "env override is trimmed");
    std::env::remove_var("NEXUSMODS_SSO_SLUG");
}

#[test]
fn sso_id_is_a_uuid_v4() {
    use bs_gui::nexusmods_sso::new_sso_id;
    let id = new_sso_id();
    let parts: Vec<&str> = id.split('-').collect();
    assert_eq!(parts.len(), 5);
    assert_eq!(
        parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
        vec![8, 4, 4, 4, 12]
    );
    assert!(parts[2].starts_with('4'), "version nibble: {id}");
    assert!(
        matches!(parts[3].chars().next(), Some('8' | '9' | 'a' | 'b')),
        "variant nibble: {id}"
    );
}
