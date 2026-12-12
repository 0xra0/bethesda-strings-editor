//! Settings window — backend, model, languages, encoding, concurrency, prompt
//! customization (dials + style override + addendum) and player gender.
//!
//! Mirrors the groups of `gui/settings_dialog.py` that affect translation
//! behaviour; presentation-only pages (NexusMods SSO, audio devices) live
//! elsewhere.

use crate::i18n::tr;
use crate::prompts::{self, Dials, PROMPT_DIALS};
use crate::settings::{AppSettings, SUPPORTED_LANGUAGES};

/// Which page of the settings window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Backend,
    Language,
    Prompt,
    Behavior,
    Appearance,
    Audio,
    Security,
    Nexus,
}

#[derive(Default)]
pub struct SettingsState {
    pub open: bool,
    pub tab: SettingsTab,
    /// Working copy of the dials, committed when the user saves.
    pub dials: Dials,
    pub style_overrides: std::collections::HashMap<String, String>,
    pub addendum: String,
    pub claude_api_key: String,
    /// Why the last Claude-key save failed, if it did. Shown under the key
    /// field: `save_claude_api_key` returns an error when encryption fails, and
    /// silently flipping the "stored" flag back to false made a failed save
    /// look like a successful one.
    pub claude_key_error: Option<String>,
    /// Editable style override for the current target language.
    pub style_override_edit: String,
    /// Result of the last Strata connection probe.
    pub strata_status: Option<String>,
    /// SSO progress message (URL to open, waiting, done, error).
    pub sso_status: Option<String>,
    /// A Sign-in request the app should run in the background.
    pub sso_request: bool,
    /// Appearance → Theme Editor… was clicked; the app owns the window.
    pub open_theme_editor: bool,
    /// Prompt tab → Full Prompt Editor… was clicked.
    pub open_prompt_editor: bool,
    /// New shortcut row being composed in Behavior → Keyboard Shortcuts.
    pub shortcut_action: String,
    pub shortcut_value: String,
}

impl SettingsState {
    /// Refresh the working copy from the installed prompt customizations.
    pub fn reload_from_installed(&mut self) {
        let (overrides, addendum, dials) = prompts::get_prompt_customizations();
        self.style_overrides = overrides;
        self.addendum = addendum;
        self.dials = dials;
    }
}

/// Render the settings window. Returns true when the user pressed Save.
pub fn draw(
    ctx: &egui::Context,
    state: &mut SettingsState,
    settings: &mut AppSettings,
    theme_names: &[String],
) -> bool {
    if !state.open {
        return false;
    }
    let mut open = state.open;
    let mut save_clicked = false;
    let mut close_clicked = false;

    egui::Window::new("Settings")
        .open(&mut open)
        .default_width(620.0)
        .default_height(520.0)
        .resizable(true)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.tab, SettingsTab::Backend, "Backend");
                ui.selectable_value(&mut state.tab, SettingsTab::Language, "Language");
                ui.selectable_value(&mut state.tab, SettingsTab::Prompt, "Prompt");
                ui.selectable_value(&mut state.tab, SettingsTab::Behavior, "Behavior");
                ui.selectable_value(&mut state.tab, SettingsTab::Appearance, "Appearance");
                ui.selectable_value(&mut state.tab, SettingsTab::Audio, "Audio");
                ui.selectable_value(&mut state.tab, SettingsTab::Security, "Security");
                ui.selectable_value(&mut state.tab, SettingsTab::Nexus, "NexusMods");
            });
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| match state.tab {
                    SettingsTab::Backend => draw_backend(ui, settings, state),
                    SettingsTab::Language => draw_language(ui, settings),
                    SettingsTab::Prompt => draw_prompt(ui, settings, state),
                    SettingsTab::Behavior => draw_behavior(ui, settings, state),
                    SettingsTab::Appearance => {
                        draw_appearance(ui, settings, state, theme_names)
                    }
                    SettingsTab::Audio => draw_audio(ui, settings),
                    SettingsTab::Security => draw_security(ui, settings),
                    SettingsTab::Nexus => draw_nexus(ui, settings, state),
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(tr("Save")).clicked() {
                    save_clicked = true;
                }
                if ui.button(tr("Cancel")).clicked() {
                    close_clicked = true;
                }
                ui.separator();
                ui.label(
                    egui::RichText::new(crate::trfp!("config: {}", crate::settings::config_dir().display()))
                    .small()
                    .weak(),
                );
            });
        });

    if save_clicked || close_clicked {
        state.open = false;
    } else {
        state.open = open;
    }
    save_clicked
}

