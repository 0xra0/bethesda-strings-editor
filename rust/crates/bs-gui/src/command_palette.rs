//! Port of `gui/keyboard_manager.py` + `gui/command_palette.py` — a central
//! registry of application actions that powers the Ctrl+K command palette.
//!
//! In Qt the actions were QActions with real shortcuts; in egui the palette is
//! the dispatcher: the app renders the palette window, and the *chosen* action
//! is handed back so the app runs it. Matching is substring against
//! name/description/category/keywords, as in the Python `search`.

/// One registered application action.
#[derive(Debug, Clone)]
pub struct ActionEntry {
    /// e.g. `translate_selected`
    pub id: &'static str,
    /// Display name in the palette
    pub name: &'static str,
    /// Grouping: "File", "Translation", "Tools", "View"…
    pub category: &'static str,
    /// Shortcut shown for orientation ("Ctrl+O", "F7", "")
    pub shortcut: &'static str,
    /// Extra search terms
    pub keywords: &'static [&'static str],
}

/// The registry: every action the palette can run, in display order.
pub fn all_actions() -> Vec<ActionEntry> {
    vec![
        ActionEntry {
            id: "open",
            name: "Open…",
            category: "File",
            shortcut: "",
            keywords: &["load", "strings", "esp", "ba2"],
        },
        ActionEntry {
            id: "save",
            name: "Save",
            category: "File",
            shortcut: "",
            keywords: &["write"],
        },
        ActionEntry {
            id: "save_as",
            name: "Save As…",
            category: "File",
            shortcut: "",
            keywords: &["write", "export"],
        },
        ActionEntry {
            id: "translate_all",
            name: "Translate All Pending",
            category: "Translation",
            shortcut: "",
            keywords: &["batch", "ai"],
        },
        ActionEntry {
            id: "translate_selected",
            name: "Translate Selected",
            category: "Translation",
            shortcut: "",
            keywords: &["one", "row", "ai"],
        },
        ActionEntry {
            id: "cancel_batch",
            name: "Cancel batch",
            category: "Translation",
            shortcut: "",
            keywords: &["stop"],
        },
        ActionEntry {
            id: "quality_check",
            name: "Run Quality Check",
            category: "Translation",
            shortcut: "",
            keywords: &["qc", "verify"],
        },
        ActionEntry {
            id: "auto_fix",
            name: "Auto-fix issues",
            category: "Translation",
            shortcut: "",
            keywords: &["repair", "whitespace"],
        },
        ActionEntry {
            id: "consistency",
            name: "Consistency Check",
            category: "Translation",
            shortcut: "Ctrl+Alt+K",
            keywords: &["canonical", "same source"],
        },
        ActionEntry {
            id: "gender_check",
            name: "Gender Agreement Check",
            category: "Translation",
            shortcut: "Ctrl+Alt+G",
            keywords: &["ukrainian", "adjective"],
        },
        ActionEntry {
            id: "next_untranslated",
            name: "Next untranslated",
            category: "Navigation",
            shortcut: "F7",
            keywords: &["jump", "pending"],
        },
        ActionEntry {
            id: "advanced_search",
            name: "Advanced Search…",
            category: "Navigation",
            shortcut: "Ctrl+F",
            keywords: &["find", "replace", "regex"],
        },
        ActionEntry {
            id: "tools",
            name: "Tools…",
            category: "Tools",
            shortcut: "",
            keywords: &["width", "fonts", "vmad", "validate", "dialogue"],
        },
        ActionEntry {
            id: "batch_folder",
            name: "Batch Translate Folder…",
            category: "Tools",
            shortcut: "",
            keywords: &["directory", "bulk"],
        },
        ActionEntry {
            id: "dialogue_tree",
            name: "Dialogue Tree…",
            category: "Tools",
            shortcut: "",
            keywords: &["quest", "topic", "response", "context"],
        },
        ActionEntry {
            id: "glossary",
            name: "Glossary…",
            category: "Tools",
            shortcut: "",
            keywords: &["terms", "terminology"],
        },
        ActionEntry {
            id: "quick_add_term",
            name: "Quick Add Glossary Term…",
            category: "Tools",
            shortcut: "",
            keywords: &["glossary", "term", "add"],
        },
        ActionEntry {
            id: "lore",
            name: "Lore Library…",
            category: "Tools",
            shortcut: "",
            keywords: &["rag", "context"],
        },
        ActionEntry {
            id: "sessions",
            name: "Sessions…",
            category: "View",
            shortcut: "",
            keywords: &["workspace", "switch"],
        },
        ActionEntry {
            id: "macros",
            name: "Macros…",
            category: "View",
            shortcut: "Ctrl+M",
            keywords: &["record", "replay"],
        },
        ActionEntry {
            id: "diff",
            name: "Diff Viewer…",
            category: "View",
            shortcut: "",
            keywords: &["compare", "changes"],
        },
        ActionEntry {
            id: "tm_browser",
            name: "Browse Translation Memory…",
            category: "View",
            shortcut: "",
            keywords: &["memory", "entries"],
        },
        ActionEntry {
            id: "nexus_browser",
            name: "Browse NexusMods…",
            category: "Tools",
            shortcut: "",
            keywords: &["nexusmods", "mods", "download", "search", "translation"],
        },
        ActionEntry {
            id: "settings",
            name: "Settings…",
            category: "View",
            shortcut: "",
            keywords: &["preferences", "backend", "strata"],
        },
        ActionEntry {
            id: "prompt_editor",
            name: "Translation Prompt Editor…",
            category: "Translation",
            shortcut: "",
            keywords: &["prompt", "dials", "style", "addendum"],
        },
        ActionEntry {
            id: "glossary_suggest",
            name: "Glossary Suggestions…",
            category: "Translation",
            shortcut: "",
            keywords: &["terms", "dictionary", "suggest"],
        },
        ActionEntry {
            id: "protected_terms",
            name: "Protected Terms…",
            category: "Translation",
            shortcut: "",
            keywords: &["names", "locked", "placeholders"],
        },
        ActionEntry {
            id: "speaker_panel",
            name: "Speaker Panel…",
            category: "View",
            shortcut: "",
            keywords: &["npc", "voice", "formid"],
        },
        ActionEntry {
            id: "whats_this",
            name: "What's This…",
            category: "Help",
            shortcut: "",
            keywords: &["help", "guide", "widgets"],
        },
        ActionEntry {
            id: "theme",
            name: "Theme…",
            category: "View",
            shortcut: "",
            keywords: &["dark", "light", "appearance"],
        },
        ActionEntry {
            id: "theme_editor",
            name: "Theme Manager…",
            category: "View",
            shortcut: "",
            keywords: &["custom", "color", "stylesheet", "appear"],
        },
        ActionEntry {
            id: "chat",
            name: "Chat with AI…",
            category: "View",
            shortcut: "",
            keywords: &["claude", "ask", "assistant"],
        },
        ActionEntry {
            id: "check_updates",
            name: "Check for updates",
            category: "View",
            shortcut: "",
            keywords: &["update", "version", "release", "github"],
        },
        ActionEntry {
            id: "focus",
            name: "Focus Mode (one string at a time)",
            category: "View",
            shortcut: "",
            keywords: &["zen", "fullscreen", "distraction"],
        },
        ActionEntry {
            id: "preview",
            name: "Visual Context Preview",
            category: "View",
            shortcut: "",
            keywords: &["widget", "render", "context", "game ui"],
        },
        ActionEntry {
            id: "detached",
            name: "Detach string list (second monitor)",
            category: "View",
            shortcut: "",
            keywords: &["popout", "window", "monitor"],
        },
    ]
}

