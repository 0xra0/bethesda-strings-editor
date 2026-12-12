//! Tools window — the analysis dialogs that operate on the loaded file, in one
//! tabbed surface: UI width-fit, glyph coverage, translation validation, VMAD
//! script properties and version diff.
//!
//! Each tab is a thin renderer over a `bs-core` module; the heavy lifting
//! (measuring, parsing, classifying) happens in the core crates so the GUI
//! never re-implements game semantics.

use crate::i18n::tr;
use std::path::PathBuf;

use bs_core::font_checker::FontChecker;
use bs_core::strings_validator::validate_translation;
use bs_core::width_fit;

/// Which tools tab is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolsTab {
    #[default]
    WidthFit,
    FontCheck,
    Validate,
    Vmad,
    VersionDiff,
    OfficialTm,
    EspMigrate,
    Voice,
    PluginCheck,
    BatchFolder,
    DialogueTree,
}

/// Results of the glyph-coverage scan.
#[derive(Default)]
pub struct FontCheckState {
    pub scanned: bool,
    pub total_scanned: usize,
    /// (string id, missing glyphs, fix suggestion)
    pub issues: Vec<(String, String, String)>,
    pub loaded_fonts: usize,
    pub has_metrics: bool,
}

/// Results of the width-fit scan.
#[derive(Default)]
pub struct WidthFitState {
    pub scanned: bool,
    pub checked: usize,
    pub skipped: usize,
    /// (string id, translation, width, budget, fill %, vs source)
    pub rows: Vec<(String, String, f32, f32, f32, f32)>,
    pub font_families: usize,
}

/// Results of the translation-folder validation.
#[derive(Default)]
pub struct ValidateState {
    pub scanned: bool,
    pub summary: String,
    /// (file, status, detail)
    pub files: Vec<(String, String, String)>,
}

/// One VMAD script-property row.
pub struct VmadRow {
    pub form_id: u32,
    pub record_sig: String,
    pub script: String,
    pub prop: String,
    pub risk: String,
    pub original: String,
    pub translation: String,
    pub vmad_index: usize,
}

#[derive(Default)]
pub struct VmadState {
    pub plugin: Option<PathBuf>,
    pub scanned: bool,
    pub rows: Vec<VmadRow>,
    pub records_with_vmad: usize,
    pub parse_warnings: usize,
    pub allow_locked: bool,
}

/// One version-diff row.
pub struct DiffRow {
    pub string_id: u32,
    pub status: String,
    pub old_text: String,
    pub new_text: String,
    pub existing_translation: String,
}

#[derive(Default)]
pub struct VersionDiffState {
    pub old_file: Option<PathBuf>,
    pub new_file: Option<PathBuf>,
    pub computed: bool,
    pub summary: String,
    pub rows: Vec<DiffRow>,
    pub only_changed: bool,
    /// The raw entries, kept so CSV/HTML reports can be exported.
    pub entries: Vec<bs_core::version_diff::VersionDiffEntry>,
}

/// Voice/speaker lookup state (FormID → original clip + NPC description).
#[derive(Default)]
pub struct VoiceState {
    pub form_id_text: String,
    pub status: String,
    pub speakers: Vec<String>,
    pub voice_types: Vec<String>,
    pub wav_path: Option<PathBuf>,
    pub index: Option<bs_core::wwise_voice::VoiceIndex>,
    pub index_built: bool,
    pub language: String,
}

/// Result of mining the game's official localizations.
#[derive(Default)]
pub struct OfficialTmState {
    pub source_lang: String,
    pub target_lang: String,
    pub reference_langs: String,
    pub available: Vec<String>,
    pub mined: Option<bs_core::official_tm_miner::MineResult>,
    pub status: String,
}

/// An ESP/ESM mod-update diff (FormID-keyed).
#[derive(Default)]
pub struct EspMigrateState {
    pub old_plugin: Option<PathBuf>,
    pub new_plugin: Option<PathBuf>,
    pub translated_plugin: Option<PathBuf>,
    pub rows: Vec<(u32, String, String, String, String, String)>, // formid, edid, record·field, status, new_text, translation
    pub summary: String,
}

#[derive(Default)]
pub struct ToolsState {
    pub open: bool,
    pub tab: ToolsTab,
    /// Game Data folder (source of SWFs, fonts, official localisations).
    pub data_dir: Option<PathBuf>,
    /// Translation folder to validate.
    pub translation_dir: Option<PathBuf>,
    pub font: FontCheckState,
    pub width: WidthFitState,
    pub validate: ValidateState,
    pub vmad: VmadState,
    pub diff: VersionDiffState,
    pub official: OfficialTmState,
    pub voice: VoiceState,
    pub esp: EspMigrateState,
    pub plugin: PluginCheckState,
    pub batch: BatchFolderState,
    pub dialogue: DialogueTreeState,
    pub busy: bool,
}

/// Batch Folder state: folder pair, options, running job, live log.
#[derive(Default)]
pub struct BatchFolderState {
    pub target_dir: Option<PathBuf>,
    pub source_dir: Option<PathBuf>,
    pub translate_untranslated: bool,
    pub retranslate_leaks: bool,
    pub running: bool,
    pub log: Vec<String>,
    pub summary: Option<String>,
}

/// What the tools window asks the app to do with its results.
#[derive(Default)]
pub struct PluginCheckState {
    pub path: Option<PathBuf>,
    pub result: Option<bs_core::plugin_validator::PluginValidationResult>,
    pub error: Option<String>,
    pub message: Option<String>,
}

/// Dialogue Tree state: plugin path, parsed tree, filter.
#[derive(Default)]
pub struct DialogueTreeState {
    pub path: Option<PathBuf>,
    pub tree: Option<bs_core::dialogue_tree::DialogueTree>,
    pub error: Option<String>,
    pub filter: String,
}

/// What the tools window asks the app to do with its results.
pub enum ToolsAction {
    /// Merge (source, target) pairs into the translation memory.
    ImportTmPairs(Vec<(String, String)>),
    /// Add glossary candidates as canonical entries.
    ImportGlossary(Vec<bs_core::official_tm_miner::GlossaryCandidate>),
    /// Fill pending rows from an ESP migration: (form_id, record, field, occ, translation).
    MigrateEsp(Vec<(u32, String, String, usize, String)>),
    /// Start a batch-folder retranslation job (folders and options come from
    /// the tools state; backend knobs from the app settings).
    StartBatchFolder,
    /// Cancel the running batch-folder job.
    CancelBatchFolder,
    /// Select the first table row whose source text equals this string.
    JumpToSource(String),
}

