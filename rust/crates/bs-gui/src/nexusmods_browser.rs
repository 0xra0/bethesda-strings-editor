//! Port of `gui/nexusmods_browser_dialog.py` — the NexusMods Translation
//! Browser: a card-grid search UI on the left, a mod-detail panel (banner,
//! summary, file table) on the right, and three download actions:
//! *Download & Open in Editor*, *Download & Import as TM*, *Download & Merge
//! into Current*.
//!
//! The Python version used QRunnables on a thread pool with signals; the egui
//! port uses the app-wide worker-slot pattern (`Arc<Mutex<Option<…>>>` polled
//! every frame). Thumbnails and banners are decoded with the `image` crate
//! into egui textures and cached on disk under `<cache>/banner_cache` keyed by
//! the MD5 of the URL, exactly like the Python `_ThumbnailLoader`. Archive
//! extraction covers zip natively and 7z/rar through the `7z` CLI — the same
//! library-then-CLI fallback the Python helpers had.

use crate::nexusmods::{NexusClient, NexusModFile, NexusSearchResult};
use egui::Color32;
use std::collections::HashMap;
use crate::i18n::tr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// (display name, domain slug, numeric game id) — the Python `GAMES` table.
pub const GAMES: &[(&str, &str, i64)] = &[
    ("Starfield", "starfield", 4853),
    ("Skyrim Special Edition", "skyrimspecialedition", 1704),
    ("Skyrim (Legendary Edition)", "skyrim", 110),
    ("Fallout 4", "fallout4", 1151),
    ("Fallout: New Vegas", "falloutnv", 130),
    ("Oblivion", "oblivion", 101),
];

/// What to do with a downloaded file, mirroring the Python `on_done_action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadAction {
    OpenPlugin,
    ImportTm,
    Merge,
}

impl DownloadAction {}

/// Outcome of one finished download, consumed by the app.
#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    pub action: DownloadAction,
    /// saved file (or extracted candidates for strings/imports)
    pub paths: Vec<PathBuf>,
    pub mod_name: String,
}

struct DownloadJob {
    cancel: Arc<AtomicBool>,
    done_bytes: Arc<AtomicU64>,
    total_bytes: Arc<AtomicU64>,
}

type Slot<T> = Arc<Mutex<Option<T>>>;

/// The NexusMods browser window state.
pub struct NexusBrowser {
    pub open: bool,
    client: Option<Arc<NexusClient>>,
    cache_dir: PathBuf,
    game_idx: usize,
    query: String,
    searching: bool,
    results: Vec<NexusSearchResult>,
    selected_mod: Option<NexusSearchResult>,
    selected_version: String,
    files: Vec<NexusModFile>,
    file_sel: Option<usize>,
    status: String,
    status_error: bool,
    count_label: String,
    /// thumbnail textures by mod id (present = requested; None = still loading)
    thumbs: HashMap<i64, Option<egui::TextureHandle>>,
    banner: Option<egui::TextureHandle>,
    banner_mod: i64,
    download: Option<DownloadJob>,
    download_name: String,
    /// consumed by the app after `poll` sets it
    pub download_finished: Option<DownloadOutcome>,
    search_slot: Slot<Result<Vec<NexusSearchResult>, String>>,
    files_slot: Slot<Result<Vec<NexusModFile>, String>>,
    info_slot: Slot<Result<serde_json::Value, String>>,
    img_slot: Slot<(i64, bool, Vec<u8>)>, // (mod_id, is_banner, bytes)
    dl_slot: Slot<Result<DownloadOutcome, String>>,
}

impl Default for NexusBrowser {
    fn default() -> Self {
        Self::new("", PathBuf::new())
    }
}

impl NexusBrowser {
    pub fn new(api_key: &str, cache_dir: PathBuf) -> Self {
        let client = if api_key.is_empty() {
            None
        } else {
            NexusClient::new(api_key).ok().map(Arc::new)
        };
        Self {
            open: false,
            client,
            cache_dir,
            game_idx: 0,
            query: String::new(),
            searching: false,
            results: Vec::new(),
            selected_mod: None,
            selected_version: String::new(),
            files: Vec::new(),
            file_sel: None,
            status: String::new(),
            status_error: false,
            count_label: String::new(),
            thumbs: HashMap::new(),
            banner: None,
            banner_mod: -1,
            download: None,
            download_name: String::new(),
            download_finished: None,
            search_slot: Arc::new(Mutex::new(None)),
            files_slot: Arc::new(Mutex::new(None)),
            info_slot: Arc::new(Mutex::new(None)),
            img_slot: Arc::new(Mutex::new(None)),
            dl_slot: Arc::new(Mutex::new(None)),
        }
    }

