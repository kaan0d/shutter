//! The windows and state around a capture: one area picker per screen, then (for video) a small
//! control bar and a red frame while ffmpeg records. Positions and sizes are pure functions in
//! `capture.rs`; this file only opens windows and moves them.
//!
//! The bar and the frame are also excluded from screen capture by Windows, so even when they
//! have to sit over the recorded area (a whole-screen recording) they never reach the video.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, HGDIOBJ, RGN_DIFF, SetWindowRgn,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, WDA_EXCLUDEFROMCAPTURE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use crate::capture::{self, Rect, Recording, Settings};

const SEL_PREFIX: &str = "capture-sel-";
const MAIN: &str = "main";
const BAR: &str = "capture-bar";
const FRAME: &str = "capture-frame";
/// Control bar size in CSS pixels.
const BAR_SIZE: (f64, f64) = (300.0, 48.0);
/// Below this much free space a running recording is stopped (bytes).
const STOP_FREE: u64 = 200 << 20;
/// Time the compositor needs to drop the picker before a screenshot is taken.
const PICKER_GONE: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Shot,
    Video,
}

struct Active {
    rec: Recording,
}

#[derive(Default)]
struct Inner {
    selecting: Option<Mode>,
    rec: Option<Active>,
    /// The capture was started from the main window: bring it back when the capture is over.
    reopen: bool,
    /// Seconds to wait after the area is picked.
    delay: u64,
}

/// How a capture was asked for; the shortcuts and the tray use the default.
#[derive(Default, Clone, Copy)]
pub struct Opts {
    pub reopen: bool,
    pub delay: u64,
}

/// Picker and recording state, shared by the tray, the shortcuts, the windows and the watcher.
#[derive(Default)]
pub struct CaptureState {
    inner: Mutex<Inner>,
}

impl CaptureState {
    pub fn is_recording(&self) -> bool {
        self.inner.lock().unwrap().rec.is_some()
    }
}

#[derive(Serialize)]
pub struct Status {
    secs: u64,
}

fn state(app: &AppHandle) -> tauri::State<'_, CaptureState> {
    app.state::<CaptureState>()
}

fn settings(app: &AppHandle) -> Settings {
    app.state::<Mutex<Settings>>().lock().unwrap().clone()
}

/// What the toast page shows. The page asks for it with `toast_data` when it has loaded.
#[derive(Clone, Serialize)]
pub struct ToastData {
    kind: &'static str,
    title: String,
    body: String,
    path: Option<String>,
    video: bool,
    ms: u64,
}

const TOAST_PREFIX: &str = "capture-toast-";
const TOAST_SIZE: (f64, f64) = (380.0, 104.0);
const TOAST_MARGIN: f64 = 12.0;
static TOAST: Mutex<Option<(u64, ToastData)>> = Mutex::new(None);

fn close_toasts(app: &AppHandle) {
    for (label, w) in app.webview_windows() {
        if label.starts_with(TOAST_PREFIX) {
            let _ = w.destroy();
        }
    }
}

