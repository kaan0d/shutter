# shutter

Windows screen capture tool: screenshots, screen recordings and an image editor in one dark window. Tauri 2, Rust, vanilla JS. Windows only; the capture engine is ffmpeg `gdigrab`.

## Features

- **Screenshots:** region, window, monitor, all screens, a scrolling page joined into one picture, or the last area once more. PNG or JPG, optional delay and clipboard copy.
- **Text (OCR):** drag over text on screen, or pick a saved picture, and the text goes to the clipboard. Runs PP-OCRv6 on Windows ML, offline.
- **Recording:** region, window, monitor or all screens to MP4, WebM or GIF, with pause, microphone, system sound, webcam and click rings. A small bar shows time and size and can pause, mute the microphone or take a screenshot.
- **After a capture:** a small panel to edit, copy, save, share, show in folder or delete.
- **Libraries:** captures and recordings as grid or list, with search, filter, sort, multi-select, rename and details. Videos can be trimmed.
- **Editor:** crop, resize, arrow, line, shapes, freehand, text, highlighter, numbers, blur, pixelate, undo and redo.
- **App:** tray menu, global shortcuts with conflict check, PrintScreen with any held keys except the excluded ones, start with Windows, automatic updates, English and Turkish.

## Setup

Run `shutter-setup.exe` (2.2 MB, no administrator rights). It installs into `%LOCALAPPDATA%\Programs\Shutter`: the app, ffmpeg (160 MB download) and, if wanted, the text recognition models (30 MB download). It looks for new releases on GitHub every 6 hours and installs them at the next start (can be switched off); Windows settings > Apps removes it. The file is not signed, so SmartScreen may warn.

From source:

```
scripts\get-ffmpeg.ps1      # once: pinned ffmpeg to %LOCALAPPDATA%\shutter\ffmpeg
scripts\get-ocr.ps1         # once: text recognition models (31 MB) to %LOCALAPPDATA%\shutter\ocr
scripts\build-setup.ps1     # release build packed into setup\target\release\shutter-setup.exe
scripts\dev-restart.ps1     # stop old app, build, start
cd src-tauri; cargo test    # unit tests + real captures with ffmpeg
cargo test measure_ocr -- --ignored --nocapture   # OCR error rate
```

No tauri CLI or npm needed; `ui/` is embedded by the build. Settings are in `%LOCALAPPDATA%\shutter\settings.json`.

## Limits

- Recording a window records the area the window had at the start; it does not follow the window.
- Sound comes from the default Windows devices. It is written to its own file and joined when the recording stops.
- WebM and GIF are converted from the MP4 after stopping, so long recordings take a while.
- Scrolling capture needs content that reacts to the mouse wheel and stands still between steps. It cannot scroll windows that run as administrator, such as Task Manager.
- OCR gets 0.7% of the letters wrong on the 60 drawn test pictures; without the models the OCR of Windows takes over, with 8.6%. It takes about 0.4 s for a small area and several seconds for a screen full of text. Slanted text is not supported. Indentation is kept for code fonts only.
- Table rows are copied with tabs between the cells, also for empty ones. Two columns of text next to a table or a menu can be joined line by line.
- While the control bar lies over the recorded area it is hidden from screen capture, so remote desktop programs do not show it either. A recording setting keeps it visible, then it is in the video too.
- Recordings can be trimmed, not edited further; GIFs cannot be trimmed. There is only a dark theme.

## Layout

```
src-tauri/src/   capture.rs (ffmpeg, settings), audio.rs (WASAPI), scroll.rs, ocr.rs, ppocr.rs, win.rs,
                 setup.rs (install, remove), update.rs,
                 library.rs (file commands), ui.rs (windows), i18n.rs, main.rs (tray, shortcuts)
setup/           packs the release build into the setup file
ui/              index.html + js/ (main window), capture* and toast (overlays), setup.*, lang/ (en, tr)
scripts/         ffmpeg and model download, dev restart, pictures of the OCR test set
```