/// Render the tools window. `rows` are `(id, original, translated)`.
pub fn draw(
    ctx: &egui::Context,
    state: &mut ToolsState,
    rows: &[(String, String, String)],
    target_lang: &str,
) -> Option<ToolsAction> {
    if !state.open {
        return None;
    }
    let mut action: Option<ToolsAction> = None;
    let mut open = state.open;
    egui::Window::new("Tools")
        .open(&mut open)
        .default_width(920.0)
        .default_height(560.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.tab, ToolsTab::WidthFit, "UI Width-Fit");
                ui.selectable_value(&mut state.tab, ToolsTab::FontCheck, "Glyph Coverage");
                ui.selectable_value(&mut state.tab, ToolsTab::Validate, "Validate Folder");
                ui.selectable_value(&mut state.tab, ToolsTab::Vmad, "VMAD Scripts");
                ui.selectable_value(&mut state.tab, ToolsTab::VersionDiff, "Version Diff");
                ui.selectable_value(&mut state.tab, ToolsTab::OfficialTm, "Official TM");
                ui.selectable_value(&mut state.tab, ToolsTab::EspMigrate, "ESP Migration");
                ui.selectable_value(&mut state.tab, ToolsTab::Voice, "Voice / Speaker");
                ui.selectable_value(&mut state.tab, ToolsTab::PluginCheck, "Plugin Validator");
                ui.selectable_value(&mut state.tab, ToolsTab::BatchFolder, "Batch Folder");
                ui.selectable_value(&mut state.tab, ToolsTab::DialogueTree, "Dialogue Tree");
            });
            ui.separator();
            match state.tab {
                ToolsTab::WidthFit => draw_width_fit(ui, state, rows),
                ToolsTab::FontCheck => draw_font_check(ui, state, rows),
                ToolsTab::Validate => draw_validate(ui, state),
                ToolsTab::Vmad => draw_vmad(ui, state),
                ToolsTab::VersionDiff => draw_version_diff(ui, state),
                ToolsTab::OfficialTm => {
                    if let Some(a) = draw_official_tm(ui, state) {
                        action = Some(a);
                    }
                }
                ToolsTab::EspMigrate => {
                    if let Some(a) = draw_esp_migrate(ui, state) {
                        action = Some(a);
                    }
                }
                ToolsTab::Voice => draw_voice(ui, state),
                ToolsTab::PluginCheck => draw_plugin_check(ui, state),
                ToolsTab::BatchFolder => {
                    if let Some(a) = draw_batch_folder(ui, state) {
                        action = Some(a);
                    }
                }
                ToolsTab::DialogueTree => {
                    if let Some(a) = draw_dialogue_tree(ui, state) {
                        action = Some(a);
                    }
                }
            }
            let _ = target_lang;
        });
    state.open = open;
    action
}

fn draw_width_fit(ui: &mut egui::Ui, state: &mut ToolsState, rows: &[(String, String, String)]) {
    ui.label(
        egui::RichText::new(
            "Measures each length-critical label against its real UI box using the game's \
             own font advances. Prose that wraps is skipped — it fails downward, not sideways.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Run width check")).clicked() {
            run_width_fit(state, rows);
        }
        ui.separator();
        ui.label(format!(
            "{} checked, {} skipped (prose), {} font families",
            state.width.checked, state.width.skipped, state.width.font_families
        ));
    });
    ui.separator();
    if state.width.rows.is_empty() {
        if state.width.scanned {
            ui.label(tr("No overflowing labels — every measured string fits its box."));
        }
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Grid::new("width_grid")
                .num_columns(6)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("ID");
                    ui.strong("Translation");
                    ui.strong("Width");
                    ui.strong("Budget");
                    ui.strong("Fill %");
                    ui.strong("vs Source");
                    ui.end_row();
                    for (id, text, width, budget, fill, ratio) in &state.width.rows {
                        ui.label(id);
                        ui.label(truncate(text, 52));
                        ui.label(format!("{width:.0}px"));
                        ui.label(format!("{budget:.0}px"));
                        let color = if *fill >= 100.0 {
                            egui::Color32::from_rgb(220, 90, 90)
                        } else {
                            egui::Color32::from_rgb(220, 175, 80)
                        };
                        ui.colored_label(color, format!("{fill:.0}%"));
                        ui.label(format!("{ratio:.0}%"));
                        ui.end_row();
                    }
                });
        });
}

fn draw_font_check(ui: &mut egui::Ui, state: &mut ToolsState, rows: &[(String, String, String)]) {
    ui.label(
        egui::RichText::new(
            "Answers \"can the game draw this character?\" — a glyph missing from every \
             font renders as tofu (□).",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Scan glyph coverage")).clicked() {
            run_font_check(state, rows);
        }
        ui.separator();
        ui.label(format!(
            "{} font source(s), {} string(s) scanned, metrics {}",
            state.font.loaded_fonts,
            state.font.total_scanned,
            if state.font.has_metrics {
                "available"
            } else {
                "unavailable"
            }
        ));
    });
    ui.separator();
    if state.font.issues.is_empty() {
        if state.font.scanned {
            ui.label(tr("Every character is drawable by the loaded fonts."));
        }
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Grid::new("font_grid")
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("ID");
                    ui.strong("Missing glyphs");
                    ui.strong("Suggested fix");
                    ui.end_row();
                    for (id, missing, fix) in &state.font.issues {
                        ui.label(id);
                        ui.colored_label(egui::Color32::from_rgb(220, 90, 90), missing);
                        ui.label(truncate(fix, 60));
                        ui.end_row();
                    }
                });
        });
}

