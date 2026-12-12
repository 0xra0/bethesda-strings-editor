//! Port of `gui/macro_recorder.py` — a small sequence recorder that replays
//! regex-replace / set-status steps across many table rows at once.
//!
//! Steps are plain data (serialisable to JSON), so a macro can be saved, shared
//! and replayed on a different file.

use serde::{Deserialize, Serialize};

/// Which field a regex step edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacroField {
    Translated,
    Source,
}

impl MacroField {
    pub fn label(&self) -> &'static str {
        match self {
            MacroField::Translated => "Translated",
            MacroField::Source => "Source",
        }
    }
}

/// The row status a step can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum MacroStatus {
    #[default]
    Pending,
    Translated,
    Approved,
}

impl MacroStatus {
    pub fn label(&self) -> &'static str {
        match self {
            MacroStatus::Pending => "pending",
            MacroStatus::Translated => "translated",
            MacroStatus::Approved => "approved",
        }
    }
}

/// One replayable step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "args", rename_all = "snake_case")]
pub enum MacroStep {
    /// Regex substitution in one field.
    RegexReplace {
        pattern: String,
        replacement: String,
        #[serde(default)]
        field: Option<MacroField>,
        #[serde(default)]
        ignore_case: bool,
    },
    /// Set the row's status (and clear the text when moving to pending).
    SetStatus { status: MacroStatus },
}

impl MacroStep {
    pub fn regex_replace(
        pattern: &str,
        replacement: &str,
        field: MacroField,
        ignore_case: bool,
    ) -> Self {
        MacroStep::RegexReplace {
            pattern: pattern.to_string(),
            replacement: replacement.to_string(),
            field: Some(field),
            ignore_case,
        }
    }

    pub fn description(&self) -> String {
        match self {
            MacroStep::RegexReplace {
                pattern,
                replacement,
                field,
                ignore_case,
            } => crate::trf!("Replace /{pattern}/ → '{replacement}' in {arg0}{arg1}", pattern = pattern, replacement = replacement, arg0 = field.unwrap_or(MacroField::Translated).label(), arg1 = if *ignore_case { " (ignore case)" } else { "" }),
            MacroStep::SetStatus { status } => crate::trfp!("Set status → {}", status.label()),
        }
    }
}

/// A row as the macro sees it: the two editable fields plus the status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacroRow {
    pub source: String,
    pub translation: String,
    pub status: MacroStatus,
}

/// Records a sequence of steps and replays them against rows.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MacroRecorder {
    steps: Vec<MacroStep>,
}

impl MacroRecorder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn steps(&self) -> &[MacroStep] {
        &self.steps
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }

    pub fn set_steps(&mut self, steps: Vec<MacroStep>) {
        self.steps = steps;
    }

    pub fn push(&mut self, step: MacroStep) {
        self.steps.push(step);
    }

    /// Apply all steps to one row. Returns true if the row changed.
    pub fn apply_to_row(&self, row: &mut MacroRow) -> bool {
        let mut touched = false;
        for step in &self.steps {
            match step {
                MacroStep::RegexReplace {
                    pattern,
                    replacement,
                    field,
                    ignore_case,
                } => {
                    if pattern.is_empty() {
                        continue;
                    }
                    let field = field.unwrap_or(MacroField::Translated);
                    let text = match field {
                        MacroField::Translated => row.translation.clone(),
                        MacroField::Source => row.source.clone(),
                    };
                    let Some(re) = build_regex(pattern, *ignore_case) else {
                        continue;
                    };
                    let new_text = re.replace_all(&text, replacement.as_str()).into_owned();
                    if new_text != text {
                        match field {
                            MacroField::Translated => row.translation = new_text,
                            MacroField::Source => row.source = new_text,
                        }
                        touched = true;
                    }
                }
                MacroStep::SetStatus { status } => {
                    if row.status != *status {
                        if *status == MacroStatus::Pending {
                            row.translation.clear();
                        }
                        row.status = *status;
                        touched = true;
                    }
                }
            }
        }
        touched
    }

    /// Apply all steps to each selected row; returns how many rows changed.
    pub fn replay_on_rows(&self, rows: &mut [&mut MacroRow], row_indices: &[usize]) -> usize {
        let mut modified = 0usize;
        for &index in row_indices {
            if let Some(row) = rows.get_mut(index) {
                if self.apply_to_row(row) {
                    modified += 1;
                }
            }
        }
        modified
    }

    /// Dry run: count rows that *would* change, without changing anything.
    pub fn count_matches(&self, rows: &[MacroRow], row_indices: &[usize]) -> usize {
        let mut count = 0usize;
        for &index in row_indices {
            let Some(row) = rows.get(index) else { continue };
            let mut probe = row.clone();
            if self.apply_to_row(&mut probe) {
                count += 1;
            }
        }
        count
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{\"steps\":[]}".into())
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }
}

fn build_regex(pattern: &str, ignore_case: bool) -> Option<regex::Regex> {
    let source = if ignore_case {
        format!("(?i){pattern}")
    } else {
        pattern.to_string()
    };
    regex::Regex::new(&source).ok()
}
