# FilmCraft for Android (arm64-v8a)

An unofficial Android port of **[FilmCraft](https://github.com/storytold/filmcraft)** — the real
engine and egui interface, packaged as a NativeActivity APK for sideloading on arm64 devices.

| | |
|---|---|
| Upstream project | [`storytold/filmcraft`](https://github.com/storytold/filmcraft) — Apache-2.0 OR MIT |
| Pinned commit | `78fe0102b` (upstream version `0.6.0`) |
| Android package | `ai.storyteller.filmcraft` |
| Published APK | `filmcraft-0.6.0-arm64-v8a.apk` — 21.1 MB, arm64-v8a, signed |
| APK sha256 | `da90f20da1f8b36f6483c9d9b15fc73ceab5e7ee0023f38d46126f940a9c52da` |
| Upstream files changed | 4 |
| New port crate | `apps/filmcraft-android/` — about 1 400 lines of Rust plus resources |

## What this repository is

This is **not a fork** of FilmCraft. It holds only the Android layer, so it stays small, readable,
and obviously separable from upstream:

```
apps/filmcraft-android/   the new shell crate — copy it into your checkout of upstream
patches/                  the diff against upstream — apply it after checking out the pin
docs/PORT-NOTES.md        what was changed and why, fix by fix, with how each one was checked
scripts/                  cross-compile environment, build and verify scripts (from shared-android-port)
CHANGELOG.md              what is in the published APK
```

The Android layer is not a reimplementation. It is a shell crate that implements the same `Services`
trait the desktop binary implements, so the real engine, the real codecs and the real egui UI run
unchanged.

## Build it

Prerequisites: Rust (rustup) with the `aarch64-linux-android` target, Android SDK + NDK r27, a
JDK 21, and `cargo install cargo-apk`.

```bash
git clone https://github.com/storytold/filmcraft.git
cd filmcraft
git fetch --depth 1 origin 78fe0102bd0bbe9e55070a4fb4a3924faa545d02
git checkout FETCH_HEAD                        # the exact commit this port targets
git apply /path/to/0001-filmcraft-android-port.patch
cp -r /path/to/filmcraft-android apps/         # the shell crate from this repository

# any keystore of your own signs an installable APK; a throwaway test key is fine for sideloading
keytool -genkeypair -keystore ks.jks -alias filmcraft -keyalg RSA -keysize 2048 -validity 10000 \
        -storepass android -keypass android -dname "CN=Local Test, O=Local, C=US"
export CARGO_APK_RELEASE_KEYSTORE="$PWD/ks.jks" CARGO_APK_RELEASE_KEYSTORE_PASSWORD=android
cargo apk build --release -p filmcraft-android
```

`scripts/android-env.sh` is the cross-compile environment this port was built with (the NDK linker
and the C compiler the native dependencies need, and the x86_64 linker for an emulator build),
`scripts/build-apk.sh` wraps the build, and `scripts/verify-apk.sh` checks the artifact:
`aapt2 dump badging`, `apksigner verify`, and `llvm-nm` on the `.so` inside the APK.

## Install

```bash
adb install -r filmcraft-0.6.0-arm64-v8a.apk
```

or copy the APK to the device and open it (installing from unknown sources must be allowed).

On first run, grant **Settings ▸ Apps ▸ FilmCraft ▸ Special access ▸ All files access** if you want
the in-app picker to reach footage outside the app's own folders. Without it, Android 10+ refuses a
`read_dir` of shared storage by path: the picker can list the app's own directory, and it says so on
the other roots rather than pretending they are empty.

## Verification status

| Claim | How it was checked |
|---|---|
| Installs and launches | `adb install -r`, then the app's own log (`/data/data/ai.storyteller.filmcraft/files/Logs/filmcraft.log`) starts with `FilmCraft 0.6.0 starting on Android` |
| The real editor runs | a screen grab of the Edit workspace: Source / Program / Properties panels, the tool strip, the timeline, the audio meters, and a status hint line |
| **The codecs work** | tapping *Open Demo Project* loaded a sequence whose **Program monitor decodes and renders real video frames**, with the video tracks, an audio waveform clip and fades on the timeline |
| Fonts come from the device | `fonts: FilmCraft's own folder is …/Android/media/ai.storyteller.filmcraft/Fonts` in the log; the UI renders in the platform face |
| Auto-save and recovery | `auto-save and crash recovery started` in the log, and `files/Recovery/<id>/session.json` on disk |
| **The file picker works, end to end** | Import ▸ *Browse files…* → the picker above the editor → `Download` reported that shared storage needs "All files access" and named the Settings path; after granting it and tapping *Refresh* a pushed `.wav` was listed, chosen, and FilmCraft imported it — the Project panel went 12 → 13 items |
| Preferences survive | `files/preferences.json` is written while the app runs |
| The artifact is what it claims | `aapt2 dump badging` → package `ai.storyteller.filmcraft`, `versionName 0.6.0`, `minSdk 26`, `targetSdk 35`, `native-code: 'arm64-v8a'`; `apksigner verify --verbose` → v2 and v3 true; `llvm-nm --dynamic --defined-only` on the `.so` inside the APK → `android_main` and `ANativeActivity_onCreate`; the injected `android.app.lib_name` is `filmcraft`, matching `libfilmcraft.so`; `configChanges=0x40001ff8` (cargo-apk's default is `0x4a0`); the theme resolves to `attr/windowFullscreen`; the exit path's log strings (`File > Exit: ending the process`, `the window was closed with nothing unsaved`, `the user confirmed the quit`) are `grep -a`'d out of that `.so` |

**Not verified:** the exit path could not be *driven* in the emulator — FilmCraft has no in-app Exit
item on Android (the command is `Cmd+Q` / control-channel only, as on the desktop), and `adb` cannot
deliver a modifier chord — so that fix is verified at source and binary level, not by tapping it. The
picker's touch targets and scrolling are only real on a tablet. Anything about GPU-specific
rendering and performance is not something an emulator running SwiftShader can answer (it falls back
to CPU compositing here).

## Known gaps

- **No audio.** `cpal` has no backend for this target, so playback is silent and Voice-Over recording
  is not offered. The video and audio *codecs* are unaffected — they are pure Rust.
- **No system clipboard**, so Paste pastes clips copied inside FilmCraft but not media copied in
  another app.
- **No OS hardware decoders** (VideoToolbox / VA-API / NVDEC are not registered): decoding is
  FilmCraft's own.
- **No system browser** for the Help / About / Discord links.
- **Auto-save names and recovery times read in UTC** (no timezone database on the device).
- `whisper` (speech-to-text) and `neural-voices` are off — as they are in the official build, whose
  release path passes no `--features`.

## The rest of this set

- [DeckCraft](https://github.com/kanaaka/deckcraft-android)
- [EffectCraft](https://github.com/kanaaka/effectcraft-android)
- [GridCraft](https://github.com/kanaaka/gridcraft-android)
- [LightCraft](https://github.com/kanaaka/lightcraft-android)
- [PdfCraft](https://github.com/kanaaka/pdfcraft-android)
- [PhotoCraft](https://github.com/kanaaka/photocraft-android)
- [SoundCraft](https://github.com/kanaaka/soundcraft-android)
- [VectorCraft](https://github.com/kanaaka/vectorcraft-android)
- [WordCraft](https://github.com/kanaaka/wordcraft-android)
- [shared-android-port](https://github.com/kanaaka/shared-android-port) — the pieces every port shares

## Credits and licence

FilmCraft is © its authors at [`storytold/filmcraft`](https://github.com/storytold/filmcraft) and is
dual-licensed Apache-2.0 / MIT; both licence texts are kept here. The Android layer in this repository
is an unofficial modification by [@kanaaka](https://github.com/kanaaka), carrying the same licence. Not
affiliated with or endorsed by the upstream project. See [`ATTRIBUTION.md`](ATTRIBUTION.md).