fn draw_validate(ui: &mut egui::Ui, state: &mut ToolsState) {
    ui.label(
        egui::RichText::new(
            "Compares the IDs a translated folder defines against the ones the game's source \
             files contain. A missing ID shows in-game as <Error: Unknown lstring ID …>.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Choose translation folder…")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                state.translation_dir = Some(dir);
            }
        }
        ui.label(
            state
                .translation_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(none)".into()),
        );
    });
    ui.horizontal(|ui| {
        if ui.button(tr("Choose game Data folder…")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                state.data_dir = Some(dir);
            }
        }
        ui.label(
            state
                .data_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(none)".into()),
        );
    });
    let can_run = state.translation_dir.is_some() && state.data_dir.is_some();
    if ui
        .add_enabled(can_run, egui::Button::new(tr("Validate")))
        .clicked()
    {
        run_validate(state);
    }
    ui.separator();
    if !state.validate.summary.is_empty() {
        ui.label(egui::RichText::new(&state.validate.summary).strong());
    }
    if state.validate.files.is_empty() {
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Grid::new("validate_grid")
                .num_columns(3)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("File");
                    ui.strong("Status");
                    ui.strong("Detail");
                    ui.end_row();
                    for (file, status, detail) in &state.validate.files {
                        ui.label(file);
                        let color = match status.as_str() {
                            "ok" => egui::Color32::from_rgb(120, 200, 120),
                            "incomplete" | "orphan" => egui::Color32::from_rgb(220, 175, 80),
                            _ => egui::Color32::from_rgb(220, 90, 90),
                        };
                        ui.colored_label(color, status);
                        ui.label(truncate(detail, 70));
                        ui.end_row();
                    }
                });
        });
}

fn draw_vmad(ui: &mut egui::Ui, state: &mut ToolsState) {
    ui.label(
        egui::RichText::new(
            "Script-property strings (VMAD) live outside the .strings table. Only String \
             property *values* are listed — script and property names are never offered \
             for editing, because changing them breaks the binding.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Choose plugin…")).clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Bethesda plugin", &["esp", "esm", "esl"])
                .pick_file()
            {
                state.vmad.plugin = Some(path);
                state.vmad.scanned = false;
            }
        }
        ui.label(
            state
                .vmad
                .plugin
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(none)".into()),
        );
        let can = state.vmad.plugin.is_some();
        if ui.add_enabled(can, egui::Button::new(tr("Scan"))).clicked() {
            run_vmad_scan(state);
        }
    });
    if state.vmad.scanned {
        ui.label(format!(
            "{} propert{} across {} record(s){}",
            state.vmad.rows.len(),
            if state.vmad.rows.len() == 1 {
                "y"
            } else {
                "ies"
            },
            state.vmad.records_with_vmad,
            if state.vmad.parse_warnings > 0 {
                format!(", {} record(s) partially parsed", state.vmad.parse_warnings)
            } else {
                String::new()
            }
        ));
    }
    ui.separator();
    if state.vmad.rows.is_empty() {
        return;
    }
    ui.checkbox(
        &mut state.vmad.allow_locked,
        "Allow editing locked properties (advanced)",
    );
    ui.separator();
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Grid::new("vmad_grid")
                .num_columns(6)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("FormID");
                    ui.strong("Script · Property");
                    ui.strong("Risk");
                    ui.strong("Original");
                    ui.strong("Translation");
                    ui.strong("");
                    ui.end_row();
                    for row in &mut state.vmad.rows {
                        ui.label(format!("{:08X}", row.form_id));
                        ui.label(format!("{} · {}", row.script, row.prop));
                        let color = match row.risk.as_str() {
                            "translatable" => egui::Color32::from_rgb(120, 200, 120),
                            "review" => egui::Color32::from_rgb(220, 175, 80),
                            _ => egui::Color32::from_rgb(220, 90, 90),
                        };
                        ui.colored_label(color, &row.risk);
                        ui.label(truncate(&row.original, 34));
                        let editable = row.risk != "locked" || state.vmad.allow_locked;
                        ui.add_enabled(
                            editable,
                            egui::TextEdit::singleline(&mut row.translation).desired_width(220.0),
                        );
                        ui.end_row();
                    }
                });
        });
    ui.separator();
    if ui
        .button("Apply && Save")
        .on_hover_text("Writes only the edited value spans; a .bak is created first.")
        .clicked()
    {
        apply_vmad(state);
    }
}

fn draw_version_diff(ui: &mut egui::Ui, state: &mut ToolsState) {
    ui.label(
        egui::RichText::new(
            "Compares two versions of the same file by string ID, so unchanged translations \
             carry forward instead of being retranslated.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    for (label, slot) in [
        ("Old version:", &mut state.diff.old_file),
        ("New version:", &mut state.diff.new_file),
    ] {
        ui.horizontal(|ui| {
            ui.label(label);
            if ui.button(tr("Choose…")).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Bethesda strings", &["strings", "dlstrings", "ilstrings"])
                    .pick_file()
                {
                    *slot = Some(path);
                    state.diff.computed = false;
                }
            }
            ui.label(
                slot.as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "(none)".into()),
            );
        });
    }
    let can = state.diff.old_file.is_some() && state.diff.new_file.is_some();
    if ui.add_enabled(can, egui::Button::new(tr("Compare"))).clicked() {
        run_version_diff(state);
    }
    if !state.diff.summary.is_empty() {
        ui.label(egui::RichText::new(&state.diff.summary).strong());
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut state.diff.only_changed, tr("Changed only"));
        if ui
            .add_enabled(
                !state.diff.entries.is_empty(),
                egui::Button::new(tr("Export CSV…")),
            )
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("version_diff.csv")
                .save_file()
            {
                let csv =
                    bs_core::version_diff::to_csv(&state.diff.entries, "old", "new", "translation");
                let _ = std::fs::write(&path, csv);
            }
        }
        if ui
            .add_enabled(
                !state.diff.entries.is_empty(),
                egui::Button::new(tr("Export HTML…")),
            )
            .clicked()
        {
            if let Some(path) = rfd::FileDialog::new()
                .set_file_name("version_diff.html")
                .save_file()
            {
                let html = bs_core::version_diff::to_html(
                    &state.diff.entries,
                    "old",
                    "new",
                    "translation",
                    state.diff.only_changed,
                    "Version diff",
                );
                let _ = std::fs::write(&path, html);
            }
        }
    });
    ui.separator();
    if state.diff.rows.is_empty() {
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            egui::Grid::new("diff_grid")
                .num_columns(5)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("ID");
                    ui.strong("Status");
                    ui.strong("Old source");
                    ui.strong("New source");
                    ui.strong("Translation to carry");
                    ui.end_row();
                    for row in &state.diff.rows {
                        if state.diff.only_changed
                            && row.old_text == row.new_text
                            && row.status != "added"
                            && row.status != "removed"
                        {
                            continue;
                        }
                        ui.label(format!("{:08X}", row.string_id));
                        let color = match row.status.as_str() {
                            "added" => egui::Color32::from_rgb(120, 200, 120),
                            "removed" => egui::Color32::from_rgb(220, 90, 90),
                            "modified" => egui::Color32::from_rgb(220, 175, 80),
                            _ => egui::Color32::GRAY,
                        };
                        ui.colored_label(color, &row.status);
                        ui.label(truncate(&row.old_text, 30));
                        ui.label(truncate(&row.new_text, 30));
                        ui.label(truncate(&row.existing_translation, 30));
                        ui.end_row();
                    }
                });
        });
}

