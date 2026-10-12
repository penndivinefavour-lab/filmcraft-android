# Changelog

## v0.1.0 — first published port (FilmCraft 0.6.0)

| | |
|---|---|
| APK | `filmcraft-0.6.0-arm64-v8a.apk` (21.1 MB) |
| sha256 | `da90f20da1f8b36f6483c9d9b15fc73ceab5e7ee0023f38d46126f940a9c52da` |
| Built from | upstream `storytold/filmcraft` @ `78fe0102bd0bbe9e55070a4fb4a3924faa545d02` + `patches/0001-filmcraft-android-port.patch` + `apps/filmcraft-android/` |
| Package | `ai.storyteller.filmcraft` — versionName `0.6.0`, minSdk 26, targetSdk 35 |
| ABI | `arm64-v8a` only |
| Signature | throwaway local test key, not an official key |

### In this release

- Android shell crate implementing FilmCraft's `Services` **trait** (file access, range reads, a
  random-access `FileReader` so a large camera file opens by index, directory listings, volumes and a
  home directory), the NativeActivity entry point, a file logger, preferences written while the app
  runs (atomic), modifier-key synthesis, and an Activity that is not recreated on configuration
  change.
- **The file dialogs work.** The shell registers the app's asynchronous `run_dialog` seam, and the two
  upstream call sites that bypassed it — Quick Export's `Browse…` and Settings ▹ Labels ▹ Label Color
  Presets ▹ Import/Export — now go through it too, so no menu item has a button that does nothing.
- **System fonts** are loaded from `/system/fonts` (and `/product/fonts`, `/system_ext/fonts`,
  `/vendor/fonts`), with the app's own USB-visible `<App media>/Fonts` folder registered from the
  shell — previously Android took the Linux branch of the font scan and the app had none.
- **`File ▸ Exit` ends the process** where the app decides to close. FilmCraft has no in-app Exit on
  this platform, so the shell keys off `close_requested` and `quit_confirmed` (checked in both
  `logic` and `ui`) and calls `std::process::exit(0)` after flushing the log, instead of leaving a
  stale close request that looks like a hang and cannot be reopened until cleared from Recents.
- **Ctrl / Shift / Alt work** — the platform reports no modifiers, so they are tracked from key events
  and re-injected.
- Launcher icon, storage permissions, the edge-to-edge theme variant, and the `config_changes` list
  that keeps the Activity alive across rotation, the keyboard, density changes and split screen.
- The full ~60-crate engine — every pure-Rust video and audio codec, the render graph and the media
  pool — builds and runs for Android unchanged.

### Known issues

See *Known gaps* in the [README](README.md) and [`docs/PORT-NOTES.md`](docs/PORT-NOTES.md).
