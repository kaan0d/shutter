# Shutter

![Shutter: an area of a sunset is selected, and its link is copied](docs/pictures/hero.png)

[![CI](https://github.com/kaan0d/shutter/actions/workflows/ci.yml/badge.svg)](https://github.com/kaan0d/shutter/actions/workflows/ci.yml)

Screenshots, screen recordings, offline text recognition and an image editor for Windows, in a 2.2 MB setup file. Tauri 2, Rust and vanilla JS; ffmpeg encodes.

![Marking up a screenshot in the editor](docs/editor.gif)

<details>
<summary>The dashboard</summary>

![Dashboard with capture modes and recent captures](docs/pictures/home.png)

</details>

## Features

- **Screenshots:** region, window, monitor, all screens, a scrolling page joined into one picture, or the last area once more. PNG or JPG, optional delay and clipboard copy. The screen can be frozen when the key is pressed, to choose from that moment.
- **Text (OCR):** drag over text on screen, or pick a saved picture, and the text goes to the clipboard. Runs PP-OCRv6 on Windows ML, offline.
- **Recording:** region, window, monitor or all screens at up to 60 fps to MP4, WebM or GIF, with pause, microphone, system sound, webcam and click rings. A small bar shows time and size and can pause, mute the microphone or take a screenshot. A recorded window is followed when it moves, and nothing that lies over it gets into the video.
- **After a capture:** a small panel to edit, copy, save, share, show in folder or delete.
- **Sharing:** sends a capture to your own server and copies the link, on a click or by itself. Off by default, with separate switches for screenshots and recordings. The [server](server/README.md) runs in a container on [Linux](server/LINUX.md) or as a program on [Windows](server/WINDOWS.md); other services with a similar upload address work too.
- **Libraries:** captures and recordings as grid or list, with search, filter, sort, multi-select, rename and details. Videos can be trimmed.
- **Editor:** crop, resize, arrow, line, shapes, freehand, text, highlighter, numbers, blur, pixelate, undo and redo. Back and Cancel leave without saving; changes are never lost without a question.
- **App:** tray menu, global shortcuts with conflict check, PrintScreen with any held keys except the excluded ones, start with Windows, automatic updates, English and Turkish.

## Share with your own link

![You take a screenshot, your server keeps it, you paste the link](docs/pictures/flow.png)

No cloud account: the files stay on your machine. Set it up on a [Linux server](server/LINUX-EASY.md) or your [Windows computer](server/WINDOWS-EASY.md), with every click explained, or read [more about the server](server/README.md).

## Setup

Download [`shutter-setup.exe`](https://github.com/kaan0d/shutter/releases/latest/download/shutter-setup.exe) and run it (2.2 MB, no administrator rights). It installs into `%LOCALAPPDATA%\Programs\Shutter`: the app, ffmpeg (160 MB download) and, if wanted, the text recognition models (30 MB download). It looks for new releases on GitHub every 6 hours and installs them at the next start (can be switched off); Windows settings > Apps removes it. The file is not signed, so SmartScreen may warn.

From source:

```
scripts\get-ffmpeg.ps1      # once: pinned ffmpeg to %LOCALAPPDATA%\shutter\ffmpeg
scripts\get-ocr.ps1         # once: text recognition models (31 MB) to %LOCALAPPDATA%\shutter\ocr
scripts\build-setup.ps1     # release build packed into setup\target\release\shutter-setup.exe
scripts\dev-restart.ps1     # stop old app, build, start
cd src-tauri; cargo test    # unit tests + real captures with ffmpeg
```

No tauri CLI or npm needed; `ui/` is embedded by the build. Settings are in `%LOCALAPPDATA%\shutter\settings.json`. To release, raise the version in `src-tauri/Cargo.toml` and push a tag like `v0.3.0`; a workflow tests, builds and publishes it.

## Verification

| Check | Result |
| --- | --- |
| Letters read wrong, 60 drawn test pictures | 0.7% with PP-OCRv6, 8.6% with the OCR of Windows |
| Pictures read without any mistake | 52 of 60 with PP-OCRv6 |
| Time to read a small area | about 0.4 s |
| From the choice of an area to the clipboard, 800 × 500 / 2560 × 1440 | about 30 / 55 ms |
| From the choice to the panel on screen | under 0.1 s |
| Different pictures in a 60 fps recording, 2560 × 1440 screen or window | 60 a second (42 with `gdigrab` at 1280 × 720) |
| Setup file | 2.2 MB, CI fails above 5 MB |

CI runs the tests with real ffmpeg captures (without sound, the machine has no audio device), then installs the setup on a clean Windows machine, starts the app and quits it. On Linux it installs the server with Docker as its guide says and uploads a picture over HTTPS. `cargo test measure_ocr -- --ignored --nocapture` in `src-tauri` repeats the text measurement.

## Limits

- A window is recorded by itself, so menus and dialogs that open as windows of their own are missing. With the webcam or click rings on, the area of the window is recorded instead and does not follow it.
- An area on several screens is read the old way and reaches about 25 pictures a second.
- Protected video (Netflix and similar) is black in screenshots and recordings; Windows leaves it out.
- Sound comes from the default Windows devices. It is written to its own file and joined when the recording stops.
- WebM and GIF are converted from the MP4 after stopping, so long recordings take a while.
- Scrolling capture needs content that reacts to the mouse wheel and stands still between steps. It cannot scroll windows that run as administrator, such as Task Manager.
- Text recognition does not read slanted text and keeps indentation for code fonts only. A screen full of text takes several seconds.
- Table rows are copied with tabs between the cells, also for empty ones. Two columns of text next to a table or a menu can be joined line by line.
- While the control bar lies over the recorded area it is hidden from screen capture, so remote desktop programs do not show it either. A recording setting keeps it visible, then it is in the video too.
- Recordings can be trimmed, not edited further; GIFs cannot be trimmed. There is only a dark theme.

## Layout

```
src-tauri/src/   capture.rs (ffmpeg, settings), grab.rs (windows, screens), audio.rs (WASAPI), scroll.rs, ocr.rs, ppocr.rs, win.rs,
                 setup.rs (install, remove), update.rs, upload.rs (links),
                 library.rs (file commands), ui.rs (windows), i18n.rs, main.rs (tray, shortcuts)
server/          the optional upload server (axum) and its guides for Linux and Windows
setup/           packs the release build into the setup file
ui/              index.html + js/ (main window), capture* and toast (overlays), setup.*, lang/ (en, tr)
docs/art/        drawings of the guides; make.mjs turns them and the real pages into docs/pictures
scripts/         ffmpeg and model download, setup build, dev restart, pictures of the OCR test set
```

## License

MIT, see [LICENSE](LICENSE). Icons are based on Lucide; ffmpeg and the PP-OCRv6 models keep their own licenses, see [NOTICE](NOTICE).