/// Our own notification: a small card at the bottom right of the main screen. It never takes
/// the focus, is kept out of screenshots, and goes away by itself (or on a click).
fn toast(app: &AppHandle, kind: &'static str, title: &str, body: &str, path: Option<&std::path::Path>) {
    let ms = if kind == "err" { 9000 } else { 5500 };
    let data = ToastData {
        kind,
        title: title.into(),
        body: body.into(),
        video: path.is_some_and(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"))),
        path: path.map(|p| p.to_string_lossy().into_owned()),
        ms,
    };
    let id = {
        let mut g = TOAST.lock().unwrap();
        let id = g.as_ref().map_or(0, |t| t.0) + 1;
        *g = Some((id, data));
        id
    };
    let app = app.clone();
    // windows are built off the event loop thread (building from it can deadlock)
    std::thread::spawn(move || {
        close_toasts(&app);
        let Ok(w) = overlay_window(&app, &format!("{TOAST_PREFIX}{id}"), "toast.html") else { return };
        if TOAST.lock().unwrap().as_ref().is_none_or(|t| t.0 != id) {
            let _ = w.destroy(); // a newer toast was asked for while this window was being built
            return;
        }
        overlay(&w);
        if let Some(m) = app.primary_monitor().ok().flatten() {
            let k = m.scale_factor();
            let wa = m.work_area();
            let (tw, th) = ((TOAST_SIZE.0 * k).round() as u32, (TOAST_SIZE.1 * k).round() as u32);
            let g = (TOAST_MARGIN * k).round() as i32;
            let r = Rect {
                x: wa.position.x + wa.size.width as i32 - tw as i32 - g,
                y: wa.position.y + wa.size.height as i32 - th as i32 - g,
                w: tw,
                h: th,
            };
            place(&w, r, false);
        }
        std::thread::sleep(Duration::from_millis(ms));
        if TOAST.lock().unwrap().as_ref().is_some_and(|t| t.0 == id) {
            let _ = w.destroy();
        }
    });
}

pub fn notify(app: &AppHandle, title: &str, body: &str) {
    toast(app, "info", title, body, None);
}

fn fail(app: &AppHandle, msg: &str) {
    eprintln!("shutter: {msg}");
    toast(app, "err", "Hata", msg, None);
}

/// An error the page could not show itself (a file that is gone, a folder that will not open).
pub fn warn(app: &AppHandle, title: &str, body: &str) {
    toast(app, "err", title, body, None);
}

#[tauri::command]
pub fn report_error(app: AppHandle, msg: String) {
    warn(&app, "Hata", &msg);
}

#[tauri::command]
pub fn toast_data() -> Option<ToastData> {
    TOAST.lock().unwrap().as_ref().map(|t| t.1.clone())
}

#[tauri::command]
pub fn toast_close(app: AppHandle) {
    close_toasts(&app);
}

fn hwnd(w: &WebviewWindow) -> Option<HWND> {
    w.hwnd().ok().map(|h| HWND(h.0))
}

/// Puts `w` at `r` (desktop pixels) in one call, topmost; `activate` lets it take the focus.
fn place(w: &WebviewWindow, r: Rect, activate: bool) {
    if let Some(h) = hwnd(w) {
        let flags = if activate { SWP_SHOWWINDOW } else { SWP_SHOWWINDOW | SWP_NOACTIVATE };
        // SAFETY: plain window positioning on a window this process owns.
        unsafe {
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.x, r.y, r.w as i32, r.h as i32, flags);
        }
    }
}

/// Keeps the window out of screenshots and recordings, and a click on it from taking the focus.
fn overlay(w: &WebviewWindow) {
    if let Some(h) = hwnd(w) {
        // SAFETY: plain calls on a window this process owns; failing only leaves it capturable.
        unsafe {
            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize);
        }
    }
}

/// Cuts `hole` (relative to the window) out of the window's shape.
fn punch(w: &WebviewWindow, size: (u32, u32), hole: Rect) {
    if let Some(h) = hwnd(w) {
        // SAFETY: the regions are ours until SetWindowRgn takes the combined one; the two
        // helpers are deleted here.
        unsafe {
            let outer = CreateRectRgn(0, 0, size.0 as i32, size.1 as i32);
            let inner = CreateRectRgn(hole.x, hole.y, hole.right(), hole.bottom());
            let ring = CreateRectRgn(0, 0, 0, 0);
            CombineRgn(Some(ring), Some(outer), Some(inner), RGN_DIFF);
            let _ = DeleteObject(HGDIOBJ(outer.0));
            let _ = DeleteObject(HGDIOBJ(inner.0));
            SetWindowRgn(h, Some(ring), true);
        }
    }
}

fn monitor_rect(m: &tauri::Monitor) -> Rect {
    Rect { x: m.position().x, y: m.position().y, w: m.size().width, h: m.size().height }
}

fn overlay_window(app: &AppHandle, label: &str, page: &str) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
        .title(capture::APP_NAME)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible(false)
        .data_directory(capture::data_dir().join("webview"))
        .build()
}

/// Starts the area picker (tray, shortcut). A picker or recording already open, or no ffmpeg,
/// answers with a notification instead.
pub fn begin(app: &AppHandle, mode: Mode, opts: Opts) {
    if !capture::ffmpeg_exe().is_file() {
        return fail(app, "ffmpeg yok: scripts\\get-ffmpeg.ps1 çalıştır");
    }
    {
        let st = state(app);
        let mut g = st.inner.lock().unwrap();
        if g.selecting.is_some() || g.rec.is_some() {
            drop(g);
            return notify(app, "shutter", "Bir seçim veya kayıt zaten açık");
        }
        g.selecting = Some(mode);
        g.reopen = opts.reopen;
        g.delay = opts.delay.min(30);
    }
    if opts.reopen {
        if let Some(w) = app.get_webview_window(MAIN) {
            let _ = w.hide();
        }
    }
    let app = app.clone();
    // windows are built off the event loop thread (building from it can deadlock)
    std::thread::spawn(move || {
        if let Err(e) = open_pickers(&app) {
            abort_select(&app);
            fail(&app, &e.to_string());
        }
    });
}