fn draw_backend(ui: &mut egui::Ui, settings: &mut AppSettings, state: &mut SettingsState) {
    ui.heading(tr("Translation backend"));
    ui.label(
        egui::RichText::new(
            "Strata is the local backend and the default: it serves qwen4-35b for both \
             translation and the AI quality check. Only a `claude-*` model name routes \
             elsewhere (the Claude API, or the Claude Code CLI for `claude-code:*`).",
        )
        .small()
        .weak(),
    );
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.label(tr("Model:"));
        ui.add(egui::TextEdit::singleline(&mut settings.strata_model).desired_width(240.0));
        if ui
            .button("Reset to default")
            .on_hover_text(crate::strata::DEFAULT_MODEL)
            .clicked()
        {
            settings.strata_model = crate::strata::DEFAULT_MODEL.to_string();
        }
    });
    let route = if crate::claude::is_claude_code_model(&settings.strata_model) {
        "Claude Code CLI (subscription)"
    } else if crate::claude::is_claude_model(&settings.strata_model) {
        "Claude API"
    } else {
        "Strata (local)"
    };
    ui.label(egui::RichText::new(crate::trf!("→ routes to: {route}", route = route)).small());

    ui.add_space(8.0);
    ui.collapsing("Strata server", |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("Server URL:"));
            ui.add(egui::TextEdit::singleline(&mut settings.strata_url).desired_width(240.0));
            if ui
                .button("Reset")
                .on_hover_text(crate::strata::DEFAULT_URL)
                .clicked()
            {
                settings.strata_url = crate::strata::DEFAULT_URL.to_string();
            }
            if ui
                .button(tr("Use Ollama"))
                .on_hover_text(tr(
                    "Point this OpenAI-compatible client at a local Ollama server on port 11434",
                ))
                .clicked()
            {
                settings.strata_url = crate::strata::OLLAMA_COMPAT_URL.to_string();
                state.strata_status = None;
            }
            if ui
                .button("Test connection")
                .on_hover_text("GETs /health, /api/tags or /v1/models from the configured server")
                .clicked()
            {
                state.strata_status = Some(probe_strata(&settings.strata_url));
            }
        });
        if let Some(status) = &state.strata_status {
            let color = if status.starts_with('✓') {
                egui::Color32::from_rgb(120, 200, 120)
            } else {
                egui::Color32::from_rgb(220, 120, 90)
            };
            ui.colored_label(color, status);
        }
        ui.label(
            egui::RichText::new(
                "Start it with /mnt/ssd/Strata/run-strata-qwen4.sh (serves port 8087).",
            )
            .small()
            .weak(),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(tr("In-flight requests:"));
            ui.add(egui::Slider::new(&mut settings.strata_workers, 1..=16))
                .on_hover_text(
                    "Strata runs one sequence at a time; extra requests only prime its queue.",
                );
        });
        ui.horizontal(|ui| {
            ui.label(tr("Answer budget (max_tokens):"));
            ui.add(egui::Slider::new(
                &mut settings.strata_max_tokens,
                128..=8192,
            ));
        });
        ui.horizontal(|ui| {
            ui.label(tr("Temperature:"));
            ui.add(egui::Slider::new(
                &mut settings.strata_temperature,
                0.0..=1.5,
            ));
        });
        ui.horizontal(|ui| {
            ui.label(tr("Request timeout:"));
            ui.add(egui::Slider::new(&mut settings.strata_timeout_secs, 30..=1800).suffix(" s"));
        });
        ui.checkbox(
            &mut settings.strata_disable_thinking,
            "Disable thinking for translations",
        )
        .on_hover_text(
            "Sends chat_template_kwargs.enable_thinking=false so the reasoning pass never \
             lands in the translation. The AI quality check keeps thinking on, because the \
             VERDICT block follows the reasoning.",
        );
    });

    ui.add_space(6.0);
    ui.collapsing("AI quality check", |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("Model:"));
            ui.add(egui::TextEdit::singleline(&mut settings.ai_qc_model).desired_width(200.0));
            if ui.button(tr("Reset")).clicked() {
                settings.ai_qc_model = crate::strata::DEFAULT_MODEL.to_string();
            }
        });
        ui.label(
            egui::RichText::new(
                "Runs on the same Strata server. A truncated verdict would read as \"no \
                 issues\", so its budget is larger than a translation's.",
            )
            .small()
            .weak(),
        );
    });

    ui.add_space(6.0);
    ui.collapsing("Claude (optional)", |ui| {
        ui.horizontal(|ui| {
            ui.label(tr("API key:"));
            ui.add(
                egui::TextEdit::singleline(&mut state.claude_api_key)
                    .password(true)
                    .hint_text(if settings.claude_api_key_set {
                        "stored on disk (obfuscated) — leave blank to keep"
                    } else {
                        "sk-ant-…"
                    })
                    .desired_width(320.0),
            );
            if ui.button(tr("Save key")).clicked() {
                let key = state.claude_api_key.trim().to_string();
                state.claude_key_error = None;
                if key.is_empty() {
                    settings.claude_api_key_set = false;
                } else {
                    match crate::settings::save_claude_api_key(&key) {
                        Ok(()) => {
                            settings.claude_api_key_set = true;
                            state.claude_api_key.clear();
                        }
                        Err(e) => {
                            // Do not leave the flag claiming the key is stored
                            // when it is not, and say why rather than reverting
                            // the checkbox with no explanation.
                            settings.claude_api_key_set = false;
                            state.claude_key_error = Some(format!("{}: {e}", tr("Could not save the key")));
                        }
                    }
                }
            }
            if ui.button(tr("Clear")).clicked() {
                state.claude_api_key.clear();
                let _ = crate::settings::save_claude_api_key("");
                settings.claude_api_key_set = false;
            }
        });
        if let Some(err) = &state.claude_key_error {
            ui.colored_label(egui::Color32::from_rgb(220, 120, 120), err);
        }
        let cli = crate::claude::find_claude_cli();
        ui.label(match cli {
            Some(p) => crate::trf!("claude CLI: {p}", p = p),
            None => "claude CLI: not found (set CLAUDE_CLI_PATH to override)".into(),
        });

        ui.add_space(6.0);
        ui.checkbox(
            &mut settings.enable_mcp,
            "Let Claude use remote MCP servers in chat (Messages-API connector)",
        );
        ui.label(
            egui::RichText::new(
                "The connection is made server-side: Anthropic fetches the URL and runs the \
                 tools. Chat only — the translation pipeline never issues tool calls.",
            )
            .small()
            .weak(),
        );
        // the server table: name / url / token rows with add+remove
        let mut remove: Option<usize> = None;
        for (i, server) in settings.mcp_servers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}.", i + 1));
                ui.add(
                    egui::TextEdit::singleline(&mut server.name)
                        .hint_text(tr("name"))
                        .desired_width(90.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut server.url)
                        .hint_text(tr("https://…/mcp"))
                        .desired_width(240.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut server.authorization_token)
                        .hint_text(tr("auth token (optional)"))
                        .password(true)
                        .desired_width(140.0),
                );
                if ui.small_button("✗").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            settings.mcp_servers.remove(i);
        }
        if ui.button(tr("+ Add server")).clicked() {
            settings
                .mcp_servers
                .push(crate::claude::McpServer::default());
        }
    });

    ui.add_space(8.0);
    ui.checkbox(
        &mut settings.protect_english_text,
        "Protect English text when the source is not English",
    );
}

