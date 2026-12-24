//! The windows and state around a capture: one area picker per screen, then (for video) a small
//! control bar and a red frame while ffmpeg records. Positions and sizes are pure functions in
//! `capture.rs`; this file only opens windows and moves them.
//!
//! The bar is excluded from screen capture by Windows only while it is over the recorded area
//! (a whole-screen recording): remote desktop programs do not show an excluded window either.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_HIDE, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WINDOW_EX_STYLE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use crate::capture::{self, Rect, Recording, Settings};
use crate::i18n::{t, tx};
use crate::scroll::Pointer;
use crate::{library, scroll, win};

const SEL_PREFIX: &str = "capture-sel-";
pub const MAIN: &str = "main";
const BAR: &str = "capture-bar";
const FRAME: &str = "capture-frame";
const CAM: &str = "capture-cam";
const CLICK: &str = "capture-click";
/// Webcam window and click ring in CSS pixels.
const CAM_SIZE: (f64, f64) = (240.0, 180.0);
const CLICK_SIZE: f64 = 64.0;
/// Control bar size in CSS pixels.
const BAR_SIZE: (f64, f64) = (560.0, 48.0);
/// Below this much free space a running recording is stopped (bytes).
const STOP_FREE: u64 = 200 << 20;
/// Time until our own window is gone and what was under it has drawn itself.
const PICKER_GONE: Duration = Duration::from_millis(250);
/// Time a picked window needs to draw itself as the active one.
const ACTIVE: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Shot,
    Video,
}

struct Active {
    rec: Recording,
    settings: Settings,
}

#[derive(Default)]
struct Inner {
    selecting: Option<Mode>,
    rec: Option<Active>,
    /// The capture was started from the main window: bring it back when the capture is over.
    reopen: bool,
    /// What the open picker offers; the pages ask for it when they are shown.
    kind: String,
    windows: Vec<win::Window>,
    /// The area of the last screenshot, for `AGAIN`.
    last: Option<Rect>,
    /// The desktop when the key was pressed, with the setting `freeze`.
    frozen: Option<Arc<Frozen>>,
}

struct Frozen {
    all: Rect,
    px: Vec<u8>,
}

/// Where the pixels of a capture come from.
enum From {
    /// The screen, after the time it needs. `picked`: the pointer still has the cross of the picker.
    Screen { ready: Duration, picked: bool },
    /// The area cut out of the frozen screen.
    Frozen(Vec<u8>),
}

/// Takes the area of the last screenshot once more; without one the picker opens.
pub const AGAIN: &str = "again";

/// How a capture was asked for; the shortcuts and the tray use the default.
#[derive(Default, Clone, Copy)]
pub struct Opts {
    pub reopen: bool,
    /// One of `capture::KINDS` or `AGAIN`; None is the one from the settings.
    pub kind: Option<&'static str>,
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
    /// The recording ends by itself after this many seconds.
    limit: u64,
    bytes: u64,
    paused: bool,
    mic: bool,
    muted: bool,
    system: bool,
    webcam: bool,
}

fn state(app: &AppHandle) -> tauri::State<'_, CaptureState> {
    app.state::<CaptureState>()
}

pub fn settings(app: &AppHandle) -> Settings {
    app.state::<Mutex<Settings>>().lock().unwrap().clone()
}

/// What the toast page shows. It comes with the event "toast", or the page asks with `toast_data`.
#[derive(Clone, Serialize)]
pub struct ToastData {
    kind: &'static str,
    title: String,
    body: String,
    path: Option<String>,
    video: bool,
    /// The panel offers a link, or fetches it by itself.
    link: bool,
    auto: bool,
    /// The file is written; until then the page waits for the event "saved".
    saved: bool,
    lang: &'static str,
    /// Time on screen; the page counts it and stops while the mouse is over it.
    ms: u64,
}

const TOAST_PREFIX: &str = "capture-toast-";
const TOAST_SIZE: (f64, f64) = (380.0, 92.0);
/// The panel after a capture: a preview and the actions.
const PANEL_SIZE: (f64, f64) = (380.0, 300.0);
/// A toast whose page never answered is removed after this.
const TOAST_MAX: Duration = Duration::from_secs(120);
const TOAST_MARGIN: f64 = 12.0;
static TOAST: Mutex<Option<(u64, ToastData)>> = Mutex::new(None);
/// A hidden window with the toast page already loaded, so the next toast shows at once.
static SPARE: Mutex<Option<String>> = Mutex::new(None);

/// True when there was one.
fn close_toasts(app: &AppHandle) -> bool {
    let mut any = false;
    for (label, w) in app.webview_windows() {
        if label.starts_with(TOAST_PREFIX) && !is_spare(&label) {
            hide_now(&w);
            let _ = w.destroy();
            any = true;
        }
    }
    any
}