fn draw_voice(ui: &mut egui::Ui, state: &mut ToolsState) {
    ui.label(
        egui::RichText::new(
            "Original voice lines live in *Voices*.ba2 as Wwise .wem. A FormID maps to one \
             line per voice type, which is the most reliable \"who is speaking\" signal.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Choose game Data folder…")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                state.data_dir = Some(dir);
                state.voice.index = None;
                state.voice.index_built = false;
            }
        }
        ui.label(
            state
                .data_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(none)".into()),
        );
        let can = state.data_dir.is_some();
        if ui
            .add_enabled(can, egui::Button::new(tr("Build voice index")))
            .on_hover_text("Reads every voice archive's name table — a few seconds.")
            .clicked()
        {
            if let Some(dir) = state.data_dir.clone() {
                let lang = state.official.target_lang.clone();
                let language = if lang.is_empty() {
                    "en".to_string()
                } else {
                    lang
                };
                let mut index =
                    bs_core::wwise_voice::VoiceIndex::new(&dir).with_language(&language);
                let count = index.build();
                state.voice.status = crate::trf!("Indexed {count} FormID(s) across {arg0} archive(s) (lang={language})", count = count, arg0 = index.archive_count(), language = language);
                state.voice.index = Some(index);
                state.voice.index_built = true;
            }
        }
    });
    if !state.voice.status.is_empty() {
        ui.label(egui::RichText::new(&state.voice.status).small());
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(tr("FormID:"));
        ui.add(
            egui::TextEdit::singleline(&mut state.voice.form_id_text)
                .hint_text(tr("8 hex digits"))
                .desired_width(110.0),
        );
        if ui.button(tr("Look up")).clicked() {
            run_voice_lookup(state);
        }
        if ui
            .add_enabled(
                state.voice.form_id_text.len() >= 6,
                egui::Button::new(tr("Decode clip")),
            )
            .clicked()
        {
            decode_voice(state);
        }
    });
    for speaker in &state.voice.speakers {
        ui.label(egui::RichText::new(speaker).strong());
    }
    if !state.voice.voice_types.is_empty() {
        ui.label(crate::trfp!("Voice types: {}", state.voice.voice_types.join(", ")));
    }
    if let Some(path) = &state.voice.wav_path {
        ui.horizontal(|ui| {
            ui.label(crate::trfp!("Decoded: {}", path.display()));
            if ui.small_button("Open").clicked() {
                let _ = std::process::Command::new("xdg-open").arg(path).spawn();
            }
        });
    }
}

fn parse_form_id(text: &str) -> Option<u32> {
    let cleaned = text
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    u32::from_str_radix(cleaned, 16).ok()
}

fn run_voice_lookup(state: &mut ToolsState) {
    let Some(form_id) = parse_form_id(&state.voice.form_id_text) else {
        state.voice.status = "Not a valid hex FormID".into();
        return;
    };
    let Some(index) = &state.voice.index else {
        state.voice.status = "Build the voice index first".into();
        return;
    };
    let clips = index.find(form_id);
    if clips.is_empty() {
        state.voice.status = crate::trf!(
            "No voice clip found for {form_id}",
            form_id = format!("{form_id:08X}"),
        );
        state.voice.speakers.clear();
        state.voice.voice_types.clear();
        return;
    }
    state.voice.voice_types = index.voice_types(form_id);
    state.voice.speakers = crate::speaker_map::describe_voice_types(&state.voice.voice_types)
        .iter()
        .map(|s| {
            format!(
                "{}  ·  {}  ·  {}{}",
                s.display_name,
                s.category,
                if s.gender.is_empty() {
                    "unspecified"
                } else {
                    &s.gender
                },
                if s.source.is_empty() {
                    String::new()
                } else {
                    format!("  ·  {}", s.source)
                }
            )
        })
        .collect();
    state.voice.status = format!("{form_id:08X}: {} clip(s)", clips.len());
}

fn decode_voice(state: &mut ToolsState) {
    let Some(form_id) = parse_form_id(&state.voice.form_id_text) else {
        state.voice.status = "Not a valid hex FormID".into();
        return;
    };
    let Some(index) = &state.voice.index else {
        state.voice.status = "Build the voice index first".into();
        return;
    };
    let voice_type = state.voice.voice_types.first().cloned();
    match index.get_wav(form_id, voice_type.as_deref()) {
        Some(path) => {
            state.voice.wav_path = Some(path);
            state.voice.status = "Decoded (vgmstream-cli)".into();
        }
        None => {
            state.voice.status = "Could not decode — is vgmstream-cli installed?".into();
        }
    }
}

