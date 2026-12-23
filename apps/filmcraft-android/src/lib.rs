//! FilmCraft on Android (arm64-v8a): the real engine and egui shell, running on winit's
//! NativeActivity backend.
//!
//! # What this crate is
//!
//! A shell around the *unmodified* FilmCraft crates — `filmcraft-engine` (the session, the command
//! registry, the edit model, the renderer, the media pool and every codec) and `filmcraft-ui-egui`
//! (the header, dock, panels, timeline, monitors and every dialog). Nothing in those crates is
//! patched. This crate supplies only what `apps/filmcraft` would normally supply: the
//! [`filmcraft_engine::Services`] implementation, the data directory, the auto-save/recovery
//! configuration, the file picker, the window options and the entry point. The same shape the
//! PhotoCraft, VectorCraft, WordCraft, GridCraft and DeckCraft ports used.
//!
//! # Why a separate crate, and not a feature on `apps/filmcraft`
//!
//! That crate cannot build for Android as written: it carries native dialogs (`rfd`), the OS
//! clipboard (`arboard`), a CPAL audio sink and input, and `open` for browser links. Verified with
//! `cargo check -p filmcraft --target aarch64-linux-android`: `arboard` stops first, with
//! `cannot find Set in module platform` — it has no Android backend at all — and `rfd` fails the
//! same way with `the trait bound FileDialog: FilePickerDialogImpl is not satisfied`.
//!
//! # The seam
//!
//! `filmcraft_engine::Services` is a *trait* — `read_file`, `write_file`, `file_size`, `read_range`,
//! `reader`, `list_dir`, `file_loader`, `export_in_memory`, `list_entries`, `volumes`, `home_dir` —
//! with a ready-made [`filmcraft_engine::FsServices`] implementation beside it. This shell
//! implements the same trait for [`AndroidServices`], mirroring `FsServices` method for method: the
//! app's own storage and shared storage are both ordinary filesystem paths, so `std::fs` reads them,
//! `filmcraft_format::atomic_write` writes them, and `list_dir` / `list_entries` / `volumes` /
//! `home_dir` are filled in so the Media Browser works. [`Session::new`] takes the `Arc<dyn
//! Services>`.
//!
//! The dialogs go through `filmcraft_ui_egui::HostHooks`, a struct of `Option<Box<dyn FnMut…>>` that
//! derives `Default` — a platform supplies what it can and omits the rest. Its **asynchronous**
//! dialog seam is the one to use: `HostHooks::run_dialog`,
//! `Box<dyn FnMut(FileDialog) -> Receiver<Vec<String>>>`. `FilmcraftApp::pick` and
//! `FilmcraftApp::pick_ui` consult it *first*, before the synchronous `pick_files` / `pick_save` /
//! `pick_save_as` / `pick_folder` / `pick_folder_at` / `pick_open_file` / `pick_open_project` /
//! `pick_file_for_relink` slots, and `FileDialog::available` answers `true` as soon as it is set.
//!
//! # Where the synchronous slots are left `None`, and why that is not a dead button
//!
//! `pick_files`, `pick_save_as`, `pick_folder`, `pick_open_file` and the rest are the *blocking*
//! ones: on the desktop they run `rfd::FileDialog` in line and return a path immediately. That
//! cannot work here — a picker this shell has to *draw* needs the frame to end and come back, so a
//! function that must return a path now can never show one — and they are unreachable anyway: `pick`
//! and `pick_ui` check `run_dialog` first.
//!
//! Two upstream call sites bypassed `pick` and called a synchronous slot directly, which would have
//! left a button in the interface that silently did nothing (the Quick Export popup's Browse…, and
//! Settings ▸ Labels ▸ Label Color Presets ▸ Import/Export). Those now go through `pick_ui` as well,
//! so every dialog in the app routes through this shell's picker. Nothing else in the crate touches
//! the synchronous slots.
//!
//! # Feature notes
//!
//! - `android-native-activity` **must** be on (`[dependencies]` here): without a backend feature,
//!   `android-activity` is pulled with no backend and the build fails with `file not found for
//!   module activity_impl` plus `Either "game-activity" or "native-activity" must be enabled as
//!   features`.
//! - `accesskit` **must** be off, and it cannot be on: eframe `compile_error!`s when it meets
//!   `android-native-activity`. `filmcraft-ui-egui` is the crate that enables eframe elsewhere in
//!   this workspace, so it carries the feature behind `[target.'cfg(not(target_os = "android"))'
//!   .dependencies]`; the desktop build keeps it. Verified in both directions.
//! - `NativeOptions::android_app` must be `Some(..)`: eframe hands it to
//!   `EventLoopBuilderExtAndroid::with_android_app` and returns an error without it.
//!
//! # What Android cannot do yet
//!
//! Honest gaps, not oversights:
//!
//! - **No audio.** `cpal` has no Android backend here, so [`FilmcraftApp::audio`] stays `None` and
//!   `session.voiceover.input` stays `None`: playback is silent and Voice-Over recording is not
//!   offered, the same quiet the desktop gives without an output device. The *codecs* are unaffected
//!   — every decoder in this suite is pure Rust, all 60 of them build for Android, and the frames
//!   are drawn by the engine.
//! - **No system clipboard.** `arboard` has no Android backend, so `HostHooks::clipboard_media`
//!   stays `None`: Paste still pastes clips copied inside FilmCraft, but not a picture or a file
//!   copied in another app.
//! - **No hardware video decoders.** `filmcraft-platform` registers VideoToolbox/VA-API/NVDEC
//!   through the OS; there is no Android equivalent here, so decoding is our own — which is what the
//!   engine falls back to everywhere.
//! - **No system browser for Help/About links.** `HostHooks::open_url` stays `None`, so egui's
//!   `Context::open_url` handles it, and the native egui backend is built without its `links`
//!   feature — those links do nothing.
//! - **Preferences carry a UTC offset.** `AutoSaveConfig::local_offset` is a `fn(i64) -> i32` that the
//!   desktop fills from `chrono`'s local zone; without a timezone database here it stays the
//!   default (0), so an auto-save file name and a recovery time read in UTC.
//! - **No stylus pressure or tilt.** A pen degrades to ordinary touch.
//! - **No system title bar.** `integrated_titlebar` is off (the desktop sets it on macOS only, for
//!   the traffic lights), so the app draws its own header, fullscreen.
//! - **A saved project does not always learn its own path.** `FileDialog::SaveProject` and
//!   `FileDialog::SaveAs` answer through the **async** seam, so the app gets the path back in the
//!   dialog's continuation and records it — the same as on the desktop's Linux shell, which uses
//!   `run_dialog` for the same reason. This is *not* the DeckCraft situation, where the host was only
//!   handed finished bytes.
//!
//! The project model, the renderer, the timeline, the exporters and the codecs are platform-neutral
//! and unaffected.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use filmcraft_engine::media_browser::{self, DirEntry, Volume, VolumeKind};
use filmcraft_engine::{Services, Session};
use filmcraft_ui_egui::FilmcraftApp;

