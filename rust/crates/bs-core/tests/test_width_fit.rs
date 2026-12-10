//! Port of key tests from `tests/test_width_fit.py` — measurement exactness,
//! placeholder rendering, length-critical classification, widget inference,
//! and the scan behaviour. Plus `test_swf_widgets.py` essentials.

use bs_core::swf_widgets::{
    dedupe, parse_edit_text, parse_swf_text_fields, FontSizeSource, TextField, VariantOutcome,
    HEIGHT_TO_FONT_PX,
};
use bs_core::width_fit::{
    check_fit, infer_widget_key, is_length_critical, load_bundled_metrics, load_metrics_for_family,
    metrics_from_sources, render_text, scan_rows, Confidence, FontMetrics, ScanRow, WidgetSpec,
    DEFAULT_WIDGET, ROLE_BODY, ROLE_BOLD,
};
use std::collections::HashMap;

// ── placeholder rendering ────────────────────────────────────────────────────

#[test]
fn formatting_tags_render_as_nothing() {
    let (out, has_value) = render_text("<font size=\"18\">Hello</font><br>world");
    assert_eq!(out, "Helloworld");
    assert!(!has_value);
}

#[test]
fn value_placeholders_become_representative_text() {
    let (out, has_value) = render_text("<Alias=Player> has <mag> credits");
    assert_eq!(out, "Vasco has 25 credits");
    assert!(has_value);
}

#[test]
fn every_value_placeholder_form_is_substituted_and_flagged() {
    for text in [
        "<Alias=Player>",
        "[PLYR]",
        "<GlobalValue=Quest_Target>",
        "<mag>",
        "<dur>",
        "<area>",
        "<repetitions>",
        "<basename>",
        "<relat>",
        "%d",
        "%s",
        "%2$s",
        "{5}",
    ] {
        let (out, has_value) = render_text(&format!("x {text} y"));
        assert!(has_value, "{text} must be flagged");
        assert!(!out.contains(['<', '[', '{', '%']), "{text} left raw: {out}");
    }
}

#[test]
fn runtime_value_marks_the_result_approximate() {
    let metrics = FontMetrics::default();
    let widget = WidgetSpec {
        key: "button".into(),
        label: "Button".into(),
        budget_px: 300.0,
        font_px: 24.0,
        role: ROLE_BOLD.into(),
        uppercase: false,
        confidence: Confidence::Estimated,
        note: String::new(),
        family: String::new(),
    };
    let r = check_fit("<Alias=Player> ready", &widget, &metrics, "", 0, "1");
    assert!(r.has_runtime_value);
    assert!(r.is_approximate());
}

// ── length-critical classification ───────────────────────────────────────────

#[test]
fn short_labels_are_length_critical() {
    for text in ["Continue", "Отмена", "AP", "Ship Parts", "<Alias=Player> ready"] {
        assert!(is_length_critical(text), "{text}");
    }
}

#[test]
fn prose_and_multiline_are_not_length_critical() {
    for text in [
        "This is a long sentence with a period.",
        "Line one\nLine two",
        "",
        "Question? Yes!",
    ] {
        assert!(!is_length_critical(text), "{text:?}");
    }
}

#[test]
fn all_caps_label_infers_a_button() {
    assert_eq!(infer_widget_key("CONTINUE").as_deref(), Some("button"));
    assert_eq!(infer_widget_key("Scan").as_deref(), Some("tab"));
    assert_eq!(infer_widget_key("Ship Component Parts").as_deref(), Some(DEFAULT_WIDGET));
    assert_eq!(infer_widget_key("ПРИЙНЯТИ").as_deref(), Some("button"), "Cyrillic caps count too");
    assert_eq!(infer_widget_key("This is a full sentence, and it wraps."), None);
}

// ── measurement ──────────────────────────────────────────────────────────────

fn bundled_metrics() -> HashMap<String, FontMetrics> {
    let m = load_bundled_metrics();
    assert!(!m.is_empty(), "bundled Starfield fonts must load");
    m
}

#[test]
fn measure_sums_advances_times_pixel_size() {
    let metrics = bundled_metrics();
    let body = &metrics[ROLE_BODY];
    let w = body.measure("AB", 20.0);
    let expected = (body.advance('A') + body.advance('B')) * 20.0;
    assert!((w - expected).abs() < 1e-4);
}

