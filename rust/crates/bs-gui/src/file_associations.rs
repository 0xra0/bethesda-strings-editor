//! Desktop integration: register the app as the handler for
//! `.strings`/`.dlstrings`/`.ilstrings`/`.esp`/`.esm`/`.esl`/`.ba2`, per user,
//! on Linux (`$XDG_DATA_HOME`). No root, no system-wide change.
//!
//! Port of `gui/file_associations.py`'s Linux half. It is split into **plan**
//! (pure functions: the desktop-entry text, MIME XML, icon targets) and
//! **apply** (writing the files), so the plan is unit-testable without
//! touching the user's home directory.

use std::path::{Path, PathBuf};

/// (extension, MIME type) pairs, and the dashed icon name each maps to.
pub const EXTENSION_TYPES: &[(&str, &str)] = &[
    ("strings", "application/x-bethesda-strings"),
    ("dlstrings", "application/x-bethesda-dlstrings"),
    ("ilstrings", "application/x-bethesda-ilstrings"),
    ("esp", "application/x-bethesda-plugin"),
    ("esm", "application/x-bethesda-plugin"),
    ("esl", "application/x-bethesda-plugin"),
    ("ba2", "application/x-bethesda-archive"),
];

/// Distinct MIME types (deduped, in order).
pub fn mime_types() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (_, mime) in EXTENSION_TYPES {
        if !out.contains(mime) {
            out.push(mime);
        }
    }
    out
}

/// The dashed MIME type is what a file manager actually looks for when drawing
/// a per-file icon (`application-x-bethesda-strings`), so icon names must use
/// that spelling — any other yields the generic page icon silently.
pub fn icon_name(mime: &str) -> String {
    mime.replace(['/', '.'], "-")
}

/// The `MimeType=` list for the desktop entry.
pub fn mime_type_list() -> String {
    mime_types().join(";") + ";"
}

/// The desktop entry, with Exec/Icon rewritten for this install.
pub fn desktop_entry_text(exec_path: &str, icon: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Bethesda Strings Editor\n\
         Comment=Translate Bethesda localisation files (.strings, .esp, .ba2)\n\
         Exec={exec_path} %f\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Development;Translation;\n\
         MimeType={mime_types}\n\
         StartupNotify=true\n",
        mime_types = mime_type_list()
    )
}

/// Windows ProgID per MIME type: (description, prog_id, extensions).
///
/// Mirrors the Python `FILE_TYPES` table so the registry plan is generated from
/// the same data on both platforms.
pub const PROG_IDS: &[(&str, &str, &[&str])] = &[
    (
        "Bethesda Strings File",
        "BethesdaStringsEditor.Strings",
        &["strings", "dlstrings", "ilstrings"],
    ),
    (
        "Bethesda Plugin",
        "BethesdaStringsEditor.Plugin",
        &["esp", "esm", "esl"],
    ),
    (
        "Bethesda Archive 2",
        "BethesdaStringsEditor.Archive",
        &["ba2"],
    ),
];

/// `(subkey, value name, value)` triples to write under `HKCU\Software\Classes`.
///
/// `OpenWithProgids` is always written — that is what puts the app in Explorer's
/// "Open with" list and gives the extension our icon. The extension's *default*
/// handler is only claimed with `set_default`: Windows 10+ protects a
/// user-chosen default behind a UserChoice hash no application may forge, and
/// silently stealing `.esp` from a modding tool the user already picked would be
/// worse than not being the default.
///
/// The plan is pure data so it can be unit-tested on Linux CI, exactly like the
/// Python one: a wrong ProgID or an unquoted `%1` yields an entry Explorer
/// accepts and then fails to launch, logging nothing.
pub fn windows_registry_plan(
    command: &str,
    icon: &str,
    set_default: bool,
) -> Vec<(String, String, String)> {
    let mut plan = Vec::new();
    for (description, prog_id, extensions) in PROG_IDS {
        plan.push((prog_id.to_string(), String::new(), description.to_string()));
        plan.push((
            crate::trf!(r"{prog_id}\DefaultIcon", prog_id = prog_id),
            String::new(),
            icon.to_string(),
        ));
        plan.push((
            crate::trf!(r"{prog_id}\shell\open\command", prog_id = prog_id),
            String::new(),
            command.to_string(),
        ));
        for ext in *extensions {
            plan.push((
                crate::trf!(r"\.{ext}\OpenWithProgids", ext = ext),
                prog_id.to_string(),
                String::new(),
            ));
            if set_default {
                plan.push((crate::trf!(r"\.{ext}", ext = ext), String::new(), prog_id.to_string()));
            }
        }
    }
    plan
}

