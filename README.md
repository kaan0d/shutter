# shutter

Personal Windows screen capture tool (screenshot + video) modelled on the Snipping Tool. Tauri 2, Rust, vanilla JS. Windows only; capture engine is ffmpeg `gdigrab`.

## Features

- **Capture:** area picker on every monitor, PNG/JPG screenshots, MP4 video (quality, fps, cursor, time limit).
- **Shell:** tray menu, global shortcuts, single instance, main window hides to tray.
- **Settings:** folders, name templates, formats, clipboard, notifications (`%LOCALAPPDATA%\shutter\settings.json`).

## Setup

```
scripts\get-ffmpeg.ps1      # once: pinned ffmpeg to %LOCALAPPDATA%\shutter\ffmpeg
scripts\dev-restart.ps1     # stop old app, build, start
cd src-tauri; cargo test    # unit tests + one real ffmpeg capture
```

No tauri CLI or npm needed; `ui/` is embedded by `cargo run`.

## Limits

- A recording is stopped by writing `q` to ffmpeg, so the MP4 gets its index. Output goes to `.part` first.
- The main window is empty until the new design lands; use the tray menu or the shortcuts.
- No audio, pause, or single-window capture yet.

## Layout

```
src-tauri/src/   capture.rs (core), ui.rs (windows, commands), main.rs (tray, shortcuts)
ui/              main window (empty), picker, bar, frame and toast pages
scripts/         ffmpeg download, dev restart
```