mod control_server;
mod file_picker;
mod modifiers;
mod prefs_watch;

/// The app's private data directory, captured in `android_main` before any service closure runs:
/// `<internal storage>/Android/data/ai.storyteller.filmcraft/files`.
///
/// `internal_data_path()` needs no runtime permission — it is the app's own sandbox — which is why
/// the preferences, the shortlists, the auto-save ring and the crash-recovery journal all land here.
/// The desktop resolves the same things from `--data-dir` / `FILMCRAFT_DATA_DIR` /
/// `filmcraft_engine::autosave::default_data_dir()`.
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Native filesystem services for Android.
///
/// A method-for-method mirror of `filmcraft_engine::FsServices`, which is what the desktop uses.
/// There is nothing Android-specific in the reads and writes: the app's own folders and shared
/// storage are both plain paths, and `internal_data_path()` needs no permission at all. The
/// difference is in `volumes` and `home_dir`, where the desktop would answer with `/`, `/media` and
/// `$HOME` — none of which exist here — so the app's own folder and the storage the device actually
/// has are reported instead.
pub struct AndroidServices;

/// The shared storage root every Android device has.
const SHARED_ROOT: &str = "/storage/emulated/0";

/// Drives this device actually has: the emulated internal storage, any mounted SD card or USB
/// stick under `/storage`, and the app's own USB-visible media folder.
///
/// `std_volumes()` on Android would take its Linux branch and offer `/` plus whatever is under
/// `/media` and `/mnt` — a root the app cannot read, and two directories that do not exist on a
/// device. The Media Browser's Local Drives list has to name something a user recognises.
fn android_volumes() -> Vec<Volume> {
    let mut v = vec![Volume { name: "Internal storage".into(), path: SHARED_ROOT.into(), kind: VolumeKind::Local }];
    if let Ok(rd) = std::fs::read_dir("/storage") {
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() && name != "emulated" && name != "self" {
                v.push(Volume { name: format!("{name} (removable)"), path: p.to_string_lossy().into_owned(), kind: VolumeKind::Local });
            }
        }
    }
    if let Some(d) = file_picker::EXT_DIR.get() {
        v.push(Volume { name: "FilmCraft".into(), path: d.to_string_lossy().into_owned(), kind: VolumeKind::Local });
    }
    v
}

