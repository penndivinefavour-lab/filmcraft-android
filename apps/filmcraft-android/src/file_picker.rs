//! An in-app file picker for Android, drawn with egui — no Java, no native dialog.
//!
//! # Why this exists
//!
//! `rfd` has no Android backend at all (its `backend.rs` compiles no module for a target that is
//! neither Linux/BSD, macOS, Windows nor wasm32), and Android's own picker — the Storage Access
//! Framework — needs `startActivityForResult`, which `android-activity` 0.6 does not expose. So a
//! ported desktop app has no file dialogs whatsoever: every one of them is silently treated as
//! cancelled, and File ▸ Import does nothing when tapped. This module draws the picker instead.
//!
//! # How it plugs in
//!
//! FilmCraft already has the seam for this and it is the *asynchronous* one:
//! [`filmcraft_ui_egui::HostHooks::run_dialog`], `Box<dyn FnMut(FileDialog) -> Receiver<Vec<String>>>`.
//! `FilmcraftApp::pick` and `FilmcraftApp::pick_ui` consult it **first**, before the synchronous
//! `pick_files` / `pick_save` / `pick_save_as` / `pick_folder` / `pick_folder_at` /
//! `pick_open_file` / `pick_open_project` / `pick_file_for_relink` slots, and
//! `FileDialog::available` is true as soon as it is set. So registering [`start`] there is the whole
//! of the wiring: every menu item, every panel's Import…/Export…/Browse…, the Export mode's
//! destination folder and the Link Media relink dialog all route through it, and the app keeps
//! running while the dialog is up (`FilmcraftApp::poll_native_dialog` answers it on a later frame).
//! The synchronous slots are left `None` on purpose — see the note at the bottom of `lib.rs`.
    //!
//! [`start`] stashes the dialog and returns the receiver the app polls; a later frame's [`draw`]
//! sends the answer on it. An **empty** answer means cancelled, which is what the app reads as
//! "the user backed out" — never drop the sender instead.
//!
//! # One dialog per window, not per process
//!
//! The dialog in flight is a **thread-local**, not a global. A second window of the same app is a
//! second `android_main` on a thread of its own (a second Activity, which android-activity
//! supports), and a global would give the two windows one shared dialog: the second window's
//! request would cancel the first's, both would draw it, and the file the user tapped could open
//! in the other window.
//!
//! # Permissions
//!
//! Android 10+ forbids reading `/storage/emulated/0/Download` by path. Two routes exist and this
//! picker works with either, because it probes each root and only offers the ones it can actually
//! read:
//!
//! - **App folder** — `external_data_path()`, the app's own directory. Always readable and
//!   writable, no permission at all.
//! - **Shared storage** — Download / Movies / Pictures / DCIM / Documents. Needs "All files
//!   access" (`MANAGE_EXTERNAL_STORAGE`, granted by hand in Settings ▸ Apps ▸ FilmCraft ▸ Special
//!   access) or `READ_MEDIA_*` for reading media. All of them are declared in `Cargo.toml`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};

use filmcraft_ui_egui::native_dialogs::FileDialog;

/// The app's external files directory, captured in `android_main`.
///
/// `<shared storage>/Android/data/<package>/files` — always readable and writable with no
/// permission, so it is both the picker's default root and the place a Save falls back to. Shared
/// by every window of the app, which is right: there is one such folder.
pub static EXT_DIR: OnceLock<PathBuf> = OnceLock::new();

const SHARED_ROOT: &str = "/storage/emulated/0";

/// Which dialog is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// One file to open.
    Open,
    /// Several files (File ▸ Import).
    OpenMany,
    /// A path to save to.
    Save,
    /// A folder.
    Folder,
}

/// The dialog being shown: what was asked, and how to answer it.
struct Pending {
    kind: Kind,
    /// Extensions the listing is filtered to (none: every file).
    extensions: Option<Vec<String>>,
    /// Where the answer goes; the app polls it once a frame.
    answer: Option<Sender<Vec<String>>>,
}