/// Actions matching `query` against name/description/category/keywords.
/// An empty query returns everything, in display order.
pub fn search(query: &str) -> Vec<ActionEntry> {
    let all = all_actions();
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return all;
    }
    all.into_iter()
        .filter(|e| {
            e.name.to_lowercase().contains(&query)
                || e.category.to_lowercase().contains(&query)
                || e.keywords
                    .iter()
                    .any(|kw| kw.to_lowercase().contains(&query))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_lists_everything() {
        assert!(search("").len() >= 20);
    }

    #[test]
    fn substring_matches_name_category_and_keywords() {
        let by_name: Vec<&str> = search("translate").iter().map(|e| e.id).collect();
        assert!(by_name.contains(&"translate_all"));
        assert!(by_name.contains(&"translate_selected"));

        let by_keyword: Vec<&str> = search("vmad").iter().map(|e| e.id).collect();
        assert_eq!(by_keyword, vec!["tools"]);

        let by_category: Vec<&str> = search("file").iter().map(|e| e.id).collect();
        assert!(by_category.contains(&"open"));
    }

    #[test]
    fn no_match_returns_nothing() {
        assert!(search("definitely-not-a-command").is_empty());
    }

    #[test]
    fn query_is_trimmed_and_case_insensitive() {
        let a: Vec<&str> = search("  SAVE ").iter().map(|e| e.id).collect();
        let b: Vec<&str> = search("save").iter().map(|e| e.id).collect();
        assert_eq!(a, b);
    }
}
