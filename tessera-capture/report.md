# Screen recorder: techniques from Tessera (hand-off report)

Written for another Claude Code session that builds a standalone screen-recording app.
Source: Tessera (Tauri 2 + Rust, vanilla JS UI, Windows only). The feature is being removed
from Tessera; the code stays in git history. Run `git show 12faaac:src-tauri/src/capture.rs`
(and `capture_ui.rs`, `src/capture*.{html,js,css}`) in the Tessera repo for the full files.
Commits: `26cf93d` core, `5c7fed6` tray/shortcut/CLI/UI, `23d8c2f` settings, `850bc2b` merge.

Status when removed: core verified with a real 640x360 gdigrab capture via the CLI and 20+
unit tests on the pure parts. The picker / control bar / frame windows were written and compile
but were **not verified by eye** (DPI matrix, frame hidden from capture, two monitors).
Treat the UI parts as a strong draft, not proven.

## 1. Flow

1. Tray item, global shortcut (Ctrl+Alt+R, off by default) or `--capture` starts the **area picker**.
2. One borderless transparent window per monitor dims the screen. Drag a box, Enter confirms,
   Esc cancels, right click = whole screen.
3. App converts the box (CSS px) to **desktop physical px**, clamps it, starts **ffmpeg gdigrab**.
4. Two small windows appear: a **red frame** around the area and a **control bar**
   (red pulsing dot, timer, Stop, Cancel). Both are hidden from the recording.
5. Stop writes MP4; GIF/WebM are produced from that MP4 by the app's normal converter.

## 2. Recording engine: ffmpeg gdigrab

- Chosen over a native capture API because the app already ships ffmpeg (downloaded on demand,
  LGPL build from BtbN, **no x264**, so the encoder is `libopenh264`). A fresh app must decide:
  ship ffmpeg, or use Windows.Graphics.Capture / DXGI duplication in Rust (better perf, more work).
  `ddagrab` (GPU, ffmpeg 6+) was considered and not done; gdigrab is fine at 15 fps for UI work.
- Arguments (order matters: input options before `-i`, output options after):
  ```
  -hide_banner -loglevel error -y
  -f gdigrab -framerate 15 -draw_mouse 1
  -offset_x X -offset_y Y -video_size WxH -i desktop
  -t <max_secs> -fs 2147483648
  -an -c:v libopenh264 -b:v <k>k -pix_fmt yuv420p -f mp4 -movflags +faststart  out.mp4.part
  ```
  - `-offset_x/-offset_y` may be **negative** (monitor left of / above the primary).
  - `yuv420p` needs **even** width and height: round down (`even_down`).
  - Bitrate for readable screen text: `w*h*fps*0.15` bit/s, clamped to 1..12 Mbit/s.
  - `-t` and `-fs` make ffmpeg end the file cleanly on its own (time limit 1-30 min, size 2 GB).
  - No audio. Cursor drawing is a setting (`-draw_mouse`).
- **DPI trap:** ffmpeg.exe is not DPI-aware, so gdigrab reads scaled coordinates on a 125/150 %
  display. Fix: spawn it with env `__COMPAT_LAYER=HighDpiAware`. The Tessera process itself and
  the CLI must also be DPI-aware (`SetProcessDPIAware`) before reading monitor sizes.
- **Stop = write `q` to ffmpeg's stdin**, then wait up to 3 s. Never kill it normally: a killed
  MP4 has no `moov` index and is unplayable (`+faststart` moves it at the end, so a kill loses
  everything). If it must be killed, delete the file and report it. Do **not** pass `-nostdin`.
- Write to `name.mp4.part`, rename to `.mp4` only after a clean exit with non-zero size. A crash
  never leaves a half file with a real name. File name: `capture-2026-11-08-142530.mp4`.