/// Our own notification: a small card at the bottom right of the main screen. It never takes
/// the focus and goes away by itself (or on a click).
fn toast(app: &AppHandle, kind: &'static str, title: &str, body: &str, path: Option<&Path>) {
    toast_with(app, kind, title, body, path, true);
}

/// The file of the panel on screen is written now.
fn toast_saved(app: &AppHandle, path: &Path) {
    let mut g = TOAST.lock().unwrap();
    if let Some((_, d)) = g.as_mut()
        && d.path.as_deref() == Some(&*path.to_string_lossy())
    {
        d.saved = true;
    }
    let _ = app.emit("saved", path);
}

fn is_spare(label: &str) -> bool {
    SPARE.lock().unwrap().as_deref() == Some(label)
}

/// Loads the toast page into a hidden window, if none is waiting.
pub fn ensure_toast(app: &AppHandle) -> tauri::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    static BUILDING: Mutex<()> = Mutex::new(());
    let _one = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    if SPARE.lock().unwrap().is_some() {
        return Ok(());
    }
    let label = format!("{TOAST_PREFIX}{}", COUNT.fetch_add(1, Ordering::Relaxed));
    *SPARE.lock().unwrap() = Some(label.clone());
    let made = overlay_window(app, &label, "toast.html");
    match made {
        Ok(w) => {
            overlay(&w);
            no_transitions(&w); // there at once, and gone at once when the next capture closes it
            Ok(())
        }
        Err(e) => {
            *SPARE.lock().unwrap() = None;
            Err(e)
        }
    }
}

fn toast_with(app: &AppHandle, kind: &'static str, title: &str, body: &str, path: Option<&Path>, saved: bool) {
    let ms = if kind == "err" || path.is_some() { 9000 } else { 5000 };
    let passing = kind == "info"; // shown while something is captured
    let css = if path.is_some() { PANEL_SIZE } else { TOAST_SIZE };
    let data = ToastData {
        kind,
        title: title.into(),
        body: body.into(),
        video: path.is_some_and(library::is_video),
        link: path.is_some_and(|p| settings(app).may_upload(library::is_video(p))),
        auto: path.is_some_and(|p| settings(app).uploads_itself(library::is_video(p))),
        path: path.map(|p| p.to_string_lossy().into_owned()),
        saved,
        lang: crate::i18n::current(),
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
        let label = loop {
            if ensure_toast(&app).is_err() {
                return;
            }
            // another toast may have been faster
            if let Some(l) = SPARE.lock().unwrap().take() {
                break l;
            }
        };
        let Some(w) = app.get_webview_window(&label) else { return };
        if TOAST.lock().unwrap().as_ref().is_none_or(|t| t.0 != id) {
            let _ = w.destroy(); // a newer toast was asked for while this window was being built
            return;
        }
        hide_from_capture(&w, passing);
        // under the lock, so that "saved" comes after it or is already in it
        if let Some((_, d)) = TOAST.lock().unwrap().as_ref() {
            let _ = app.emit_to(w.label(), "toast", d);
        }
        if let Some(m) = app.primary_monitor().ok().flatten() {
            let k = m.scale_factor();
            let wa = m.work_area();
            let (tw, th) = ((css.0 * k).round() as u32, (css.1 * k).round() as u32);
            let g = (TOAST_MARGIN * k).round() as i32;
            let r = Rect {
                x: wa.position.x + wa.size.width as i32 - tw as i32 - g,
                y: wa.position.y + wa.size.height as i32 - th as i32 - g,
                w: tw,
                h: th,
            };
            place(&w, r, false);
        }
        std::thread::sleep(Duration::from_millis(500)); // the next one can wait until this one is drawn
        if let Err(e) = ensure_toast(&app) {
            eprintln!("shutter: toast: {e}");
        }
        std::thread::sleep(TOAST_MAX);
        if TOAST.lock().unwrap().as_ref().is_some_and(|t| t.0 == id) {
            let _ = w.destroy();
        }
    });
}

pub fn notify(app: &AppHandle, title: &str, body: &str) {
    toast(app, "info", title, body, None);
}

pub fn fail(app: &AppHandle, msg: &str) {
    eprintln!("shutter: {msg}");
    toast(app, "err", &t("toast.error"), msg, None);
}

/// An error the page could not show itself (a file that is gone, a folder that will not open).
pub fn warn(app: &AppHandle, title: &str, body: &str) {
    toast(app, "err", title, body, None);
}

#[tauri::command]
pub fn report_error(app: AppHandle, msg: String) {
    warn(&app, &t("toast.error"), &msg);
}