#[test]
fn measure_scales_linearly_with_font_size() {
    let metrics = bundled_metrics();
    let body = &metrics[ROLE_BODY];
    let w20 = body.measure("Test", 20.0);
    let w40 = body.measure("Test", 40.0);
    assert!((w40 - w20 * 2.0).abs() < 1e-4);
}

#[test]
fn unknown_codepoint_falls_back_without_understating_width() {
    let metrics = bundled_metrics();
    let body = &metrics[ROLE_BODY];
    // A CJK codepoint is not in the Starfield faces.
    let w = body.measure("\u{4E00}", 20.0);
    assert!(w > 0.0, "fallback advance must not be zero");
    assert!((w - bs_core::width_fit::FALLBACK_ADVANCE * 20.0).abs() < 1e-4);
    assert!(body.coverage("\u{4E00}") < 1.0);
}

// ── overflow arithmetic ──────────────────────────────────────────────────────

#[test]
fn overflow_is_flagged_with_pixel_arithmetic() {
    let metrics = bundled_metrics();
    let body = &metrics[ROLE_BODY];
    let widget = WidgetSpec {
        key: "menu_item".into(),
        label: "Menu label".into(),
        budget_px: 50.0,
        font_px: 26.0,
        role: ROLE_BODY.into(),
        uppercase: false,
        confidence: Confidence::Estimated,
        note: String::new(),
        family: String::new(),
    };
    let r = check_fit("A longer menu entry label", &widget, body, "Short", 3, "77");
    assert!(!r.fits);
    assert_eq!(r.overflow_px(), r.width_px - 50.0);
    assert!(r.fill_ratio() > 1.0);
    // source_ratio is budget-independent
    let expected = r.width_px / body.measure("Short", 26.0);
    assert!((r.source_ratio() - expected).abs() < 1e-4);
}

#[test]
fn uppercase_widget_measures_the_transformed_text() {
    let metrics = bundled_metrics();
    let body = &metrics[ROLE_BODY];
    let widget = WidgetSpec {
        key: "button".into(),
        label: "Button".into(),
        budget_px: 300.0,
        font_px: 24.0,
        role: ROLE_BODY.into(),
        uppercase: true,
        confidence: Confidence::Estimated,
        note: String::new(),
        family: String::new(),
    };
    let r = check_fit("Scan", &widget, body, "scan", 0, "1");
    assert_eq!(r.rendered, "Scan");
    assert_eq!(r.width_px, body.measure("SCAN", 24.0));
    assert!(r.width_px > body.measure("scan", 24.0));
}

#[test]
fn with_budget_overrides_only_the_budget() {
    let widget = WidgetSpec {
        key: "button".into(),
        label: "Button".into(),
        budget_px: 300.0,
        font_px: 24.0,
        role: ROLE_BOLD.into(),
        uppercase: true,
        confidence: Confidence::Measured,
        note: "n".into(),
        family: "RF_55_M".into(),
    };
    let w2 = widget.with_budget(250.0);
    assert_eq!(w2.budget_px, 250.0);
    assert_eq!(w2.font_px, 24.0);
    assert_eq!(w2.confidence, Confidence::Measured);
    assert_eq!(w2.family, "RF_55_M");
}

#[test]
fn budgets_declare_their_provenance_honestly() {
    let specs = bs_core::width_fit::widgets();
    // Only the two HUD presets may claim MEASURED, and must cite their source.
    for (key, spec) in &specs {
        if spec.confidence == Confidence::Measured {
            assert!(
                *key == "hud_objective" || *key == "notification",
                "{key} must not claim MEASURED"
            );
            assert!(!spec.note.is_empty(), "{key} must cite its source field");
        } else {
            assert_eq!(spec.confidence, Confidence::Estimated, "{key}");
        }
    }
}

// ── family resolution ────────────────────────────────────────────────────────

#[test]
fn family_resolves_to_the_bundled_face() {
    let m = load_metrics_for_family("RF_55_M");
    assert!(m.is_some());
    let m = m.unwrap();
    assert_eq!(m.role, ROLE_BOLD);
    // Cyrillic available in the RF faces
    assert!(m.advances.contains_key(&('А' as u32)));
}

#[test]
fn unbundled_and_icon_fonts_are_refused_not_guessed() {
    assert!(load_metrics_for_family("Genesis Controller Buttons").is_none());
    assert!(load_metrics_for_family("Starfield_Grotesk_R").is_none());
}