/// Probe a Strata server and describe the result in one line.
fn probe_strata(url: &str) -> String {
    if !crate::strata::is_up(url) {
        return crate::trf!("✗ no response from {url}/health — is the server running?", url = url);
    }
    let models = crate::strata::list_models(url);
    if models.is_empty() {
        "✓ server is up (it lists no models)".to_string()
    } else {
        crate::trfp!("✓ server is up — models: {}", models.join(", "))
    }
}

fn draw_language(ui: &mut egui::Ui, settings: &mut AppSettings) {
    ui.heading(tr("Languages"));
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(tr("Source:"));
        egui::ComboBox::from_id_salt("src_lang")
            .selected_text(
                crate::settings::language_code_to_name(&settings.default_source_lang)
                    .unwrap_or(&settings.default_source_lang)
                    .to_string(),
            )
            .show_ui(ui, |ui| {
                for (name, code) in SUPPORTED_LANGUAGES {
                    if ui
                        .selectable_label(settings.default_source_lang == *code, *name)
                        .clicked()
                    {
                        settings.default_source_lang = code.to_string();
                    }
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(tr("Target:"));
        egui::ComboBox::from_id_salt("tgt_lang")
            .selected_text(
                crate::settings::language_code_to_name(&settings.default_target_lang)
                    .unwrap_or(&settings.default_target_lang)
                    .to_string(),
            )
            .show_ui(ui, |ui| {
                for (name, code) in SUPPORTED_LANGUAGES {
                    if ui
                        .selectable_label(settings.default_target_lang == *code, *name)
                        .clicked()
                    {
                        settings.default_target_lang = code.to_string();
                    }
                }
            });
    });

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(tr("Target file encoding:"));
        egui::ComboBox::from_id_salt("tgt_enc")
            .selected_text(settings.target_encoding.clone())
            .show_ui(ui, |ui| {
                for enc in ["windows-1251", "windows-1250", "windows-1252", "utf-8"] {
                    if ui
                        .selectable_label(settings.target_encoding == enc, enc)
                        .clicked()
                    {
                        settings.target_encoding = enc.to_string();
                    }
                }
            });
    });

    ui.add_space(10.0);
    ui.heading(tr("Player gender"));
    ui.label(
        egui::RichText::new(
            "English does not encode the player's grammatical gender, but many targets do. \
             The choice applies to the whole file (a .strings file stores one text per ID).",
        )
        .small()
        .weak(),
    );
    let gendered = prompts::is_gendered_target(&settings.default_target_lang);
    ui.horizontal(|ui| {
        for (label, value) in [
            ("Unspecified", ""),
            ("Male", "male"),
            ("Female", "female"),
            ("Neutral", "neutral"),
        ] {
            if ui.radio(settings.player_gender == value, label).clicked() {
                settings.player_gender = value.to_string();
                prompts::set_player_gender(value);
            }
        }
    });
    if !gendered {
        ui.label(
            egui::RichText::new(format!(
                "{} has no grammatical gender — this setting does nothing for it.",
                crate::settings::language_code_to_name(&settings.default_target_lang)
                    .unwrap_or(&settings.default_target_lang)
            ))
            .small()
            .weak(),
        );
    }
    ui.checkbox(
        &mut settings.warn_player_gender_unset,
        "Warn before a batch that contains player-referring strings",
    );
}