#[tauri::command]
pub fn toast_data(w: WebviewWindow) -> Option<ToastData> {
    if is_spare(w.label()) {
        return None;
    }
    TOAST.lock().unwrap().as_ref().map(|t| t.1.clone())
}

#[tauri::command]
pub fn toast_close(app: AppHandle) {
    close_toasts(&app);
}

pub fn hwnd(w: &WebviewWindow) -> Option<HWND> {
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

/// Keeps the window out of screenshots and recordings. Remote desktop programs (AnyDesk) do not
/// show it either, so only for windows that may lie over a captured area.
/// False when Windows cannot do it (before Windows 10 2004).
fn hide_from_capture(w: &WebviewWindow, hide: bool) -> bool {
    // SAFETY: a plain call on a window this process owns; failing only leaves it capturable.
    hwnd(w).is_some_and(|h| unsafe { SetWindowDisplayAffinity(h, if hide { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) }.is_ok())
}

/// Hides a window before this returns; `WebviewWindow::hide` only asks for it.
fn hide_now(w: &WebviewWindow) {
    if let Some(h) = hwnd(w) {
        // SAFETY: a plain call on a window this process owns.
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

/// Waits until what was hidden before this call is off the screen: the picture being put together
/// now may still have it, the one after that does not.
fn next_picture() {
    for _ in 0..2 {
        // SAFETY: takes nothing; without a compositor it fails at once.
        unsafe {
            let _ = windows::Win32::Graphics::Dwm::DwmFlush();
        }
    }
}

/// Keeps a click on the window from taking the focus.
fn overlay(w: &WebviewWindow) {
    add_style(w, WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
}

fn add_style(w: &WebviewWindow, style: WINDOW_EX_STYLE) {
    if let Some(h) = hwnd(w) {
        // SAFETY: plain calls on a window this process owns.
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | style.0 as isize);
        }
    }
}

fn monitor_rect(m: &tauri::Monitor) -> Rect {
    Rect { x: m.position().x, y: m.position().y, w: m.size().width, h: m.size().height }
}

/// The screen that holds the middle of `r`, else the main one.
fn screen_of(app: &AppHandle, r: Rect) -> Option<tauri::Monitor> {
    let (x, y) = (r.x + r.w as i32 / 2, r.y + r.h as i32 / 2);
    let all = app.available_monitors().ok()?;
    let on = |m: &tauri::Monitor| {
        let b = monitor_rect(m);
        x >= b.x && x < b.right() && y >= b.y && y < b.bottom()
    };
    all.into_iter().find(on).or_else(|| app.primary_monitor().ok().flatten())
}

/// All screens together.
fn desktop(app: &AppHandle) -> Option<Rect> {
    app.available_monitors().ok()?.iter().map(monitor_rect).reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect { x, y, w: (a.right().max(b.right()) - x) as u32, h: (a.bottom().max(b.bottom()) - y) as u32 }
    })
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
        // only the webcam window asks for anything, and only when the user turned the webcam on
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Camera => PermissionResponse::Allow,
            _ => PermissionResponse::Deny,
        })
        .build()
}

/// Starts a capture (window, tray, shortcut): the picker, or straight away when there is nothing
/// to choose. A picker or recording already open, or no ffmpeg for a video, answers with a notification.
pub fn begin(app: &AppHandle, mode: Mode, opts: Opts) {
    if mode == Mode::Video && !capture::ffmpeg_exe().is_file() {
        return fail(app, &t("err.no_ffmpeg"));
    }
    let s = settings(app);
    let mut kind = opts.kind.map_or(if mode == Mode::Shot { s.shot_mode } else { s.video_mode }, String::from);
    let mut same = None;
    {
        let st = state(app);
        let mut g = st.inner.lock().unwrap();
        if g.rec.is_some() && mode == Mode::Shot && kind != "text" {
            drop(g);
            let app = app.clone();
            std::thread::spawn(move || snap(&app).map_err(|e| fail(&app, &e)));
            return;
        }
        if g.selecting.is_some() || g.rec.is_some() {
            drop(g);
            return notify(app, capture::APP_NAME, &t("toast.busy"));
        }
        if kind == AGAIN {
            same = g.last;
            kind = "region".into();
        }
        g.selecting = Some(mode);
        g.reopen = opts.reopen;
        g.kind = kind.clone();
    }
    let main = app.get_webview_window(MAIN).filter(|_| opts.reopen);
    if let Some(w) = &main {
        let _ = w.hide();
    }
    let skip = main.as_ref().and_then(hwnd).map(|h| h.0 as isize);
    let app = app.clone();
    // windows are built off the event loop thread (building from it can deadlock)
    std::thread::spawn(move || {
        let had_toast = close_toasts(&app);
        let wait = if opts.reopen || mode == Mode::Video { PICKER_GONE } else { Duration::ZERO };
        // a screen may be gone since then
        if let Some(r) = same.and_then(|r| capture::cut_rect(r, desktop(&app)?)) {
            return go(&app, mode, &kind, r, None, From::Screen { ready: wait, picked: false });
        }
        let one_screen = app.available_monitors().is_ok_and(|m| m.len() == 1);
        if kind == "full" || (kind == "monitor" && one_screen) {
            match desktop(&app).and_then(|d| fit(mode)(d, d)) {
                Some(d) => go(&app, mode, &kind, d, None, From::Screen { ready: wait, picked: false }),
                None => {
                    abort_select(&app);
                    fail(&app, &t("err.screen"));
                }
            }
            return;
        }
        let s = settings(&app);
        // a delay is for what happens after the choice, so it needs the living screen
        let frozen = if s.freeze && s.delay == 0 && mode == Mode::Shot && kind != "scroll" {
            std::thread::sleep(wait);
            if had_toast {
                next_picture();
            }
            let pointer = if s.cursor { Pointer::Shown } else { Pointer::Hidden };
            desktop(&app).and_then(|all| Some(Arc::new(Frozen { all, px: scroll::pixels(all, pointer)? })))
        } else {
            None
        };
        {
            let st = state(&app);
            let mut g = st.inner.lock().unwrap();
            g.windows = win::list(skip);
            g.frozen = frozen;
        }
        if let Err(e) = open_pickers(&app) {
            abort_select(&app);
            fail(&app, &e.to_string());
        }
    });
}