/// One hidden picker window per screen stays alive between captures, so showing it is instant:
/// the page is already loaded and painted. Rebuilt when the number of screens changed.
pub fn ensure_pickers(app: &AppHandle) -> tauri::Result<()> {
    let n = app.available_monitors()?.len();
    let have = app.webview_windows().keys().filter(|l| l.starts_with(SEL_PREFIX)).count();
    if have == n {
        return Ok(());
    }
    for (label, w) in app.webview_windows() {
        if label.starts_with(SEL_PREFIX) {
            let _ = w.destroy();
        }
    }
    for i in 0..n {
        let w = overlay_window(app, &format!("{SEL_PREFIX}{i}"), "capture.html")?;
        no_transitions(&w);
    }
    Ok(())
}

/// Windows fades a window in when it is shown; the dimmed screen must just be there.
fn no_transitions(w: &WebviewWindow) {
    use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
    if let Some(h) = hwnd(w) {
        let off: i32 = 1;
        // SAFETY: `off` outlives the call; failing only leaves the fade on.
        unsafe {
            let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &off as *const _ as *const _, 4);
        }
    }
}

fn open_pickers(app: &AppHandle) -> tauri::Result<()> {
    ensure_pickers(app)?;
    let monitors = app.available_monitors()?;
    let cursor = app.cursor_position().ok();
    let mut focus = None;
    // every screen first, so they all dim at the same moment; the focus comes after
    for (i, m) in monitors.iter().enumerate() {
        let Some(w) = app.get_webview_window(&format!("{SEL_PREFIX}{i}")) else { continue };
        let r = monitor_rect(m);
        place(&w, r, true);
        let under_cursor = match cursor {
            Some(c) => {
                (c.x as i32) >= r.x && (c.x as i32) < r.right() && (c.y as i32) >= r.y && (c.y as i32) < r.bottom()
            }
            None => i == 0,
        };
        if under_cursor {
            focus = Some(w);
        }
    }
    // Esc cancels even when the page has no keyboard focus yet (a shown window gets the
    // window focus but not always its page's)
    if let Err(e) = app.global_shortcut().register("Escape") {
        eprintln!("shutter: Escape: {e}");
    }
    if let Some(w) = focus {
        let _ = w.set_focus();
        let wv: &tauri::Webview = w.as_ref();
        let _ = wv.set_focus();
    }
    Ok(())
}

/// Closes the pickers and builds fresh hidden ones for the next capture. (A hidden transparent
/// window left a ghost of its hint on screen, so they are replaced, not hidden.)
fn close_pickers(app: &AppHandle) {
    for (label, w) in app.webview_windows() {
        if label.starts_with(SEL_PREFIX) {
            let _ = w.destroy();
        }
    }
    let _ = app.global_shortcut().unregister("Escape");
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400)); // let the old windows go first
        if let Err(e) = ensure_pickers(&app) {
            eprintln!("shutter: pickers: {e}");
        }
    });
}

/// Esc or a closed picker: back to idle.
pub fn abort_select(app: &AppHandle) {
    close_pickers(app);
    state(app).inner.lock().unwrap().selecting = None;
    reopen(app);
}