fn draw_prompt(ui: &mut egui::Ui, settings: &mut AppSettings, state: &mut SettingsState) {
    if ui.button(tr("Open Full Prompt Editor…")).clicked() {
        state.open_prompt_editor = true;
    }
    ui.separator();
    ui.heading(tr("Translation prompt"));
    ui.label(
        egui::RichText::new(
            "These apply to every backend: dials tweak tone, the style override replaces \
             Rule 1 for one target language, the addendum is appended to every prompt.",
        )
        .small()
        .weak(),
    );
    ui.add_space(6.0);

    for spec in PROMPT_DIALS {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(spec.label).strong());
            if spec.multi {
                let mut selected = state.dials.multi.get(spec.key).cloned().unwrap_or_default();
                for (key, label, _) in spec.options {
                    let mut on = selected.iter().any(|s| s == key);
                    if ui.checkbox(&mut on, *label).changed() {
                        selected.retain(|s| s != key);
                        if on {
                            selected.push((*key).to_string());
                        }
                        if selected.is_empty() {
                            state.dials.multi.remove(spec.key);
                        } else {
                            state
                                .dials
                                .multi
                                .insert(spec.key.to_string(), selected.clone());
                        }
                    }
                }
            } else {
                let current = state
                    .dials
                    .single
                    .get(spec.key)
                    .cloned()
                    .unwrap_or_else(|| spec.default.to_string());
                for (key, label, _) in spec.options {
                    if ui.radio(current == *key, *label).clicked() {
                        if *key == spec.default {
                            state.dials.single.remove(spec.key);
                        } else {
                            state
                                .dials
                                .single
                                .insert(spec.key.to_string(), (*key).to_string());
                        }
                    }
                }
            }
        });
        ui.add_space(4.0);
    }

    ui.separator();
    ui.heading(tr("Style rule override"));
    let target = settings.default_target_lang.clone();
    ui.label(
        egui::RichText::new(crate::trfp!("Replaces the built-in style rule for {} (leave blank to keep it).", crate::settings::language_code_to_name(&target).unwrap_or(&target)))
        .small(),
    );
    if state.style_override_edit.is_empty() {
        state.style_override_edit = state
            .style_overrides
            .get(&target)
            .cloned()
            .unwrap_or_default();
    }
    ui.add(
        egui::TextEdit::multiline(&mut state.style_override_edit)
            .desired_rows(4)
            .desired_width(f32::INFINITY),
    );
    let builtin = prompts::default_style_rule(&target);
    ui.collapsing("Built-in rule (read-only)", |ui| {
        ui.label(egui::RichText::new(builtin).small().monospace());
    });

    ui.separator();
    ui.heading(tr("Global addendum"));
    ui.add(
        egui::TextEdit::multiline(&mut state.addendum)
            .desired_rows(4)
            .desired_width(f32::INFINITY),
    );
}