/// A video needs even sides.
fn fit(mode: Mode) -> fn(Rect, Rect) -> Option<Rect> {
    if mode == Mode::Video { capture::fit_rect } else { capture::cut_rect }
}

/// The choice is made: captures `rect`.
fn go(app: &AppHandle, mode: Mode, kind: &str, rect: Rect, window: Option<isize>, from: From) {
    if mode == Mode::Shot && ["region", "window", "monitor"].contains(&kind) {
        state(app).inner.lock().unwrap().last = Some(rect);
    }
    let (ready, picked) = match from {
        From::Frozen(px) if kind == "text" => return take_text(app, rect, Some(px)),
        From::Frozen(px) => return take_shot(app, Some((rect.w, rect.h, px))),
        From::Screen { ready, picked } => (ready, picked),
    };
    std::thread::sleep(ready);
    next_picture();
    let wait = settings(app).delay;
    if wait > 0 {
        toast(app, "info", &tx("toast.delay", wait), "", None);
        std::thread::sleep(Duration::from_secs(wait.into()));
    }
    match mode {
        Mode::Shot if kind == "text" => take_text(app, rect, scroll::pixels(rect, Pointer::Hidden)),
        Mode::Shot if kind == "scroll" => {
            toast(app, "info", &t("toast.scrolling"), &t("toast.scrolling_hint"), None);
            let page = scroll::run(rect);
            close_toasts(app);
            take_shot(app, page.map(|p| (p.width(), p.height(), p.pixels().flat_map(|p| [p.0[2], p.0[1], p.0[0], 0]).collect())));
        }
        Mode::Shot => {
            // the cross of the picker stays until the mouse moves
            let pointer = match settings(app).cursor {
                false => Pointer::Hidden,
                true if picked && wait == 0 => Pointer::Arrow,
                true => Pointer::Shown,
            };
            take_shot(app, scroll::pixels(rect, pointer).map(|px| (rect.w, rect.h, px)));
        }
        Mode::Video => start_recording(app, rect, window),
    }
}

#[derive(Serialize)]
pub struct PickerData {
    video: bool,
    kind: String,
    /// Windows on this screen, topmost first, in its pixels.
    windows: Vec<win::Window>,
    width: u32,
    /// The page asks for `picker_frozen` and shows it.
    frozen: bool,
}

/// What picker number `monitor` offers. None while nothing is being picked.
#[tauri::command]
pub fn picker_data(monitor: usize, app: AppHandle) -> Option<PickerData> {
    let b = monitor_rect(app.available_monitors().ok()?.get(monitor)?);
    let st = state(&app);
    let g = st.inner.lock().unwrap();
    let windows = g
        .windows
        .iter()
        .filter(|w| capture::cut_rect(w.rect, b).is_some_and(|r| r.w.min(r.h) >= win::MIN_SIDE))
        .map(|w| win::Window { rect: Rect { x: w.rect.x - b.x, y: w.rect.y - b.y, ..w.rect }, ..w.clone() })
        .collect();
    Some(PickerData { video: g.selecting? == Mode::Video, kind: g.kind.clone(), windows, width: b.w, frozen: g.frozen.is_some() })
}

