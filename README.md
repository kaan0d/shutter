# shutter

Windows screen capture tool: screenshots, screen recordings and an image editor in one dark window. Tauri 2, Rust, vanilla JS. Windows only; the capture engine is ffmpeg `gdigrab`.

## Features

- **Screenshots:** region, window, monitor, all screens, or a scrolling page joined into one picture. PNG or JPG, optional delay and clipboard copy.
- **Text (OCR):** drag over text on screen, or pick a saved picture, and the text goes to the clipboard. Uses the OCR built into Windows, offline.
- **Recording:** region, window, monitor or all screens to MP4, WebM or GIF, with pause, microphone, system sound, webcam and click rings. A small bar shows time and size and can pause, mute the microphone or take a screenshot.
- **After a capture:** a small panel to edit, copy, save, share, show in folder or delete.
- **Libraries:** captures and recordings as grid or list, with search, filter, sort, multi-select, rename and details.
- **Editor:** crop, resize, arrow, line, shapes, freehand, text, highlighter, numbers, blur, pixelate, undo and redo.
- **App:** tray menu, global shortcuts with conflict check, PrintScreen with any held keys except the excluded ones, start with Windows, English and Turkish.

## Setup

```
scripts\get-ffmpeg.ps1      # once: pinned ffmpeg to %LOCALAPPDATA%\shutter\ffmpeg
scripts\dev-restart.ps1     # stop old app, build, start
cd src-tauri; cargo test    # unit tests + real captures with ffmpeg
```

No tauri CLI or npm needed; `ui/` is embedded by the build. Settings are in `%LOCALAPPDATA%\shutter\settings.json`.

## Limits

- Recording a window records the area the window had at the start; it does not follow the window.
- Sound comes from the default Windows devices. It is written to its own file and joined when the recording stops.
- WebM and GIF are converted from the MP4 after stopping, so long recordings take a while.
- Scrolling capture needs content that reacts to the mouse wheel and stands still between steps. It cannot scroll windows that run as administrator, such as Task Manager.
- OCR reads the languages that have a text recognition pack in Windows. On the 60 test pictures (Turkish pack) it gets 1-3% of the letters wrong in normal text, 5% in tables, 7% in small text and 25% in code, where it drops symbols such as `=`. Table rows are copied with tabs between the cells; a cell it misses shifts the ones after it to the left. Measure with `cargo test measure_ocr -- --ignored --nocapture`.
- While the control bar lies over the recorded area it is hidden from screen capture, so remote desktop programs do not show it either. A recording setting keeps it visible, then it is in the video too.
- Recordings cannot be trimmed or edited. There is only a dark theme.

## Layout

```
src-tauri/src/   capture.rs (ffmpeg, settings), audio.rs (WASAPI), scroll.rs, ocr.rs, win.rs,
                 library.rs (file commands), ui.rs (windows), i18n.rs, main.rs (tray, shortcuts)
ui/              index.html + js/ (main window), capture* and toast (overlays), lang/ (en, tr)
scripts/         ffmpeg download, dev restart, pictures of the OCR test set
```