impl Services for AndroidServices {
    fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn write_file(&self, path: &str, data: &[u8]) -> std::io::Result<()> {
        // Atomic + durable, exactly as the desktop: temp file in the same directory, fsync, rename,
        // fsync the directory. A project write interrupted by the system (a low-memory kill, a
        // swipe) leaves the previous file intact rather than a half-written one.
        filmcraft_format::atomic_write(Path::new(path), data)
    }

    fn file_size(&self, path: &str) -> std::io::Result<u64> {
        let m = std::fs::metadata(path)?;
        if m.is_file() { Ok(m.len()) } else { Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{path} is not a file"))) }
    }

    fn read_range(&self, path: &str, offset: u64, len: usize) -> std::io::Result<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::Start(offset))?;
        let mut out = Vec::with_capacity(len);
        f.take(len as u64).read_to_end(&mut out)?;
        Ok(out)
    }

    /// Media are read in place from the open file: a clip costs its index, not its size. This is why
    /// a 4 GB camera file opens without copying it anywhere.
    fn reader(&self, path: &str) -> Option<std::io::Result<filmcraft_media::SharedReader>> {
        Some(filmcraft_media::reader::FileReader::open(Path::new(path)).map(|r| Arc::new(r) as filmcraft_media::SharedReader))
    }

    fn list_dir(&self, dir: &str) -> Option<std::io::Result<Vec<String>>> {
        let dir = if dir.is_empty() { "." } else { dir };
        Some(std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect()))
    }

    fn file_loader(&self) -> Option<filmcraft_media::sequence::FrameLoader> {
        Some(Arc::new(|p: &str| std::fs::read(p)))
    }

    fn list_entries(&self, dir: &str) -> Option<std::io::Result<Vec<DirEntry>>> {
        Some(media_browser::std_list_entries(dir))
    }

    fn volumes(&self) -> Vec<Volume> {
        android_volumes()
    }

    /// Where the Media Browser starts. The desktop answers `$HOME`; there is no such directory on
    /// Android, so this is the app's own external folder — always readable, no permission — falling
    /// back to shared storage.
    fn home_dir(&self) -> Option<String> {
        Some(file_picker::EXT_DIR.get().map_or_else(|| SHARED_ROOT.to_string(), |d| d.to_string_lossy().into_owned()))
    }
}

/// The data directory the app keeps everything of its own in, or `None` before `android_main` has
/// captured it.
fn data_dir() -> Option<&'static Path> {
    DATA_DIR.get().map(PathBuf::as_path)
}