/// The frozen picture of screen number `monitor`: red, green, blue, 255 for every pixel. Empty without one.
#[tauri::command(async)]
pub fn picker_frozen(monitor: usize, app: AppHandle) -> tauri::ipc::Response {
    let b = app.available_monitors().ok().and_then(|m| m.get(monitor).map(monitor_rect));
    let f = state(&app).inner.lock().unwrap().frozen.clone();
    let mut px = b.zip(f).and_then(|(b, f)| scroll::crop(&f.px, f.all, b)).unwrap_or_default();
    for p in px.as_chunks_mut::<4>().0 {
        *p = [p[2], p[1], p[0], 255];
    }
    tauri::ipc::Response::new(px)
}

/// One hidden picker window per screen stays alive between captures, so showing it is instant:
/// the page is already loaded and painted. Rebuilt when the number of screens changed.
pub fn ensure_pickers(app: &AppHandle) -> tauri::Result<()> {
    // a new capture right after the last one meets the rebuild that is still running
    static BUILDING: Mutex<()> = Mutex::new(());
    let _one = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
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
        // Browsers take any other window of this size for one that hides them: they stop drawing, and
        // YouTube goes on with a blurred picture. A tool window does not count.
        add_style(&w, WS_EX_TOOLWINDOW);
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
    let _ = app.emit("picker", ()); // the pages ask for `picker_data` now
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
    {
        let st = state(app);
        let mut g = st.inner.lock().unwrap();
        g.selecting = None;
        g.frozen = None;
    }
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
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    monitor: usize,
    kind: String,
    /// A window from `picker_data` instead of a box.
    window: Option<isize>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    inner_w: f64,
}

