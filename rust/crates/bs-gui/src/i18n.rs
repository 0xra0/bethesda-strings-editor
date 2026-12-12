//! UI localization — the egui counterpart of Python's QTranslator.
//!
//! Qt ships compiled `.qm` files; egui has no translator, so the source `.ts`
//! catalogs are exported to JSON by `scripts/export_ui_translations.py` and
//! embedded here. English falls back to the source string, and any string
//! missing from a catalog does the same (never a key or an empty label).

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// Display name → locale stored in settings. Matches `rust/i18n-source/*.ts`.
pub const LOCALES: &[(&str, &str)] = &[
    ("English", "en"),
    ("Ukrainian", "uk_UA"),
    ("German", "de_DE"),
    ("Spanish", "es_ES"),
    ("French", "fr_FR"),
    ("Korean", "ko_KR"),
    ("Polish", "pl_PL"),
    ("Czech", "cs_CZ"),
];

static STATE: OnceLock<RwLock<State>> = OnceLock::new();

#[derive(Default)]
struct State {
    locale: String,
    catalog: HashMap<String, String>,
}

fn state() -> &'static RwLock<State> {
    STATE.get_or_init(|| RwLock::new(State::default()))
}

fn normalize(locale: &str) -> String {
    locale.trim().replace('-', "_")
}

fn embedded(locale: &str) -> Option<&'static str> {
    match normalize(locale).as_str() {
        "uk_UA" => Some(include_str!("../i18n/uk_UA.json")),
        "de_DE" => Some(include_str!("../i18n/de_DE.json")),
        "es_ES" => Some(include_str!("../i18n/es_ES.json")),
        "fr_FR" => Some(include_str!("../i18n/fr_FR.json")),
        "ko_KR" => Some(include_str!("../i18n/ko_KR.json")),
        "pl_PL" => Some(include_str!("../i18n/pl_PL.json")),
        "cs_CZ" => Some(include_str!("../i18n/cs_CZ.json")),
        _ => None,
    }
}

/// Install a locale. An unknown code falls back to English (source strings).
pub fn set_locale(locale: &str) {
    let catalog = embedded(locale)
        .and_then(|text| serde_json::from_str::<HashMap<String, String>>(text).ok())
        .unwrap_or_default();
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    guard.locale = if embedded(locale).is_some() {
        normalize(locale)
    } else {
        "en".into()
    };
    guard.catalog = catalog;
}

pub fn current_locale() -> String {
    state()
        .read()
        .map(|g| g.locale.clone())
        .unwrap_or_else(|e| e.into_inner().locale.clone())
}

/// Translate a UI string, falling back to the source text if there is no
/// translation (the catalogs are not complete for Rust-only dialogs).
pub fn tr(source: &str) -> String {
    let clean = source.replace('&', "");
    let plain = clean.trim_end_matches(['…', '.', ':']).to_string();
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    let translated = [source, clean.as_str(), plain.as_str()]
        .into_iter()
        .find_map(|key| guard.catalog.get(key))
        .cloned()
        .unwrap_or_else(|| source.to_string());
    translated
}