#[test]
fn metrics_from_sources_refuses_metricless_fonts() {
    let source = bs_core::font_checker::FontSource {
        name: "NoLayout".into(),
        path: Default::default(),
        codepoints: [('A' as u32)].into_iter().collect(),
        source_type: "swf".into(),
        advances: HashMap::new(),
    };
    assert!(metrics_from_sources(&[source], ROLE_BODY, "").is_none());
}

// ── scan ─────────────────────────────────────────────────────────────────────

#[test]
fn scan_reports_only_overflowing_length_critical_rows() {
    let metrics = bundled_metrics();
    let rows = vec![
        ScanRow { id: "1".into(), original: "Scan".into(), translated: "Сканування".into() },
        ScanRow {
            id: "2".into(),
            original: "This is a long prose paragraph that wraps.".into(),
            translated: "Это длинный абзац прозы, который переносится.".into(),
        },
        ScanRow { id: "3".into(), original: "Continue".into(), translated: String::new() },
    ];
    let result = scan_rows(&rows, &metrics, None, None);
    assert_eq!(result.untranslated, 1);
    assert_eq!(result.skipped_prose, 1);
    assert_eq!(result.checked, 1);
    assert!(!result.font_name.is_empty());
}

#[test]
fn scan_sorts_worst_overflow_first() {
    let metrics = bundled_metrics();
    let mut budgets = bs_core::width_fit::widgets();
    budgets.insert("tab".to_string(), budgets["tab"].clone().with_budget(1.0));
    let rows = vec![
        ScanRow { id: "1".into(), original: "AP".into(), translated: "ЭНЕРГИЯ".into() },
        ScanRow { id: "2".into(), original: "Scan".into(), translated: "Сканировать".into() },
    ];
    let result = scan_rows(&rows, &metrics, Some(&budgets), Some("tab"));
    assert!(result.overflow_count() >= 1);
    // worst first
    for w in result.results.windows(2) {
        assert!(w[0].overflow_px() >= w[1].overflow_px());
    }
}

#[test]
fn widget_override_still_never_width_checks_prose() {
    let metrics = bundled_metrics();
    let rows = vec![ScanRow {
        id: "1".into(),
        original: "A prose sentence ends here.".into(),
        translated: "Предложение прозы заканчивается здесь.".into(),
    }];
    let result = scan_rows(&rows, &metrics, None, Some("button"));
    assert_eq!(result.checked, 0);
    assert_eq!(result.skipped_prose, 1);
}

#[test]
fn scan_without_any_metrics_reports_nothing_rather_than_guessing() {
    let empty = HashMap::new();
    let rows = vec![ScanRow { id: "1".into(), original: "AP".into(), translated: "ЭНЕРГИЯ".into() }];
    let result = scan_rows(&rows, &empty, None, None);
    assert_eq!(result.checked, 0);
    assert!(result.results.is_empty());
}

// ── swf_widgets: DefineEditText ──────────────────────────────────────────────

#[allow(clippy::too_many_arguments)] // mirrors the SWF field's optional chain
fn build_edit_text_body(
    char_id: u16,
    width_tw: i32,
    height_tw: i32,
    flags: u16,
    font_class: &str,
    font_height: Option<u16>,
    variable: &str,
    initial: &str,
) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&char_id.to_le_bytes());
    // RECT: nbits=15, xmin 0, xmax width_tw, ymin 0, ymax height_tw
    let mut bits = String::new();
    bits.push_str(&format!("{:05b}", 15));
    for v in [0i32, width_tw, 0, height_tw] {
        bits.push_str(&format!("{:015b}", (v as u32) & 0x7FFF));
    }
    while !bits.len().is_multiple_of(8) {
        bits.push('0');
    }
    for i in (0..bits.len()).step_by(8) {
        body.push(u8::from_str_radix(&bits[i..i + 8], 2).unwrap());
    }
    body.extend_from_slice(&flags.to_be_bytes());
    if flags & 0x0100 != 0 {
        body.extend_from_slice(&1u16.to_le_bytes()); // FontID
    }
    if flags & 0x0080 != 0 {
        body.extend_from_slice(font_class.as_bytes());
        body.push(0);
    }
    if flags & 0x0100 != 0 {
        body.extend_from_slice(&font_height.unwrap_or(0).to_le_bytes());
    }
    if flags & 0x0400 != 0 {
        body.extend_from_slice(&[0, 0, 0, 0]); // RGBA
    }
    if flags & 0x0200 != 0 {
        body.extend_from_slice(&100u16.to_le_bytes()); // MaxLength
    }
    if flags & 0x0020 != 0 {
        body.push(0); // Align
        body.extend_from_slice(&0u16.to_le_bytes()); // LeftMargin
        body.extend_from_slice(&0u16.to_le_bytes()); // RightMargin
        body.extend_from_slice(&0i16.to_le_bytes()); // Indent
        body.extend_from_slice(&0i16.to_le_bytes()); // Leading
    }
    body.extend_from_slice(variable.as_bytes());
    body.push(0);
    if flags & 0x8000 != 0 {
        body.extend_from_slice(initial.as_bytes());
        body.push(0);
    }
    body
}