#[tauri::command]
pub fn capture_pick(pick: Pick, app: AppHandle) -> Result<(), String> {
    let all = desktop(&app).ok_or_else(|| t("err.screen"))?;
    let mode = state(&app).inner.lock().unwrap().selecting.ok_or_else(|| t("err.no_pick"))?;
    let fit = fit(mode);
    let frozen = state(&app).inner.lock().unwrap().frozen.clone().filter(|_| pick.kind != "scroll");
    let rect = if pick.kind == "full" {
        fit(all, all)
    } else if let (Some(id), Some(_)) = (pick.window, &frozen) {
        // where it was, not where it is
        let st = state(&app);
        let g = st.inner.lock().unwrap();
        g.windows.iter().find(|w| w.id == id).and_then(|w| fit(w.rect, all))
    } else if let Some(id) = pick.window {
        win::activate(id);
        win::rect(id).and_then(|r| fit(r, all))
    } else {
        let monitors = app.available_monitors().map_err(|e| e.to_string())?;
        let m = monitors.get(pick.monitor).ok_or_else(|| t("err.screen"))?;
        let b = monitor_rect(m);
        let scale = capture::effective_scale(m.scale_factor(), b.w, pick.inner_w);
        fit(capture::to_physical((b.x, b.y), scale, (pick.x, pick.y, pick.w, pick.h)), b)
    };
    let rect = rect.ok_or_else(|| t("err.small"))?;
    state(&app).inner.lock().unwrap().frozen = None;
    if let Some(px) = frozen.and_then(|f| scroll::crop(&f.px, f.all, rect)) {
        close_pickers(&app);
        std::thread::spawn(move || go(&app, mode, &pick.kind, rect, None, From::Frozen(px)));
        return Ok(());
    }
    // a picture can be taken while the pickers are still closing, unless Windows cannot leave them out
    let left_out = app.webview_windows().iter().filter(|(l, _)| l.starts_with(SEL_PREFIX)).all(|(_, w)| hide_from_capture(w, true));
    let ready = match pick.window {
        _ if mode == Mode::Video || !left_out => PICKER_GONE,
        None => Duration::ZERO,
        // a program does not draw what is covered, so a covered window needs longer
        Some(id) => {
            let st = state(&app);
            let g = st.inner.lock().unwrap();
            let free = g.windows.iter().find(|w| capture::cut_rect(w.rect, rect).is_some()).is_some_and(|w| w.id == id);
            if free { ACTIVE } else { PICKER_GONE }
        }
    };
    close_pickers(&app);
    std::thread::spawn(move || go(&app, mode, &pick.kind, rect, pick.window, From::Screen { ready, picked: true }));
    Ok(())
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// The main window's lists are out of date.
pub fn changed(app: &AppHandle) {
    let _ = app.emit_to(MAIN, "changed", ());
}

fn shot_path(s: &Settings) -> PathBuf {
    let (dir, ext) = (s.shot_dir(), s.shot_ext());
    dir.join(format!("{}.{ext}", capture::unique_stem(&dir, &s.shot_name, ext)))
}

/// A screenshot of the area being recorded. The bar tells about it: a panel could get into the
/// video.
fn snap(app: &AppHandle) -> Result<(), String> {
    let Some((rect, window)) = state(app).inner.lock().unwrap().rec.as_ref().map(|a| (a.rec.rect(), a.rec.window())) else {
        return Ok(());
    };
    let rect = match window {
        None => rect,
        Some(id) => win::rect(id).and_then(|r| capture::cut_rect(r, desktop(app)?)).ok_or_else(|| t("err.capture"))?,
    };
    let s = settings(app);
    let out = shot_path(&s);
    let pointer = if s.cursor { Pointer::Shown } else { Pointer::Hidden };
    let px = scroll::pixels(rect, pointer).ok_or_else(|| t("err.capture"))?;
    let copied = if s.copy_shot { library::clip_pixels(&px, rect.w, rect.h) } else { Ok(()) };
    library::write_image(&scroll::picture(&px, rect.w, rect.h).into(), s.jpg(), &out)?;
    changed(app);
    let _ = app.emit_to(BAR, "snapped", ());
    let app = app.clone();
    std::thread::spawn(move || crate::upload::by_itself(&app, &out));
    copied
}

/// Copies the text in the pixels of `rect`; no file is made.
fn take_text(app: &AppHandle, rect: Rect, px: Option<Vec<u8>>) {
    let img = px.map(|px| scroll::picture(&px, rect.w, rect.h));
    let res = img.ok_or_else(|| t("err.capture")).and_then(|img| library::clip_text(&img.into()));
    state(app).inner.lock().unwrap().selecting = None;
    reopen(app);
    match res {
        Ok(text) if text.is_empty() => warn(app, &t("toast.no_text"), &t("toast.no_text_hint")),
        Ok(text) if settings(app).notify => toast(app, "ok", &t("done.text"), &text, None),
        Ok(_) => drop(close_toasts(app)),
        Err(e) => fail(app, &e),
    }
}

/// The picture goes to the clipboard and the panel shows at once; the file is written meanwhile.
fn take_shot(app: &AppHandle, grabbed: Option<(u32, u32, Vec<u8>)>) {
    let s = settings(app);
    reopen(app);
    let free = || state(app).inner.lock().unwrap().selecting = None;
    let Some((w, h, px)) = grabbed else {
        free();
        return fail(app, &t("err.capture"));
    };
    let out = shot_path(&s);
    // takes the name, so that the next screenshot need not wait for this file; `write_image` tells what fails
    let _ = std::fs::create_dir_all(s.shot_dir()).and_then(|()| std::fs::File::create(&out));
    free();
    let saved = std::thread::scope(|on| {
        let save = on.spawn(|| library::write_image(&scroll::picture(&px, w, h).into(), s.jpg(), &out));
        let copied = if s.copy_shot { library::clip_pixels(&px, w, h) } else { Ok(()) };
        if let Err(e) = &copied {
            eprintln!("shutter: {e}");
        }
        if s.notify {
            let title = match copied {
                Err(_) => "toast.shot_not_copied",
                Ok(()) if s.copy_shot => "toast.shot_copied",
                Ok(()) => "toast.shot",
            };
            toast_with(app, "ok", &t(title), &file_name(&out), Some(&out), false);
        } else if let Err(e) = copied {
            fail(app, &e);
        }
        save.join().unwrap_or_else(|_| Err(t("err.capture")))
    });
    match saved {
        Ok(()) => {
            changed(app);
            toast_saved(app, &out);
            if !s.notify {
                crate::upload::by_itself(app, &out);
            }
        }
        Err(e) => fail(app, &e),
    }
}

fn start_recording(app: &AppHandle, rect: Rect, window: Option<isize>) {
    let mut s = settings(app);
    // it may have been moved while the delay ran
    let rect = window.and_then(|id| capture::fit_rect(win::rect(id)?, desktop(app)?)).unwrap_or(rect);
    let screen = screen_of(app, rect);
    let scale = screen.map_or(1.0, |m| m.scale_factor());
    if s.webcam && !show_webcam(app, rect, scale) {
        s.webcam = false;
        warn(app, &t("err.webcam"), &t("err.webcam_hint"));
    }
    let dir = s.video_dir();
    // the name must be free for the MP4 and for the format it may become
    let stem = {
        let a = capture::unique_stem(&dir, &s.video_name, &s.video_format);
        if dir.join(format!("{a}.mp4")).exists() { capture::unique_stem(&dir, &s.video_name, "mp4") } else { a }
    };
    // the webcam and the rings are windows of ours: only a recording of the screen has them
    let window = window.filter(|_| !s.webcam && !s.clicks);
    let rec = match capture::start(&capture::ffmpeg_exe(), rect, window, &s, &dir, &stem) {
        Ok(r) => r,
        Err(e) => {
            state(app).inner.lock().unwrap().selecting = None;
            hide_indicators(app);
            reopen(app);
            return fail(app, &e);
        }
    };
    let (clicks, window) = (s.clicks, rec.window());
    {
        let st = state(app);
        let mut g = st.inner.lock().unwrap();
        g.selecting = None;
        g.rec = Some(Active { rec, settings: s });
    }
    // nothing records without its indicator
    if let Err(e) = show_indicators(app, rect, scale, window) {
        cancel(app);
        return fail(app, &e.to_string());
    }
    crate::refresh_tray(app);
    changed(app);
    if clicks {
        show_clicks(app.clone(), rect, scale);
    }
    watch(app.clone(), dir);
}

/// 0 while the webcam page starts, then 1 (picture) or 2 (no camera).
static CAM_STATE: AtomicU8 = AtomicU8::new(0);

#[tauri::command]
pub fn cam_state(ok: bool) {
    CAM_STATE.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
}

/// Puts the webcam picture in the bottom right corner of the area, where it is recorded with the
/// rest. Waits for the camera; false when there is none.
fn show_webcam(app: &AppHandle, rect: Rect, scale: f64) -> bool {
    CAM_STATE.store(0, Ordering::Relaxed);
    let Ok(w) = overlay_window(app, CAM, "capture-cam.html") else { return false };
    overlay(&w);
    // never more than a third of the area
    let k = scale.min(f64::from(rect.w) / 3.0 / CAM_SIZE.0).min(f64::from(rect.h) / 3.0 / CAM_SIZE.1);
    let (cw, ch) = ((CAM_SIZE.0 * k) as u32, (CAM_SIZE.1 * k) as u32);
    let gap = (16.0 * k) as i32;
    place(&w, Rect { x: rect.right() - cw as i32 - gap, y: rect.bottom() - ch as i32 - gap, w: cw, h: ch }, false);
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(100));
        match CAM_STATE.load(Ordering::Relaxed) {
            0 => {}
            1 => return true,
            _ => break,
        }
    }
    let _ = w.destroy();
    false
}