/// Format a translated template with named `{key}` placeholders. Rust's
/// `format!` needs a literal, so UI strings with values use this helper.
pub fn tformat(template: &str, args: &[(&str, String)]) -> String {
    let mut out = tr(template);
    for (key, value) in args {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

/// Format a translated template with **positional** `{}` placeholders, filled
/// in order. Most status/error messages in the Rust UI use `{}` rather than
/// `{name}` (103 templates vs 260), so this keeps those call sites a
/// one-token change from `format!` instead of forcing every argument list to
/// be rewritten.
///
/// Substitution is done by splitting the *translated* template first, so an
/// argument that itself contains `{}` is never re-scanned — only real
/// placeholders in the template are filled. A template that asks for more
/// values than it was given keeps the literal `{}` rather than dropping text,
/// which is visible in the UI instead of silently truncating a message.
pub fn tformat_pos(template: &str, args: &[String]) -> String {
    let translated = tr(template);
    let mut parts = translated.split("{}");
    let mut out = String::with_capacity(translated.len());
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for (index, part) in parts.enumerate() {
        match args.get(index) {
            Some(value) => out.push_str(value),
            None => out.push_str("{}"),
        }
        out.push_str(part);
    }
    out
}

#[macro_export]
macro_rules! trf {
    ($fmt:literal $(, $key:ident = $value:expr)* $(,)?) => {{
        $crate::i18n::tformat(
            $fmt,
            &[$( (stringify!($key), $value.to_string()) ),*],
        )
    }};
}

/// Positional counterpart of [`trf!`]: `crate::trfp!("Saved {}", path)`.
#[macro_export]
macro_rules! trfp {
    ($fmt:literal $(, $arg:expr)* $(,)?) => {{
        // Collected into a `Vec` rather than a slice literal: with exactly one
        // argument clippy reads `&[x]` as a missed `slice::from_ref`, at every
        // call site, which is noise the macro would be responsible for.
        let args: ::std::vec::Vec<::std::string::String> =
            ::std::vec![$($arg.to_string()),*];
        $crate::i18n::tformat_pos($fmt, &args)
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uk_catalog_translates_menu_bar() {
        set_locale("uk_UA");
        assert_eq!(tr("File"), "Файл");
        assert_eq!(tr("Translation"), "Переклад");
        assert_eq!(tr("string with no translation"), "string with no translation");
        set_locale("en");
        assert_eq!(tr("File"), "File");
    }

    #[test]
    fn tformat_keeps_named_placeholders() {
        set_locale("en");
        assert_eq!(
            tformat("Total {total} · Left {left}", &[
                ("total", "3".into()),
                ("left", "2".into()),
            ]),
            "Total 3 · Left 2"
        );
    }

    #[test]
    fn tformat_pos_fills_in_order() {
        set_locale("en");
        assert_eq!(
            tformat_pos("Exported {} string(s) to {}", &["7".into(), "/tmp/a.txt".into()]),
            "Exported 7 string(s) to /tmp/a.txt"
        );
    }

    #[test]
    fn tformat_pos_does_not_rescan_substituted_values() {
        set_locale("en");
        // A path/value containing "{}" must survive verbatim rather than
        // consuming the next argument.
        assert_eq!(
            tformat_pos("Saved {} and {}", &["a{}b".into(), "c".into()]),
            "Saved a{}b and c"
        );
    }

    #[test]
    fn tformat_pos_keeps_placeholder_when_argument_missing() {
        set_locale("en");
        assert_eq!(tformat_pos("A {} B {}", &["x".into()]), "A x B {}");
    }

    #[test]
    fn tformat_pos_translates_the_template() {
        set_locale("uk_UA");
        // Catalog-driven substitution must use the translated template while
        // still filling the same number of holes. The Ukrainian rendering puts
        // the value last, so a naive "contains 12" check passes either way —
        // compare against the untranslated string instead.
        let out = tformat_pos("Translation memory loaded: {} entries", &["12".into()]);
        assert!(out.contains("12"), "value must be substituted: {out}");
        assert_ne!(out, "Translation memory loaded: 12 entries", "catalog not applied");
        assert!(out.contains("Пам’ять"), "expected Ukrainian template: {out}");
        set_locale("en");
    }

    /// Every `trf!`/`trfp!` template must resolve in all seven catalogs.
    ///
    /// `tr()` falls back to the English source silently, so a missing entry is
    /// invisible at runtime — the UI just stays English. This walks the real
    /// `format!` literals out of the crate source and demands a translation for
    /// each one, which is what stops the ~100 converted templates from drifting
    /// back out of the catalogs.
    #[test]
    fn every_ui_template_is_translated_in_every_catalog() {
        const SOURCES: &[&str] = &[
            include_str!("app.rs"),
            include_str!("batch_folder.rs"),
            include_str!("claude.rs"),
            include_str!("estimator.rs"),
            include_str!("nexusmods.rs"),
            include_str!("nexusmods_browser.rs"),
            include_str!("nexusmods_upload.rs"),
            include_str!("quality.rs"),
            include_str!("speaker_map.rs"),
            include_str!("tools_window.rs"),
        ];

        let mut templates: Vec<String> = Vec::new();
        for source in SOURCES {
            for line in source.lines() {
                let Some(pos) = line.find("crate::trf!(\"").or_else(|| line.find("crate::trfp!(\"")) else {
                    continue;
                };
                let rest = &line[pos..];
                let Some(open) = rest.find('"') else { continue };
                // Walk the literal honouring backslash escapes: several
                // templates legitimately contain `\"` (quoted session names),
                // and stopping at the first raw `"` truncated them to
                // `Deleted session \` — a key no catalog could ever hold.
                let body = &rest[open + 1..];
                let mut end = None;
                let mut escaped = false;
                for (index, ch) in body.char_indices() {
                    match ch {
                        _ if escaped => escaped = false,
                        '\\' => escaped = true,
                        '"' => {
                            end = Some(index);
                            break;
                        }
                        _ => {}
                    }
                }
                let Some(close) = end else { continue };
                templates.push(body[..close].replace("\\\"", "\""));
            }
        }
        templates.sort();
        templates.dedup();
        assert!(templates.len() > 90, "expected the converted templates, found {}", templates.len());

        for locale in ["uk_UA", "de_DE", "es_ES", "fr_FR", "ko_KR", "pl_PL", "cs_CZ"] {
            let json = embedded(locale).expect("catalog is embedded");
            let catalog: HashMap<String, String> =
                serde_json::from_str(json).expect("catalog parses");
            let missing: Vec<&String> = templates
                .iter()
                .filter(|t| !catalog.contains_key(t.as_str()))
                .collect();
            assert!(
                missing.is_empty(),
                "{locale} is missing {} template(s), e.g. {:?}",
                missing.len(),
                &missing[..missing.len().min(3)],
            );

            // A translation that drops or renames a placeholder renders the
            // literal `{n}` in the status bar, so check the holes survive.
            for template in &templates {
                let holes = |s: &str| {
                    let mut found: Vec<String> = s
                        .split('{')
                        .skip(1)
                        .filter_map(|chunk| chunk.split('}').next().map(str::to_string))
                        .collect();
                    found.sort();
                    found
                };
                assert_eq!(
                    holes(template),
                    holes(&catalog[template]),
                    "{locale}: placeholders changed in {template:?}",
                );
            }
        }
    }

    /// Every plain `tr("…")` UI string must resolve too.
    ///
    /// The guard above only walks `trf!`/`trfp!`; a literal passed straight to
    /// `tr()` was never checked, so a new control could ship English-only and
    /// nothing failed. Prose is the bulk of that set and is worth pinning.
    ///
    /// Three kinds of literal are deliberately excluded, because a catalog
    /// entry for them would be wrong rather than missing:
    ///   * **placeholders** with no letters (`00082C7A`, `🔍`, `https://…/mcp`)
    ///     — examples and icons, identical in every locale;
    ///   * **the English name in English** — `tr()` on a token whose translation
    ///     is itself is correct behaviour, not a gap;
    ///   * **test fixtures** (`string with no translation`), which exist to
    ///     prove the fallback works.
    #[test]
    fn every_plain_ui_string_is_translated_in_every_catalog() {
        const SOURCES: &[&str] = &[
            include_str!("app.rs"),
            include_str!("audio_panel.rs"),
            include_str!("batch_folder.rs"),
            include_str!("settings_window.rs"),
            include_str!("tools_window.rs"),
        ];

        // Prose-only: at least two letters and a space, which every real label
        // has and every icon/hex-example/URL does not.
        fn is_prose(s: &str) -> bool {
            let letters = s.chars().filter(|c| c.is_alphabetic()).count();
            letters >= 2 && s.contains(' ')
        }

        let mut strings: Vec<String> = Vec::new();
        for source in SOURCES {
            let bytes = source.as_bytes();
            let mut from = 0usize;
            while let Some(rel) = source[from..].find("tr(\"") {
                let open = from + rel + 3;
                // Skip `trf!("` / `trfp!("`: those carry placeholders the other
                // guard owns, and `trf!(` does not contain `tr("` anyway once
                // the callee path is accounted for.
                if open >= 4 && &source[open - 4..open] == "trf(" {
                    from = open;
                    continue;
                }
                let mut i = open + 1;
                let mut buf: Vec<u8> = Vec::new();
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' if i + 1 < bytes.len() => {
                            buf.push(bytes[i + 1]);
                            i += 2;
                        }
                        b'"' => break,
                        b => {
                            buf.push(b);
                            i += 1;
                        }
                    }
                }
                if let Ok(text) = String::from_utf8(buf) {
                    if is_prose(&text) {
                        strings.push(text);
                    }
                }
                from = i;
            }
        }
        strings.sort();
        strings.dedup();
        assert!(
            strings.len() > 150,
            "expected the plain UI strings, found {}",
            strings.len()
        );

        for locale in ["uk_UA", "de_DE", "es_ES", "fr_FR", "ko_KR", "pl_PL", "cs_CZ"] {
            let json = embedded(locale).expect("catalog is embedded");
            let catalog: HashMap<String, String> =
                serde_json::from_str(json).expect("catalog parses");
            let mut missing: Vec<&String> = strings
                .iter()
                .filter(|t| !catalog.contains_key(t.as_str()))
                .collect();
            missing.sort();
            assert!(
                missing.is_empty(),
                "{locale} is missing {} plain string(s), e.g. {:?}",
                missing.len(),
                &missing[..missing.len().min(5)],
            );
        }
    }

    #[test]
    fn hyphenated_and_unknown_locales_are_safe() {
        set_locale("uk-UA");
        assert_eq!(current_locale(), "uk_UA");
        set_locale("xx_XX");
        assert_eq!(current_locale(), "en");
    }
}