/// The argv prefix that starts this application on Windows: the frozen binary
/// itself. (A source checkout on Windows is not a supported install shape.)
pub fn windows_command(exe_path: &str) -> String {
    format!("\"{exe_path}\" \"%1\"")
}

/// Registry values to delete on uninstall: every `OpenWithProgids` entry.
pub fn windows_uninstall_values() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (_, prog_id, extensions) in PROG_IDS {
        for ext in *extensions {
            out.push((crate::trf!(r"\.{ext}\OpenWithProgids", ext = ext), prog_id.to_string()));
        }
    }
    out
}

/// The shared-mime-info XML declaring which extensions each type covers.
pub fn mime_xml() -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n",
    );
    for mime in mime_types() {
        let exts: Vec<&&str> = EXTENSION_TYPES
            .iter()
            .filter(|(_, m)| *m == mime)
            .map(|(e, _)| e)
            .collect();
        xml.push_str(&format!(
            "  <mime-type type=\"{mime}\">\n    <comment>Bethesda localisation file</comment>\n"
        ));
        for ext in exts {
            xml.push_str(&format!("    <glob pattern=\"*.{ext}\"/>\n"));
        }
        xml.push_str("  </mime-type>\n");
    }
    xml.push_str("</mime-info>\n");
    xml
}

/// Where the desktop entry, MIME XML and icons go, given an XDG data home.
pub struct InstallPlan {
    pub desktop_file: PathBuf,
    pub mime_file: PathBuf,
    /// `(icon_name, context_dir)` — icons are installed in **two** contexts:
    /// `apps/` backs the desktop entry's `Icon=`, `mimetypes/` is what the file
    /// manager draws per file.
    pub icon_targets: Vec<(String, PathBuf)>,
}

/// Compute the install destinations. `icon_sizes` are installed as empty
/// placeholder names for the caller to copy real PNGs into.
pub fn plan_install(xdg_data_home: &Path, icon_sizes: &[u32]) -> InstallPlan {
    let applications = xdg_data_home.join("applications");
    let mime_packages = xdg_data_home.join("mime/packages");

    let mut icon_targets: Vec<(String, PathBuf)> = Vec::new();
    for size in icon_sizes {
        for mime in mime_types() {
            let name = icon_name(mime);
            icon_targets.push((
                name.clone(),
                xdg_data_home.join(crate::trf!("icons/hicolor/{size}x{size}/mimetypes", size = size)),
            ));
            // The dashed spelling is what mimetype icons use.
            icon_targets.push((
                name.replace('/', "-"),
                xdg_data_home.join(crate::trf!("icons/hicolor/{size}x{size}/mimetypes", size = size)),
            ));
        }
    }

    InstallPlan {
        desktop_file: applications.join("bethesda-strings-editor.desktop"),
        mime_file: mime_packages.join("bethesda-strings-editor.xml"),
        icon_targets,
    }
}

/// Locate the icon files shipped beside the binary.
pub fn find_icon(exe_dir: &Path, size: u32) -> Option<PathBuf> {
    [
        exe_dir.join(crate::trf!("icons/{size}x{size}/bethesda-strings-editor.png", size = size)),
        exe_dir.join(crate::trf!("icons/bethesda-strings-editor-{size}.png", size = size)),
        exe_dir.join("icons/bethesda-strings-editor.png"),
    ]
    .into_iter()
    .find(|candidate| candidate.exists())
}