/// How often the preferences are looked at; a change is written at the next look. Short enough that
/// nothing a user would miss is stale, long enough to cost nothing while the app is idle.
const PREFS_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// `preferences.json`, as the engine would write it.
///
/// The engine writes this file itself whenever a `prefs.*` command runs
/// (`Session::set_prefs` → `Preferences::save`, which is already atomic), so nothing a user *sets* is
/// lost when Android kills the process. Two things are not covered by that and are why this exists:
/// `Session::start_autosave` can change the preferences it has just loaded without saving them (the
/// hardware-decoding fallback), and a preference can be changed by a route that does not go through
/// `set_prefs` at all. Writing the file whenever the serialised state *differs* from what was last
/// written — and at most every [`PREFS_EVERY`] — puts the difference on disk before Android gets its
/// chance, and an idle app writes nothing.
fn prefs_bytes(app: &FilmcraftApp) -> Vec<u8> {
    serde_json::to_vec_pretty(&app.session.prefs).unwrap_or_default()
}

fn prefs_path() -> Option<PathBuf> {
    let dir = data_dir()?;
    let _ = std::fs::create_dir_all(dir);
    Some(dir.join("preferences.json"))
}

/// A minimal file logger, so a sideloaded APK leaves a readable trace.
///
/// `logcat` is only reachable over adb; a file in the app's own data directory can be pulled with any
/// file manager, which is what a sideloaded build needs. `Logs/filmcraft.log` is the same name (and
/// the same directory) the desktop uses under its data root.
struct FileLogger {
    sink: Mutex<Option<std::fs::File>>,
}