fn draw_official_tm(ui: &mut egui::Ui, state: &mut ToolsState) -> Option<ToolsAction> {
    ui.label(
        egui::RichText::new(
            "Bethesda ships every supported language side-by-side on identical string IDs, so \
             aligning them yields the game's own canonical translation of every term — with no \
             AI calls at all.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Choose game Data folder…")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                state.data_dir = Some(dir.clone());
                let langs = bs_core::official_tm_miner::available_languages(&dir);
                let mut v: Vec<String> = langs.into_iter().collect();
                v.sort();
                state.official.available = v;
                if state.official.target_lang.is_empty() {
                    state.official.source_lang = "en".into();
                }
            }
        }
        ui.label(
            state
                .data_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(none)".into()),
        );
    });
    if !state.official.available.is_empty() {
        ui.label(crate::trfp!("Shipped official languages: {}", state.official.available.join(", ")));
    }
    ui.horizontal(|ui| {
        ui.label(tr("Source:"));
        ui.add(egui::TextEdit::singleline(&mut state.official.source_lang).desired_width(60.0));
        ui.label(tr("Official target:"));
        ui.add(egui::TextEdit::singleline(&mut state.official.target_lang).desired_width(60.0));
        ui.label(tr("Reference langs:"));
        ui.add(egui::TextEdit::singleline(&mut state.official.reference_langs).desired_width(80.0));
        let can = state.data_dir.is_some()
            && !state.official.source_lang.is_empty()
            && !state.official.target_lang.is_empty();
        if ui.add_enabled(can, egui::Button::new(tr("Mine"))).clicked() {
            run_official_mine(state);
        }
    });
    if !state.official.status.is_empty() {
        ui.label(egui::RichText::new(&state.official.status).small());
    }
    ui.separator();

    let mut action = None;
    if let Some(result) = &state.official.mined {
        ui.label(format!(
            "{} aligned pair(s) across {} plugin(s); {} glossary candidate(s)",
            result.aligned_pairs,
            result.plugin_count,
            result.glossary.len()
        ));
        ui.horizontal(|ui| {
            if ui.button(tr("Import TM pairs")).clicked() {
                action = Some(ToolsAction::ImportTmPairs(result.tm_pairs.clone()));
            }
            if ui.button(tr("Import glossary")).clicked() {
                action = Some(ToolsAction::ImportGlossary(result.glossary.clone()));
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Grid::new("official_grid")
                    .num_columns(4)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("Source term");
                        ui.strong("Official target");
                        ui.strong("Count");
                        ui.strong("Consistency");
                        ui.end_row();
                        for g in result.glossary.iter().take(300) {
                            ui.label(&g.source);
                            ui.label(&g.target);
                            ui.label(g.count.to_string());
                            ui.label(format!("{:.0}%", g.consistency * 100.0));
                            ui.end_row();
                        }
                    });
            });
    }
    action
}

fn run_official_mine(state: &mut ToolsState) {
    let Some(dir) = state.data_dir.clone() else {
        return;
    };
    let refs: Vec<String> = state
        .official
        .reference_langs
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let result = bs_core::official_tm_miner::mine_official(
        &dir,
        &state.official.source_lang,
        &state.official.target_lang,
        &refs,
        None,
        true,
        true,
        5,
        60,
        0.6,
        false,
        None,
    );
    state.official.status = crate::trfp!("Mined {} pair(s), {} glossary term(s)", result.tm_pairs.len(), result.glossary.len());
    state.official.mined = Some(result);
}

fn draw_esp_migrate(ui: &mut egui::Ui, state: &mut ToolsState) -> Option<ToolsAction> {
    ui.label(
        egui::RichText::new(
            "FormIDs are stable across mod releases, so the same logical string matches \
             between two versions of a plugin. Unchanged strings carry their translation \
             forward verbatim.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    for (label, slot) in [
        ("Old plugin:", &mut state.esp.old_plugin),
        ("New plugin:", &mut state.esp.new_plugin),
        ("Prior translation:", &mut state.esp.translated_plugin),
    ] {
        ui.horizontal(|ui| {
            ui.label(label);
            if ui.button(tr("Choose…")).clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Bethesda plugin", &["esp", "esm", "esl"])
                    .pick_file()
                {
                    *slot = Some(path);
                }
            }
            ui.label(
                slot.as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "(none)".into()),
            );
        });
    }
    let can = state.esp.old_plugin.is_some() && state.esp.new_plugin.is_some();
    if ui.add_enabled(can, egui::Button::new(tr("Compare"))).clicked() {
        run_esp_diff(state);
    }
    if !state.esp.summary.is_empty() {
        ui.label(egui::RichText::new(&state.esp.summary).strong());
    }
    ui.separator();
    let mut action = None;
    if !state.esp.rows.is_empty() {
        if ui.button(tr("Migrate translations")).clicked() {
            let items: Vec<(u32, String, String, usize, String)> = state
                .esp
                .rows
                .iter()
                .filter(|r| r.3 == "unchanged" && !r.5.is_empty())
                .map(|r| {
                    let mut parts = r.2.split("·");
                    let rec = parts.next().unwrap_or("").trim().to_string();
                    let field = parts.next().unwrap_or("").trim().to_string();
                    (r.0, rec, field, 0usize, r.5.clone())
                })
                .collect();
            action = Some(ToolsAction::MigrateEsp(items));
        }
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Grid::new("esp_migrate_grid")
                    .num_columns(5)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("FormID");
                        ui.strong("EditorID");
                        ui.strong("Record · Field");
                        ui.strong("Status");
                        ui.strong("New source");
                        ui.end_row();
                        for row in &state.esp.rows {
                            ui.label(format!("{:08X}", row.0));
                            ui.label(truncate(&row.1, 18));
                            ui.label(&row.2);
                            let color = match row.3.as_str() {
                                "added" => egui::Color32::from_rgb(120, 200, 120),
                                "removed" => egui::Color32::from_rgb(220, 90, 90),
                                "modified" => egui::Color32::from_rgb(220, 175, 80),
                                _ => egui::Color32::GRAY,
                            };
                            ui.colored_label(color, &row.3);
                            ui.label(truncate(&row.4, 40));
                            ui.end_row();
                        }
                    });
            });
    }
    action
}

fn run_esp_diff(state: &mut ToolsState) {
    let (Some(old), Some(new)) = (state.esp.old_plugin.clone(), state.esp.new_plugin.clone())
    else {
        return;
    };
    let read = |p: &std::path::Path| -> Option<Vec<bs_core::esp_handler::EspStringEntry>> {
        let mut f = bs_core::esp_handler::EspFile::default();
        f.load(p, "windows-1252").ok().map(|_| f.strings)
    };
    let Some(old_entries) = read(&old) else {
        state.esp.summary = "Cannot read the old plugin".into();
        return;
    };
    let Some(new_entries) = read(&new) else {
        state.esp.summary = "Cannot read the new plugin".into();
        return;
    };
    let translated = state.esp.translated_plugin.clone().and_then(|p| read(&p));

    let entries =
        bs_core::esp_diff::compute_esp_diff(&old_entries, &new_entries, translated.as_deref());
    let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for e in &entries {
        *counts.entry(e.status().value()).or_default() += 1;
    }
    state.esp.rows = entries
        .iter()
        .map(|e| {
            (
                e.form_id,
                e.edid.clone(),
                format!("{} · {}", e.record_sig, e.field_sig),
                e.status().value().to_string(),
                e.new_text.clone(),
                e.existing_translation.clone(),
            )
        })
        .collect();
    let mut keys: Vec<_> = counts.into_iter().collect();
    keys.sort();
    state.esp.summary = keys
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("   ");
}