/// Shows the main window again when the capture came from it.
fn reopen(app: &AppHandle) {
    let again = std::mem::take(&mut state(app).inner.lock().unwrap().reopen);
    if again {
        show_main(app);
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[tauri::command]
pub fn capture_abort_select(app: AppHandle) {
    abort_select(&app);
}

/// The picker reports a box in its CSS pixels; `inner_w` is the page's width, which exposes a
/// webview whose scale has not caught up with the screen.
#[tauri::command]
pub fn capture_pick(
    monitor: usize,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    inner_w: f64,
    app: AppHandle,
) -> Result<(), String> {
    let monitors = app.available_monitors().map_err(|e| e.to_string())?;
    let m = monitors.get(monitor).ok_or("ekran bulunamadı")?;
    let bounds = monitor_rect(m);
    let reported = m.scale_factor();
    let scale = capture::effective_scale(reported, bounds.w, inner_w);
    let rect = capture::to_physical((bounds.x, bounds.y), scale, (x, y, w, h));
    let rect = capture::fit_rect(rect, bounds).ok_or("alan çok küçük")?;
    let mode = state(&app).inner.lock().unwrap().selecting.ok_or("seçim açık değil")?;
    close_pickers(&app);
    std::thread::spawn(move || match mode {
        Mode::Shot => take_shot(&app, rect),
        Mode::Video => start_recording(&app, rect, bounds, scale),
    });
    Ok(())
}

fn take_shot(app: &AppHandle, rect: Rect) {
    let s = settings(app);
    std::thread::sleep(PICKER_GONE + Duration::from_secs(delay(app)));
    let (dir, ext) = (s.shot_dir(), s.shot_ext());
    let out = dir.join(format!("{}.{ext}", capture::unique_stem(&dir, &s.shot_name, ext)));
    let res = capture::shot(&capture::ffmpeg_exe(), rect, s.cursor, s.jpg(), &out);
    state(app).inner.lock().unwrap().selecting = None;
    reopen(app);
    match res {
        Ok(()) => {
            let copied = s.copy_shot.then(|| copy_to_clipboard(&out).is_ok());
            if s.notify {
                let name = out.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let note = match copied {
                    Some(true) => " (panoya da kopyalandı)",
                    Some(false) => " (panoya kopyalanamadı)",
                    None => "",
                };
                toast(app, "ok", "Ekran görüntüsü kaydedildi", &format!("{name}{note}"), Some(&out));
            }
        }
        Err(e) => fail(app, &e),
    }
}

fn copy_to_clipboard(png: &std::path::Path) -> Result<(), String> {
    let img = image::open(png).map_err(|e| e.to_string())?.to_rgba8();
    let (width, height) = (img.width() as usize, img.height() as usize);
    arboard::Clipboard::new()
        .and_then(|mut c| {
            c.set_image(arboard::ImageData { width, height, bytes: img.into_raw().into() })
        })
        .map_err(|e| e.to_string())
}

fn delay(app: &AppHandle) -> u64 {
    state(app).inner.lock().unwrap().delay
}

fn start_recording(app: &AppHandle, rect: Rect, bounds: Rect, scale: f64) {
    let s = settings(app);
    std::thread::sleep(Duration::from_secs(delay(app)));
    let dir = s.video_dir();
    let rec = match capture::start(&capture::ffmpeg_exe(), rect, &s, &dir, &capture::unique_stem(&dir, &s.video_name, "mp4")) {
        Ok(r) => r,
        Err(e) => {
            state(app).inner.lock().unwrap().selecting = None;
            reopen(app);
            return fail(app, &e);
        }
    };
    {
        let st = state(app);
        let mut g = st.inner.lock().unwrap();
        g.selecting = None;
        g.rec = Some(Active { rec });
    }
    // indicator first: nothing records without it
    if let Err(e) = show_indicators(app, rect, bounds, scale) {
        cancel(app);
        return fail(app, &e.to_string());
    }
    crate::refresh_tray(app);
    watch(app.clone(), dir);
}

fn show_indicators(app: &AppHandle, rect: Rect, bounds: Rect, scale: f64) -> tauri::Result<()> {
    let (outer, hole) = capture::frame_window(rect);
    let frame = overlay_window(app, FRAME, "capture-frame.html")?;
    overlay(&frame);
    place(&frame, outer, false);
    punch(&frame, (outer.w, outer.h), hole);
    let _ = frame.set_ignore_cursor_events(true);

    let size = ((BAR_SIZE.0 * scale).round() as u32, (BAR_SIZE.1 * scale).round() as u32);
    let (x, y) = capture::place_bar(rect, size, bounds).unwrap_or_else(|| capture::place_bar_inside(rect, size));
    let bar = overlay_window(app, BAR, "capture-bar.html")?;
    overlay(&bar);
    place(&bar, Rect { x, y, w: size.0, h: size.1 }, false);
    Ok(())
}

fn hide_indicators(app: &AppHandle) {
    for label in [BAR, FRAME] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.destroy();
        }
    }
}