/// Moves a ring to every mouse click inside `rect` until the recording ends.
fn show_clicks(app: AppHandle, rect: Rect, scale: f64) {
    std::thread::spawn(move || {
        let Ok(w) = overlay_window(&app, CLICK, "capture-click.html") else { return };
        overlay(&w);
        no_transitions(&w);
        let _ = w.set_ignore_cursor_events(true);
        let side = (CLICK_SIZE * scale) as u32;
        let mut was_down = true;
        while state(&app).is_recording() {
            std::thread::sleep(Duration::from_millis(15));
            let mut p = POINT::default();
            // SAFETY: reads the mouse; `p` outlives the call.
            let down = unsafe {
                let _ = GetCursorPos(&mut p);
                GetAsyncKeyState(VK_LBUTTON.0.into()) < 0 || GetAsyncKeyState(VK_RBUTTON.0.into()) < 0
            };
            let inside = p.x >= rect.x && p.x < rect.right() && p.y >= rect.y && p.y < rect.bottom();
            if down && !was_down && inside {
                place(&w, Rect { x: p.x - side as i32 / 2, y: p.y - side as i32 / 2, w: side, h: side }, false);
                let _ = w.emit_to(CLICK, "click", ());
            }
            was_down = down;
        }
        let _ = w.destroy();
    });
}

fn show_indicators(app: &AppHandle, rect: Rect, scale: f64, window: Option<isize>) -> tauri::Result<()> {
    let frame = overlay_window(app, FRAME, "capture-frame.html")?;
    overlay(&frame);
    let _ = frame.set_ignore_cursor_events(true); // before `place`: it hides the window
    place(&frame, capture::frame_window(rect), false);
    if let Some(id) = window {
        follow(app.clone(), frame, id, rect);
    }

    let size = ((BAR_SIZE.0 * scale).round() as u32, (BAR_SIZE.1 * scale).round() as u32);
    let work = screen_of(app, rect).map_or(rect, |m| {
        let a = m.work_area();
        Rect { x: a.position.x, y: a.position.y, w: a.size.width, h: a.size.height }
    });
    let (x, y) = capture::place_bar(work, size, (TOAST_MARGIN * scale).round() as i32);
    let bar = overlay_window(app, BAR, "capture-bar.html")?;
    overlay(&bar);
    let at = Rect { x, y, w: size.0, h: size.1 };
    if window.is_none() && !settings(app).show_bar {
        hide_from_capture(&bar, capture::bar_in_area(at, rect));
        let b = bar.clone();
        bar.on_window_event(move |ev| {
            if let tauri::WindowEvent::Moved(p) = ev {
                hide_from_capture(&b, capture::bar_in_area(Rect { x: p.x, y: p.y, ..at }, rect));
            }
        });
    }
    place(&bar, at, false);
    Ok(())
}