    fn set_status(&mut self, msg: impl Into<String>, error: bool) {
        self.status = msg.into();
        self.status_error = error;
    }

    fn game(&self) -> (&'static str, i64) {
        let (_, domain, id) = GAMES[self.game_idx];
        (domain, id)
    }

    // ── search ────────────────────────────────────────────────────────────

    fn do_search(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let query = self.query.trim().to_string();
        if query.is_empty() {
            return;
        }
        let (domain, _id) = self.game();
        self.results.clear();
        self.thumbs.clear();
        self.selected_mod = None;
        self.files.clear();
        self.file_sel = None;
        self.count_label.clear();
        self.searching = true;
        self.set_status("Searching…", false);
        let client = client.clone();
        let (_, game_id) = self.game();
        let slot = self.search_slot.clone();
        std::thread::spawn(move || {
            let outcome = client
                .search(&query, game_id, domain)
                .map_err(|e| e.to_string());
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(outcome);
            }
        });
    }

    // ── mod selection ─────────────────────────────────────────────────────

    fn select_mod(&mut self, mod_id: i64) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(result) = self.results.iter().find(|r| r.mod_id == mod_id).cloned() else {
            return;
        };
        if self
            .selected_mod
            .as_ref()
            .is_some_and(|m| m.mod_id == mod_id)
        {
            return;
        }
        self.selected_mod = Some(result);
        self.selected_version.clear();
        self.files.clear();
        self.file_sel = None;
        self.banner = None;
        self.banner_mod = mod_id;
        self.set_status("", false);

        let client_files = client.clone();
        let (domain, _) = self.game();
        let slot = self.files_slot.clone();
        std::thread::spawn(move || {
            let outcome = client_files
                .mod_files(domain, mod_id)
                .map_err(|e| format!("Files: {e}"));
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(outcome);
            }
        });

        // full mod info for banner + version
        let slot = self.info_slot.clone();
        std::thread::spawn(move || {
            let outcome = client.get_mod(domain, mod_id).map_err(|e| e.to_string());
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(outcome);
            }
        });
    }

    fn selected_file(&self) -> Option<&NexusModFile> {
        self.file_sel.and_then(|i| self.files.get(i))
    }

    // ── download ──────────────────────────────────────────────────────────

    fn start_download(&mut self, action: DownloadAction) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(result) = self.selected_mod.clone() else {
            return;
        };
        let Some(file) = self.selected_file().cloned() else {
            return;
        };
        let (domain, _) = self.game();
        let dest_dir = self
            .cache_dir
            .join("nexus_cache")
            .join(result.mod_id.to_string());
        self.download_name = file.file_name.clone();
        self.set_status(format!("Downloading {}…", file.file_name), false);
        let file_id = file.file_id;
        let file_name = file.file_name.clone();
        let mod_id = result.mod_id;
        let mod_name = result.name.clone();
        let client = client.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicU64::new(0));
        let total = Arc::new(AtomicU64::new(0));
        let dl_slot = self.dl_slot.clone();
        let cancel2 = cancel.clone();
        let done2 = done.clone();
        let total2 = total.clone();
        std::thread::spawn(move || {
            let outcome = run_download(
                &client, domain, mod_id, file_id, &file_name, &mod_name, &dest_dir, action,
                &cancel2, &done2, &total2,
            );
            if let Ok(mut guard) = dl_slot.lock() {
                *guard = Some(outcome);
            }
        });
        self.download = Some(DownloadJob {
            cancel,
            done_bytes: done,
            total_bytes: total,
        });
    }

    fn cancel_download(&mut self) {
        if let Some(job) = &self.download {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.download = None;
        self.set_status("Download cancelled.", false);
    }

    /// Poll every worker slot and build textures; call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let search_outcome = self.search_slot.lock().ok().and_then(|mut g| g.take());
        if let Some(outcome) = search_outcome {
            {
                self.searching = false;
                match outcome {
                    Ok(results) if results.is_empty() => {
                        self.set_status("No results found.", false);
                        self.count_label = "0 results".into();
                    }
                    Ok(results) => {
                        let n = results.len();
                        self.results = results;
                        self.count_label = if n == 1 {
                            "1 result".into()
                        } else {
                            format!("{n} results")
                        };
                        self.set_status("", false);
                    }
                    Err(e) => self.set_status(format!("Search failed: {e}"), true),
                }
            }
        }
        let files_outcome = self.files_slot.lock().ok().and_then(|mut g| g.take());
        if let Some(outcome) = files_outcome {
            {
                match outcome {
                    Ok(files) => {
                        let n = files.len();
                        self.files = files;
                        self.set_status(
                            format!("{n} file(s) — translation-related files shown in green"),
                            false,
                        );
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
        }
        let info_outcome = self.info_slot.lock().ok().and_then(|mut g| g.take());
        if let Some(Ok(data)) = info_outcome {
            {
                let version = data
                    .get("version")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.selected_version = version;
                if let Some(result) = &self.selected_mod {
                    if result.mod_id == self.banner_mod {
                        let pic = data
                            .get("picture_url")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !pic.is_empty() {
                            let slot = self.img_slot.clone();
                            let cache = self.cache_dir.clone();
                            let mod_id = self.banner_mod;
                            std::thread::spawn(move || {
                                let bytes = load_image_cached(&pic, &cache);
                                if let Ok(mut g) = slot.lock() {
                                    *g = Some((mod_id, true, bytes));
                                }
                            });
                        }
                    }
                }
            }
        }
        let img_outcome = self.img_slot.lock().ok().and_then(|mut g| g.take());
        if let Some((mod_id, is_banner, bytes)) = img_outcome {
            {
                match image::load_from_memory(&bytes) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let size = [rgba.width() as usize, rgba.height() as usize];
                        let handle = ctx.load_texture(
                            if is_banner {
                                format!("nexus-banner-{mod_id}")
                            } else {
                                format!("nexus-thumb-{mod_id}")
                            },
                            egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
                            egui::TextureOptions::LINEAR,
                        );
                        if is_banner {
                            if mod_id == self.banner_mod {
                                self.banner = Some(handle);
                            }
                        } else {
                            self.thumbs.insert(mod_id, Some(handle));
                        }
                    }
                    Err(_) if !is_banner => {
                        // failed decode: drop the entry so we don't loop on it
                        self.thumbs.remove(&mod_id);
                    }
                    Err(_) => {}
                }
            }
        }
        let dl_outcome = self.dl_slot.lock().ok().and_then(|mut g| g.take());
        if let Some(outcome) = dl_outcome {
            {
                self.download = None;
                match outcome {
                    Ok(done) => self.download_finished = Some(done),
                    Err(e) => self.set_status(format!("Download failed: {e}"), true),
                }
            }
        }
        if let Some(job) = &self.download {
            let done = job.done_bytes.load(Ordering::Relaxed);
            let total = job.total_bytes.load(Ordering::Relaxed);
            if total > 0 {
                self.set_status(
                    format!(
                        "Downloading… {:.1} / {:.1} MB",
                        done as f64 / 1_048_576.0,
                        total as f64 / 1_048_576.0
                    ),
                    false,
                );
            }
        }
    }
}