#[derive(Clone, Copy)]
enum Why {
    Limit,
    Disk,
}

/// Ends the recording when ffmpeg stops by itself (time or size limit) or the disk runs low.
fn watch(app: AppHandle, dir: PathBuf) {
    std::thread::spawn(move || {
        let mut last_disk = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(400));
            let why = {
                let st = state(&app);
                let mut g = st.inner.lock().unwrap();
                let Some(a) = g.rec.as_mut() else { return };
                if a.rec.has_ended() || a.rec.size() >= capture::MAX_BYTES {
                    Some(Why::Limit)
                } else if last_disk.elapsed() >= Duration::from_secs(1) {
                    last_disk = Instant::now();
                    capture::free_bytes(&dir).is_some_and(|f| f < STOP_FREE).then_some(Why::Disk)
                } else {
                    None
                }
            };
            if let Some(w) = why {
                finish(&app, Some(w));
                return;
            }
        }
    });
}

fn take(app: &AppHandle) -> Option<Active> {
    let a = state(app).inner.lock().unwrap().rec.take();
    if a.is_some() {
        hide_indicators(app);
        crate::refresh_tray(app);
    }
    a
}

/// Stops, saves, and tells the user. `why` is set when a limit ended it, not the user.
fn finish(app: &AppHandle, why: Option<Why>) {
    let Some(a) = take(app) else { return };
    reopen(app);
    match a.rec.stop() {
        Ok(path) => {
            let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let body = match why {
                None => name,
                Some(Why::Limit) => format!("{name} (süre veya boyut sınırı doldu)"),
                Some(Why::Disk) => format!("{name} (disk doluyordu, durduruldu)"),
            };
            if why.is_some() || settings(app).notify {
                toast(app, "ok", "Video kaydedildi", &body, Some(&path));
            }
        }
        Err(e) => fail(app, &e),
    }
}

/// Stop button, tray item, shortcut.
pub fn stop(app: &AppHandle) {
    let app = app.clone();
    // stopping waits for ffmpeg: not on the event loop thread
    std::thread::spawn(move || finish(&app, None));
}

fn cancel(app: &AppHandle) {
    if let Some(a) = take(app) {
        a.rec.cancel();
    }
}

/// Shortcut: starts the picker, or stops a running recording.
pub fn toggle_video(app: &AppHandle) {
    if state(app).is_recording() {
        stop(app);
    } else {
        begin(app, Mode::Video, Opts::default());
    }
}

/// App exit: a running recording is finished properly (its file stays playable).
pub fn shutdown(app: &AppHandle) {
    finish(app, None);
}

pub fn open_video_dir(app: &AppHandle) {
    let dir = settings(app).video_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}

#[tauri::command]
pub fn capture_stop(app: AppHandle) {
    stop(&app);
}

#[tauri::command]
pub fn capture_cancel(app: AppHandle) {
    std::thread::spawn(move || cancel(&app));
}

/// Seconds recorded so far (the control bar's timer); None when nothing records.
#[tauri::command]
pub fn capture_status(app: AppHandle) -> Option<Status> {
    state(&app).inner.lock().unwrap().rec.as_ref().map(|a| Status { secs: a.rec.elapsed().as_secs() })
}

#[derive(Serialize)]
pub struct Item {
    name: String,
    path: String,
    video: bool,
    /// Seconds since the file was last written.
    age: u64,
    bytes: u64,
}

/// The newest captures of both folders, newest first.
#[tauri::command]
pub fn recent(app: AppHandle) -> Result<Vec<Item>, String> {
    let s = settings(&app);
    let mut items: Vec<(std::time::SystemTime, Item)> = Vec::new();
    for (dir, video) in [(s.video_dir(), true), (s.shot_dir(), false)] {
        let exts: &[&str] = if video { &["mp4"] } else { &["png", "jpg"] };
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("klasör okunamadı: {} ({e})", dir.display())),
        };
        for e in rd.flatten() {
            let p = e.path();
            if !p.extension().is_some_and(|x| exts.iter().any(|y| x == *y)) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            let t = m.modified().unwrap_or(std::time::UNIX_EPOCH);
            items.push((
                t,
                Item {
                    name: e.file_name().to_string_lossy().into_owned(),
                    path: p.to_string_lossy().into_owned(),
                    video,
                    age: t.elapsed().map_or(0, |d| d.as_secs()),
                    bytes: m.len(),
                },
            ));
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(items.into_iter().take(20).map(|(_, i)| i).collect())
}