/// Behaviour tab: the Python editor's workflow toggles and thresholds.
fn draw_behavior(ui: &mut egui::Ui, settings: &mut AppSettings, state: &mut SettingsState) {
    ui.heading(tr("Translation behavior"));
    ui.checkbox(&mut settings.auto_save, tr("Save table after each successful translation"));
    ui.checkbox(&mut settings.auto_self_review, tr("Run quality check after a batch"));
    ui.checkbox(&mut settings.enable_ai_qc, tr("Enable AI quality check"));
    ui.checkbox(&mut settings.enable_glossary, tr("Enable glossary"));
    ui.checkbox(&mut settings.enable_term_protection, tr("Enable term protection"));
    ui.checkbox(&mut settings.enable_cache, tr("Enable translation cache"));
    ui.checkbox(
        &mut settings.enable_pre_translation_estimate,
        tr("Show cost/size estimate before a batch"),
    );
    ui.checkbox(&mut settings.enable_lore_rag, tr("Enable Lore RAG context"));
    ui.checkbox(&mut settings.protect_named_entities, tr("Protect named entities"));
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(tr("Quality level:"));
        egui::ComboBox::from_id_salt("quality_level")
            .selected_text(settings.quality_level.clone())
            .show_ui(ui, |ui| {
                for level in ["quick", "standard", "strict"] {
                    ui.selectable_value(&mut settings.quality_level, level.to_string(), level);
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(tr("Long string threshold:"));
        ui.add(egui::DragValue::new(&mut settings.long_string_threshold).range(0..=100_000));
    });
    ui.horizontal(|ui| {
        ui.label(tr("Long string action:"));
        egui::ComboBox::from_id_salt("long_string_action")
            .selected_text(settings.long_string_action.clone())
            .show_ui(ui, |ui| {
                for action in ["warn", "skip", "split"] {
                    ui.selectable_value(&mut settings.long_string_action, action.to_string(), action);
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(tr("Fuzzy TM ceiling:"));
        ui.add(egui::Slider::new(&mut settings.tm_fuzzy_max_score, 0.5..=1.0));
    });
    ui.horizontal(|ui| {
        ui.label(tr("Lore snippet limit:"));
        ui.add(egui::DragValue::new(&mut settings.lore_rag_max_snippet_chars).range(0..=10_000));
    });
    ui.horizontal(|ui| {
        ui.label(tr("Protected terms file:"));
        ui.text_edit_singleline(&mut settings.protected_terms_file);
    });
    ui.horizontal(|ui| {
        ui.label(tr("Skipped string types (comma separated):"));
        let mut joined = settings.skip_string_types.join(", ");
        if ui.text_edit_singleline(&mut joined).changed() {
            settings.skip_string_types = joined
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
        }
    });
    ui.separator();
    ui.heading(tr("Keyboard Shortcuts"));
    ui.label(
        egui::RichText::new(tr(
            "egui handles its own keys; these labels are shown in the command palette.",
        ))
        .small()
        .weak(),
    );
    let mut remove = None;
    for (i, (action, key)) in settings.custom_shortcuts.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(crate::trf!("{action} → {key}", action = action, key = key));
            if ui.small_button(tr("Remove")).clicked() {
                remove = Some(action.clone());
            }
        });
        let _ = i;
    }
    if let Some(action) = remove {
        settings.custom_shortcuts.remove(&action);
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut state.shortcut_action).hint_text(tr("Action")));
        ui.add(egui::TextEdit::singleline(&mut state.shortcut_value).hint_text(tr("Key")));
        if ui.button(tr("Add shortcut")).clicked()
            && !state.shortcut_action.trim().is_empty()
            && !state.shortcut_value.trim().is_empty()
        {
            settings.custom_shortcuts.insert(
                state.shortcut_action.trim().to_string(),
                state.shortcut_value.trim().to_string(),
            );
            state.shortcut_action.clear();
            state.shortcut_value.clear();
        }
    });
}