/// Fetch an image URL with an MD5-of-URL disk cache (Python parity).
fn load_image_cached(url: &str, cache_dir: &Path) -> Vec<u8> {
    use md5::Digest;
    let key = format!("{:x}", md5::Md5::digest(url.as_bytes()));
    let cache_file = cache_dir.join("banner_cache").join(key);
    if let Ok(data) = std::fs::read(&cache_file) {
        return data;
    }
    let bytes = match ureq::get(url)
        .timeout(std::time::Duration::from_secs(15))
        .call()
    {
        Ok(resp) => {
            let mut data = Vec::new();
            let _ = resp.into_reader().read_to_end(&mut data);
            data
        }
        Err(_) => Vec::new(),
    };
    if !bytes.is_empty() {
        let _ = std::fs::create_dir_all(cache_file.parent().unwrap_or(cache_dir));
        let _ = std::fs::write(&cache_file, &bytes);
    }
    bytes
}

/// Is this file's extension one of `exts`?
fn has_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| exts.contains(&&*format!(".{}", e.to_lowercase())))
        .unwrap_or(false)
}

/// Extract files whose extension is in `wanted` from `path` into `out_dir`.
/// zip is native; 7z/rar fall back to the `7z` CLI if installed.
/// Test hook: the same extraction, callable from integration tests.
pub fn extract_archive_for_test(path: &Path, out_dir: &Path, wanted: &[&str]) -> Vec<PathBuf> {
    extract_archive(path, out_dir, wanted)
}