fn run_vmad_scan(state: &mut ToolsState) {
    let Some(plugin) = state.vmad.plugin.clone() else {
        return;
    };
    match bs_core::esp_handler::scan_vmad(&plugin, "windows-1252") {
        Ok(result) => {
            state.vmad.rows = result
                .entries
                .iter()
                .map(|e| VmadRow {
                    form_id: e.form_id,
                    record_sig: e.record_sig.clone(),
                    script: e.script_name.clone(),
                    prop: e.prop_name.clone(),
                    risk: e.risk.clone(),
                    original: e.original.clone(),
                    translation: e.original.clone(),
                    vmad_index: e.vmad_index,
                })
                .collect();
            state.vmad.records_with_vmad = result.records_with_vmad;
            state.vmad.parse_warnings = result.parse_warnings;
            state.vmad.scanned = true;
            state.vmad.allow_locked = false;
        }
        Err(e) => {
            state.validate.summary = crate::trf!("VMAD scan failed: {e}", e = e);
        }
    }
}

fn apply_vmad(state: &mut ToolsState) {
    let Some(plugin) = state.vmad.plugin.clone() else {
        return;
    };
    let mut edits: std::collections::HashMap<(u32, usize), String> =
        std::collections::HashMap::new();
    for row in &state.vmad.rows {
        if row.translation != row.original && (row.risk != "locked" || state.vmad.allow_locked) {
            edits.insert((row.form_id, row.vmad_index), row.translation.clone());
        }
    }
    if edits.is_empty() {
        state.validate.summary = "No VMAD edits to apply".into();
        return;
    }
    match bs_core::esp_handler::apply_vmad_translations(&plugin, &edits, "windows-1252", true) {
        Ok(_) => {
            state.validate.summary = crate::trfp!("Applied {} VMAD edit(s) to {}", edits.len(), plugin.display());
            for row in &mut state.vmad.rows {
                row.original = row.translation.clone();
            }
        }
        Err(e) => state.validate.summary = crate::trf!("VMAD apply failed: {e}", e = e),
    }
}

fn run_version_diff(state: &mut ToolsState) {
    let (Some(old), Some(new)) = (state.diff.old_file.clone(), state.diff.new_file.clone()) else {
        return;
    };
    let old_strings = match bs_core::version_diff::load_strings_file(&old, "windows-1252") {
        Ok(m) => m,
        Err(e) => {
            state.diff.summary = crate::trf!("Cannot read old file: {e}", e = e);
            return;
        }
    };
    let new_strings = match bs_core::version_diff::load_strings_file(&new, "windows-1252") {
        Ok(m) => m,
        Err(e) => {
            state.diff.summary = crate::trf!("Cannot read new file: {e}", e = e);
            return;
        }
    };
    let entries = bs_core::version_diff::compute_version_diff(&old_strings, &new_strings, None);
    let summary = bs_core::version_diff::diff_summary(&entries);
    state.diff.entries = entries.clone();
    state.diff.rows = entries
        .iter()
        .map(|e| DiffRow {
            string_id: e.string_id,
            status: e.status().value().to_string(),
            old_text: e.old_text.clone(),
            new_text: e.new_text.clone(),
            existing_translation: e.existing_translation.clone(),
        })
        .collect();
    state.diff.summary = summary
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("   ");
    state.diff.computed = true;
}

// ── runners ───────────────────────────────────────────────────────────────────

fn run_width_fit(state: &mut ToolsState, rows: &[(String, String, String)]) {
    let metrics = width_fit::load_bundled_metrics();
    state.width.font_families = metrics.len();
    let scan_rows: Vec<width_fit::ScanRow> = rows
        .iter()
        .map(|(id, original, translated)| width_fit::ScanRow {
            id: id.clone(),
            original: original.clone(),
            translated: translated.clone(),
        })
        .collect();
    // Group by role; the bundled metrics key on family, so fall back to a
    // single role bucket when the lookup misses.
    let mut by_role: std::collections::HashMap<String, width_fit::FontMetrics> =
        std::collections::HashMap::new();
    if let Some(m) = metrics.values().next() {
        by_role.insert(width_fit::ROLE_BODY.to_string(), m.clone());
    }
    let result = width_fit::scan_rows(&scan_rows, &by_role, None, None);
    state.width.checked = result.checked;
    state.width.skipped = result.skipped_prose;
    state.width.rows = result
        .measured
        .iter()
        .map(|r| {
            (
                r.string_id.clone(),
                r.translated.clone(),
                r.width_px,
                r.budget_px,
                if r.budget_px > 0.0 {
                    r.width_px / r.budget_px * 100.0
                } else {
                    0.0
                },
                if r.source_width_px > 0.0 {
                    r.width_px / r.source_width_px * 100.0
                } else {
                    100.0
                },
            )
        })
        .collect();
    state.width.scanned = true;
}

fn run_font_check(state: &mut ToolsState, rows: &[(String, String, String)]) {
    let mut checker = FontChecker::new();
    if let Some(dir) = &state.data_dir {
        checker.load_game_directory(dir);
    }
    state.font.loaded_fonts = checker.sources.len();
    state.font.has_metrics = checker.has_metrics();
    let result = checker.check_rows(rows);
    state.font.total_scanned = result.total_strings_scanned;
    state.font.issues = result
        .issues
        .iter()
        .map(|i| {
            (
                i.string_id.clone(),
                i.missing_chars.iter().collect::<String>(),
                i.fixed_text.clone().unwrap_or_default(),
            )
        })
        .collect();
    state.font.scanned = true;
}