#[test]
fn edit_text_decodes_bounds_and_declared_size() {
    // HasText(0x8000) | HasFont(0x0100) | HasFontClass(0x0080) | HasLayout(0x0020)
    let flags = 0x8000u16 | 0x0100 | 0x0080 | 0x0020;
    let body = build_edit_text_body(
        35,
        200 * 20,
        29 * 20,
        flags,
        "$MAIN_Font",
        Some(29 * 20),
        "Label_tf",
        "<p align=\"left\"><font size=\"18\">Hello</font></p>",
    );
    let raw = parse_edit_text(&body).expect("parses");
    assert_eq!(raw.char_id, 35);
    assert!((raw.width_px - 200.0).abs() < 1.0);
    assert!((raw.height_px - 29.0).abs() < 1.0);
    // FontHeight wins over the HTML size
    assert_eq!(raw.font_px, Some(29.0));
    assert_eq!(raw.font_class, "$MAIN_Font");
}

#[test]
fn starfield_convention_html_size_when_no_fontheight() {
    // HasText only — Starfield leaves HasFont clear
    let flags = 0x8000u16 | 0x0020;
    let body = build_edit_text_body(
        7,
        264 * 20,
        20 * 20,
        flags,
        "",
        None,
        "Location_tf",
        "<font size=\"18\">Location</font>",
    );
    let raw = parse_edit_text(&body).expect("parses");
    assert_eq!(raw.font_px, Some(18.0), "HTML initial text size is DECLARED");
    assert_eq!(raw.font_class, "", "no FontClass field, no HTML face");
}

#[test]
fn edit_text_optional_field_chain_does_not_misalign() {
    // HasTextColor + HasMaxLength present but skipped — everything after must
    // still decode correctly.
    let flags = 0x8000u16 | 0x0400 | 0x0200 | 0x0020;
    let body = build_edit_text_body(9, 100 * 20, 20 * 20, flags, "", None, "v", "x");
    let raw = parse_edit_text(&body).expect("parses despite optional fields");
    assert_eq!(raw.char_id, 9);
    assert!((raw.width_px - 100.0).abs() < 1.0);
}

#[test]
fn clips_true_only_when_no_multiline_wordwrap_autosize() {
    let flags = 0x8000u16 | 0x0020;
    let body = build_edit_text_body(1, 100 * 20, 20 * 20, flags, "", None, "v", "");
    let raw = parse_edit_text(&body).unwrap();
    assert!(!raw.multiline && !raw.word_wrap && !raw.auto_size);
}

#[test]
fn malformed_edit_text_returns_none() {
    assert!(parse_edit_text(&[0, 0]).is_none());
    assert!(parse_edit_text(b"").is_none());
}