fn extract_archive(path: &Path, out_dir: &Path, wanted: &[&str]) -> Vec<PathBuf> {
    let _ = std::fs::create_dir_all(out_dir);
    let suffix = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    let mut found = Vec::new();
    if suffix == "zip" {
        if let Ok(file) = std::fs::File::open(path) {
            if let Ok(mut archive) = zip::ZipArchive::new(file) {
                for i in 0..archive.len() {
                    if let Ok(mut member) = archive.by_index(i) {
                        let name = member.name().to_string();
                        if !wanted.iter().any(|w| name.to_lowercase().ends_with(w)) {
                            continue;
                        }
                        let target = out_dir.join(name.rsplit('/').next().unwrap_or(&name));
                        if member.is_dir() {
                            continue;
                        }
                        if let Ok(mut out) = std::fs::File::create(&target) {
                            if std::io::copy(&mut member, &mut out).is_ok() {
                                found.push(target);
                            }
                        }
                    }
                }
            }
        }
    } else if suffix == "7z" || suffix == "rar" {
        if let Ok(output) = std::process::Command::new("7z")
            .args(["e", &path.to_string_lossy(), "-y"])
            .arg(format!("-o{}", out_dir.display()))
            .output()
        {
            if output.status.success() {
                if let Ok(entries) = std::fs::read_dir(out_dir) {
                    for entry in entries.flatten() {
                        if has_ext(&entry.path(), wanted) {
                            found.push(entry.path());
                        }
                    }
                }
            }
        }
    }
    found.sort();
    found
}

/// Stream one download with progress + cancel, then dispatch on the
/// extension — the Python `_DownloadWorker` + `_on_download_done` pair.
#[allow(clippy::too_many_arguments)]
fn run_download(
    client: &NexusClient,
    domain: &str,
    mod_id: i64,
    file_id: i64,
    file_name: &str,
    mod_name: &str,
    dest_dir: &Path,
    action: DownloadAction,
    cancel: &AtomicBool,
    done: &AtomicU64,
    total: &AtomicU64,
) -> Result<DownloadOutcome, String> {
    let _ = std::fs::create_dir_all(dest_dir);
    let url = client
        .download_url(domain, mod_id, file_id)
        .map_err(|e| e.to_string())?;
    let resp = ureq::get(&url)
        .timeout(std::time::Duration::from_secs(600))
        .call()
        .map_err(|e| format!("download failed: {e}"))?;
    if let Some(len) = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
    {
        total.store(len, Ordering::Relaxed);
    }
    let saved = dest_dir.join(file_name);
    let mut reader = resp.into_reader();
    let mut out =
        std::fs::File::create(&saved).map_err(|e| format!("create {}: {e}", saved.display()))?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(&saved);
            return Err("cancelled".into());
        }
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                done.fetch_add(n as u64, Ordering::Relaxed);
            }
            Err(e) => return Err(format!("read failed: {e}")),
        }
    }
    drop(out);

    // dispatch on extension — mirrors `_on_download_done`
    let paths = if has_ext(&saved, crate::nexusmods::PLUGIN_EXTS)
        || has_ext(&saved, crate::nexusmods::STRINGS_EXTS)
    {
        vec![saved.clone()]
    } else if saved
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("zip"))
        .unwrap_or(false)
    {
        let out_dir = saved.parent().unwrap_or(dest_dir).join(
            saved
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
        );
        match action {
            DownloadAction::OpenPlugin => {
                let plugins = extract_archive(&saved, &out_dir, crate::nexusmods::PLUGIN_EXTS);
                if plugins.is_empty() {
                    return Err(format!(
                        "No .esp/.esm/.esl found in {}.",
                        saved.file_name().unwrap_or_default().to_string_lossy()
                    ));
                }
                vec![plugins[0].clone()]
            }
            DownloadAction::ImportTm | DownloadAction::Merge => {
                let strings = extract_archive(&saved, &out_dir, crate::nexusmods::STRINGS_EXTS);
                if strings.is_empty() {
                    return Err("No files found in the downloaded archive.".into());
                }
                strings
            }
        }
    } else {
        // .ba2 / .7z / .rar — the editor opens these itself via File → Open
        vec![saved.clone()]
    };

    Ok(DownloadOutcome {
        action,
        paths,
        mod_name: mod_name.to_string(),
    })
}