impl log::Log for FileLogger {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        if let Ok(mut guard) = self.sink.lock()
            && let Some(f) = guard.as_mut()
        {
            use std::io::Write;
            let _ = writeln!(f, "[{}] {} {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {
        if let Ok(mut guard) = self.sink.lock()
            && let Some(f) = guard.as_mut()
        {
            use std::io::Write;
            let _ = f.flush();
        }
    }
}

static LOGGER: OnceLock<FileLogger> = OnceLock::new();

fn init_logging(dir: &Path) {
    let log_dir = dir.join("Logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(log_dir.join("filmcraft.log")) else {
        return;
    };
    let logger = LOGGER.get_or_init(|| FileLogger { sink: Mutex::new(None) });
    if let Ok(mut guard) = logger.sink.lock() {
        *guard = Some(file);
    }
    if log::set_logger(logger).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// The Android entry point.
///
/// `android-activity` spawns a dedicated thread for this and calls it with the activity handle.
/// `#[unsafe(no_mangle)]` with the Rust ABI is the required shape (edition 2024 requires the
/// `unsafe(..)` wrapper around `no_mangle`), and it is the symbol the injected NativeActivity looks
/// for.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    // Count this window while its loop runs (see `prefs_watch`).
    let _window = prefs_watch::counted_window();
    let data = app.internal_data_path().unwrap_or_else(|| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&data);
    let _ = DATA_DIR.set(data.clone());
    init_logging(&data);
    log::info!("FilmCraft {} starting on Android; data dir {}", env!("CARGO_PKG_VERSION"), data.display());
    // The app's external files directory: always readable and writable with no permission, so the
    // picker offers it as a root and a Save suggests it first (see `file_picker`).
    if let Some(ext) = app.external_data_path() {
        let _ = std::fs::create_dir_all(&ext);
        let _ = file_picker::EXT_DIR.set(ext);
    }

    // The fonts. `filmcraft_text::fonts::DirectorySource::system` takes its Linux branch on Android
    // and looks in `/usr/share/fonts` and `$HOME/.fonts`, none of which exist, so the app would know
    // only its bundled families and every project set in the device's own typeface would fall back
    // with nothing said. The crate has the Android folders now; this adds FilmCraft's own, which is
    // the USB-visible one a `.ttf` can be dropped into over a cable. The scan is one-shot, so both
    // registrations have to be made before the window opens.
    if let Some(fonts) = file_picker::fonts_dir() {
        let _ = std::fs::create_dir_all(&fonts);
        log::info!("fonts: FilmCraft's own folder is {}", fonts.display());
        filmcraft_text::fonts::set_extra_font_dirs(vec![fonts]);
    } else {
        log::warn!("fonts: no FilmCraft Fonts folder to register");
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("FilmCraft").with_app_id("ai.storyteller.filmcraft"),
        // Required on Android: eframe hands this to
        // `EventLoopBuilderExtAndroid::with_android_app` and errors without it.
        android_app: Some(app),
        ..Default::default()
    };

    let result = eframe::run_native(
        "FilmCraft",
        options,
        Box::new(|cc| {
            let mut session = Session::new(Arc::new(AndroidServices));
            // The data root the desktop gets from `--data-dir` / `default_data_dir()`: the preferences
            // (`preferences.json`), the shortcut/preset/export-preset folders, the media cache, the
            // auto-save ring and the crash-recovery journal all hang off it. `local_offset` stays the
            // default (UTC) — see the module docs.
            if let Some(dir) = DATA_DIR.get().cloned() {
                match session.start_autosave(filmcraft_engine::autosave::AutosaveConfig::new(dir)) {
                    Ok(()) => log::info!("auto-save and crash recovery started"),
                    Err(e) => log::warn!("auto-save and crash recovery unavailable: {e}"),
                }
            }
            // Panics anywhere go to <data dir>/Logs/crash-<day>.log, the same as the desktop, and the
            // app's own UI pass catches them so a panic does not close the session (see
            // `filmcraft_ui_egui::crash`).
            filmcraft_ui_egui::crash::install(DATA_DIR.get().map(|d| d.join("Logs")));
            let mut app = FilmcraftApp::new(session);
            // The dialogs: one seam, consulted first by `pick` and `pick_ui` (see the module docs).
            app.hooks.run_dialog = Some(Box::new(file_picker::start));
            // The macOS switch that leaves room for the traffic lights inside the app's own header;
            // on Android nothing draws them, so it stays off, as on Windows and Linux.
            app.integrated_titlebar = false;
            let (control_rx, control_ok) =
                control_server::start(control_server::DEFAULT_PORT, cc.egui_ctx.clone());
            app = app.with_control(control_rx);
            if control_ok {
                log::info!("AI Control Server ready on 127.0.0.1:{}", control_server::DEFAULT_PORT);
            }
            if let Some(rs) = cc.wgpu_render_state.clone() {
                let info = rs.adapter.get_info();
                log::info!("wgpu adapter: {info:?}");
                // The GPU compositor, exactly as the desktop wires it; it falls back to the CPU
                // compositor on its own where the device's adapter cannot do Rgba16Float.
                app.set_wgpu(rs);
            } else {
                log::warn!("no wgpu render state; previews composite on the CPU");
            }
            Ok(Box::new(Shell {
                inner: app,
                modifiers: modifiers::Tracked::default(),
                prefs: prefs_watch::Writer::new(prefs_path(), PREFS_EVERY),
            }))
        }),
    );

    match result {
        Ok(()) => log::info!("FilmCraft exited normally"),
        Err(e) => log::error!("FilmCraft stopped: {e}"),
    }
}

/// Wraps the real app so the platform can act on the frame around it: the picker, the preferences
/// written as the app runs, and the end of the process when the user confirms a quit.
///
/// The same shape as the desktop shell (`apps/filmcraft/src/main.rs`) and the web build:
/// `FilmcraftApp` stays untouched and the platform-specific layer hangs off the outside. Every
/// method the app implements is forwarded, so the app sees no difference.
struct Shell {
    inner: FilmcraftApp,
    /// Modifier keys, tracked here because the platform never reports them: winit's Android backend
    /// sends no `ModifiersChanged` at all, which is why Shift+click and every Ctrl shortcut are dead
    /// without this (see `modifiers`).
    modifiers: modifiers::Tracked,
    /// The preferences, written as the app runs rather than only on the way out: Android never gives
    /// that ending (see [`prefs_watch`]).
    prefs: prefs_watch::Writer,
}

impl Shell {
    /// End the process, the way the desktop shell ends it when the window closes.
    ///
    /// **On Android `ViewportCommand::Close` ends nothing.** `egui-winit` turns it into a plain
    /// `ViewportEvent::Close` and never calls winit's window API, which is stubbed on Android anyway
    /// (`set_visible`, `focus_window` and `pre_drag_notify` are no-ops, `drag_window` returns an error,
    /// `set_fullscreen` only warns, and winit 0.30 has no `request_close` at all). eframe takes that
    /// event as its own cue to leave the event loop, so `run_native` returns and the native thread
    /// ends — but the Activity lives on: the window is still there, painting nothing, and cannot be
    /// reopened until the app is cleared from Recents. That is what "File > Exit does nothing" looks
    /// like from the outside.
    ///
    /// `log::logger().flush()` first: a process exit runs no `on_exit`, so an unflushed log loses its
    /// last lines, and the preferences are written here for the same reason.
    fn exit_now(&mut self, why: &str) {
        self.prefs.store_now(&prefs_bytes(&self.inner));
        log::info!("File > Exit: ending the process ({why})");
        log::logger().flush();
        std::process::exit(0);
    }

