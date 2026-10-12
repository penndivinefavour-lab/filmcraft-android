# Port notes — FilmCraft on Android

Upstream: [`storytold/filmcraft`](https://github.com/storytold/filmcraft) @
`78fe0102bd0bbe9e55070a4fb4a3924faa545d02` (v0.6.0)
Published APK: `filmcraft-0.6.0-arm64-v8a.apk`

The port is `apps/filmcraft-android/` (`src/lib.rs`, `src/file_picker.rs` 403, `src/modifiers.rs` 92,
`src/prefs_watch.rs` 139 — about 1 400 lines of Rust) plus **4 upstream files**.

FilmCraft is the largest app in this set — roughly 60 crates: one pure-Rust codec per video and audio
container (Matroska, MXF, ProRes, DNxHD, AV1, VP9, HEVC, Opus, FLAC…), the render graph, the media
pool and the egui editor. All of it builds for Android without a change; what needed changing was the
platform seam around it.

## 1. `Services` is a trait here, not a struct of closures

Every other app in this set hands its platform a struct of `Option<Box<dyn Fn…>>` fields. FilmCraft
declares a **trait**:

```rust
pub trait Services: Send + Sync {
    fn read_file(&self, path: &str) -> std::io::Result<Vec<u8>>;
    fn write_file(&self, path: &str, data: &[u8]) -> std::io::Result<()>;
    fn file_size(..) / read_range(..) / list_dir(..) / list_entries(..) / volumes(..) / home_dir(..)
    fn reader(&self, path: &str) -> Option<std::io::Result<filmcraft_media::SharedReader>>;
    fn file_loader(&self) -> Option<filmcraft_media::sequence::FrameLoader>;
}
```

`crates/engine/src/lib.rs` ships an `FsServices` impl for the desktop; the shell's
`AndroidServices` mirrors it method for method — `std::fs` reads, `filmcraft_format::atomic_write`
writes, `read_range` on a real `File`, and a `filmcraft_media` `FileReader` for random access so a
multi-gigabyte camera file is opened by index rather than read whole. Two of them are Android's own:

- `volumes()` reports the device's own storage (internal, any `/storage` card, and the app's
  USB-visible media folder) rather than the desktop's mount table;
- `home_dir()` is the app's external folder, because the Media Browser starts at `$HOME` and Android
  sets neither `HOME` nor `USERPROFILE`.

`Session::new(Arc::new(AndroidServices))` is then the whole wiring.

## 2. The dialogs' *asynchronous* half, and two call sites that bypassed it

`filmcraft_ui_egui::HostHooks` has the async dialog seam already:

```rust
pub run_dialog: Option<Box<dyn FnMut(native_dialogs::FileDialog) -> Receiver<Vec<String>>>>,
```

Registering that and leaving the eight synchronous pickers `None` is the correct half for a host that
draws its own dialog — **but only if every command actually goes through it.** Reading
`FilmcraftApp::pick` / `pick_ui` rather than assuming showed two upstream call sites that called a
synchronous slot directly, which on Android would have been a `Browse…` button that does nothing:

| Site | Change |
|---|---|
| `crates/ui-egui/src/panels/export_mode.rs` — Quick Export's `Browse…` | now goes through `pick_ui` |
| `crates/ui-egui/src/panels/settings.rs` — Label Color Presets ▹ Import / Export | now goes through `pick_ui` |

Both keep their `run_now` fallback, so a desktop host without `run_dialog` behaves exactly as before.
This is the same class of fix the DeckCraft port needed for Save As and Export, and it is the reason
the brief says to enumerate the call sites instead of trusting the seam's shape.

## 3. `File ▸ Exit` — there is no such item on this platform

Worth stating plainly, because it is unlike its siblings: FilmCraft's `app.quit` command exists (the
shortcut preset names it `Cmd+Q`, and the control channel can run it), but **no menu item invokes it
on Android, Windows or Linux** — closing the app is the window's job there. So the port keys off what
the app does when it *decides* to close:

- `close_requested` is read around the app's own `logic` — a close the app does not cancel is the app
  agreeing to go;
- `quit_confirmed` is checked in **both** `logic` and `ui`, because the quit prompt's OK is a click
  during `ui` and no repaint is guaranteed afterwards.

Either one writes the preferences, flushes the log and calls `std::process::exit(0)`, because
`ViewportCommand::Close` ends nothing on Android: `egui-winit` turns it into a plain
`ViewportEvent::Close` and winit's Android window API is stubbed, so the app would sit on a stale close
request, look frozen, die on the next input event, and not reopen until cleared from Recents. The
log strings this path writes are `grep -a`'d out of the `libfilmcraft.so` inside the published APK.

## 4. Fonts: `crates/text/src/fonts.rs`

FilmCraft resolves its font database through
`filmcraft_text::fonts::DirectorySource::system()`, whose directory list takes the **Linux branch on
Android** (`/usr/share/fonts`, `$HOME/.fonts`) — none of which exists, so the app had zero system
fonts. The list gains `/system/fonts`, `/product/fonts`, `/system_ext/fonts` and `/vendor/fonts`, and
a public `set_extra_font_dirs()` (read by the same scan) lets the shell register FilmCraft's own
USB-visible `<App media>/Fonts` folder. Both registrations happen before the window opens, because the
scan is one-shot. `external_data_path()` is turned into that media path by swapping `data` → `media`
on the grandparent, so the package name is written down once.

## 5. The rest of the shell