impl NexusBrowser {
    /// Apply a finished download inside the app: open the plugin, or load the
    /// strings into the TM and pre-fill pending rows (never clobbering
    /// in-progress work, matching the Python dialogs' contract).
    pub fn finish_download(app: &mut crate::app::EditorApp, outcome: DownloadOutcome) {
        match outcome.action {
            DownloadAction::OpenPlugin => {
                let plugin = outcome
                    .paths
                    .iter()
                    .find(|p| has_ext(p, crate::nexusmods::PLUGIN_EXTS))
                    .cloned();
                match plugin {
                    Some(path) => {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        match app.open_file(&path) {
                            Ok(()) => app.status_message = format!("✓ Opening {name} in editor…"),
                            Err(e) => app.status_message = format!("Could not open {name}: {e}"),
                        }
                    }
                    None => app.status_message = "No .esp/.esm/.esl found in the archive.".into(),
                }
            }
            DownloadAction::ImportTm | DownloadAction::Merge => {
                let mut loaded = 0usize;
                for path in &outcome.paths {
                    loaded += app.tm.load_strings_file(path);
                }
                let _ = app.tm.save_snapshot(None);
                let mut filled = 0usize;
                for row in &mut app.rows {
                    if !row.translation.is_empty() {
                        continue;
                    }
                    if let Some(target) = app.tm.get_by_source(&row.source).map(str::to_string) {
                        row.translation = target;
                        row.status = crate::app::RowStatus::Translated;
                        filled += 1;
                    }
                }
                app.status_message = format!(
                    "✓ TM imported: {loaded} string(s) from {} file(s); pre-filled {filled} pending row(s)",
                    outcome.paths.len()
                );
            }
        }
    }