/// Install the association for the current user. Returns the files written.
pub fn install(xdg_data_home: &Path, exe_path: &str) -> std::io::Result<Vec<PathBuf>> {
    let plan = plan_install(xdg_data_home, &[48, 128]);
    let mut written: Vec<PathBuf> = Vec::new();

    if let Some(parent) = plan.desktop_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(
        &plan.desktop_file,
        desktop_entry_text(exe_path, "bethesda-strings-editor"),
    )?;
    written.push(plan.desktop_file.clone());

    if let Some(parent) = plan.mime_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&plan.mime_file, mime_xml())?;
    written.push(plan.mime_file.clone());

    // Best-effort icon copy + cache refresh; failures are not fatal.
    let exe_dir = Path::new(exe_path)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    for (name, dir) in &plan.icon_targets {
        let _ = std::fs::create_dir_all(dir);
        if let Some(src) = find_icon(&exe_dir, 48) {
            let dest = dir.join(crate::trf!("{name}.png", name = name));
            let _ = std::fs::copy(&src, &dest);
            written.push(dest);
        }
    }

    let _ = std::process::Command::new("update-desktop-database")
        .arg(xdg_data_home.join("applications"))
        .status();
    let _ = std::process::Command::new("update-mime-database")
        .arg(xdg_data_home.join("mime"))
        .status();

    Ok(written)
}

/// Remove every file written by [`install`].
pub fn uninstall(xdg_data_home: &Path) -> std::io::Result<()> {
    let plan = plan_install(xdg_data_home, &[48, 128]);
    let _ = std::fs::remove_file(&plan.desktop_file);
    let _ = std::fs::remove_file(&plan.mime_file);
    for (name, dir) in &plan.icon_targets {
        let _ = std::fs::remove_file(dir.join(crate::trf!("{name}.png", name = name)));
    }
    let _ = std::process::Command::new("update-desktop-database")
        .arg(xdg_data_home.join("applications"))
        .status();
    let _ = std::process::Command::new("update-mime-database")
        .arg(xdg_data_home.join("mime"))
        .status();
    Ok(())
}

/// The current user's XDG data home.
pub fn xdg_data_home() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_DATA_HOME") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    Path::new(&home).join(".local/share")
}

/// Apply the tested registry plan per user on Windows. `reg.exe` ships with
/// every supported Windows install, so this needs no extra crate and still
/// writes only `HKCU\Software\Classes` — no admin, no machine-wide changes.
#[cfg(target_os = "windows")]
pub fn install_windows(exe_path: &str, set_default: bool) -> std::io::Result<usize> {
    let command = windows_command(exe_path);
    let icon = crate::trf!("\"{exe_path}\",0", exe_path = exe_path);
    let mut written = 0usize;
    for (subkey, name, value) in windows_registry_plan(&command, &icon, set_default) {
        let key = crate::trf!(r"HKCU\Software\Classes\{subkey}", subkey = subkey);
        let mut cmd = std::process::Command::new("reg");
        cmd.arg("add").arg(&key);
        if name.is_empty() {
            cmd.arg("/ve");
        } else {
            cmd.arg("/v").arg(&name);
        }
        let status = cmd.arg("/d").arg(&value).arg("/f").status()?;
        if status.success() {
            written += 1;
        }
    }
    Ok(written)
}

#[cfg(target_os = "windows")]
pub fn uninstall_windows() -> std::io::Result<()> {
    for (description, prog_id, _extensions) in PROG_IDS {
        let _ = description;
        let key = crate::trf!(r"HKCU\Software\Classes\{prog_id}", prog_id = prog_id);
        let _ = std::process::Command::new("reg")
            .args(["delete", &key, "/f"])
            .status();
    }
    for (subkey, name) in windows_uninstall_values() {
        let key = crate::trf!(r"HKCU\Software\Classes\{subkey}", subkey = subkey);
        let _ = std::process::Command::new("reg")
            .args(["delete", &key, "/v", &name, "/f"])
            .status();
    }
    Ok(())
}