    /// End the process once the user has confirmed a quit.
    ///
    /// FilmCraft asks before quitting with unsaved changes (`panels::clip_dialogs::intercept_quit`,
    /// from the close request), and the answer sets `quit_confirmed` — at which point the app sends
    /// `ViewportCommand::Close` and expects the *host* to act on it. The desktop host closes the
    /// window; here the process ends (see [`Self::exit_now`]).
    ///
    /// Called from **both** `logic` and `ui`: the quit dialog's Save / Don't Save is a click handled
    /// during `ui`, and no repaint is guaranteed afterwards, so waiting for the next `logic` is how
    /// Exit ends up doing nothing until the user taps again.
    fn quit_if_confirmed(&mut self) {
        if self.inner.quit_confirmed {
            self.exit_now("the user confirmed the quit");
        }
    }
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // A close request the app does not cancel is the app agreeing to go. `close_requested` is only
        // true on the frame the close event arrives (egui answers it from `ViewportInfo::events`, which
        // is per-pass), so it is read here, on the same frame eframe reads it. A session with unsaved
        // changes answers the close with `intercept_quit`: it puts the Save / Don't Save prompt up and
        // cancels the close, and the answer sets `quit_confirmed` — picked up below, on a later frame.
        let closing = ctx.input(|i| i.viewport().close_requested());
        self.inner.logic(ctx, frame);
        if self.prefs.due() {
            let bytes = prefs_bytes(&self.inner);
            self.prefs.store(&bytes);
        }
        if closing && !self.inner.session.is_dirty() {
            self.exit_now("the window was closed with nothing unsaved");
        }
        self.quit_if_confirmed();
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // Before the app, so the frame it sees already has the modifiers a desktop backend would have
        // reported (see `modifiers`).
        self.modifiers.apply(raw);
        self.inner.raw_input_hook(ctx, raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.inner.ui(ui, _frame);
        // After the app, so the picker floats above the editor.
        file_picker::draw(ui.ctx());
        // The quit dialog's OK is a click during this call: check here, in the same frame, rather than
        // leaving it to the next `logic` — no repaint is guaranteed after a click.
        self.quit_if_confirmed();
    }

    fn on_exit(&mut self) {
        // Flush the recovery journal and stop the auto-save worker; a session with nothing unsaved
        // removes its journal, one with unsaved changes keeps it for the next launch.
        self.inner.session.shutdown();
        let bytes = prefs_bytes(&self.inner);
        self.prefs.store_now(&bytes);
    }
}