    /// Draw the browser window; call after `poll`.
    pub fn draw(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = self.open;
        // request any not-yet-loaded thumbnails before the borrow-heavy closure
        let wanted: Vec<(i64, String)> = self
            .results
            .iter()
            .map(|r| (r.mod_id, r.picture_url.clone()))
            .collect();
        for (id, url) in wanted {
            if url.is_empty() || self.thumbs.contains_key(&id) {
                continue;
            }
            self.thumbs.insert(id, None);
            let slot = self.img_slot.clone();
            let cache = self.cache_dir.clone();
            std::thread::spawn(move || {
                let bytes = load_image_cached(&url, &cache);
                if let Ok(mut g) = slot.lock() {
                    *g = Some((id, false, bytes));
                }
            });
        }

        // actions captured inside the closure, applied after it ends
        let mut do_search = false;
        let mut clicked: Option<i64> = None;
        let mut file_clicked: Option<usize> = None;
        let mut open_page = false;
        let mut start: Option<DownloadAction> = None;
        let mut cancel = false;

        egui::Window::new("NexusMods Translation Browser")
            .open(&mut open)
            .default_width(1100.0)
            .default_height(640.0)
            .show(ctx, |ui| {
                if self.client.is_none() {
                    ui.colored_label(
                        Color32::from_rgb(218, 54, 51),
                        tr("⚠  No NexusMods API key configured — go to Settings → NexusMods to add one."),
                    );
                    ui.add_space(6.0);
                }
                ui.columns(2, |cols| {
                    // ── left: search panel ──
                    cols[0].horizontal(|h| {
                        h.label("Game:");
                        egui::ComboBox::from_id_salt("nexus_game")
                            .selected_text(GAMES[self.game_idx].0)
                            .show_ui(h, |h| {
                                for (i, (name, _, _)) in GAMES.iter().enumerate() {
                                    if h.selectable_label(self.game_idx == i, *name).clicked() {
                                        self.game_idx = i;
                                    }
                                }
                            });
                    });
                    cols[0].horizontal(|h| {
                        let entered = h
                            .add(
                                egui::TextEdit::singleline(&mut self.query)
                                    .hint_text(tr("Search: e.g. \"Ukrainian translation\""))
                                    .desired_width(240.0),
                            )
                            .lost_focus()
                            && h.input(|i| i.key_pressed(egui::Key::Enter));
                        if entered {
                            do_search = true;
                        }
                        if h
                            .add_enabled(
                                self.client.is_some() && !self.searching,
                                egui::Button::new(tr("🔍  Search")),
                            )
                            .clicked()
                        {
                            do_search = true;
                        }
                    });
                    cols[0].label(egui::RichText::new(&self.count_label).weak().small());
                    egui::ScrollArea::vertical()
                        .id_salt("nexus_cards")
                        .auto_shrink(false)
                        .show(&mut cols[0], |ui| {
                            let mut col = 0usize;
                            egui::Grid::new("nexus_card_grid")
                                .num_columns(3)
                                .spacing([8.0, 8.0])
                                .show(ui, |grid| {
                                    for result in &self.results {
                                        self.draw_card(grid, result, &mut clicked);
                                        col += 1;
                                        if col == 3 {
                                            grid.end_row();
                                            col = 0;
                                        }
                                    }
                                });
                            if self.results.is_empty() && !self.searching {
                                ui.weak("Search for translation mods…");
                            }
                        });
                    // ── right: detail panel ──
                    let right = &mut cols[1];
                    if let Some(tex) = &self.banner {
                        let size = tex.size_vec2();
                        let scale = (560.0 / size.x).min(180.0 / size.y).min(1.0);
                        right.add(
                            egui::Image::new(tex).fit_to_exact_size(egui::vec2(
                                size.x * scale,
                                size.y * scale,
                            )),
                        );
                    }
                    let Some(result) = self.selected_mod.clone() else {
                        right.label("(click a mod card)");
                        return;
                    };
                    right.label(egui::RichText::new(&result.name).strong().size(14.0));
                    right.label(
                        egui::RichText::new(format!(
                            "by {}{}  ·  ↓ {}  ·  ★ {}  ·  updated {}",
                            result.author,
                            if self.selected_version.is_empty() {
                                String::new()
                            } else {
                                format!(" v{}", self.selected_version)
                            },
                            comma(result.downloads),
                            comma(result.endorsements),
                            fmt_date(result.updated_ts),
                        ))
                        .weak()
                        .small(),
                    );
                    right.separator();
                    right.label(egui::RichText::new(&result.summary).weak());
                    right.separator();
                    right.label("Files:");
                    egui::ScrollArea::vertical()
                        .id_salt("nexus_files")
                        .auto_shrink(false)
                        .max_height(220.0)
                        .show(right, |ui| {
                            egui::Grid::new("nexus_file_grid")
                                .num_columns(4)
                                .striped(true)
                                .show(ui, |grid| {
                                    grid.label(egui::RichText::new(tr("File name")).strong());
                                    grid.label(egui::RichText::new(tr("Version")).strong());
                                    grid.label(egui::RichText::new(tr("Size")).strong());
                                    grid.label(egui::RichText::new(tr("Category")).strong());
                                    grid.end_row();
                                    for (i, f) in self.files.iter().enumerate() {
                                        let mut text =
                                            egui::RichText::new(&f.file_name).size(11.0);
                                        if f.likely_translation() {
                                            text = text
                                                .color(Color32::from_rgb(0x3f, 0xb9, 0x50));
                                        }
                                        if grid
                                            .selectable_label(self.file_sel == Some(i), text)
                                            .clicked()
                                        {
                                            file_clicked = Some(i);
                                        }
                                        grid.label(&f.version);
                                        grid.label(fmt_size(f.size_kb));
                                        grid.label(&f.category);
                                        grid.end_row();
                                    }
                                });
                        });
                    right.separator();
                    if right
                        .add_enabled(true, egui::Button::new(tr("🌐  Open mod page in browser")))
                        .clicked()
                    {
                        open_page = true;
                    }
                    let downloading = self.download.is_some();
                    if downloading {
                        right.label(
                            egui::RichText::new(format!("Downloading {}…", self.download_name))
                                .weak(),
                        );
                    }
                    let can = self.selected_file().is_some() && self.client.is_some() && !downloading;
                    let open_ok = self
                        .selected_file()
                        .map(|f| f.is_plugin() || f.is_container())
                        .unwrap_or(false)
                        && can;
                    if right
                        .add_enabled(open_ok, egui::Button::new(tr("⬇  Download & Open in Editor")))
                        .clicked()
                    {
                        start = Some(DownloadAction::OpenPlugin);
                    }
                    right.horizontal(|h| {
                        if h.add_enabled(can, egui::Button::new(tr("⬇  Download & Import as TM")))
                            .clicked()
                        {
                            start = Some(DownloadAction::ImportTm);
                        }
                        if h.add_enabled(can, egui::Button::new(tr("⬇  Download & Merge into Current")))
                            .clicked()
                        {
                            start = Some(DownloadAction::Merge);
                        }
                    });
                    if downloading && right.button("✕  Cancel download").clicked() {
                        cancel = true;
                    }
                });
                ui.separator();
                let colour = if self.status_error {
                    Color32::from_rgb(218, 54, 51)
                } else {
                    Color32::from_rgb(139, 148, 158)
                };
                ui.colored_label(colour, &self.status);
            });
        self.open = open;

        if do_search {
            self.do_search();
        }
        if let Some(id) = clicked {
            self.select_mod(id);
        }
        if let Some(i) = file_clicked {
            self.file_sel = Some(i);
        }
        if open_page {
            if let Some(result) = &self.selected_mod {
                let (domain, _) = self.game();
                let url = crate::nexusmods::mod_page_url(domain, result.mod_id);
                open_in_browser(&url);
            }
        }
        if let Some(action) = start {
            self.start_download(action);
        }
        if cancel {
            self.cancel_download();
        }
    }