- **Preferences while the app runs** (`prefs_watch.rs`), change-detected, at most every two seconds,
  atomic temp-file-and-rename. Note this is a *complement* here: FilmCraft's engine already writes its
  own `preferences.json` through `atomic_write`, and the auto-save/recovery journal is written by a
  worker during the run — the shell's writer covers what those miss (the hardware-decoding fixup
  applied after load, and any preference changed by a route that does not go through `set_prefs`). It
  deliberately does **not** call `Persistence::flush()` from the frame loop: that blocks the UI thread
  for up to 30 s while the worker serialises the project, which would stutter the editor every two
  seconds.
- **Modifier keys** (`modifiers.rs`), tracked from key events in `raw_input_hook` and re-injected,
  because winit's Android backend never emits `ModifiersChanged` and egui carries modifiers as an
  event.
- **The in-app picker** (`file_picker.rs`), on FilmCraft's `FileDialog` + `Vec<String>` seam, floating
  above the editor, sized from `ctx.content_rect()`, with per-visit cached listings, tappable locked
  roots that name the permission and the Settings path, a Refresh that re-probes, "Show all files"
  with a count of what the filter hides, and an unreadable folder reported as an error rather than as
  "empty".
- **`config_changes`** in the APK metadata, so rotation, the keyboard, density, font scale and
  split-screen resizing do not recreate the Activity — a recreated Activity destroys the native window
  while the render thread lives on.
- **A file logger** in the app's own data directory at `Logs/filmcraft.log`, the same name and place
  the desktop uses.
- **`[lib] name = "filmcraft"`**, `crate-type = ["cdylib"]`; the injected `android.app.lib_name` is
  `filmcraft` and the APK ships `lib/<abi>/libfilmcraft.so`.
- **Every `eframe::App` method the app implements is forwarded** — `logic`, `ui`, `raw_input_hook`,
  `on_exit`. There are no others: this app implements exactly those four.

## 6. The accesskit trap, and a second one behind it

`crates/ui-egui/Cargo.toml` declared eframe with `accesskit`, which `eframe` `compile_error!`s
alongside `android-native-activity`, and Cargo unions features across the whole graph — so it is
declared twice: the base dependency without `accesskit`, and
`[target.'cfg(not(target_os = "android"))'.dependencies]` with it. Checking the crate *in isolation*
then died inside `android-activity` with `cannot find type PointerImpl in this scope`, which is the
missing-backend-feature trap rather than a code problem; a third declaration under
`[target.'cfg(target_os = "android")']` with `android-native-activity` closes it. Verified in **both**
directions: `cargo check -p filmcraft-ui-egui` on the host, and the Android check.

## Upstream files this port changes (4)

| File | Change | Why |
|---|---|---|
| `crates/text/src/fonts.rs` | Android font directories + `set_extra_font_dirs()` | no candidate matched on Android, so the app had no system fonts (§4) |
| `crates/ui-egui/Cargo.toml` | eframe declared per target (`accesskit` off for Android) | the `compile_error!` pair, and the missing-backend-feature error behind it (§6) |
| `crates/ui-egui/src/panels/export_mode.rs` | Quick Export's `Browse…` goes through `pick_ui` | it called a synchronous picker directly (§2) |
| `crates/ui-egui/src/panels/settings.rs` | Label Color Presets ▹ Import/Export go through `pick_ui` | same (§2) |

## What is deliberately *not* in the patch

`Cargo.lock` is excluded on purpose: it moves only because the port crate is a new workspace member,
and `cargo` regenerates it on the first build.

## What Android cannot do yet

- **No audio at all.** `cpal` has no backend for this target on this toolchain, so
  `FilmcraftApp::audio` and `session.voiceover.input` stay `None`: playback is silent and Voice-Over
  recording is not offered. The codecs are unaffected — every decoder here is pure Rust.
- **No system clipboard** (`arboard` has no Android backend), so Paste still pastes clips copied
  inside FilmCraft but not a picture or files copied in another app.
- **No OS hardware video decoders** — `filmcraft-platform`'s VideoToolbox / VA-API / NVDEC are not
  registered, so decoding is FilmCraft's own, the same fallback the desktop uses everywhere.
- **No system browser** for Help / About / Discord: the native egui backend is built without its
  `links` feature.
- **Auto-save file names and recovery times read in UTC**: `AutoSaveConfig::local_offset` keeps its
  default `0`, there being no timezone database on the device.
- **`whisper` and `neural-voices` are off.** Checked against the release path rather than assumed:
  nothing in `.github/workflows`, `packaging/` or `xtask/` passes `--features`, so the official build
  ships them off too.

## Verified on the emulator (x86_64 Android 15 tablet)

- The editor opens on the demo project and the **Program monitor decodes and renders real video
  frames**, with a working timeline (video and audio tracks, a waveform clip, fades).
- The **file picker works end to end**: Import ▸ *Browse files…* opens it above the editor; it reports
  the app's own folder, and shared storage stays unreadable until "All files access" is granted — the
  picker says which permission and where. After granting it and tapping Refresh, a pushed
  `.wav` appeared, was chosen, and FilmCraft imported it (the Project panel went 12 → 13 items).
- The crash-recovery journal and `preferences.json` are written while the app runs.

**Not verified:** the exit path could not be driven in the emulator, because the app has no in-app
Exit item on this platform (§3) and `adb` cannot deliver a `Cmd+Q` chord — it is verified at source
and binary level only. The picker's touch targets and scrolling are only real on a tablet.