/// Security/performance tab. These flags are persisted; the cache encryption
/// and audit log are applied when the matching managers are constructed.
fn draw_security(ui: &mut egui::Ui, settings: &mut AppSettings) {
    ui.heading(tr("Security & performance"));
    ui.checkbox(&mut settings.encrypt_cache, tr("Encrypt translation cache at rest"));
    ui.checkbox(&mut settings.audit_logging, tr("Write an audit log"));
    ui.checkbox(&mut settings.color_blind_mode, tr("Use color-blind-safe status colors"));
    ui.checkbox(
        &mut settings.check_updates_on_startup,
        tr("Check for updates on startup"),
    );
    ui.horizontal(|ui| {
        ui.label(tr("Last known update:"));
        ui.text_edit_singleline(&mut settings.last_known_update);
    });
}

fn draw_appearance(
    ui: &mut egui::Ui,
    settings: &mut AppSettings,
    state: &mut SettingsState,
    theme_names: &[String],
) {
    ui.heading(tr("Appearance"));
    ui.horizontal(|ui| {
        ui.label(tr("Theme:"));
        egui::ComboBox::from_id_salt("theme")
            .selected_text(settings.theme.clone())
            .show_ui(ui, |ui| {
                for theme in theme_names {
                    if ui
                        .selectable_label(settings.theme == *theme, theme)
                        .clicked()
                    {
                        settings.theme = theme.clone();
                    }
                }
            });
        if ui.button(tr("Theme Editor…")).clicked() {
            state.open_theme_editor = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label(tr("UI language:"));
        egui::ComboBox::from_id_salt("ui_language")
            .selected_text(
                crate::i18n::LOCALES
                    .iter()
                    .find(|(_, code)| *code == settings.ui_language)
                    .map(|(name, _)| *name)
                    .unwrap_or(&settings.ui_language),
            )
            .show_ui(ui, |ui| {
                for (name, code) in crate::i18n::LOCALES {
                    if ui
                        .selectable_label(settings.ui_language == *code, *name)
                        .clicked()
                    {
                        settings.ui_language = (*code).to_string();
                        crate::i18n::set_locale(code);
                    }
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(tr("UI font size:"));
        ui.add(egui::Slider::new(&mut settings.ui_font_size, 9.0..=22.0));
    });
    ui.separator();
    ui.heading(tr("Background"));
    ui.checkbox(&mut settings.background_enabled, tr("Show a background image"));
    ui.horizontal(|ui| {
        ui.label(tr("Image:"));
        ui.text_edit_singleline(&mut settings.background_path);
    });
    ui.horizontal(|ui| {
        ui.label(tr("Opacity:"));
        ui.add(egui::Slider::new(&mut settings.background_opacity, 0.05..=0.9));
    });
    ui.horizontal(|ui| {
        ui.label(tr("Fit:"));
        egui::ComboBox::from_id_salt("background_fit")
            .selected_text(settings.background_fit_mode.clone())
            .show_ui(ui, |ui| {
                for fit in ["fit", "fill", "stretch"] {
                    ui.selectable_value(
                        &mut settings.background_fit_mode,
                        fit.to_string(),
                        fit,
                    );
                }
            });
    });
}

/// Audio tab: which TTS engine the "Speak translation" button will use.
///
/// The picker is not a free choice — `tts_engine::synthesize` falls back to
/// eSpeak-NG whenever Piper is unavailable — so this page reports what is
/// actually detected rather than offering a setting that might be ignored.
fn draw_audio(ui: &mut egui::Ui, settings: &mut AppSettings) {
    ui.heading(tr("Audio / Text-to-speech"));
    ui.label(
        egui::RichText::new(
            "Text-to-speech reads a translation aloud so its length can be compared \
             with the original voice clip. Piper sounds closer to a game narrator; \
             eSpeak-NG needs no extra download.",
        )
        .small()
        .weak(),
    );
    ui.add_space(8.0);

    // One source of truth for "is Piper usable": the same helper the audio
    // panel calls, so this status line cannot disagree with what plays.
    let piper_args = crate::tts_engine::piper_args(&settings.piper_binary, &settings.piper_model);
    let binary_ok = piper_args
        .as_ref()
        .is_some_and(|(b, _)| crate::tts_engine::piper_available(b));
    let model_set = !settings.piper_model.trim().is_empty();
    let model_exists = piper_args.as_ref().is_some_and(|(_, m)| m.is_file());
    let piper_ok = binary_ok && model_exists;
    let espeak_ok = crate::tts_engine::espeak_available("espeak-ng");

    ui.horizontal(|ui| {
        ui.label(tr("Active engine:"));
        let (text, colour) = if piper_ok {
            ("Piper (neural)", egui::Color32::from_rgb(120, 200, 120))
        } else if espeak_ok {
            (
                "eSpeak-NG (built-in)",
                egui::Color32::from_rgb(200, 200, 120),
            )
        } else {
            ("none — TTS unavailable", egui::Color32::from_rgb(220, 120, 120))
        };
        ui.colored_label(colour, text);
    });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(tr("Piper executable:"));
        ui.add(
            egui::TextEdit::singleline(&mut settings.piper_binary)
                .hint_text("piper")
                .desired_width(320.0),
        );
    });
    ui.horizontal(|ui| {
        ui.label(tr("Piper voice model:"));
        ui.add(
            egui::TextEdit::singleline(&mut settings.piper_model)
                .hint_text("/path/to/en_US-lessac-medium.onnx")
                .desired_width(320.0),
        );
        if ui.button("…").clicked() {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Piper voice", &["onnx"])
                .pick_file()
            {
                settings.piper_model = path.display().to_string();
            }
        }
    });

    // State the reason Piper is inactive instead of leaving the user to guess
    // why their configured engine is not being used.
    if !piper_ok {
        let reason = if !model_set {
            "No voice model set, so Piper is skipped and eSpeak-NG is used."
        } else if !binary_ok {
            "That Piper executable could not be run (check the path or install it)."
        } else {
            "That voice model file does not exist."
        };
        ui.label(egui::RichText::new(reason).small().weak());
    }
    if !espeak_ok && !piper_ok {
        ui.label(
            egui::RichText::new("Install espeak-ng to enable text-to-speech.")
                .small()
                .weak(),
        );
    }
    ui.separator();
    ui.heading(tr("eSpeak-NG fallback"));
    ui.horizontal(|ui| {
        ui.label(tr("Engine:"));
        egui::ComboBox::from_id_salt("tts_engine_type")
            .selected_text(settings.tts_engine_type.clone())
            .show_ui(ui, |ui| {
                for engine in ["auto", "piper", "espeak"] {
                    ui.selectable_value(
                        &mut settings.tts_engine_type,
                        engine.to_string(),
                        engine,
                    );
                }
            });
    });
    ui.horizontal(|ui| {
        ui.label(tr("eSpeak executable:"));
        ui.text_edit_singleline(&mut settings.espeak_binary);
    });
    ui.horizontal(|ui| {
        ui.label(tr("Voice:"));
        ui.text_edit_singleline(&mut settings.espeak_voice);
        ui.label(tr("Speed:"));
        ui.add(egui::DragValue::new(&mut settings.espeak_speed).range(80..=400));
    });
    ui.checkbox(&mut settings.tts_auto_preview, tr("Auto-preview on selection"));
    ui.horizontal(|ui| {
        ui.label(tr("Audio directory:"));
        ui.text_edit_singleline(&mut settings.audio_dir);
    });
    ui.horizontal(|ui| {
        ui.label(tr("Voice data:"));
        ui.text_edit_singleline(&mut settings.voice_data_dir);
    });
    ui.horizontal(|ui| {
        ui.label(tr("Voice language:"));
        ui.text_edit_singleline(&mut settings.voice_language);
    });
    ui.horizontal(|ui| {
        ui.label(tr("vgmstream executable:"));
        ui.text_edit_singleline(&mut settings.vgmstream_binary);
    });
}

/// NexusMods tab: SSO sign-in per the API Acceptable Use Policy — the key is
/// issued through the browser, never pasted by hand.
fn draw_nexus(ui: &mut egui::Ui, settings: &mut AppSettings, state: &mut SettingsState) {
    ui.label(
        egui::RichText::new(
            "NexusMods' Acceptable Use Policy forbids public apps from using pasted \
             personal API keys, so the key is issued through Single Sign-On: click \
             Sign in, open the URL in your browser, approve the request, and the \
             per-user key is delivered over the WebSocket.",
        )
        .small()
        .weak(),
    );
    ui.add_space(6.0);

    let signed_in = !settings.nexusmods_api_key.is_empty();
    ui.horizontal(|ui| {
        if signed_in {
            ui.colored_label(
                egui::Color32::from_rgb(120, 200, 120),
                tr("Signed in (key stored, obfuscated on disk)"),
            );
            if ui.button(tr("Sign out")).clicked() {
                settings.nexusmods_api_key.clear();
                settings.nexusmods_sso_token.clear();
                let _ = settings.save_settings();
                state.sso_status = Some("Signed out.".to_string());
            }
        } else if ui
            .add_enabled(
                !state.sso_request,
                egui::Button::new(tr("Sign in with browser…")),
            )
            .clicked()
        {
            state.sso_request = true;
            state.sso_status = Some("Connecting to sso.nexusmods.com…".into());
        }
    });

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(tr("SSO app slug:"));
        if ui
            .add(
                egui::TextEdit::singleline(&mut settings.nexusmods_sso_slug)
                    .hint_text(crate::nexusmods_sso::DEFAULT_SLUG)
                    .desired_width(260.0),
            )
            .lost_focus()
        {
            let _ = settings.save_settings();
        }
    });
    ui.label(
        egui::RichText::new(
            "The slug must be registered with NexusMods (name + description + logo); \
             an unregistered one shows \"Application ID was invalid\" in the browser.",
        )
        .small()
        .weak(),
    );

    if let Some(status) = &state.sso_status {
        ui.add_space(6.0);
        ui.label(status);
    }
}