/// Only files inside the capture folders may be opened from the page.
fn own_file(app: &AppHandle, path: &str) -> Result<PathBuf, String> {
    let s = settings(app);
    let p = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    for d in [s.video_dir(), s.shot_dir()] {
        if p.is_file() && std::fs::canonicalize(d).is_ok_and(|d| p != d && p.starts_with(d)) {
            return Ok(p);
        }
    }
    Err("dosya shutter klasöründe değil".into())
}

#[tauri::command]
pub fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    let p = own_file(&app, &path)?;
    // explorer opens the file with its default program; no shell sees the name (cmd would
    // run the part after an `&`)
    std::process::Command::new("explorer")
        .arg(p)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal(app: AppHandle, path: String) -> Result<(), String> {
    let p = own_file(&app, &path)?;
    std::process::Command::new("explorer")
        .arg(format!("/select,{}", p.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The main window's "Yeni" button. `video` picks the mode, `delay` is in seconds.
#[tauri::command]
pub fn new_capture(app: AppHandle, video: bool, delay: u64) {
    let mode = if video { Mode::Video } else { Mode::Shot };
    begin(&app, mode, Opts { reopen: true, delay });
}

/// "Klasörü aç" in the main window: the folder of the selected kind.
#[tauri::command]
pub fn open_dir(app: AppHandle, video: bool) {
    let s = settings(&app);
    let dir = if video { s.video_dir() } else { s.shot_dir() };
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
}

#[derive(Serialize)]
pub struct Full {
    settings: Settings,
    shot_default: String,
    video_default: String,
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> Full {
    Full {
        settings: settings(&app),
        shot_default: capture::default_shot_dir().to_string_lossy().into_owned(),
        video_default: capture::default_video_dir().to_string_lossy().into_owned(),
    }
}

/// Saves the settings and re-registers the shortcuts. Returns what could not be applied.
#[tauri::command]
pub fn save_settings(app: AppHandle, settings: Settings) -> Result<Vec<String>, String> {
    let s = settings.normalized();
    if !s.shot_key.is_empty() && s.shot_key.eq_ignore_ascii_case(&s.video_key) {
        return Err("iki kısayol aynı olamaz".into());
    }
    for d in [s.shot_dir(), s.video_dir()] {
        if bad_dir(&d) {
            return Err(format!("bu klasör seçilemez: {}", d.display()));
        }
    }
    s.save()?;
    *app.state::<Mutex<Settings>>().lock().unwrap() = s;
    allow_dirs(&app);
    Ok(crate::apply_hotkeys(&app))
}

/// A drive root or a system folder: the page may delete inside the capture folders, so these never qualify.
fn bad_dir(d: &std::path::Path) -> bool {
    d.parent().is_none()
        || ["WINDIR", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"]
            .iter()
            .filter_map(std::env::var_os)
            .any(|v| d.starts_with(v))
}

/// Shortcuts off while the page records a new key (the old one would start a capture), back on after.
#[tauri::command]
pub fn set_hotkeys(app: AppHandle, on: bool) {
    if on {
        crate::apply_hotkeys(&app);
    } else {
        crate::pause_hotkeys(&app);
    }
}

/// The name a template gives right now, for the live preview in the settings.
#[tauri::command]
pub fn preview_name(template: String, ext: String) -> String {
    format!("{}.{ext}", capture::render_name(&template, &capture::now(), 1))
}

#[tauri::command(async)]
pub async fn pick_dir(app: AppHandle, start: String) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file();
    if !start.is_empty() {
        d = d.set_directory(start);
    }
    d.blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned())
}

/// Moves a capture to the recycle bin.
#[tauri::command(async)]
pub fn delete_path(app: AppHandle, path: String) -> Result<(), String> {
    let p = own_file(&app, &path)?;
    trash::delete(p).map_err(|e| e.to_string())
}

/// The page may show files from the capture folders (thumbnails); nothing else.
pub fn allow_dirs(app: &AppHandle) {
    let s = settings(app);
    for d in [s.shot_dir(), s.video_dir()] {
        let _ = std::fs::create_dir_all(&d);
        let _ = app.asset_protocol_scope().allow_directory(&d, true);
    }
}