- Cancel = kill process tree, delete `.part`.
- Stderr: a thread reads it and keeps the **last 4 lines** to put in the error message.
- **Job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`**: every ffmpeg child is assigned to
  one job, so if the app crashes or is killed Windows ends ffmpeg too. Otherwise an orphan keeps
  grabbing the screen and filling the disk. Also implement `Drop` for the recording handle.
- **Guards:** refuse to start under 1 GB free (`GetDiskFreeSpaceExW` on the target dir); a watcher
  thread polls every 400 ms and stops the recording when ffmpeg has ended by itself, the file
  reached 2 GB, or free space fell under 200 MB (checked once per second). The user gets a
  different message for each reason ("stopped: limit", "stopped: disk full").
- Minimum recorded side 64 px. Default output folder `Videos\Tessera`.
- App quit during a recording: finish it properly (send `q`) so the file stays playable.

## 3. Coordinates (the part that breaks)

Pure functions in `capture.rs`, all unit tested:

- `to_physical(origin, scale, sel)`: picker box in the window's CSS px, plus the window's
  top-left on the virtual desktop (physical px) and physical-px-per-CSS-px, gives a desktop
  `Rect`. Negative width/height (drag up/left) are normalized.
- `effective_scale(reported, monitor_w, inner_css_w)`: a webview that has not caught up with a
  monitor DPI change reports a stale scale. The picker page sends `innerWidth`; if
  `monitor_w / innerWidth` disagrees with the reported scale, trust the page. Cheap and it fixed
  a real class of off-by-125 % bugs on paper; verify on a mixed-DPI setup.
- `fit_rect(r, bounds)`: clip to the screen, even sides, min size, `None` if nothing usable.
- `parse_region("x,y,w,h")` for the CLI (`tessera capture --region ...`).
- `screens()`: primary screen rect and virtual-desktop rect via `GetSystemMetrics`.
- Picker window per monitor: label `capture-sel-<index>`; the JS reads its index from the window
  label and reports `{monitor, x, y, w, h, innerW}` to the backend command `capture_pick`.

## 4. Windows that must not be recorded

Both overlay windows call `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`
(Windows 10 2004+). The bar and frame then never appear in the video even when they overlap the
recorded area (whole-screen recording). **gdigrab honours this**; verify once on the target OS.
Still, the design also keeps them geometrically outside the area, as a second safety:

- **Red frame**: a window slightly larger than the area (`FRAME_GAP` 3 px gap + `FRAME_W` 2 px
  frame), solid red background, with the inside **cut out of the window shape**
  (`CreateRectRgn` outer minus inner via `CombineRgn(RGN_DIFF)`, `SetWindowRgn`). The cut-out
  makes it a click-through ring that can never cover the picture. Also
  `set_ignore_cursor_events(true)`.
- **Control bar**: 300x48 CSS px, placed outside the frame: below the area, else above, right,
  left (`place_bar`); falls back to bottom-centre inside the area (`place_bar_inside`) for
  whole-screen recordings, where the capture exclusion makes it invisible in the video.
- Window flags for all overlays: `decorations(false)`, `shadow(false)`, `transparent(true)`
  (bar and picker), `skip_taskbar(true)`, `always_on_top(true)`, `focused(false)` for bar/frame
  so a click on Record never steals focus. A Win32 subclass sets `WS_EX_NOACTIVATE |
  WS_EX_TOOLWINDOW` and answers `WM_MOUSEACTIVATE` with `MA_NOACTIVATE` (the bar is clickable
  without becoming the active window). Position everything with one `SetWindowPos(HWND_TOPMOST,
  x, y, w, h, SWP_SHOWWINDOW [| SWP_NOACTIVATE])` call in physical px; letting the toolkit place
  windows on mixed-DPI setups was unreliable.
- Windows are created `visible(false)`, then placed, then shown, to avoid a flash at the wrong place.
- Shared WebView2 data dir across extra windows (`data_directory(.../webview)`) so each
  overlay does not spin up a new profile.

## 5. Design (what looked good)

Everything lives in one small stylesheet (`capture.css`), dark, self-contained, no framework.

- Font: `"Segoe UI Variable Text","Segoe UI",system-ui`; CJK pages switch to Yu Gothic UI /
  Microsoft YaHei UI / Malgun Gothic.
- Tokens: `--red:#e5322d` (stop button hover `#c92a26`), bar `rgba(24,24,28,.97)` with a
  `1px solid rgba(255,255,255,.16)` border and 12 px radius, text `#f2f2f0`, timer `#c9c9cf`
  with `font-variant-numeric: tabular-nums`, buttons `rgba(255,255,255,.1)` radius 8,
  hover `.18`, focus ring `2px solid #fff`.