/// The picker's state, shared with the shell that draws it.
#[derive(Default)]
struct Shared {
    pending: Option<Pending>,
    /// Directory being browsed.
    dir: PathBuf,
    /// File name for a Save dialog.
    name: String,
    /// A message to show inside the picker (usually a permission problem).
    note: Option<String>,
    /// Chosen files, for a multi-select Open.
    picked: Vec<PathBuf>,
    /// Whether the starting directory was already applied.
    started: bool,
    /// List every file, whatever the app's type filter says — the desktop dialogs' "All files (*)".
    /// A filter must never be able to hide a file the app can open.
    show_all: bool,
    /// The roots and whether each can be read, worked out once when the picker opens: probing them
    /// every frame would be six `read_dir`s per frame.
    roots: Option<Vec<(String, PathBuf, bool)>>,
    /// The browsed folder, read once per visit rather than once per frame.
    listing: Option<Listing>,
    /// Where a `Folder { at }` dialog was told to start.
    start_at: Option<PathBuf>,
}

/// One folder's entries, kept between frames.
struct Listing {
    dir: PathBuf,
    /// `Err` when the folder can't be read at all — shared storage without the permission.
    entries: Result<(Vec<PathBuf>, Vec<PathBuf>), String>,
}

thread_local! {
    // The dialog *this* window is showing. One per thread; see the module docs. (`//`, not a doc
    // comment: a `///` on a `thread_local!` invocation is an unused-doc-comment warning.)
    static SHARED: RefCell<Shared> = RefCell::new(Shared::default());
}

/// Every extension a list of filters offers, or `None` when there is nothing to filter by (then
/// every file is listed).
pub fn extensions(filters: &[Vec<String>]) -> Option<Vec<String>> {
    let exts: Vec<String> = filters.iter().flat_map(|e| e.iter().cloned()).collect();
    (!exts.is_empty()).then_some(exts)
}

/// The `HostHooks::run_dialog` body: queue the dialog and return the receiver at once.
///
/// A dialog already open in *this* window is answered "cancelled" first; the app can only use one
/// answer at a time (it refuses a second `pick` while one is pending), and leaving the old request
/// waiting would strand it.
pub fn start(dialog: FileDialog) -> Receiver<Vec<String>> {
    let (kind, extensions, name, at) = match &dialog {
        FileDialog::OpenFiles { exts } => (Kind::OpenMany, extensions(std::slice::from_ref(exts)), String::new(), None),
        FileDialog::OpenFile { exts, .. } => (Kind::Open, extensions(std::slice::from_ref(exts)), String::new(), None),
        FileDialog::OpenProject => (Kind::Open, Some(vec!["fcproj".to_string()]), String::new(), None),
        FileDialog::SaveProject { name } => (Kind::Save, Some(vec!["fcproj".to_string()]), name.clone(), None),
        FileDialog::SaveAs { exts, name, .. } => (Kind::Save, extensions(std::slice::from_ref(exts)), name.clone(), None),
        FileDialog::Folder { at } => (Kind::Folder, None, String::new(), at.clone()),
        // Link Media ▸ Locate…, Attach Proxies, Reconnect Full Resolution: one file, and the app
        // runs `hint.command` itself with the answer (see `FileDialog::Relink`).
        FileDialog::Relink { exts, .. } => (Kind::Open, extensions(std::slice::from_ref(exts)), String::new(), None),
    };
    let (tx, rx) = channel();
    SHARED.with(|slot| {
        let mut s = slot.borrow_mut();
        if let Some(prev) = s.pending.take()
            && let Some(tx) = prev.answer
        {
            let _ = tx.send(Vec::new());
        }
        s.pending = Some(Pending { kind, extensions, answer: Some(tx) });
        s.name = name;
        s.picked.clear();
        s.started = false;
        s.note = None;
        // Re-probe and re-read for every dialog. Cached for the app's lifetime, a permission granted
        // in Settings — or a folder whose first read failed — would keep its old answer until the
        // app was killed, which looks exactly like the picker ignoring the grant.
        s.roots = None;
        s.listing = None;
        s.start_at = at.filter(|d| !d.is_empty()).map(PathBuf::from);
    });
    rx
}

/// Whether this window has a dialog waiting to be drawn.
#[allow(dead_code)]
pub fn is_open() -> bool {
    SHARED.with(|slot| slot.borrow().pending.is_some())
}

/// Close this window's dialog, if any, answering "cancelled" — for a shell that is quitting while one
/// is open. (FilmCraft's quit ends no dialog early, so nothing calls this yet.)
#[allow(dead_code)]
pub fn cancel() {
    SHARED.with(|slot| {
        if let Some(pending) = slot.borrow_mut().pending.take()
            && let Some(tx) = pending.answer
        {
            let _ = tx.send(Vec::new());
        }
    });
}