fn run_validate(state: &mut ToolsState) {
    let (Some(tdir), Some(ddir)) = (state.translation_dir.clone(), state.data_dir.clone()) else {
        return;
    };
    state.validate.files.clear();
    state.validate.summary.clear();

    let ext = ["strings", "dlstrings", "ilstrings"];
    // Build the source index from the game Data folder.
    let mut source_index: bs_core::strings_validator::IdIndex = std::collections::HashMap::new();
    let mut translated_index = source_index.clone();

    let scan = |dir: &std::path::Path, index: &mut bs_core::strings_validator::IdIndex| {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(e) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.contains(&e) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            // "<plugin>_<lang>" → key on plugin + ext.
            let plugin = stem.rsplit_once('_').map(|(p, _)| p).unwrap_or(stem);
            if let Ok(f) = bs_core::strings_file::BethesdaStringFile::load(&path) {
                let ids: std::collections::HashSet<u32> = f.strings.iter().map(|s| s.id).collect();
                index.insert((plugin.to_string(), e.to_string()), Some(ids));
            }
        }
    };
    scan(&ddir, &mut source_index);
    scan(&tdir, &mut translated_index);

    let report = validate_translation(&source_index, &translated_index, 50);
    let mut bad = 0usize;
    for f in &report {
        let status = f.status.as_str();
        if status != "ok" {
            bad += 1;
        }
        let detail = if status == "ok" {
            if f.extra_ids.is_empty() {
                String::new()
            } else {
                format!("{} extra ID(s) from another file type", f.extra_ids.len())
            }
        } else {
            format!("{} missing ID(s)", f.missing_ids.len())
        };
        state
            .validate
            .files
            .push((format!("{}.{}", f.base, f.ext), status.to_string(), detail));
    }
    state.validate.summary = format!("{} file(s) checked, {bad} with problems", report.len(),);
    state.validate.scanned = true;
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let shortened: String = text.chars().take(max).collect();
        crate::trf!("{shortened}…", shortened = shortened)
    }
}

/// Plugin Validator tab: xEdit-derived checks for dialogue camera bugs, plus a
/// one-click Localized-flag patcher (backs up first).
fn draw_plugin_check(ui: &mut egui::Ui, state: &mut ToolsState) {
    ui.label(
        egui::RichText::new(
            "Scans a plugin for the issues that cause NPC dialogue camera bugs: a missing \
             Localized flag, DIAL/SCEN/INFO overrides, ONAM overrides, and master-list \
             problems. Checks are derived from xEdit (wbDefinitionsSF1).",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Choose plugin…")).clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Plugin", &["esp", "esm", "esl"])
                .pick_file()
            {
                state.plugin.path = Some(path);
                state.plugin.result = None;
                state.plugin.error = None;
                state.plugin.message = None;
            }
        }
        if let Some(path) = &state.plugin.path {
            ui.label(path.display().to_string());
            if ui.button(tr("Scan")).clicked() {
                match bs_core::plugin_validator::validate_plugin(path) {
                    Ok(result) => state.plugin.result = Some(result),
                    Err(e) => state.plugin.error = Some(e),
                }
            }
        }
    });

    if let Some(error) = &state.plugin.error {
        ui.colored_label(egui::Color32::from_rgb(220, 90, 90), crate::trf!("✗ {error}", error = error));
        return;
    }
    let Some(result) = state.plugin.result.clone() else {
        return;
    };
    let result = &result;

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let flag = if result.is_localized {
            egui::RichText::new(tr("Localized ✓")).color(egui::Color32::from_rgb(120, 200, 120))
        } else {
            egui::RichText::new(tr("Localized ✗ (missing flag)"))
                .color(egui::Color32::from_rgb(220, 90, 90))
        };
        ui.label(flag);
        ui.separator();
        ui.label(format!(
            "{} master(s) · ONAM {} · {} record type(s)",
            result.masters.len(),
            result.onam_count,
            result.record_counts.len()
        ));
    });

    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            for issue in &result.issues {
                let (glyph, colour) = match issue.severity.as_str() {
                    "error" => ("✗", egui::Color32::from_rgb(220, 90, 90)),
                    "warning" => ("⚠", egui::Color32::from_rgb(230, 170, 60)),
                    _ => ("ℹ", egui::Color32::from_rgb(90, 140, 230)),
                };
                ui.colored_label(
                    colour,
                    crate::trf!("{glyph} [{arg0}] {arg1}", glyph = glyph, arg0 = issue.code, arg1 = issue.message),
                );
                if !issue.detail.is_empty() {
                    ui.label(egui::RichText::new(&issue.detail).small().weak());
                }
                ui.add_space(2.0);
            }
        });

    // the patcher: only meaningful when the flag is missing
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if result.is_localized {
            ui.label(egui::RichText::new(tr("The Localized flag is set — nothing to patch.")).weak());
        } else {
            if ui.button(tr("Set Localized flag (backs up first)")).clicked() {
                if let Some(path) = &state.plugin.path {
                    match bs_core::plugin_validator::patch_localized_flag(path) {
                        Ok(backup) => {
                            state.plugin.message =
                                Some(crate::trfp!("Flag set. Original saved to {}", backup.display()));
                            if let Ok(updated) = bs_core::plugin_validator::validate_plugin(path) {
                                state.plugin.result = Some(updated);
                            }
                        }
                        Err(e) => state.plugin.error = Some(e),
                    }
                }
            }
            ui.label(
                egui::RichText::new(tr("A localization plugin needs this flag — see the error above."))
                    .weak(),
            );
        }
    });
    if let Some(message) = &state.plugin.message {
        ui.colored_label(egui::Color32::from_rgb(120, 200, 120), message);
    }
}