/// Keeps the red frame around a recorded window; it goes away while the window is minimized.
fn follow(app: AppHandle, frame: WebviewWindow, id: isize, mut last: Rect) {
    std::thread::spawn(move || {
        let mut shown = true;
        while state(&app).is_recording() {
            std::thread::sleep(Duration::from_millis(16));
            let there = win::is_open(id);
            match win::rect(id).filter(|_| there) {
                Some(r) if r != last || !shown => {
                    place(&frame, capture::frame_window(r), false);
                    (last, shown) = (r, true);
                }
                None if shown => {
                    let _ = frame.hide();
                    shown = false;
                }
                _ => {}
            }
        }
    });
}

fn hide_indicators(app: &AppHandle) {
    for label in [BAR, FRAME, CAM] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.destroy();
        }
    }
}

#[derive(Clone, Copy)]
enum Why {
    Limit,
    Disk,
    /// The recorded window was closed.
    Closed,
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
                if a.rec.window().is_some_and(|id| !crate::grab::exists(id)) {
                    Some(Why::Closed)
                } else if a.rec.has_ended() || a.rec.size() >= capture::MAX_BYTES {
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
        changed(app);
    }
    a
}

/// Stops, saves, and tells the user. `why` is set when a limit ended it, not the user.
fn finish(app: &AppHandle, why: Option<Why>) {
    let Some(a) = take(app) else { return };
    reopen(app);
    if a.settings.video_format != "mp4" {
        notify(app, &t("toast.converting"), &a.settings.video_format.to_uppercase());
    }
    match a.rec.stop() {
        Ok(capture::Saved { path, note }) => {
            changed(app);
            let title = t(match why {
                None => "toast.video",
                Some(Why::Limit) => "toast.video_limit",
                Some(Why::Disk) => "toast.video_disk",
                Some(Why::Closed) => "toast.video_closed",
            });
            if let Some(n) = note {
                toast(app, "err", &title, &n, None); // the file is there, but not as asked for
                crate::upload::by_itself(app, &path);
            } else if why.is_some() || a.settings.notify {
                toast(app, "ok", &title, &file_name(&path), Some(&path));
            } else {
                close_toasts(app);
                crate::upload::by_itself(app, &path);
            }
        }
        Err(e) => {
            changed(app);
            fail(app, &e);
        }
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

/// Pause button and shortcut.
pub fn toggle_pause(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let res = match state(&app).inner.lock().unwrap().rec.as_mut() {
            Some(a) if a.rec.paused() => a.rec.resume(),
            Some(a) => a.rec.pause(),
            None => return,
        };
        crate::refresh_tray(&app);
        if let Err(e) = res {
            fail(&app, &e);
        }
    });
}

#[tauri::command]
pub fn capture_pause(app: AppHandle) {
    toggle_pause(&app);
}

/// Silences the microphone of the running recording, or turns it on again.
#[tauri::command(async)]
pub fn capture_mute(app: AppHandle) {
    if let Some(a) = state(&app).inner.lock().unwrap().rec.as_ref() {
        a.rec.toggle_mute();
    }
}

#[tauri::command(async)]
pub fn capture_snap(app: AppHandle) -> Result<(), String> {
    snap(&app)
}

/// The main window's capture buttons.
#[tauri::command]
pub fn new_capture(app: AppHandle, video: bool, kind: String) {
    let kind = capture::KINDS.into_iter().find(|k| *k == kind);
    begin(&app, if video { Mode::Video } else { Mode::Shot }, Opts { reopen: true, kind });
}

/// App exit: a running recording is finished properly (its file stays playable).
pub fn shutdown(app: &AppHandle) {
    finish(app, None);
}

#[tauri::command]
pub fn capture_stop(app: AppHandle) {
    stop(&app);
}

#[tauri::command]
pub fn capture_cancel(app: AppHandle) {
    std::thread::spawn(move || cancel(&app));
}

/// The running recording; None when nothing records. Off the main thread: a pause may hold the
/// lock for a moment.
#[tauri::command(async)]
pub fn capture_status(app: AppHandle) -> Option<Status> {
    state(&app).inner.lock().unwrap().rec.as_ref().map(|a| Status {
        secs: a.rec.elapsed().as_secs(),
        limit: u64::from(a.settings.max_minutes) * 60,
        bytes: a.rec.size(),
        paused: a.rec.paused(),
        mic: a.settings.mic,
        muted: a.rec.muted(),
        system: a.settings.system_audio,
        webcam: a.settings.webcam,
    })
}