/// `<external storage>/Android/media/<package>`: the app's own media folder.
///
/// Derived from `external_data_path()` (`…/Android/data/<package>/files`) so the package name isn't
/// written down twice.
///
/// This is the one folder that is both part of the app's own storage (**no permission**) and left
/// **visible over USB/MTP** by Android 11+ — `Android/data` is hidden there, so a file the user
/// copies into the app folder with a cable silently never arrives. Dropping footage in here works.
pub fn media_dir() -> Option<PathBuf> {
    media_dir_from(EXT_DIR.get()?)
}

/// The derivation, on its own so it can be pinned by a test:
/// `…/Android/data/<package>/files` → `…/Android/media/<package>`.
fn media_dir_from(external_files: &Path) -> Option<PathBuf> {
    let package_dir = external_files.parent()?;
    let android = package_dir.parent()?.parent()?;
    Some(android.join("media").join(package_dir.file_name()?))
}

/// FilmCraft's own Fonts folder: `<App media (USB)>/Fonts`.
///
/// [`filmcraft_text::fonts`] scans the platform's font folders and any folder registered with
/// `set_extra_font_dirs`. This is the USB-visible one, so a user can drop a `.ttf` into it over a
/// cable (`Android/data` is hidden from MTP), and it is what the shell registers before the window
/// opens.
pub fn fonts_dir() -> Option<PathBuf> {
    Some(media_dir()?.join("Fonts"))
}

/// Roots to offer, as (label, path).
fn roots() -> Vec<(String, PathBuf)> {
    let mut v = Vec::new();
    if let Some(d) = EXT_DIR.get() {
        v.push(("App folder".to_string(), d.clone()));
    }
    if let Some(m) = media_dir() {
        v.push(("App media (USB)".to_string(), m));
    }
    if let Some(d) = EXT_DIR.get().and_then(|d| d.parent()) {
        // Sibling of the app's own files, still owned by the app.
        v.push(("App storage".to_string(), d.to_path_buf()));
    }
    // Where footage actually lives on a tablet. Movies is the one Android's own camera writes to.
    for (label, sub) in [("Movies", "Movies"), ("DCIM", "DCIM"), ("Pictures", "Pictures"), ("Download", "Download"), ("Documents", "Documents")] {
        v.push((label.to_string(), Path::new(SHARED_ROOT).join(sub)));
    }
    v.push(("Internal storage".to_string(), PathBuf::from(SHARED_ROOT)));
    v
}

/// The best directory to open first: the app folder is always writable, so it is the only safe
/// default — a desktop path arriving as a suggestion never exists on the device.
fn default_dir() -> PathBuf {
    EXT_DIR.get().cloned().unwrap_or_else(|| PathBuf::from(SHARED_ROOT))
}

fn readable(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok()
}

/// Shared storage outside the app's own folders — `/storage/emulated/0/…` but not
/// `/storage/emulated/0/Android/…`.
///
/// This is where the OS lies to the app: without "All files access" a shared folder still
/// **opens** (`read_dir` succeeds, so [`readable`] says yes and no lock is shown), but its
/// **contents are filtered away** — an empty listing for a folder full of footage. Reproduced in
/// the emulator on a sibling port: `/sdcard/Documents` held five files, the picker read zero. So an
/// empty listing here is not evidence of an empty folder, and the picker must say so.
fn is_shared_storage(dir: &Path) -> bool {
    let shared = Path::new(SHARED_ROOT);
    dir.starts_with(shared) && !dir.starts_with(shared.join("Android"))
}

/// Everything in `dir`, folders first, both sorted, hidden files left out.
///
/// Unfiltered on purpose: the type filter is applied in memory by [`keep`], so the whole folder is
/// read once per visit and the picker can still say how many files a filter is hiding.
fn entries(dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    for entry in rd.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            dirs.push(path);
        } else {
            files.push(path);
        }
    }
    dirs.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()));
    files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()));
    Ok((dirs, files))
}

/// Whether the app's filter offers `path`. The picker lists the **union** of every extension the app
/// passed, so a format the app reads is never hidden behind another one's filter. `None` means every
/// file, as does "Show all files".
fn keep(path: &Path, extensions: Option<&[String]>) -> bool {
    match extensions {
        None => true,
        Some(exts) => {
            let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
            ext.is_some_and(|e| exts.iter().any(|w| w.eq_ignore_ascii_case(&e)))
        }
    }
}

