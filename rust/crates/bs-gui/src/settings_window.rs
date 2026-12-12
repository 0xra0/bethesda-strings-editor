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
    Appearance,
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
                ui.selectable_value(&mut state.tab, SettingsTab::Appearance, "Appearance");
                ui.selectable_value(&mut state.tab, SettingsTab::Nexus, "NexusMods");
            });
            ui.separator();

            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| match state.tab {
                    SettingsTab::Backend => draw_backend(ui, settings, state),
                    SettingsTab::Language => draw_language(ui, settings),
                    SettingsTab::Prompt => draw_prompt(ui, settings, state),
                    SettingsTab::Appearance => {
                        draw_appearance(ui, settings, state, theme_names)
                    }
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
                    egui::RichText::new(format!(
                        "config: {}",
                        crate::settings::config_dir().display()
                    ))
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
    ui.label(egui::RichText::new(format!("→ routes to: {route}")).small());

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
                .button("Test connection")
                .on_hover_text("GETs /health and /v1/models from the Strata server")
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
                if key.is_empty() {
                    settings.claude_api_key_set = false;
                } else {
                    settings.claude_api_key_set =
                        crate::settings::save_claude_api_key(&key).is_ok();
                    if settings.claude_api_key_set {
                        state.claude_api_key.clear();
                    }
                }
            }
            if ui.button(tr("Clear")).clicked() {
                state.claude_api_key.clear();
                let _ = crate::settings::save_claude_api_key("");
                settings.claude_api_key_set = false;
            }
        });
        let cli = crate::claude::find_claude_cli();
        ui.label(match cli {
            Some(p) => format!("claude CLI: {p}"),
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
        return format!("✗ no response from {url}/health — is the server running?");
    }
    let models = crate::strata::list_models(url);
    if models.is_empty() {
        "✓ server is up (it lists no models)".to_string()
    } else {
        format!("✓ server is up — models: {}", models.join(", "))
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
        egui::RichText::new(format!(
            "Replaces the built-in style rule for {} (leave blank to keep it).",
            crate::settings::language_code_to_name(&target).unwrap_or(&target)
        ))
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