- **Picker dimming trick:** the screen is dimmed with `rgba(10,10,12,.38)` on `body`; the chosen
  box is a transparent div with `box-shadow: 0 0 0 100vmax rgba(10,10,12,.38)` so the dim is
  "cut out" around the selection; once a box exists the body background goes transparent so the
  dim is not doubled. Box edge: `1px solid #fff` plus `outline: 1px solid rgba(0,0,0,.55)` so it
  reads on both light and dark content. Cursor `crosshair`.
- Hint pill, top centre: `rgba(20,20,24,.92)`, radius 10, 14 px, `pointer-events:none`.
  Text changes from "drag an area" to "Enter to record, Esc to cancel".
- Pulsing record dot: 10 px red, `@keyframes pulse {50% {opacity:.35}}` 1.2 s; disabled under
  `prefers-reduced-motion`.
- Timer: JS paints every 500 ms from a base plus `performance.now()`; it re-syncs from the
  backend (`capture_status`, seconds recorded) every 5 s so it cannot drift. `mm:ss`, `h:mm:ss`
  after an hour. The bar has `role="region"` + aria-label, the timer `role="timer"`.
- Keyboard: Esc cancels, Enter confirms, Stop/Cancel are real `<button>`s with visible focus.
- 12 UI languages came from the host app's i18n tables (not needed in a new app).

## 6. Output formats

Record **MP4 only** (H.264, cheap, seekable). GIF and WebM are made *after* stopping by running
the saved MP4 through the host app's converter queue (`ffmpeg` palette-based GIF; VP9 for WebM)
with output next to the recording and auto-rename on conflict; the MP4 is kept. A new app can
do the same with ffmpeg:
`ffmpeg -i in.mp4 -vf "fps=12,scale=iw:-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse" out.gif`
(Tessera's own GIF step uses the same `split / palettegen / paletteuse` filter graph).

## 7. Entry points and plumbing

- `tauri-plugin-global-shortcut` v2; register/unregister in one function; a registration failure
  (another program owns the key) is shown as a notification, not swallowed. The shortcut
  toggles: starts the picker, or stops a running recording. Off by default (a global hotkey
  surprises people). The capability file lists the `capture-*` windows so their JS can `invoke`.
- State: one `Mutex<Inner { selecting, rec: Option<Active> }>`; "a picker or recording is already
  open" answers with a notification instead of opening a second one.
- Tray menu item flips between "Record screen" and "Stop recording".
- CLI without a window: `tessera capture --region x,y,w,h --seconds N` (needs
  `make_dpi_aware()` first; used for the real end-to-end test).
- Windows crate (0.62) features used: `Win32_System_JobObjects`, `Win32_Graphics_Gdi`
  (regions), `Win32_UI_WindowsAndMessaging`, `Win32_UI_Shell` (subclass), `Win32_Storage_FileSystem`
  (disk space), DPI awareness is `SetProcessDPIAware()` (in `Win32_UI_WindowsAndMessaging`).

## 8. Settings that existed

`dir` (default `Videos\Tessera`), `fps` (10/15/30; anything else normalized), `cursor` (bool),
`max_minutes` (1-30), `format` (mp4/gif/webm), `hotkey` (bool).

## 9. Known gaps / what I would do differently in a standalone app

- Verify by eye: picker on each monitor, DPI 100/125/150/200 %, frame ring, bar excluded from
  capture, negative-offset monitors. A scripted ffmpeg `-vf` crop-edge check on the first frame
  (is the red frame in the picture?) would automate most of it.
- No audio (system or mic). WASAPI loopback is the next obvious feature.
- gdigrab cannot capture some protected / hardware-overlay content (black rectangles for DRM
  video, some games). `ddagrab` or Windows.Graphics.Capture fixes that and is cheaper on CPU.
- Pause/resume does not exist (would need segment concat).
- No countdown before start (3-2-1) and no "record a window" mode (`gdigrab -i title=...`).
- If you ship ffmpeg: pin the exact build and SHA-256, download to a temp file, verify, then
  move. Tessera does this with an own-release mirror first, upstream second.
- Disk guard thresholds (1 GB start, 200 MB stop, 2 GB file) were chosen by feel.