#[test]
fn derived_font_size_from_height() {
    let fields = parse_swf_text_fields(
        &{
            // build a tiny FWS with one DefineEditText without HasFont
            let mut bytes: Vec<u8> = Vec::new();
            bytes.extend_from_slice(b"FWS");
            bytes.extend_from_slice(&[6, 0, 0, 0, 0]);
            let mut bits = String::new();
            bits.push_str(&format!("{:05b}", 0));
            bits.push('0'); // 0 bits RECT
            while !bits.len().is_multiple_of(8) {
                bits.push('0');
            }
            for i in (0..bits.len()).step_by(8) {
                bytes.push(u8::from_str_radix(&bits[i..i + 8], 2).unwrap());
            }
            bytes.extend_from_slice(&[0, 0, 0, 1]);
            let body = build_edit_text_body(
                5,
                400 * 20,
                (HEIGHT_TO_FONT_PX * 20.0 * 20.0) as i32, // height such that font ≈ 20px
                0x8000u16 | 0x0020,
                "",
                None,
                "tf",
                "",
            );
            let record = (37u16 << 6) | 0x3F;
            bytes.extend_from_slice(&record.to_le_bytes());
            bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&body);
            bytes.extend_from_slice(&[0, 0]);
            bytes
        },
        "testmenu",
    );
    assert_eq!(fields.len(), 1);
    let f = &fields[0];
    assert_eq!(f.font_size_source, Some(FontSizeSource::Derived));
    assert!(!f.is_exact());
    assert!((f.font_px - 20.0).abs() < 1.5, "derived from height: {}", f.font_px);
}

// ── widget spec from a real text field ───────────────────────────────────────

#[test]
fn widget_spec_from_real_field_measured_vs_derived() {
    let mut field = TextField {
        swf: "shipcrewmenu".into(),
        name: "Location_tf".into(),
        char_id: 12,
        width_px: 264.0,
        height_px: 24.4,
        left_margin_px: 4.0,
        right_margin_px: 4.0,
        font_class: "$MAIN_Font".into(),
        font_px: 18.0,
        font_size_source: Some(FontSizeSource::Declared),
        multiline: false,
        word_wrap: false,
        auto_size: false,
    };
    let spec = WidgetSpec::from_text_field(&field, "RF_35_M");
    assert_eq!(spec.confidence, Confidence::Measured);
    assert!((spec.budget_px - 256.0).abs() < 1e-4, "budget excludes margins");
    assert_eq!(spec.note, "$MAIN_Font → RF_35_M");
    assert!(spec.label.contains("shipcrewmenu"));

    field.font_size_source = Some(FontSizeSource::Derived);
    let spec2 = WidgetSpec::from_text_field(&field, "");
    assert_eq!(spec2.confidence, Confidence::Derived);
    assert!(spec2.note.contains("inferred from box height"));
}

// ── dedupe ───────────────────────────────────────────────────────────────────

#[test]
fn dedupe_collapses_identical_widgets() {
    let fields = vec![
        TextField { swf: "menu1".into(), name: "text_tf".into(), char_id: 1, width_px: 300.0, height_px: 30.0, left_margin_px: 0.0, right_margin_px: 0.0, font_class: "$MAIN".into(), font_px: 20.0, font_size_source: Some(FontSizeSource::Declared), ..Default::default() },
        TextField { swf: "menu2".into(), name: "text_tf".into(), char_id: 2, width_px: 300.0, height_px: 30.0, left_margin_px: 0.0, right_margin_px: 0.0, font_class: "$MAIN".into(), font_px: 20.0, font_size_source: Some(FontSizeSource::Declared), ..Default::default() },
        TextField { swf: "menu3".into(), name: "text_tf".into(), char_id: 3, width_px: 500.0, height_px: 30.0, left_margin_px: 0.0, right_margin_px: 0.0, font_class: "$MAIN".into(), font_px: 20.0, font_size_source: Some(FontSizeSource::Declared), ..Default::default() },
    ];
    let deduped = dedupe(&fields);
    assert_eq!(deduped.len(), 2);
}

// ── large-font variant logic ─────────────────────────────────────────────────

fn catalogue_with(fields: Vec<TextField>) -> bs_core::swf_widgets::WidgetCatalogue {
    bs_core::swf_widgets::WidgetCatalogue::new(fields.clone(), HashMap::new(), fields.len())
}

#[test]
fn capacity_em_distinguishes_two_builds_sharing_a_box() {
    let std_f = TextField { swf: "missionmenu".into(), name: "text_tf".into(), char_id: 1, width_px: 869.0, font_px: 18.0, ..Default::default() };
    let lrg_f = TextField { swf: "missionmenu_lrg".into(), name: "text_tf".into(), char_id: 2, width_px: 869.0, font_px: 48.0, ..Default::default() };
    // Same box, different font → different capacity.
    assert!(lrg_f.capacity_em() < std_f.capacity_em());
    let cat = catalogue_with(vec![std_f.clone(), lrg_f.clone()]);
    let (worst, outcome) = cat.worst_case_with_reason(&std_f);
    assert_eq!(outcome, VariantOutcome::Tighter);
    assert!(worst.is_large_font());
}

