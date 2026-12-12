//! UI localization — the egui counterpart of Python's QTranslator.
//!
//! Qt ships compiled `.qm` files; egui has no translator, so the source `.ts`
//! catalogs are exported to JSON by `scripts/export_ui_translations.py` and
//! embedded here. English falls back to the source string, and any string
//! missing from a catalog does the same (never a key or an empty label).

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// Display name → locale stored in settings. Matches `gui/translations/*.ts`.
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

#[macro_export]
macro_rules! trf {
    ($fmt:literal $(, $key:ident = $value:expr)* $(,)?) => {{
        $crate::i18n::tformat(
            $fmt,
            &[$( (stringify!($key), $value.to_string()) ),*],
        )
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
    fn hyphenated_and_unknown_locales_are_safe() {
        set_locale("uk-UA");
        assert_eq!(current_locale(), "uk_UA");
        set_locale("xx_XX");
        assert_eq!(current_locale(), "en");
    }
}