/// Batch Folder tab: retranslate a whole folder of string files in place.
fn draw_batch_folder(ui: &mut egui::Ui, state: &mut ToolsState) -> Option<ToolsAction> {
    let mut action = None;
    ui.label(
        egui::RichText::new(
            "Retranslates every .strings/.dlstrings/.ilstrings file in a folder, in place. \
             Files pair with a source-language folder by module name (foo_ru.strings ↔ \
             foo_uk.strings). Untranslated rows get a translation; leak rows (source \
             text left in the target) are retranslated when enabled.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        if ui.button(tr("Target folder (edited in place)…")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                state.batch.target_dir = Some(dir);
            }
        }
        if let Some(dir) = &state.batch.target_dir {
            ui.label(dir.display().to_string());
        }
    });
    ui.horizontal(|ui| {
        if ui.button(tr("Source folder (optional)…")).clicked() {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                state.batch.source_dir = Some(dir);
            }
        }
        if let Some(dir) = &state.batch.source_dir {
            ui.label(dir.display().to_string());
        }
        if state.batch.source_dir.is_some() && ui.small_button("×").clicked() {
            state.batch.source_dir = None;
        }
    });
    ui.checkbox(
        &mut state.batch.translate_untranslated,
        "Translate untranslated rows",
    );
    ui.checkbox(
        &mut state.batch.retranslate_leaks,
        "Retranslate leak rows (source text left in the target)",
    );

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if state.batch.running {
            if ui.button(tr("Stop")).clicked() {
                action = Some(ToolsAction::CancelBatchFolder);
            }
            ui.spinner();
        } else if ui
            .add_enabled(
                state.batch.target_dir.is_some(),
                egui::Button::new(tr("Start batch")),
            )
            .clicked()
        {
            action = Some(ToolsAction::StartBatchFolder);
        }
        if let Some(summary) = &state.batch.summary {
            ui.label(egui::RichText::new(summary).strong());
        }
    });

    if !state.batch.log.is_empty() {
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in &state.batch.log {
                    ui.label(egui::RichText::new(line).small().monospace());
                }
            });
    }
    action
}

/// Dialogue Tree tab: Quest → Topic → Response read out of a plugin, with a
/// Jump button that selects the matching row in the main table.
fn draw_dialogue_tree(ui: &mut egui::Ui, state: &mut ToolsState) -> Option<ToolsAction> {
    let mut action = None;
    ui.label(
        egui::RichText::new(
            "Reads the Quest → Topic → Response hierarchy from a plugin so a line can be \
             translated in its conversation context. Responses are ordered along their \
             PNAM chain; Jump selects the same text in the main table.",
        )
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr("Choose plugin…")).clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Plugin", &["esp", "esm", "esl"])
                .pick_file()
            {
                state.dialogue.path = Some(path);
                state.dialogue.tree = None;
                state.dialogue.error = None;
            }
        }
        if let Some(path) = &state.dialogue.path {
            ui.label(path.display().to_string());
            if ui.button(tr("Build tree")).clicked() {
                match bs_core::dialogue_tree::build_dialogue_tree(path, "utf-8") {
                    Ok(tree) => state.dialogue.tree = Some(tree),
                    Err(e) => state.dialogue.error = Some(e),
                }
            }
        }
    });
    if let Some(error) = &state.dialogue.error {
        ui.colored_label(egui::Color32::from_rgb(220, 90, 90), crate::trf!("✗ {error}", error = error));
        return None;
    }
    let tree = state.dialogue.tree.as_ref()?;

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(format!(
            "{} quest(s) · {} topic(s) · {} response(s)",
            tree.quests.len(),
            tree.topics.len(),
            tree.responses.len()
        ));
        ui.separator();
        ui.label(tr("Filter:"));
        ui.text_edit_singleline(&mut state.dialogue.filter);
    });
    let filter = state.dialogue.filter.to_lowercase();
    let matches = |text: &str| filter.is_empty() || text.to_lowercase().contains(&filter);

    egui::ScrollArea::vertical()
        .max_height(420.0)
        .show(ui, |ui| {
            for (quest_id, quest) in &tree.quests {
                let topics = tree.quest_topics(*quest_id);
                let visible = matches(&quest.name) || topics.iter().any(|t| matches(&t.name));
                if !visible {
                    continue;
                }
                let header = if quest.name.is_empty() {
                    format!("{quest_id:08X}")
                } else {
                    quest.name.clone()
                };
                egui::CollapsingHeader::new(crate::trf!("◆ {header}", header = header))
                    .default_open(!filter.is_empty())
                    .show(ui, |ui| {
                        for topic in &topics {
                            let responses = tree.topic_response_list(topic.form_id);
                            let topic_visible = matches(&topic.name)
                                || responses
                                    .iter()
                                    .any(|r| matches(&r.npc_line) || matches(&r.player_prompt));
                            if !topic_visible {
                                continue;
                            }
                            ui_collapsing_topic(ui, topic, &responses, &filter, &mut action);
                        }
                        // orphan topics with no quest still deserve their responses
                    });
            }
            for topic in tree.orphan_topics() {
                if !matches(&topic.name) {
                    continue;
                }
                let responses = tree.topic_response_list(topic.form_id);
                if !filter.is_empty()
                    && !responses
                        .iter()
                        .any(|r| matches(&r.npc_line) || matches(&r.player_prompt))
                {
                    continue;
                }
                ui_collapsing_topic(ui, topic, &responses, &filter, &mut action);
            }
        });
    action
}

fn ui_collapsing_topic(
    ui: &mut egui::Ui,
    topic: &bs_core::dialogue_tree::TopicNode,
    responses: &[&bs_core::dialogue_tree::ResponseNode],
    filter: &str,
    action: &mut Option<ToolsAction>,
) {
    let matches = |text: &str| filter.is_empty() || text.to_lowercase().contains(filter);
    let title = if topic.name.is_empty() {
        format!("topic {:08X}", topic.form_id)
    } else {
        topic.name.clone()
    };
    egui::CollapsingHeader::new(crate::trf!("▸ {title} ({arg0})", title = title, arg0 = responses.len()))
        .default_open(!filter.is_empty())
        .show(ui, |ui| {
            for response in responses {
                let npc_visible = matches(&response.npc_line) || matches(&response.player_prompt);
                if !npc_visible {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.monospace(format!("{:08X}", response.form_id));
                    if !response.player_prompt.is_empty() {
                        ui.label(
                            egui::RichText::new(format!("» {}", response.player_prompt)).strong(),
                        );
                    }
                    if !response.npc_line.is_empty() {
                        ui.label(&response.npc_line);
                    }
                    let jump_text = if response.player_prompt.is_empty() {
                        response.npc_line.clone()
                    } else {
                        response.player_prompt.clone()
                    };
                    if !jump_text.is_empty() && ui.small_button("Jump").clicked() {
                        *action = Some(ToolsAction::JumpToSource(jump_text));
                    }
                });
            }
        });
}