#[test]
fn variant_no_tighter_when_font_identical() {
    let std_f = TextField { swf: "somemenu".into(), name: "text_tf".into(), char_id: 1, width_px: 400.0, font_px: 20.0, ..Default::default() };
    let lrg_f = TextField { swf: "somemenu_lrg".into(), name: "text_tf".into(), char_id: 2, width_px: 400.0, font_px: 20.0, ..Default::default() };
    let cat = catalogue_with(vec![std_f.clone(), lrg_f]);
    let (worst, outcome) = cat.worst_case_with_reason(&std_f);
    assert_eq!(outcome, VariantOutcome::NoTighter);
    assert!(!worst.is_large_font(), "336 shipped widgets keep the same font");
}

#[test]
fn missionboard_shrinks_font_so_worst_case_swaps_back() {
    // missionboard › text_tf goes 49px → 26px in the large-font build.
    let std_f = TextField { swf: "missionboard".into(), name: "text_tf".into(), char_id: 1, width_px: 500.0, font_px: 49.0, ..Default::default() };
    let lrg_f = TextField { swf: "missionboard_lrg".into(), name: "text_tf".into(), char_id: 2, width_px: 500.0, font_px: 26.0, ..Default::default() };
    let cat = catalogue_with(vec![std_f.clone(), lrg_f]);
    let (worst, outcome) = cat.worst_case_with_reason(&std_f);
    assert_eq!(outcome, VariantOutcome::NoTighter);
    assert!(!worst.is_large_font());
}

#[test]
fn ambiguous_key_refuses_to_pair_and_reports_why() {
    // Two standard same-name fields of one menu with the same width, plus a
    // large-font twin: the key cannot resolve a 1:1 twin, so the pairing is
    // refused — but a twin *existing* must be reported as AMBIGUOUS, not
    // NO_VARIANT (a check that did not happen is not a menu without one).
    let a = TextField { swf: "chargenmenu".into(), name: "text_tf".into(), char_id: 1, width_px: 844.0, font_px: 29.0, ..Default::default() };
    let b = TextField { swf: "chargenmenu".into(), name: "text_tf".into(), char_id: 2, width_px: 844.0, font_px: 29.0, ..Default::default() };
    let lrg = TextField { swf: "chargenmenu_lrg".into(), name: "text_tf".into(), char_id: 3, width_px: 844.0, font_px: 29.0, ..Default::default() };
    let cat = catalogue_with(vec![a.clone(), b, lrg]);
    let (_, outcome) = cat.worst_case_with_reason(&a);
    assert_eq!(outcome, VariantOutcome::Ambiguous);
}

#[test]
fn no_variant_when_menu_ships_no_twin() {
    let a = TextField { swf: "lonemenu".into(), name: "text_tf".into(), char_id: 1, width_px: 300.0, font_px: 20.0, ..Default::default() };
    let cat = catalogue_with(vec![a.clone()]);
    let (worst, outcome) = cat.worst_case_with_reason(&a);
    assert_eq!(outcome, VariantOutcome::NoVariant);
    assert_eq!(worst.char_id, 1);
}

#[test]
fn variant_key_ignores_char_id_but_requires_same_width() {
    let a = TextField { swf: "m".into(), name: "text_tf".into(), char_id: 1, width_px: 300.0, font_px: 20.0, ..Default::default() };
    let b = TextField { swf: "m_lrg".into(), name: "text_tf".into(), char_id: 99, width_px: 300.0, font_px: 30.0, ..Default::default() };
    let c = TextField { swf: "m".into(), name: "text_tf".into(), char_id: 1, width_px: 200.0, font_px: 20.0, ..Default::default() };
    let cat = catalogue_with(vec![a.clone(), b.clone(), c]);
    // a pairs with b (different box width on c excludes it)
    let variants = cat.variants(&a);
    assert_eq!(variants.len(), 2);
    assert!(variants.iter().any(|f| f.is_large_font()));
}

#[test]
fn zero_width_fields_are_unmeasurable() {
    let f = TextField { swf: "x".into(), name: "runtime".into(), char_id: 1, width_px: 0.0, font_px: 20.0, ..Default::default() };
    assert!(!f.is_measurable());
    let cat = catalogue_with(vec![f]);
    assert!(cat.clipping().is_empty());
}
