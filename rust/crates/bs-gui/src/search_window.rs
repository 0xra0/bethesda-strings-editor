//! Find & Replace window — the UI half of `advanced_search.rs` (the engine is
//! the port of `gui/advanced_search_dialog.py`).
//!
//! The app previously listed "Advanced Search…" in the command palette while
//! nothing opened: the module was compiled but unreferenced. This window is
//! what that palette entry now opens (and `Ctrl+F` in the app).

use crate::advanced_search::{Column, SearchQuery, SearchRow, StatusFilter};
use crate::i18n::tr;

/// What the window asks the app to do after this frame.
pub enum SearchAction {
    /// Select this row in the table.
    Jump(usize),
    /// Apply these `(row index, new translation)` pairs.
    Replace(Vec<(usize, String)>),
}

#[derive(Default)]
pub struct SearchState {
    pub open: bool,
    pub text: String,
    pub id_text: String,
    pub column: Column,
    pub status: StatusFilter,
    pub is_regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub replacement: String,
    pub results: Vec<usize>,
    pub stale: bool,
}

impl SearchState {
    fn query(&self) -> SearchQuery {
        SearchQuery {
            text: self.text.clone(),
            id_text: self.id_text.clone(),
            column: self.column,
            status: self.status,
            is_regex: self.is_regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
        }
    }
}

impl SearchState {
    /// Run the search against the current rows.
    fn run(&mut self, rows: &[(String, String, String)]) {
        let search_rows: Vec<SearchRow> = rows
            .iter()
            .map(|(id, source, translation)| SearchRow {
                id_hex: id.clone(),
                source: source.clone(),
                translation: translation.clone(),
                translated: !translation.trim().is_empty(),
            })
            .collect();
        self.results = crate::advanced_search::perform_search(&self.query(), &search_rows);
        self.stale = false;
    }
}

/// Draw the search window. `rows` is `(id hex, source, translation)` for every
/// table row, in table order.
pub fn draw(
    ctx: &egui::Context,
    state: &mut SearchState,
    rows: &[(String, String, String)],
) -> Option<SearchAction> {
    if !state.open {
        return None;
    }
    // First frame after opening (or after the table changed): run once.
    if state.stale || (state.results.is_empty() && !state.text.is_empty()) {
        state.run(rows);
    }
    let mut open = state.open;
    let mut action: Option<SearchAction> = None;

    egui::Window::new("Find & Replace")
        .open(&mut open)
        .default_width(760.0)
        .default_height(520.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Text:"));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.text)
                            .hint_text(tr("Search text…"))
                            .desired_width(280.0),
                    )
                    .changed()
                {
                    state.stale = true;
                }
                ui.label(tr("ID:"));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.id_text)
                            .hint_text(tr("0x12345 / 74565 / 00012345"))
                            .desired_width(150.0),
                    )
                    .changed()
                {
                    state.stale = true;
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .selectable_value(&mut state.column, Column::Both, "Source+Translation")
                    .clicked()
                {
                    state.stale = true;
                }
                if ui
                    .selectable_value(&mut state.column, Column::Source, "Source")
                    .clicked()
                {
                    state.stale = true;
                }
                if ui
                    .selectable_value(&mut state.column, Column::Translation, "Translation")
                    .clicked()
                {
                    state.stale = true;
                }
                if ui
                    .selectable_value(&mut state.column, Column::All, "All columns")
                    .clicked()
                {
                    state.stale = true;
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .selectable_value(&mut state.status, StatusFilter::Any, "Any status")
                    .clicked()
                {
                    state.stale = true;
                }
                if ui
                    .selectable_value(&mut state.status, StatusFilter::Translated, "Translated")
                    .clicked()
                {
                    state.stale = true;
                }
                if ui
                    .selectable_value(
                        &mut state.status,
                        StatusFilter::NotTranslated,
                        "Untranslated",
                    )
                    .clicked()
                {
                    state.stale = true;
                }
                ui.separator();
                if ui.checkbox(&mut state.is_regex, tr("Regex")).changed() {
                    state.stale = true;
                }
                if ui.checkbox(&mut state.case_sensitive, tr("Case")).changed() {
                    state.stale = true;
                }
                if ui.checkbox(&mut state.whole_word, tr("Whole word")).changed() {
                    state.stale = true;
                }
            });
            ui.horizontal(|ui| {
                if ui.button(tr("🔍 Find")).clicked() {
                    state.stale = true;
                }
                ui.separator();
                ui.label(tr("Replace with:"));
                ui.add(egui::TextEdit::singleline(&mut state.replacement).desired_width(220.0));
                let has_regex_group = state.is_regex && state.replacement.contains('$');
                if ui
                    .add_enabled(
                        !state.results.is_empty() && (!has_regex_group || state.is_regex),
                        egui::Button::new(tr("Replace in results")),
                    )
                    .on_hover_text(
                        "Replaces in the translation column of every matching row. \
                         Regex mode supports $1 group references.",
                    )
                    .clicked()
                {
                    let query = state.query();
                    let mut current: Vec<(usize, String)> = state
                        .results
                        .iter()
                        .filter_map(|&i| {
                            rows.get(i)
                                .map(|(_, _, translation)| (i, translation.clone()))
                        })
                        .collect();
                    let changed = crate::advanced_search::perform_replace(
                        &query,
                        &mut current,
                        &state.replacement,
                    );
                    if !changed.is_empty() {
                        let pairs = current
                            .iter()
                            .filter(|(i, text)| {
                                rows.get(*i).map(|(_, _, t)| t != text).unwrap_or(false)
                            })
                            .map(|(i, t)| (*i, t.clone()))
                            .collect();
                        action = Some(SearchAction::Replace(pairs));
                        state.stale = true;
                    }
                }
            });
            ui.separator();
            if state.stale {
                state.run(rows);
            }
            ui.label(
                egui::RichText::new(format!(
                    "{} match(es) of {} row(s)",
                    state.results.len(),
                    rows.len()
                ))
                .small()
                .weak(),
            );
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    egui::Grid::new("search_results")
                        .num_columns(4)
                        .striped(true)
                        .show(ui, |ui| {
                            ui.strong("ID");
                            ui.strong("Source");
                            ui.strong("Translation");
                            ui.strong("");
                            ui.end_row();
                            for &index in state.results.iter().take(500) {
                                let Some((id, source, translation)) = rows.get(index) else {
                                    continue;
                                };
                                ui.label(id);
                                ui.label(clip(source, 42));
                                ui.label(clip(translation, 42));
                                if ui.small_button("Jump").clicked() {
                                    action = Some(SearchAction::Jump(index));
                                }
                                ui.end_row();
                            }
                        });
                });
        });
    state.open = open;
    action
}

fn clip(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out.replace('\n', "⏎")
}