fn file_label(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::Open => "Open \u{2014} Android",
        Kind::OpenMany => "Import \u{2014} Android",
        Kind::Save => "Save As \u{2014} Android",
        Kind::Folder => "Choose Folder \u{2014} Android",
    }
}

/// Draw the picker if this window has a dialog queued. Called from the shell's `ui`, *after*
/// forwarding to the app's own `ui`, so the window floats above the editor.
pub fn draw(ctx: &egui::Context) {
    SHARED.with(|slot| {
        let mut s = slot.borrow_mut();
        let Some(kind) = s.pending.as_ref().map(|p| p.kind) else {
            return;
        };
        // First frame: pick a starting directory.
        if !s.started {
            s.started = true;
            s.dir = s.start_at.clone().filter(|d| d.is_dir()).unwrap_or_else(default_dir);
            if kind == Kind::Save && s.name.is_empty() {
                s.name = "untitled.fcproj".to_string();
            }
        }

        let mut answer: Option<Vec<String>> = None;
        let mut cancel = false;
        let mut navigate: Option<PathBuf> = None;
        // Set by Refresh: the caches must not be written back at the end of the frame.
        let mut refresh = false;

        let dir = s.dir.clone();
        // Probe the roots once, not seven `read_dir`s every frame.
        if s.roots.is_none() {
            s.roots = Some(roots().into_iter().map(|(label, path)| {
                let ok = readable(&path);
                (label, path, ok)
            }).collect());
        }
        // Read the folder once per visit rather than once per frame: the type filter then runs over
        // memory, and the picker can say how many files it is hiding.
        if s.listing.as_ref().is_none_or(|l| l.dir != dir) {
            s.listing = Some(Listing { dir: dir.clone(), entries: entries(&dir) });
        }
        let roots_now = s.roots.clone().unwrap_or_default();
        // Read before the window: the file loop filters by it while mutating `s`.
        let show_all = s.show_all;
        // Moved out while the window draws, so the closure can hold these and `s` at once.
        let listing = s.listing.take();
        let exts = s.pending.as_ref().and_then(|p| p.extensions.clone());
        let multi = kind == Kind::OpenMany;
        let all_files: &[PathBuf] = match listing.as_ref().map(|l| &l.entries) {
            Some(Ok((_, files))) => files,
            _ => &[],
        };
        let listed_count = if kind == Kind::Folder {
            all_files.len()
        } else {
            all_files.iter().filter(|f| show_all || keep(f, exts.as_deref())).count()
        };
        let hidden = all_files.len() - listed_count;
        // A tablet screen is smaller than the desktop default, and in portrait narrower than a
        // hard-coded desktop width. `content_rect` is the area egui considers safe (it excludes an OS
        // status bar where the backend reports one). `screen_rect` no longer exists in egui 0.36.
        let screen = ctx.content_rect();
        let (w, h) = ((screen.width() * 0.92).min(760.0), (screen.height() * 0.82).min(640.0));

        egui::Window::new(title(kind))
            .collapsible(false)
            .resizable(true)
            .default_width(w)
            .default_height(h)
            .default_pos(screen.center() - egui::vec2(w, h) / 2.0)
            .show(ctx, |ui| {
                // Finger-sized rows: the default spacing is sized for a mouse.
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                ui.spacing_mut().button_padding = egui::vec2(10.0, 8.0);

                // Roots. A locked one stays tappable and says why: greyed out with a lock, it reads
                // as "your files aren't here" and gives no way forward.
                ui.horizontal_wrapped(|ui| {
                    for (label, path, ok) in roots_now.iter() {
                        let here = *path == dir;
                        let text = if *ok { label.clone() } else { format!("{label} \u{1F512}") };
                        if ui.add_enabled(!here, egui::Button::new(text)).clicked() {
                            if *ok {
                                navigate = Some(path.clone());
                            } else {
                                s.note = Some(format!(
                                    "{label} can't be read. Grant \u{201C}All files access\u{201D} in Settings \u{25B8} Apps \u{25B8} FilmCraft \u{25B8} Special access, then tap Refresh."
                                ));
                            }
                        }
                    }
                });
                ui.separator();

                // Current path + up
                ui.horizontal_wrapped(|ui| {
                    if ui.button("\u{2B06} Up").clicked()
                        && let Some(parent) = dir.parent()
                    {
                        navigate = Some(parent.to_path_buf());
                    }
                    if ui.button("\u{1F4C1} App folder").clicked() {
                        navigate = Some(default_dir());
                    }
                    // Grant the permission, come back and tap Refresh: the roots and the folder are
                    // probed again rather than keeping the answer from before the grant.
                    if ui.button("\u{21BB} Refresh").clicked() {
                        refresh = true;
                    }
                    ui.label(egui::RichText::new(dir.display().to_string()).monospace().small());
                    ui.label(egui::RichText::new(format!("({} files)", all_files.len())).weak().small());
                });

                // The type filter, and the way out of it. The desktop dialogs always offer "All
                // files"; without one, anything the app's filter list omits is invisible with no
                // hint that it exists.
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut s.show_all, "Show all files");
                    if hidden > 0 && !s.show_all {
                        ui.colored_label(egui::Color32::from_rgb(150, 150, 150), format!("{hidden} file(s) hidden by the file-type filter"));
                    }
                });

                if let Some(note) = &s.note {
                    ui.colored_label(egui::Color32::from_rgb(220, 160, 60), note);
                }

                ui.separator();
                let list_h = (h - 215.0).max(120.0);
                egui::ScrollArea::vertical().max_height(list_h).show(ui, |ui| match listing.as_ref().map(|l| &l.entries) {
                    Some(Err(e)) => {
                        ui.label("Cannot read this folder.");
                        ui.label(egui::RichText::new(e.clone()).monospace().weak().small());
                        ui.label("Grant \"All files access\" in Settings \u{25B8} Apps \u{25B8} FilmCraft \u{25B8} Special access to browse shared storage.");
                    }
                    Some(Ok((dirs, files))) => {
                        if dirs.is_empty() && listed_count == 0 {
                            ui.label(if hidden > 0 {
                                format!("(no matching files \u{2014} {hidden} hidden by the file-type filter)")
                            } else {
                                "(no files visible here)".to_string()
                            });
                            // The commonest trap on a tablet: the folder really does have files, but
                            // the system is hiding its contents, so it reads as empty.
                            if hidden == 0 && is_shared_storage(&dir) {
                                ui.colored_label(
                                    egui::Color32::from_rgb(220, 160, 60),
                                    "If this folder has clips that don't appear, grant \u{201C}All files access\u{201D} in Settings \u{25B8} Apps \u{25B8} FilmCraft \u{25B8} Special access, then tap Refresh. Without it the system hides shared folders' contents from FilmCraft.",
                                );
                            }
                        }
                        for d in dirs {
                            if ui.button(format!("\u{1F4C1} {}", file_label(d))).clicked() {
                                navigate = Some(d.clone());
                            }
                        }
                        if kind != Kind::Folder {
                            for f in files.iter().filter(|f| show_all || keep(f, exts.as_deref())) {
                                let chosen = s.picked.iter().any(|p| p == f);
                                let mark = if chosen { "\u{2611}" } else { "\u{2610}" };
                                let label = if multi { format!("{mark} {}", file_label(f)) } else { format!("   {}", file_label(f)) };
                                if ui.button(label).clicked() {
                                    if kind == Kind::Save {
                                        s.name = file_label(f);
                                    } else if multi {
                                        if chosen {
                                            s.picked.retain(|p| p != f);
                                        } else {
                                            s.picked.push(f.clone());
                                        }
                                    } else {
                                        answer = Some(vec![f.to_string_lossy().to_string()]);
                                    }
                                }
                            }
                        }
                    }
                    // No folder read yet.
                    None => {
                        ui.label("(empty folder)");
                    }
                });

                ui.separator();
                ui.horizontal_wrapped(|ui| match kind {
                    Kind::Save => {
                        ui.label("File name:");
                        ui.add(egui::TextEdit::singleline(&mut s.name).desired_width((w - 280.0).max(160.0)));
                        if ui.button("Save").clicked() {
                            let name = s.name.trim().to_string();
                            if name.is_empty() {
                                s.note = Some("Enter a file name.".to_string());
                            } else {
                                // `dir.join(name)`: the app's own write is atomic and needs the parent
                                // directory to exist, so the answer is a path inside the folder being
                                // browsed, never a bare name.
                                answer = Some(vec![dir.join(name).to_string_lossy().to_string()]);
                            }
                        }
                    }
                    Kind::Folder => {
                        if ui.button("Choose this folder").clicked() {
                            answer = Some(vec![dir.to_string_lossy().to_string()]);
                        }
                    }
                    Kind::OpenMany => {
                        let n = s.picked.len();
                        let label = if n == 0 { "Import".to_string() } else { format!("Import {n} file(s)") };
                        if ui.add_enabled(n > 0, egui::Button::new(label)).clicked() {
                            answer = Some(s.picked.iter().map(|p| p.to_string_lossy().to_string()).collect());
                        }
                    }
                    Kind::Open => {
                        if ui.button("Open").clicked() {
                            // A file has to be tapped in the list above for an Open dialog.
                            s.note = Some("Tap a file to open it.".to_string());
                        }
                    }
                });
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }

                // Honest, and it corrects what a first draft of these ports said: Android 11+ blocks
                // copying into `Android/data` over USB/MTP, so "push files here" is wrong advice.
                if dir == default_dir() {
                    ui.label(egui::RichText::new("The app's own folder: files here open and save with no permission. Android 11+ blocks copying into Android/data over USB \u{2014} to bring footage in, put it in Movies or Download and grant \u{201C}All files access\u{201D}.").weak().small());
                }
            });

        // Back into the cache; a navigation made it stale and the next frame re-reads it. Refresh
        // clears both caches instead of keeping this frame's answer, so the probe and the folder read
        // run again — that is the whole point of the button.
        if refresh {
            s.roots = None;
            s.listing = None;
            s.note = None;
        } else {
            s.listing = listing;
        }

        if let Some(dir) = navigate {
            s.dir = dir;
            s.note = None;
        }
        if let Some(paths) = answer {
            if let Some(pending) = s.pending.take()
                && let Some(tx) = pending.answer
            {
                let _ = tx.send(paths);
            }
            s.picked.clear();
        } else if cancel {
            // Cancelled: an empty answer is what the app reads as one.
            if let Some(pending) = s.pending.take()
                && let Some(tx) = pending.answer
            {
                let _ = tx.send(Vec::new());
            }
            s.picked.clear();
        }
        // The app looks at the receiver once a second while it waits (`poll_native_dialog` asks for a
        // repaint every 100 ms only once a dialog is registered); this keeps the picker itself
        // responsive between those frames.
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder with the given files in it.
    fn scratch(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("filmcraft-android-picker-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in files {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        dir
    }

    /// The listing is unfiltered, and the type filter runs over it in memory — which is what makes
    /// the "N file(s) hidden" count possible at all.
    #[test]
    fn the_listing_is_unfiltered_and_the_filter_runs_in_memory() {
        let dir = scratch("filter", &["shot.mp4", "shot.MOV", "take.mkv", "notes.txt"]);
        let exts = vec!["mp4".to_string(), "mov".to_string()];
        let (dirs, files) = entries(&dir).unwrap();
        let listed: Vec<String> = files.iter().filter(|f| keep(f, Some(&exts))).map(|p| file_label(p)).collect();
        assert!(dirs.is_empty(), "no subfolders were made");
        assert!(listed.contains(&"shot.mp4".to_string()), "a format the app reads must be listed: {listed:?}");
        assert!(listed.contains(&"shot.MOV".to_string()), "the extension match is case-insensitive: {listed:?}");
        // Not a format the app asked for, so hidden — which is exactly why the picker says how many
        // it is hiding and offers "Show all files".
        assert!(!listed.contains(&"take.mkv".to_string()), "{listed:?}");
        // ...and the folder read still sees everything, so the hidden count is knowable.
        assert_eq!(files.len(), 4, "the folder read is unfiltered: {files:?}");
        assert_eq!(files.len() - listed.len(), 2, "two files are hidden by the filter");
        assert!(keep(&dir.join("take.mkv"), None), "no filter (and \"Show all files\") offers every file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An unreadable folder is reported, not silently empty — that is what "my footage isn't there"
    /// looks like when the permission is missing.
    #[test]
    fn an_unreadable_folder_is_an_error_not_an_empty_one() {
        let missing = std::env::temp_dir().join("filmcraft-android-picker-does-not-exist");
        let _ = std::fs::remove_dir_all(&missing);
        assert!(entries(&missing).is_err(), "a folder that can't be read is an Err, so the picker can explain");
    }

    /// Hidden files stay out of the listing, as on the desktop.
    #[test]
    fn dotfiles_are_left_out() {
        let dir = scratch("hidden", &["shown.mp4", ".hidden.mp4"]);
        let (_, files) = entries(&dir).unwrap();
        let names: Vec<String> = files.iter().map(|p| file_label(p)).collect();
        assert_eq!(names, vec!["shown.mp4".to_string()], "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The USB-visible root's path. `Android/data` is hidden from MTP on Android 11+, so this folder
    /// is the one a user can actually copy footage into; the package name is derived rather than
    /// written down a second time, and this is what pins it.
    #[test]
    fn the_usb_visible_root_is_derived_from_the_app_folder() {
        let ext = Path::new("/storage/emulated/0/Android/data/ai.storyteller.filmcraft/files");
        assert_eq!(media_dir_from(ext), Some(PathBuf::from("/storage/emulated/0/Android/media/ai.storyteller.filmcraft")));
        assert_eq!(media_dir_from(Path::new("/nowhere")), None, "a path without the Android layout has no media folder");
    }

    /// Shared storage is where the OS hides a folder's contents; the app's own `Android/…` folders
    /// are not, so an empty listing there really is empty.
    #[test]
    fn shared_storage_is_recognised_so_an_empty_listing_can_be_explained() {
        for d in ["/storage/emulated/0/Documents", "/storage/emulated/0/Movies", "/storage/emulated/0"] {
            assert!(is_shared_storage(Path::new(d)), "{d} is shared storage");
        }
        for d in [
            "/storage/emulated/0/Android/data/ai.storyteller.filmcraft/files",
            "/storage/emulated/0/Android/media/ai.storyteller.filmcraft",
            "/data/user/0/ai.storyteller.filmcraft/files",
        ] {
            assert!(!is_shared_storage(Path::new(d)), "{d} is the app's own");
        }
    }

    /// What the picker is actually handed, end to end: run FilmCraft's own `file.open` command with
    /// a recording dialog seam installed and capture the `FileDialog` the app builds. This is the
    /// extension list the picker must list `.fcproj` under, so reading the menu's filter list by eye
    /// would not have caught a route that asked with a narrower one.
    #[test]
    fn file_open_hands_the_picker_a_project_dialog() {
        use filmcraft_engine::Session;
        use filmcraft_ui_egui::FilmcraftApp;
        use std::sync::mpsc;

        let seen: std::sync::Arc<std::sync::Mutex<Vec<FileDialog>>> = Default::default();
        let recorder = seen.clone();
        let mut session = Session::default();
        // Keep the seams off the engine: no autosave worker, no journal.
        session.persistence = None;
        let mut app = FilmcraftApp::new(session);
        app.hooks.run_dialog = Some(Box::new(move |d: FileDialog| {
            recorder.lock().unwrap_or_else(|e| e.into_inner()).push(d);
            // Stand in for the picker: record what was asked, answer "still waiting".
            let (_tx, rx) = mpsc::channel::<Vec<String>>();
            rx
        }));
        let out = app.pick(FileDialog::OpenProject, |_, _| Ok(serde_json::json!({"ok": true})));

        // The dialog is deferred, so the command answers "a dialog is open" — `poll_native_dialog`
        // runs the continuation on a later frame.
        assert!(out.is_ok(), "a deferred dialog is not an error: {out:?}");
        let asked = seen.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(asked.len(), 1, "File ▸ Open asked the host for exactly one dialog: {asked:?}");
        assert!(matches!(asked[0], FileDialog::OpenProject), "File ▸ Open asks to open a project, not {:?}", asked[0]);

        // File ▸ Import asks for the footage extensions, and the picker lists every one of them.
        let import = FileDialog::open_files(&["mp4", "mov", "mxf", "braw"]);
        let exts = extensions(std::slice::from_ref(match &import {
            FileDialog::OpenFiles { exts } => exts,
            other => panic!("{other:?}"),
        }))
        .expect("the Import dialog offers extensions");
        for want in ["mp4", "mov", "mxf", "braw"] {
            assert!(exts.iter().any(|e| e == want), "\"{want}\" is not among the Import dialog's extensions: {exts:?}");
        }
    }
}
