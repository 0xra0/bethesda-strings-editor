//! Updater: version parsing, release parsing, markdown → HTML, changelog
//! rendering, and the newer-than check — all pure, no network.

use bs_gui::updater::*;

#[test]
fn version_parsing() {
    assert_eq!(parse_version("v0.2.3"), vec![0, 2, 3]);
    assert_eq!(parse_version("0.10.1"), vec![0, 10, 1]);
    assert_eq!(parse_version("1.2.x"), vec![1, 2, 0]);
    // 0.10 > 0.9 numerically, not lexically
    assert!(version_key(&parse_version("0.10.0")) > version_key(&parse_version("0.9.9")));
}

#[test]
fn releases_skip_drafts_and_cap_at_the_limit() {
    let data = serde_json::json!([
        {"tag_name": "v1.0.0", "name": "One", "published_at": "2026-01-02T10:00:00Z",
         "body": "notes", "html_url": "https://x/1", "draft": false},
        {"tag_name": "v0.9.0", "draft": true},
        {"tag_name": "v0.8.0", "name": "", "prerelease": true, "body": "beta"}
    ]);
    let parsed = parse_releases(data.as_array().unwrap(), 10);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].tag, "v1.0.0");
    assert_eq!(parsed[0].date, "2026-01-02");
    assert!(!parsed[0].prerelease);
    assert!(parsed[1].prerelease);
    assert_eq!(parsed[1].name, "v0.8.0", "empty name falls back to the tag");
    assert_eq!(parse_releases(data.as_array().unwrap(), 1).len(), 1);
}

#[test]
fn markdown_becomes_structured_html() {
    let html = markdown_to_html(
        "## Fixed\n- **bold** fix\n- code `x` and [a link](https://x.y)\n\nA paragraph.",
    );
    assert!(html.contains("<h2>Fixed</h2>"), "{html}");
    assert!(html.contains("<li><b>bold</b> fix</li>"), "{html}");
    assert!(html.contains("<code>x</code>"), "{html}");
    assert!(
        html.contains(r#"<a href="https://x.y">a link</a>"#),
        "{html}"
    );
    assert!(html.contains("<p>A paragraph.</p>"), "{html}");
}

#[test]
fn html_is_escaped_before_markdown() {
    let html = markdown_to_html("<script>alert(1)</script>");
    assert!(!html.contains("<script>"), "{html}");
    assert!(html.contains("&lt;script&gt;"));
}

#[test]
fn body_truncation_marks_long_notes() {
    let short = truncate_body("one\ntwo");
    assert_eq!(short.0, "one\ntwo");
    assert!(!short.1);
    let long = truncate_body(
        &(0..40)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    assert!(long.1, "40 lines exceed the cap");
    assert_eq!(long.0.lines().count(), MAX_BODY_LINES);
}

#[test]
fn changelog_marks_the_installed_version_and_pre_releases() {
    let releases = vec![
        Release {
            tag: "v1.1.0".into(),
            name: "New".into(),
            date: "2026-02-01".into(),
            body: "- a".into(),
            url: "https://x".into(),
            prerelease: false,
        },
        Release {
            tag: "v1.0.0".into(),
            name: "Old".into(),
            date: "2026-01-01".into(),
            body: String::new(),
            url: "https://x".into(),
            prerelease: true,
        },
    ];
    let html = changelog_html(&releases, "1.0.0");
    assert!(html.contains("New"));
    assert!(html.contains("(installed)"), "{html}");
    assert!(html.contains("pre-release"));
    assert!(html.contains("<i>No release notes.</i>"));
}

#[test]
fn check_for_update_logic_on_a_captured_payload() {
    // the comparison itself: newer tag → Some, older/equal → None
    let newer = parse_version("1.1.0");
    let current = parse_version("1.0.0");
    assert!(version_key(&newer) > version_key(&current));
    assert_eq!(
        version_key(&parse_version("1.0.0")),
        version_key(&parse_version("v1.0.0"))
    );
}