    fn draw_card(
        &self,
        grid: &mut egui::Ui,
        result: &NexusSearchResult,
        clicked: &mut Option<i64>,
    ) {
        let selected = self
            .selected_mod
            .as_ref()
            .is_some_and(|m| m.mod_id == result.mod_id);
        let fill = if selected {
            Color32::from_rgb(0x1e, 0x1b, 0x0e)
        } else {
            Color32::from_rgb(0x16, 0x16, 0x1e)
        };
        let stroke = if selected {
            egui::Stroke::new(2.0_f32, Color32::from_rgb(0xda, 0x8b, 0x15))
        } else {
            egui::Stroke::new(1.0_f32, Color32::from_rgb(0x2d, 0x2d, 0x3d))
        };
        let response = grid
            .allocate_ui(egui::vec2(219.0, 240.0), |ui| {
                egui::Frame::default()
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.set_min_width(213.0);
                        ui.set_max_width(213.0);
                        match self.thumbs.get(&result.mod_id).cloned().flatten() {
                            Some(tex) => {
                                ui.add(
                                    egui::Image::new(&tex)
                                        .max_size(egui::vec2(213.0, 121.0))
                                        .corner_radius(4.0),
                                );
                            }
                            None => {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(213.0, 121.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    rect,
                                    0.0,
                                    Color32::from_rgb(0x0d, 0x0d, 0x1a),
                                );
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "…",
                                    egui::FontId::proportional(16.0),
                                    Color32::GRAY,
                                );
                            }
                        }
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(&result.name).strong().size(10.0));
                        if !result.author.is_empty() {
                            ui.label(
                                egui::RichText::new(format!("by {}", result.author))
                                    .weak()
                                    .small(),
                            );
                        }
                        let mut stats = Vec::new();
                        if result.endorsements > 0 {
                            stats.push(format!("👍 {}", fmt_count(result.endorsements)));
                        }
                        if result.downloads > 0 {
                            stats.push(format!("↓ {}", fmt_count(result.downloads)));
                        }
                        if !stats.is_empty() {
                            ui.label(egui::RichText::new(stats.join("  ")).weak().small());
                        }
                        if result.updated_ts > 0 {
                            ui.label(
                                egui::RichText::new(fmt_date(result.updated_ts))
                                    .weak()
                                    .small(),
                            );
                        }
                    });
            })
            .response;
        if response.clicked() {
            *clicked = Some(result.mod_id);
        }
    }
}

/// Open a URL with the platform opener (no extra dependency).
fn open_in_browser(url: &str) {
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}

/// 1234 → "1.2k" (the Python `_fmt`).
pub fn fmt_count(n: i64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

/// 1234567 → "1,234,567".
pub fn comma(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// size_kb → "1.2 MB" / "800 KB".
pub fn fmt_size(kb: i64) -> String {
    if kb > 1024 {
        format!("{:.1} MB", kb as f64 / 1024.0)
    } else {
        format!("{kb} KB")
    }
}

/// Unix timestamp → "2024-03-15" (UTC), "—" for unset.
pub fn fmt_date(ts: i64) -> String {
    if ts <= 0 {
        return "—".into();
    }
    let days = ts.div_euclid(86400);
    // Howard Hinnant's civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}
