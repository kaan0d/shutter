//! Capture core: ffmpeg writes an H.264 MP4 of a window or a screen area, or one picture (gdigrab).
//! Pure parts (rectangles, DPI, arguments) are tested; `start` and `shot` spawn ffmpeg.
//! The windows around it (picker, control bar, red frame) are in `ui.rs`.

use std::ffi::OsString;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::audio::{self, Audio};
use crate::grab::{self, Feed, Screen};
use crate::i18n::{t, tx};

/// Where ffmpeg is in the program folder.
pub const FFMPEG: &str = r"ffmpeg\ffmpeg.exe";
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const APP_NAME: &str = "shutter";
/// The encoder takes no smaller side; a smaller area gets a black border.
const MIN_VIDEO: u32 = 16;
/// A recording does not start with less free space than this (bytes).
pub const MIN_FREE: u64 = 1 << 30;
/// ffmpeg stops the file itself at this size (bytes).
pub const MAX_BYTES: u64 = 2 << 30;
/// How long `q` gets to finish the file before ffmpeg is killed.
const STOP_WAIT: Duration = Duration::from_secs(20);
/// A way to record that shows no picture in this time does not work here.
const FIRST_WAIT: Duration = Duration::from_secs(4);
/// Red frame: gap between the recorded area and the frame, and the frame's thickness (physical
/// pixels). The gap keeps the frame out of the picture.
pub const FRAME_GAP: u32 = 3;
pub const FRAME_W: u32 = 2;

/// Pixels on the virtual desktop (physical), the unit gdigrab works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w as i32
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h as i32
    }
}

pub const DEFAULT_SHOT_NAME: &str = "ss-{tarih}-{saat}";
pub const DEFAULT_VIDEO_NAME: &str = "video-{tarih}-{saat}";

/// `%LOCALAPPDATA%\capture\settings.json`; every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where screenshots go; None is `Pictures\Screenshots`.
    pub shot_dir: Option<PathBuf>,
    /// File name template without extension, see `render_name`.
    pub shot_name: String,
    /// "png" or "jpg".
    pub shot_format: String,
    /// JPG quality, 10..=100.
    pub jpg_quality: u8,
    /// Where videos go; None is `Videos\capture`.
    pub video_dir: Option<PathBuf>,
    pub video_name: String,
    /// "low", "medium", "high" or "max".
    pub video_quality: String,
    /// 10, 15, 30 or 60.
    pub fps: u8,
    pub cursor: bool,
    /// Longest recording, 1..=30 minutes.
    pub max_minutes: u8,
    /// Put every screenshot on the clipboard.
    pub copy_shot: bool,
    /// Toast when a capture is saved (errors always show).
    pub notify: bool,
    /// Global shortcuts like "Ctrl+Alt+S"; empty is off.
    pub shot_key: String,
    pub video_key: String,
    pub full_key: String,
    pub window_key: String,
    pub scroll_key: String,
    pub text_key: String,
    /// The area of the last screenshot once more.
    pub again_key: String,
    pub pause_key: String,
    /// PrintScreen takes a screenshot whatever Ctrl, Alt, Shift or Win keys are held with it.
    pub print_any: bool,
    /// Combinations like "Alt+PrintScreen" that `print_any` leaves alone.
    pub print_skip: Vec<String>,
    /// "auto" (language of Windows), "en" or "tr".
    pub lang: String,
    /// Start with Windows, in the tray.
    pub autostart: bool,
    /// Look for new versions and download them.
    pub auto_update: bool,
    /// The close button hides the window; off, it ends the app.
    pub close_to_tray: bool,
    /// What the picker starts with: see `KINDS`.
    pub shot_mode: String,
    pub video_mode: String,
    /// Seconds between the choice and the capture, 0..=10.
    pub delay: u8,
    /// Highest video height; 0 keeps the size of the area.
    pub max_height: u16,
    pub mic: bool,
    pub system_audio: bool,
    pub webcam: bool,
    /// Show a ring where the mouse is clicked.
    pub clicks: bool,
    /// Leaves the control bar visible to screen capture, so also to remote desktop programs.
    pub show_bar: bool,
    /// "mp4", "webm" or "gif".
    pub video_format: String,
    /// Sharing as a whole, then what may be sent and what goes by itself.
    pub upload_on: bool,
    pub upload_shots: bool,
    pub upload_videos: bool,
    /// Server for links, see `upload.rs`; empty is off. The key is not in this file.
    pub upload_url: String,
    /// Name of the header that carries the key.
    pub upload_header: String,
    /// Where the link is in the answer, like "url" or "files.0.url".
    pub upload_link: String,
    /// Send every screenshot by itself.
    pub upload_auto: bool,
    /// Send every recording by itself.
    pub upload_auto_video: bool,
}

/// Ways to choose what is captured. "scroll" and "text" (copies the text
/// instead of saving a picture) are for screenshots only.
pub const KINDS: [&str; 6] = ["region", "window", "monitor", "full", "scroll", "text"];
pub const VIDEO_EXTS: [&str; 3] = ["mp4", "webm", "gif"];
pub const SHOT_EXTS: [&str; 3] = ["png", "jpg", "jpeg"];

const MODS: [&str; 4] = ["Ctrl", "Alt", "Shift", "Super"];

/// The held keys of a PrintScreen shortcut, one bit each in the order of `MODS`; None for
/// anything else.
fn print_mods(combo: &str) -> Option<u8> {
    let mut parts: Vec<&str> = combo.split('+').map(str::trim).collect();
    if !parts.pop()?.eq_ignore_ascii_case("PrintScreen") {
        return None;
    }
    parts.iter().try_fold(0, |bits, p| Some(bits | 1 << MODS.iter().position(|m| m.eq_ignore_ascii_case(p))?))
}

fn print_combo(mods: u8) -> String {
    let held = MODS.iter().enumerate().filter(|(i, _)| mods >> i & 1 == 1).map(|(_, m)| *m);
    held.chain(["PrintScreen"]).collect::<Vec<_>>().join("+")
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            shot_dir: None,
            shot_name: DEFAULT_SHOT_NAME.into(),
            shot_format: "png".into(),
            jpg_quality: 90,
            video_dir: None,
            video_name: DEFAULT_VIDEO_NAME.into(),
            video_quality: "medium".into(),
            fps: 15,
            cursor: true,
            max_minutes: 10,
            copy_shot: true,
            notify: true,
            shot_key: "Ctrl+Alt+S".into(),
            video_key: "Ctrl+Alt+R".into(),
            full_key: "Ctrl+Alt+F".into(),
            window_key: "Ctrl+Alt+W".into(),
            scroll_key: String::new(),
            text_key: "Ctrl+Alt+X".into(),
            again_key: "Ctrl+Alt+D".into(),
            pause_key: "Ctrl+Alt+P".into(),
            print_any: false,
            print_skip: Vec::new(),
            lang: "auto".into(),
            autostart: false,
            auto_update: true,
            close_to_tray: true,
            shot_mode: "region".into(),
            video_mode: "region".into(),
            delay: 0,
            max_height: 0,
            mic: false,
            system_audio: false,
            webcam: false,
            clicks: false,
            show_bar: false,
            video_format: "mp4".into(),
            upload_on: false,
            upload_shots: true,
            upload_videos: true,
            upload_url: String::new(),
            upload_header: "Authorization".into(),
            upload_link: "url".into(),
            upload_auto: false,
            upload_auto_video: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(data_dir().join("settings.json")).unwrap_or_default();
        serde_json::from_str::<Settings>(&text).unwrap_or_default().normalized().without_twin()
    }

    /// The default of a shortcut that is newer than the settings file may be in use already.
    fn without_twin(mut self) -> Self {
        let uses = self.keys().iter().filter(|k| k.eq_ignore_ascii_case(&self.again_key)).count();
        if uses > 1 {
            self.again_key.clear();
        }
        self
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(data_dir().join("settings.json"), json).map_err(|e| e.to_string())
    }

    /// The PrintScreen combinations `print_any` listens to: not the excluded ones, and not those
    /// that are the shortcut of something else.
    pub fn print_keys(&self) -> Vec<String> {
        if !self.print_any {
            return Vec::new();
        }
        let own = self.keys();
        let taken: Vec<u8> =
            self.print_skip.iter().chain(own).filter_map(|k| print_mods(k)).collect();
        (0..16).filter(|m| !taken.contains(m)).map(print_combo).collect()
    }

    pub fn normalized(mut self) -> Self {
        let d = Settings::default();
        let mut skip: Vec<u8> = self.print_skip.iter().filter_map(|k| print_mods(k)).collect();
        skip.sort_unstable();
        skip.dedup();
        self.print_skip = skip.into_iter().map(print_combo).collect();
        self.fps = match self.fps {
            0..=12 => 10,
            13..=22 => 15,
            23..=45 => 30,
            _ => 60,
        };
        self.max_minutes = self.max_minutes.clamp(1, 30);
        self.jpg_quality = self.jpg_quality.clamp(10, 100);
        if !["png", "jpg"].contains(&self.shot_format.as_str()) {
            self.shot_format = d.shot_format;
        }
        if !["low", "medium", "high", "max"].contains(&self.video_quality.as_str()) {
            self.video_quality = d.video_quality;
        }
        for (name, default) in [(&mut self.shot_name, d.shot_name), (&mut self.video_name, d.video_name)] {
            if name.trim().is_empty() {
                *name = default;
            }
        }
        for dir in [&mut self.shot_dir, &mut self.video_dir] {
            if dir.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
                *dir = None;
            }
        }
        for key in self.keys_mut() {
            *key = key.trim().to_string();
        }
        for text in [&mut self.upload_url, &mut self.upload_header, &mut self.upload_link] {
            *text = text.trim().to_string();
        }
        if !["auto", "en", "tr"].contains(&self.lang.as_str()) {
            self.lang = d.lang;
        }
        if !KINDS.contains(&self.shot_mode.as_str()) {
            self.shot_mode = d.shot_mode;
        }
        if !KINDS[..4].contains(&self.video_mode.as_str()) {
            self.video_mode = d.video_mode;
        }
        if !VIDEO_EXTS.contains(&self.video_format.as_str()) {
            self.video_format = d.video_format;
        }
        self.delay = self.delay.min(10);
        if ![0, 720, 1080, 1440].contains(&self.max_height) {
            self.max_height = 0;
        }
        self
    }

    /// Whether a file of this kind may be sent to the user's server.
    pub fn may_upload(&self, video: bool) -> bool {
        self.upload_on && !self.upload_url.is_empty() && if video { self.upload_videos } else { self.upload_shots }
    }

    /// Whether it goes there without a click.
    pub fn uploads_itself(&self, video: bool) -> bool {
        self.may_upload(video) && if video { self.upload_auto_video } else { self.upload_auto }
    }

    fn keys_mut(&mut self) -> [&mut String; 8] {
        [
            &mut self.shot_key,
            &mut self.full_key,
            &mut self.window_key,
            &mut self.scroll_key,
            &mut self.text_key,
            &mut self.again_key,
            &mut self.video_key,
            &mut self.pause_key,
        ]
    }

    pub fn keys(&self) -> [&String; 8] {
        [
            &self.shot_key,
            &self.full_key,
            &self.window_key,
            &self.scroll_key,
            &self.text_key,
            &self.again_key,
            &self.video_key,
            &self.pause_key,
        ]
    }

    pub fn max_secs(&self) -> u64 {
        u64::from(self.max_minutes) * 60
    }

    pub fn video_dir(&self) -> PathBuf {
        self.video_dir.clone().unwrap_or_else(default_video_dir)
    }

    pub fn shot_dir(&self) -> PathBuf {
        self.shot_dir.clone().unwrap_or_else(default_shot_dir)
    }

    /// JPG quality when screenshots are JPG, None for PNG.
    pub fn jpg(&self) -> Option<u8> {
        (self.shot_format == "jpg").then_some(self.jpg_quality)
    }

    pub fn shot_ext(&self) -> &'static str {
        if self.shot_format == "jpg" { "jpg" } else { "png" }
    }
}

pub fn default_shot_dir() -> PathBuf {
    known_dir(Known::Pictures).join("Screenshots")
}

pub fn default_video_dir() -> PathBuf {
    known_dir(Known::Videos).join(APP_NAME)
}

/// `%LOCALAPPDATA%\shutter`: settings and webview profile, from source also ffmpeg and the models.
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_NAME)
}

/// A file that comes with the app: in the program folder, or in the data folder when the app runs
/// from source (the scripts put it there).
pub fn part(name: &str) -> PathBuf {
    let installed = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(name)));
    installed.filter(|p| p.is_file()).unwrap_or_else(|| data_dir().join(name))
}

pub fn ffmpeg_exe() -> PathBuf {
    part(FFMPEG)
}

pub enum Known {
    Videos,
    Pictures,
    /// The programs in the start menu.
    Programs,
    Desktop,
}

pub fn known_dir(k: Known) -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Pictures, FOLDERID_Programs, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };
    let (id, fallback) = match k {
        Known::Videos => (&FOLDERID_Videos, "Videos"),
        Known::Pictures => (&FOLDERID_Pictures, "Pictures"),
        Known::Programs => (&FOLDERID_Programs, r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs"),
        Known::Desktop => (&FOLDERID_Desktop, "Desktop"),
    };
    // SAFETY: the returned buffer is copied and then freed as the API requires.
    let known = unsafe {
        SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)
            .ok()
            .and_then(|p| {
                let s = p.to_string().ok();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            })
    };
    known.map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(fallback)
    })
}

/// Local date and time, the inputs of a file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

pub fn now() -> Now {
    // SAFETY: GetLocalTime only fills the struct it is given.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Now { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

/// Fills a name template: {tarih} 2026-11-08, {saat} 142530, {yıl} {ay} {gün}, {sayaç} `n`; the English
/// names {date} {time} {year} {month} {day} {n} mean the same.
/// Characters Windows does not allow in a file name become `_`.
pub fn render_name(template: &str, t: &Now, n: u32) -> String {
    let name = english_tokens(template)
        .replace("{tarih}", &format!("{:04}-{:02}-{:02}", t.year, t.month, t.day))
        .replace("{saat}", &format!("{:02}{:02}{:02}", t.hour, t.minute, t.second))
        .replace("{yıl}", &format!("{:04}", t.year))
        .replace("{ay}", &format!("{:02}", t.month))
        .replace("{gün}", &format!("{:02}", t.day))
        .replace("{sayaç}", &n.to_string());
    clean_name(&name)
}

/// `name` with everything Windows does not allow in a file name replaced.
pub fn clean_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_end_matches('.').trim().to_string();
    if clean.is_empty() { "capture".into() } else { clean }
}

fn english_tokens(template: &str) -> String {
    [("{date}", "{tarih}"), ("{time}", "{saat}"), ("{year}", "{yıl}"), ("{month}", "{ay}"), ("{day}", "{gün}"), ("{n}", "{sayaç}")]
        .iter()
        .fold(template.to_string(), |s, (en, tr)| s.replace(en, tr))
}

/// A file name (no extension) from `template` that is not taken in `dir`: with {sayaç} the first
/// free number, otherwise "-2", "-3" ... after a clash.
pub fn unique_stem(dir: &Path, template: &str, ext: &str) -> String {
    let t = now();
    let counted = english_tokens(template).contains("{sayaç}");
    let first = render_name(template, &t, 1);
    for n in 1u32..10_000 {
        let stem = match (counted, n) {
            (true, _) => render_name(template, &t, n),
            (false, 1) => first.clone(),
            (false, _) => format!("{first}-{n}"),
        };
        if !dir.join(format!("{stem}.{ext}")).exists() {
            return stem;
        }
    }
    first
}

/// Free bytes for the current user on the drive of `dir` (or its nearest existing parent).
pub fn free_bytes(dir: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let existing = dir.ancestors().find(|p| p.is_dir())?;
    let wide = windows::core::HSTRING::from(existing.as_os_str());
    let mut free = 0u64;
    // SAFETY: `free` outlives the call; the other outputs are not wanted.
    unsafe { GetDiskFreeSpaceExW(&wide, Some(&mut free), None, None).ok()? };
    Some(free)
}

/// Rounds down to an even number (yuv420p needs even sides).
pub fn even_down(n: u32) -> u32 {
    n & !1
}

/// A picked area in a window's CSS pixels to desktop pixels. `origin` is the window's top-left
/// on the desktop (physical) and `scale` physical pixels per CSS pixel on that screen. Negative
/// sizes (a drag up and to the left) become positive.
pub fn to_physical(origin: (i32, i32), scale: f64, sel: (f64, f64, f64, f64)) -> Rect {
    let (x, y, w, h) = sel;
    let (x0, x1) = (x.min(x + w), x.max(x + w));
    let (y0, y1) = (y.min(y + h), y.max(y + h));
    let px = |v: f64| (v * scale).round() as i32;
    Rect {
        x: origin.0 + px(x0),
        y: origin.1 + px(y0),
        w: (px(x1) - px(x0)).max(0) as u32,
        h: (px(y1) - px(y0)).max(0) as u32,
    }
}

/// The scale to use for a window: the one the system reports, unless the page's real width says
/// otherwise (a webview that has not caught up with a monitor change).
pub fn effective_scale(reported: f64, monitor_w: u32, inner_css_w: f64) -> f64 {
    if inner_css_w >= 1.0 {
        let real = f64::from(monitor_w) / inner_css_w;
        if (real - reported).abs() > 0.02 {
            return real;
        }
    }
    reported
}

/// `r` cut to `bounds`; None when nothing is left.
pub fn cut_rect(r: Rect, bounds: Rect) -> Option<Rect> {
    let x0 = r.x.max(bounds.x);
    let y0 = r.y.max(bounds.y);
    let x1 = r.right().min(bounds.right());
    let y1 = r.bottom().min(bounds.bottom());
    (x1 > x0 && y1 > y0).then(|| Rect { x: x0, y: y0, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
}

/// `cut_rect` for a video: sides even, at least 2.
pub fn fit_rect(r: Rect, bounds: Rect) -> Option<Rect> {
    let r = cut_rect(r, bounds)?;
    let (w, h) = (even_down(r.w).max(2), even_down(r.h).max(2));
    // a single pixel at the edge grows inwards
    Some(Rect { x: r.x.min(bounds.right() - w as i32), y: r.y.min(bounds.bottom() - h as i32), w, h })
}

/// Video bitrate (bit/s) for a quality: 0.07 (low), 0.15 (medium, keeps screen text readable),
/// 0.30 (high) or 0.50 (max) bit per pixel and frame, between 1 and 40 Mbit/s.
pub fn bitrate_bps(w: u32, h: u32, fps: u8, quality: &str) -> u64 {
    let bpp100: u64 = match quality {
        "low" => 7,
        "high" => 30,
        "max" => 50,
        _ => 15,
    };
    (u64::from(w) * u64::from(h) * u64::from(fps) * bpp100 / 100).clamp(1_000_000, 40_000_000)
}

/// ffmpeg's MJPEG scale (2 best, 31 worst) for a JPG quality of 1..=100.
pub fn jpg_qscale(quality: u8) -> u32 {
    2 + (100 - u32::from(quality.clamp(1, 100))) * 29 / 99
}

/// gdigrab input options for `r` (they must come before the output options).
fn input_args(r: Rect, fps: Option<u8>, cursor: bool) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-y", "-f", "gdigrab"]
        .map(OsString::from)
        .into();
    if let Some(f) = fps {
        a.extend(["-framerate".into(), f.to_string().into()]);
    }
    a.extend(["-draw_mouse", if cursor { "1" } else { "0" }].map(OsString::from));
    a.extend(["-offset_x".into(), r.x.to_string().into()]);
    a.extend(["-offset_y".into(), r.y.to_string().into()]);
    a.extend(["-video_size".into(), format!("{}x{}", r.w, r.h).into()]);
    a.extend(["-i", "desktop"].map(OsString::from));
    a
}

/// The size of the video: `r`, or smaller when it is higher than `max_height` (0: no limit).
pub fn video_size(r: Rect, max_height: u16) -> (u32, u32) {
    let max = u32::from(max_height);
    if max == 0 || r.h <= max {
        return (r.w, r.h);
    }
    (even_down((u64::from(r.w) * u64::from(max) / u64::from(r.h)) as u32).max(2), max)
}

/// Where a recording takes its pictures from.
pub enum Input {
    /// One window, wherever it is and whatever lies over it.
    Window(isize),
    /// An area of one screen, as Windows duplicates it.
    Screen(Screen),
    /// Any area, read the old way: slower, but it works everywhere.
    Gdi,
}

/// The area `r` of a screen as an ffmpeg filter. It prints the clock time of the first picture.
fn screen_filter(r: Rect, on: &Screen, s: &Settings) -> String {
    let (x, y) = (r.x - on.corner.0, r.y - on.corner.1);
    format!(
        "ddagrab=output_idx={}:framerate={}:draw_mouse={}:offset_x={x}:offset_y={y}:video_size={}x{},hwdownload,format=bgra,\
         setpts=PTS+0*if(eq(N\\,0)\\,print(time(0))\\,0)",
        on.number, s.fps, u8::from(s.cursor), r.w, r.h
    )
}

/// ffmpeg arguments (without the program name) for recording `r` into `out`. `secs` is the time
/// left until the limit. There is no sound in it, see `audio.rs`.
pub fn build_args(r: Rect, input: &Input, s: &Settings, secs: u64, out: &Path) -> Vec<OsString> {
    let s = s.clone().normalized();
    let mut a = match input {
        Input::Gdi => input_args(r, Some(s.fps), s.cursor),
        // pictures come when there is a new one: their time is the time they arrive
        Input::Window(_) => {
            let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pixel_format", "bgr0"].map(OsString::from).into();
            a.extend(["-video_size".into(), format!("{}x{}", r.w, r.h).into()]);
            a.extend(["-framerate", "1000", "-use_wallclock_as_timestamps", "1", "-i", "pipe:0", "-r"].map(OsString::from));
            a.push(s.fps.to_string().into());
            a
        }
        Input::Screen(_) => ["-hide_banner", "-loglevel", "error", "-y"].map(OsString::from).into(),
    };
    // the summary of the input carries the time of the first picture
    a.splice(1..3, ["-nostats", "-loglevel", "info"].map(OsString::from));
    let (w, h) = video_size(r, s.max_height);
    let mut filters = Vec::new();
    if (w, h) != (r.w, r.h) {
        filters.push(format!("scale={w}:{h}"));
    }
    if w < MIN_VIDEO || h < MIN_VIDEO {
        filters.push(format!("pad={}:{}:-1:-1", w.max(MIN_VIDEO), h.max(MIN_VIDEO)));
    }
    if let Input::Screen(on) = input {
        filters.insert(0, screen_filter(r, on, &s));
        a.extend(["-filter_complex".into(), filters.join(",").into()]);
    } else if !filters.is_empty() {
        a.extend(["-vf".into(), filters.join(",").into()]);
    }
    a.push("-an".into());
    // output side: the safety limits end the file cleanly on their own
    a.extend(["-t".into(), secs.to_string().into()]);
    a.extend(["-fs".into(), MAX_BYTES.to_string().into()]);
    a.extend(["-c:v", "libopenh264", "-b:v"].map(OsString::from));
    a.push(format!("{}k", bitrate_bps(w, h, s.fps, &s.video_quality) / 1000).into());
    a.extend(["-pix_fmt", "yuv420p", "-f", "mp4", "-movflags", "+faststart"].map(OsString::from));
    a.push(out.into());
    a
}

/// ffmpeg arguments for one picture of `r`: PNG, or JPG with `jpg` as the quality.
pub fn shot_args(r: Rect, cursor: bool, jpg: Option<u8>, out: &Path) -> Vec<OsString> {
    let mut a = input_args(r, None, cursor);
    a.extend(["-frames:v", "1", "-update", "1"].map(OsString::from));
    if let Some(q) = jpg {
        a.extend(["-c:v", "mjpeg", "-pix_fmt", "yuvj420p", "-q:v"].map(OsString::from));
        a.push(jpg_qscale(q).to_string().into());
    }
    a.push(out.into());
    a
}

/// Where the control bar goes: bottom centre of `work`, the screen without the taskbar. It is
/// excluded from capture, so it may lie over the recorded area.
pub fn place_bar(work: Rect, (w, h): (u32, u32), gap: i32) -> (i32, i32) {
    let x = work.x + (work.w as i32 - w as i32) / 2;
    (x.max(work.x), (work.bottom() - h as i32 - gap).max(work.y))
}

/// Whether the bar would get into a recording of `area`. The margin leaves time to hide a bar
/// that is being dragged there.
pub fn bar_in_area(bar: Rect, area: Rect) -> bool {
    const M: i32 = 40;
    bar.x < area.right() + M && bar.right() > area.x - M && bar.y < area.bottom() + M && bar.bottom() > area.y - M
}

/// The red frame's window: `r` grown by gap and thickness on every side. The page draws only the
/// outermost `FRAME_W` pixels, so the recorded area stays free.
pub fn frame_window(r: Rect) -> Rect {
    let m = FRAME_GAP + FRAME_W;
    Rect { x: r.x - m as i32, y: r.y - m as i32, w: r.w + 2 * m, h: r.h + 2 * m }
}

/// ffmpeg.exe is not DPI aware; without this gdigrab reads scaled coordinates.
fn ffmpeg_cmd(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    c.current_dir(ffmpeg.parent().unwrap_or(Path::new(".")))
        .env("__COMPAT_LAYER", "HighDpiAware")
        .creation_flags(CREATE_NO_WINDOW);
    c
}

/// All recording children belong to one job object: when this process ends in any way, Windows
/// ends them too, so no ffmpeg keeps grabbing the screen.
fn job() -> Option<usize> {
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    *JOB.get_or_init(|| {
        // SAFETY: plain job object calls; the handle is kept for the life of the process.
        unsafe {
            let h = CreateJobObjectW(None, None).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .ok()?;
            Some(h.0 as usize)
        }
    })
}

pub fn join_job(child: &Child) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;
    if let Some(j) = job() {
        // SAFETY: both handles are valid; failure only means no orphan protection.
        unsafe {
            let _ = AssignProcessToJobObject(
                HANDLE(j as *mut _),
                HANDLE(child.as_raw_handle() as *mut _),
            );
        }
    }
}

/// One picture of `r` into `out` (PNG, or JPG when `jpg` is a quality).
pub fn shot(ffmpeg: &Path, r: Rect, cursor: bool, jpg: Option<u8>, out: &Path) -> Result<(), String> {
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| tx("err.folder", e))?;
    }
    run_ffmpeg(ffmpeg, shot_args(r, cursor, jpg, out), out)
}

/// Joins a video with the raw sound that started `skip` seconds before it.
fn sound_args(video: &Path, sound: &Path, skip: f64, out: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-y", "-i"].map(OsString::from).into();
    a.push(video.into());
    a.extend(["-ss", &format!("{:.3}", skip.max(0.0)), "-f", "s16le", "-ar", "48000", "-ac", "2", "-i"].map(OsString::from));
    a.push(sound.into());
    a.extend(["-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac", "-b:a", "160k", "-shortest"].map(OsString::from));
    a.extend(["-movflags", "+faststart", "-f", "mp4"].map(OsString::from));
    a.push(out.into());
    a
}

/// The clock time of the first picture, from the line ffmpeg prints about a live input or the one
/// that `screen_filter` prints.
fn first_frame(line: &str) -> Option<f64> {
    if let Some(l) = line.strip_prefix("[Eval @ ") {
        return l.split("] ").nth(1)?.trim().parse().ok();
    }
    line.split("Duration: N/A, start: ").nth(1)?.split(',').next()?.trim().parse().ok()
}

/// One ffmpeg run writing one file. Dropping it kills ffmpeg and removes the file.
struct Segment {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Holds the input instead of `stdin` when a window is recorded.
    feed: Option<Feed>,
    started: Instant,
    part: PathBuf,
    tail: Arc<Mutex<Vec<String>>>,
    done: bool,
    audio: Option<Audio>,
    /// Clock time of the first picture.
    first: Arc<Mutex<Option<f64>>>,
}

impl Segment {
    fn start(
        ffmpeg: &Path,
        r: Rect,
        input: &Input,
        s: &Settings,
        secs: u64,
        muted: &Arc<AtomicBool>,
        part: PathBuf,
    ) -> Result<Self, String> {
        let audio = if s.mic || s.system_audio {
            Some(audio::start(s.mic, s.system_audio, muted.clone(), &with_suffix(&part, ".pcm")).map_err(t)?)
        } else {
            None
        };
        let (stdin, feed) = match input {
            Input::Window(id) => {
                let (read, write) = grab::pipe((r.w, r.h)).map_err(|e| e.to_string())?;
                (Stdio::from(read), Some(Feed::start(*id, (r.w, r.h), s.clone().normalized().fps, s.cursor, write)))
            }
            _ => (Stdio::piped(), None),
        };
        let mut child = ffmpeg_cmd(ffmpeg)
            .args(build_args(r, input, s, secs, &part))
            .stdin(stdin)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| tx("err.ffmpeg_start", e))?;
        join_job(&child);
        let tail = Arc::new(Mutex::new(Vec::<String>::new()));
        let first = Arc::new(Mutex::new(None));
        if let Some(stderr) = child.stderr.take() {
            let (tail, first) = (tail.clone(), first.clone());
            std::thread::spawn(move || {
                use std::io::BufRead;
                for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Some(at) = first_frame(&l) {
                        *first.lock().unwrap() = Some(at);
                    }
                    let mut t = tail.lock().unwrap();
                    t.push(l.trim().to_string());
                    if t.len() > 4 {
                        t.remove(0);
                    }
                }
            });
        }
        let stdin = child.stdin.take();
        let mut seg = Segment { child, stdin, feed, started: Instant::now(), part, tail, done: false, audio, first };
        // the fast ways do not work on every computer: only a first picture proves it
        while !matches!(input, Input::Gdi) && seg.first.lock().unwrap().is_none() {
            if seg.started.elapsed() > FIRST_WAIT || seg.child.try_wait().ok().flatten().is_some() {
                std::thread::sleep(Duration::from_millis(40)); // the reader may still have the reason
                let why = seg.tail.lock().unwrap().join(" | ");
                return Err(why); // Drop ends ffmpeg
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        seg.started = Instant::now();
        Ok(seg)
    }

    /// Asks ffmpeg to finish with `q`, kills it after `STOP_WAIT`, and adds the sound. Returns
    /// the file, and false when the sound could not be added.
    fn finish(mut self, ffmpeg: &Path) -> Result<(PathBuf, bool), String> {
        self.feed = None; // sends the last picture and closes the input
        if let Some(mut si) = self.stdin.take() {
            let _ = si.write_all(b"q");
            let _ = si.flush();
        }
        let t0 = Instant::now();
        let mut clean = false;
        while !clean && t0.elapsed() < STOP_WAIT {
            clean = self.child.try_wait().ok().flatten().is_some();
            std::thread::sleep(Duration::from_millis(40)); // also lets the stderr reader drain
        }
        if !clean {
            // the file has no index and may not play, but it is the recording: keep it
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.done = true;
            return Err(tx("err.ffmpeg_hung", self.part.display()));
        }
        if file_len(&self.part) == 0 {
            let last = self.tail.lock().unwrap().last().cloned();
            return Err(last.unwrap_or_else(|| t("err.ffmpeg"))); // Drop removes the empty file
        }
        self.done = true;
        let part = self.part.clone();
        let Some(audio) = &mut self.audio else { return Ok((part, true)) };
        let skip = self.first.lock().unwrap().map_or(0.0, |at| at - audio.started);
        let mixed = with_suffix(&part, ".mix");
        let res = audio
            .finish()
            .map_err(|e| e.to_string())
            .and_then(|()| run_ffmpeg(ffmpeg, sound_args(&part, &audio.file, skip, &mixed), &mixed))
            .and_then(|()| std::fs::rename(&mixed, &part).map_err(|e| e.to_string()));
        if let Err(e) = &res {
            eprintln!("shutter: sound: {e}");
        }
        Ok((part, res.is_ok()))
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut p = p.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}

fn file_len(p: &Path) -> u64 {
    std::fs::metadata(p).map_or(0, |m| m.len())
}

/// A recording: one segment per stretch between pauses, joined when it stops.
pub struct Recording {
    seg: Option<Segment>,
    /// Finished segments, oldest first.
    parts: Vec<PathBuf>,
    /// Time in the finished segments.
    before: Duration,
    ffmpeg: PathBuf,
    rect: Rect,
    input: Input,
    settings: Settings,
    /// The microphone is silenced; holds across a pause.
    muted: Arc<AtomicBool>,
    dest: PathBuf,
    /// What went wrong without losing the recording.
    note: Option<String>,
}

/// A finished recording.
pub struct Saved {
    pub path: PathBuf,
    pub note: Option<String>,
}

/// Starts recording `r`, or the window by itself, into `<dir>\<stem>.mp4` (written as `.part` and
/// renamed when it is finished). Refuses with too little free space.
pub fn start(ffmpeg: &Path, r: Rect, window: Option<isize>, s: &Settings, dir: &Path, stem: &str) -> Result<Recording, String> {
    std::fs::create_dir_all(dir).map_err(|e| tx("err.folder", e))?;
    if free_bytes(dir).is_some_and(|f| f < MIN_FREE) {
        return Err(t("err.disk"));
    }
    let mut rec = Recording {
        seg: None,
        parts: Vec::new(),
        before: Duration::ZERO,
        ffmpeg: ffmpeg.into(),
        rect: r,
        input: Input::Gdi,
        settings: s.clone(),
        dest: dir.join(format!("{stem}.mp4")),
        note: None,
        muted: Arc::default(),
    };
    // the best way first; the old one works everywhere
    if let Some((id, (w, h))) = window.and_then(|id| Some((id, grab::window_size(id)?))) {
        (rec.input, rec.rect) = (Input::Window(id), Rect { w, h, ..r });
        match rec.resume() {
            Ok(()) => return Ok(rec),
            Err(e) => eprintln!("shutter: window capture: {e}"),
        }
        rec.rect = r;
    }
    if let Some(on) = grab::screen(r) {
        rec.input = Input::Screen(on);
        match rec.resume() {
            Ok(()) => return Ok(rec),
            Err(e) => eprintln!("shutter: screen capture: {e}"),
        }
    }
    rec.input = Input::Gdi;
    rec.resume()?;
    Ok(rec)
}

impl Recording {
    pub fn elapsed(&self) -> Duration {
        self.before + self.seg.as_ref().map_or(Duration::ZERO, |s| s.started.elapsed())
    }

    pub fn paused(&self) -> bool {
        self.seg.is_none()
    }

    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn toggle_mute(&self) {
        self.muted.fetch_xor(true, Ordering::Relaxed);
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// The window that is recorded by itself.
    pub fn window(&self) -> Option<isize> {
        if let Input::Window(id) = self.input { Some(id) } else { None }
    }

    /// Bytes written so far.
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|p| file_len(p)).sum::<u64>() + self.seg.as_ref().map_or(0, |s| file_len(&s.part))
    }

    /// ffmpeg has ended on its own (time or size limit reached, or it failed).
    pub fn has_ended(&mut self) -> bool {
        self.seg.as_mut().is_some_and(|s| s.child.try_wait().ok().flatten().is_some())
    }

    fn part(&self, suffix: &str) -> PathBuf {
        with_suffix(&self.dest, &format!(".part{suffix}"))
    }

    pub fn pause(&mut self) -> Result<(), String> {
        if let Some(seg) = self.seg.take() {
            self.before += seg.started.elapsed();
            let (part, sound) = seg.finish(&self.ffmpeg)?;
            self.parts.push(part);
            if !sound {
                self.note = Some(t("err.audio"));
            }
        }
        Ok(())
    }

    pub fn resume(&mut self) -> Result<(), String> {
        if self.seg.is_none() {
            let left = self.settings.max_secs().saturating_sub(self.before.as_secs()).max(1);
            let suffix = if self.parts.is_empty() { String::new() } else { (self.parts.len() + 1).to_string() };
            let part = self.part(&suffix);
            self.seg = Some(Segment::start(&self.ffmpeg, self.rect, &self.input, &self.settings, left, &self.muted, part)?);
        }
        Ok(())
    }

    /// Ends the recording and moves the file into place, converted when the settings ask for
    /// WebM or GIF. The MP4 stays when the conversion fails.
    pub fn stop(mut self) -> Result<Saved, String> {
        let ended = self.pause();
        if self.parts.is_empty() {
            return Err(ended.err().unwrap_or_else(|| t("err.ffmpeg")));
        }
        let whole = if self.parts.len() == 1 { self.parts[0].clone() } else { self.join()? };
        std::fs::rename(&whole, &self.dest).map_err(|e| e.to_string())?;
        for p in self.parts.drain(..) {
            let _ = std::fs::remove_file(p); // the joined ones; a single one has just been renamed
        }
        if let Err(e) = ended {
            self.note = Some(e);
        }
        let mut path = self.dest.clone();
        let fmt = self.settings.video_format.as_str();
        if fmt != "mp4" {
            let part = self.part("");
            let out = self.dest.with_extension(fmt);
            let res = run_ffmpeg(&self.ffmpeg, convert_args(&self.dest, fmt, &part), &part)
                .and_then(|()| std::fs::rename(&part, &out).map_err(|e| e.to_string()));
            match res {
                Ok(()) => {
                    let _ = std::fs::remove_file(&self.dest);
                    path = out;
                }
                Err(e) => self.note = Some(tx("err.convert", e)),
            }
        }
        Ok(Saved { path, note: self.note.take() })
    }

    /// Puts the segments one after the other without encoding again.
    fn join(&self) -> Result<PathBuf, String> {
        let list = self.part(".txt");
        let text: String =
            self.parts.iter().map(|p| format!("file '{}'\n", p.display().to_string().replace('\'', r"'\''"))).collect();
        std::fs::write(&list, text).map_err(|e| e.to_string())?;
        let out = self.part(".all");
        let mut a: Vec<OsString> =
            ["-hide_banner", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i"].map(OsString::from).into();
        a.push(list.clone().into());
        a.extend(["-c", "copy", "-movflags", "+faststart", "-f", "mp4"].map(OsString::from));
        a.push(out.clone().into());
        let res = run_ffmpeg(&self.ffmpeg, a, &out);
        let _ = std::fs::remove_file(list);
        res.map(|()| out)
    }

    /// Ends the recording and throws the files away.
    pub fn cancel(mut self) {
        self.seg = None; // Drop kills ffmpeg and removes its file
        for p in self.parts.drain(..) {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Writes the part of `from` between two times (seconds) to `out`, which has the same format.
/// The pictures are encoded again: a plain copy could only start at a key picture.
pub fn trim(ffmpeg: &Path, from: &Path, start: f64, end: f64, out: &Path) -> Result<(), String> {
    let i = probe(ffmpeg, from).ok_or_else(|| t("err.trim"))?;
    let end = end.min(i.secs);
    if !(start >= 0.0 && end - start >= 0.1) {
        return Err(t("err.trim"));
    }
    let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-y", "-ss"].map(OsString::from).into();
    a.extend([format!("{start:.3}").into(), "-i".into(), from.into(), "-t".into(), format!("{:.3}", end - start).into()]);
    if out.extension().is_some_and(|e| e.eq_ignore_ascii_case("webm")) {
        a.extend(WEBM.map(OsString::from));
    } else {
        let rate = bitrate_bps(i.w, i.h, i.fps.clamp(1.0, 60.0) as u8, "high") / 1000;
        a.extend(["-c:v", "libopenh264", "-b:v", &format!("{rate}k"), "-pix_fmt", "yuv420p"].map(OsString::from));
        a.extend(["-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart", "-f", "mp4"].map(OsString::from));
    }
    a.push(out.into());
    run_ffmpeg(ffmpeg, a, out)
}

const WEBM: [&str; 16] = [
    "-c:v", "libvpx-vp9", "-crf", "32", "-b:v", "0", "-deadline", "realtime", "-cpu-used", "6", "-row-mt", "1", "-c:a", "libopus", "-f", "webm",
];

fn convert_args(from: &Path, fmt: &str, out: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-hide_banner", "-loglevel", "error", "-y", "-i"].map(OsString::from).into();
    a.push(from.into());
    let rest: &[&str] = if fmt == "gif" {
        &["-vf", "fps=12,scale='min(iw,960)':-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse", "-f", "gif"]
    } else {
        &WEBM
    };
    a.extend(rest.iter().map(OsString::from));
    a.push(out.into());
    a
}

/// Runs ffmpeg to its end; `out` is removed when it fails.
fn run_ffmpeg(ffmpeg: &Path, args: Vec<OsString>, out: &Path) -> Result<(), String> {
    let child = ffmpeg_cmd(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tx("err.ffmpeg_start", e))?;
    join_job(&child);
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() && file_len(out) > 0 {
        return Ok(());
    }
    let _ = std::fs::remove_file(out);
    Err(String::from_utf8_lossy(&o.stderr).trim().lines().last().map_or_else(|| t("err.ffmpeg"), String::from))
}

/// What the library shows about a video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Info {
    pub secs: f64,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
}

pub fn probe(ffmpeg: &Path, file: &Path) -> Option<Info> {
    let o = ffmpeg_cmd(ffmpeg).args(["-hide_banner", "-i"]).arg(file).stdin(Stdio::null()).output().ok()?;
    parse_info(&String::from_utf8_lossy(&o.stderr))
}

/// Reads the summary ffmpeg prints about an input file.
fn parse_info(text: &str) -> Option<Info> {
    let time = text.split("Duration: ").nth(1)?.split(',').next()?;
    let secs = time.split(':').try_fold(0.0, |all, x| x.trim().parse::<f64>().ok().map(|x| all * 60.0 + x))?;
    let line = text.lines().find(|l| l.contains(" Video: "))?;
    let size = |s: &str| {
        let (w, h) = s.split_whitespace().next()?.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?))
    };
    let (w, h) = line.split(", ").find_map(size)?;
    let fps = line.split(", ").find_map(|s| s.trim().strip_suffix(" fps")?.parse().ok()).unwrap_or(0.0);
    Some(Info { secs, w, h, fps })
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: fn(i32, i32, u32, u32) -> Rect = |x, y, w, h| Rect { x, y, w, h };

    #[test]
    fn a_new_default_shortcut_gives_way() {
        let s = Settings { full_key: "ctrl+alt+d".into(), ..Settings::default() };
        assert_eq!(s.without_twin().again_key, "");
        assert_eq!(Settings::default().without_twin().again_key, "Ctrl+Alt+D");
    }

    #[test]
    fn a_video_is_trimmed_with_its_sound() {
        let ffmpeg = ffmpeg_exe();
        if !ffmpeg.is_file() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("a.mp4");
        let src = ["-f", "lavfi", "-i", "testsrc=s=320x240:r=30:d=4", "-f", "lavfi", "-i", "sine=d=4", "-c:v", "libopenh264", "-c:a", "aac"];
        assert!(ffmpeg_cmd(&ffmpeg).args(src).arg(&from).output().unwrap().status.success());
        for name in ["b.mp4", "b.webm"] {
            let out = dir.path().join(name);
            trim(&ffmpeg, &from, 1.05, 2.55, &out).unwrap();
            let i = probe(&ffmpeg, &out).unwrap();
            assert!((i.secs - 1.5).abs() < 0.1 && (i.w, i.h) == (320, 240), "{name} {i:?}");
            let o = ffmpeg_cmd(&ffmpeg).arg("-i").arg(&out).output().unwrap();
            assert!(String::from_utf8_lossy(&o.stderr).contains(" Audio: "), "{name}");
        }
        for (a, b) in [(2.0, 1.0), (-1.0, 1.0), (9.0, 10.0), (f64::NAN, 1.0)] {
            assert!(trim(&ffmpeg, &from, a, b, &dir.path().join("c.mp4")).is_err());
        }
        assert!(!dir.path().join("c.mp4").exists());
    }

    #[test]
    fn dpi_conversion_matrix() {
        for (scale, want) in [
            (1.0, R(100, 50, 400, 300)),
            (1.25, R(125, 63, 500, 375)),
            (1.5, R(150, 75, 600, 450)),
            (2.0, R(200, 100, 800, 600)),
        ] {
            assert_eq!(to_physical((0, 0), scale, (100.0, 50.0, 400.0, 300.0)), want, "{scale}");
        }
        assert_eq!(to_physical((2560, 0), 1.25, (80.0, 40.0, 160.0, 80.0)), R(2660, 50, 200, 100));
        assert_eq!(to_physical((-1920, 0), 1.0, (10.0, 20.0, 30.0, 40.0)), R(-1910, 20, 30, 40));
        assert_eq!(to_physical((0, 0), 1.0, (100.0, 100.0, -40.0, -30.0)), R(60, 70, 40, 30));
    }

    #[test]
    fn mixed_dpi_uses_the_real_page_width() {
        assert!((effective_scale(1.0, 2560, 2048.0) - 1.25).abs() < 1e-9);
        assert_eq!(effective_scale(1.25, 2560, 2048.0), 1.25);
        assert_eq!(effective_scale(1.5, 1920, 0.0), 1.5);
        assert_eq!(effective_scale(1.75, 2560, 1463.0), 1.75);
    }

    #[test]
    fn fit_rounds_even_clamps_and_enforces_minimum() {
        let screen = R(0, 0, 2560, 1440);
        assert_eq!(fit_rect(R(10, 10, 301, 201), screen), Some(R(10, 10, 300, 200)));
        assert_eq!(fit_rect(R(2500, 0, 200, 100), screen), Some(R(2500, 0, 60, 100)));
        assert_eq!(fit_rect(R(2400, 0, 400, 100), screen), Some(R(2400, 0, 160, 100)));
        assert_eq!(fit_rect(R(7, 7, 1, 3), screen), Some(R(7, 7, 2, 2)));
        assert_eq!(fit_rect(R(2559, 0, 9, 9), screen), Some(R(2558, 0, 2, 8)));
        assert_eq!(fit_rect(R(5000, 0, 200, 200), screen), None);
        assert_eq!(cut_rect(R(10, 10, 1, 3), screen), Some(R(10, 10, 1, 3)));
        assert_eq!(cut_rect(R(2559, 0, 9, 9), screen), Some(R(2559, 0, 1, 9)));
        assert_eq!(cut_rect(R(10, 10, 0, 3), screen), None);
        let left = R(-1920, 0, 1920, 1080);
        assert_eq!(fit_rect(R(-1000, 100, 640, 360), left), Some(R(-1000, 100, 640, 360)));
    }

    fn strings(a: Vec<OsString>) -> Vec<String> {
        a.iter().map(|x| x.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn video_args_have_offsets_limits_and_order() {
        let out = Path::new(r"C:\My Videos\a.mp4.part");
        let a = strings(build_args(R(-1920, 40, 640, 360), &Input::Gdi, &Settings::default(), 600, out));
        let has = |w: &[&str]| a.windows(w.len()).any(|x| x == w);
        assert!(has(&["-f", "gdigrab", "-framerate", "15"]));
        assert!(has(&["-draw_mouse", "1", "-offset_x", "-1920", "-offset_y", "40"]));
        assert!(has(&["-video_size", "640x360", "-i", "desktop"]));
        assert!(has(&["-t", "600", "-fs", "2147483648"]));
        assert!(has(&["-c:v", "libopenh264", "-b:v", "1000k"]));
        assert!(!a.contains(&"-nostdin".to_string()), "stdin carries q");
        assert_eq!(a.last().unwrap(), r"C:\My Videos\a.mp4.part");
        let on = Input::Screen(Screen { number: 1, corner: (-1920, 0) });
        let f = strings(build_args(R(-1900, 40, 640, 1440), &on, &Settings { max_height: 720, ..Settings::default() }, 5, out));
        let f = &f[f.iter().position(|x| x == "-filter_complex").unwrap() + 1];
        assert!(f.starts_with("ddagrab=output_idx=1:framerate=15:draw_mouse=1:offset_x=20:offset_y=40:video_size=640x1440,"), "{f}");
        assert!(f.ends_with(",scale=320:720"), "{f}");
        assert_eq!(first_frame("[Eval @ 0000005f13dfec60] 1798117264.776786"), Some(1798117264.776786));
        let pos = |k: &str| a.iter().position(|x| x == k).unwrap();
        assert!(pos("-offset_x") < pos("-i") && pos("-i") < pos("-t") && pos("-t") < pos("-c:v"));
    }

    #[test]
    fn a_smaller_size_and_the_sound_set_the_arguments() {
        let s = Settings { max_height: 720, ..Settings::default() };
        let a = strings(build_args(R(0, 0, 1920, 1080), &Input::Gdi, &s, 5, Path::new("a")));
        let has = |w: &[&str]| a.windows(w.len()).any(|x| x == w);
        assert!(has(&["-vf", "scale=1280:720"]) && has(&["-nostats", "-loglevel", "info"]));
        let a = strings(sound_args(Path::new("v"), Path::new("p"), 0.25, Path::new("o")));
        let has = |w: &[&str]| a.windows(w.len()).any(|x| x == w);
        assert!(has(&["-i", "v", "-ss", "0.250", "-f", "s16le"]) && has(&["-i", "p", "-map", "0:v"]));
        assert_eq!(first_frame("  Duration: N/A, start: 1766395623.250000, bitrate: 1 kb/s"), Some(1766395623.25));
        let a = strings(build_args(R(0, 0, 4, 1440), &Input::Gdi, &s, 5, Path::new("a")));
        assert!(a.windows(2).any(|x| x == ["-vf", "scale=2:720,pad=16:720:-1:-1"]));
        assert_eq!(video_size(R(0, 0, 1000, 500), 720), (1000, 500));
        assert_eq!(video_size(R(0, 0, 2561, 1441), 1080).1, 1080);
    }

    #[test]
    fn reads_the_file_summary() {
        let text = "  Duration: 00:01:02.50, start: 0.000000, bitrate: 10 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 1280x720 [SAR 1:1 DAR 16:9], 9 kb/s, 29.97 fps, 30 tbr\n";
        assert_eq!(parse_info(text), Some(Info { secs: 62.5, w: 1280, h: 720, fps: 29.97 }));
        assert_eq!(parse_info("nope"), None);
    }

    #[test]
    fn shot_args_take_one_frame() {
        let a = strings(shot_args(R(0, 0, 100, 80), false, None, Path::new("a.png")));
        let has = |w: &[&str]| a.windows(w.len()).any(|x| x == w);
        assert!(has(&["-draw_mouse", "0"]) && has(&["-frames:v", "1", "-update", "1"]));
        assert!(!a.contains(&"-framerate".to_string()) && !a.contains(&"mjpeg".to_string()));
        assert_eq!(a.last().unwrap(), "a.png");
        let j = strings(shot_args(R(0, 0, 100, 80), true, Some(100), Path::new("a.jpg")));
        assert!(j.windows(2).any(|x| x == ["-q:v", "2"]) && j.contains(&"mjpeg".to_string()));
        assert_eq!(jpg_qscale(1), 31);
        assert_eq!(jpg_qscale(90), 4);
    }

    #[test]
    fn bitrate_scales_with_size_and_stays_in_range() {
        assert_eq!(bitrate_bps(64, 64, 10, "medium"), 1_000_000);
        assert_eq!(bitrate_bps(1920, 1080, 15, "medium"), 4_665_600);
        assert_eq!(bitrate_bps(1920, 1080, 15, "max"), 15_552_000);
        assert!(bitrate_bps(1920, 1080, 15, "low") < bitrate_bps(1920, 1080, 15, "high"));
        assert_eq!(bitrate_bps(7680, 4320, 60, "max"), 40_000_000);
    }

    #[test]
    fn settings_are_clamped_and_partial_files_read() {
        let s = Settings { fps: 99, max_minutes: 0, shot_format: "bmp".into(), shot_name: " ".into(), jpg_quality: 1, ..Settings::default() }.normalized();
        assert_eq!((s.fps, s.max_minutes, s.max_secs()), (60, 1, 60));
        assert_eq!((s.shot_format.as_str(), s.shot_name.as_str(), s.jpg_quality), ("png", DEFAULT_SHOT_NAME, 10));
        assert_eq!(s.jpg(), None);
        let d: Settings = serde_json::from_str(r#"{"fps":10}"#).unwrap();
        assert_eq!((d.fps, d.cursor), (10, true));
    }

    #[test]
    fn names_fill_tokens_and_stay_unique() {
        let t = Now { year: 2026, month: 11, day: 8, hour: 14, minute: 25, second: 30 };
        assert_eq!(render_name("ss-{tarih}-{saat}", &t, 1), "ss-2026-11-08-142530");
        assert_eq!(render_name("{yıl}{ay}{gün} #{sayaç}", &t, 7), "20261108 #7");
        assert_eq!(render_name("{year}{month}{day} #{n} {date}-{time}", &t, 7), "20261108 #7 2026-11-08-142530");
        assert_eq!(render_name("a/b:c*", &t, 1), "a_b_c_");
        assert_eq!(render_name("  .. ", &t, 1), "capture");
        let d = tempfile::tempdir().unwrap();
        assert_eq!(unique_stem(d.path(), "shot-{sayaç}", "png"), "shot-1");
        std::fs::write(d.path().join("shot-1.png"), b"x").unwrap();
        std::fs::write(d.path().join("shot-2.png"), b"x").unwrap();
        assert_eq!(unique_stem(d.path(), "shot-{sayaç}", "png"), "shot-3");
        // a name without a counter gets a suffix after a clash
        std::fs::write(d.path().join("fixed.png"), b"x").unwrap();
        assert_eq!(unique_stem(d.path(), "fixed", "png"), "fixed-2");
        assert_eq!(unique_stem(d.path(), "fixed", "jpg"), "fixed");
    }

    #[test]
    fn print_screen_listens_to_everything_but_the_excluded() {
        let mut s = Settings { print_skip: vec!["shift+alt+printscreen".into(), "junk".into()], ..Settings::default() };
        assert!(s.print_keys().is_empty(), "off by default");
        s.print_any = true;
        s.full_key = "Ctrl+PrintScreen".into();
        let s = s.normalized();
        assert_eq!(s.print_skip, ["Alt+Shift+PrintScreen"]);
        let k = s.print_keys();
        assert_eq!(k.len(), 14);
        for on in ["PrintScreen", "Shift+PrintScreen", "Ctrl+Alt+Shift+Super+PrintScreen"] {
            assert!(k.iter().any(|x| x == on), "{on}");
        }
        assert!(!k.iter().any(|x| x == "Alt+Shift+PrintScreen" || x == "Ctrl+PrintScreen"));
    }

    #[test]
    fn every_part_of_sharing_can_be_off() {
        let url = "https://ss.example.com".into();
        let mut s = Settings { upload_url: url, upload_auto: true, upload_auto_video: true, ..Settings::default() };
        assert!(!s.may_upload(false) && !s.may_upload(true) && !s.uploads_itself(false), "off by default");
        s.upload_on = true;
        assert!(s.uploads_itself(false) && s.uploads_itself(true));
        s.upload_videos = false;
        assert!(!s.may_upload(true) && !s.uploads_itself(true) && s.uploads_itself(false));
        s.upload_auto = false;
        assert!(s.may_upload(false) && !s.uploads_itself(false));
        s.upload_url.clear();
        assert!(!s.may_upload(false));
    }

    #[test]
    fn bar_is_hidden_only_over_the_area() {
        let bar = R(730, 968, 460, 48);
        assert!(bar_in_area(bar, R(0, 0, 1920, 1080)));
        assert!(bar_in_area(bar, R(200, 200, 800, 740)), "close counts");
        assert!(!bar_in_area(bar, R(200, 200, 800, 500)) && !bar_in_area(bar, R(1920, 0, 1920, 1080)));
    }

    #[test]
    fn bar_sits_above_the_taskbar() {
        assert_eq!(place_bar(R(0, 0, 1920, 1032), (460, 48), 16), (730, 968));
        assert_eq!(place_bar(R(-1280, 40, 1280, 984), (460, 48), 16), (-870, 960));
        assert_eq!(place_bar(R(0, 0, 400, 40), (460, 48), 16), (0, 0), "never off the top left");
    }

    #[test]
    fn frame_surrounds_the_area_without_touching_it() {
        assert_eq!(frame_window(R(100, 100, 640, 360)), R(95, 95, 650, 370));
    }

    /// Real capture, when ffmpeg is installed (skipped otherwise): a PNG, a 2 s MP4, a cancel.
    #[test]
    fn captures_for_real_when_ffmpeg_is_there() {
        let exe = ffmpeg_exe();
        if !exe.is_file() {
            eprintln!("skipped: no ffmpeg at {}", exe.display());
            return;
        }
        let d = tempfile::tempdir().unwrap();
        shot(&exe, R(0, 0, 320, 240), true, None, &d.path().join("s.png")).unwrap();
        shot(&exe, R(0, 0, 320, 240), true, Some(80), &d.path().join("s.jpg")).unwrap();
        assert!(d.path().join("s.jpg").metadata().unwrap().len() > 0);
        assert!(d.path().join("s.png").metadata().unwrap().len() > 0);
        let s = Settings::default();
        let rec = start(&exe, R(0, 0, 320, 240), None, &s, d.path(), "t").unwrap();
        std::thread::sleep(Duration::from_secs(2));
        let out = rec.stop().unwrap().path;
        assert_eq!(out, d.path().join("t.mp4"));
        assert!(!d.path().join("t.mp4.part").exists());
        assert!(out.metadata().unwrap().len() > 1000);
        // two stretches around a pause, with sound, become one file
        let s = Settings { system_audio: std::env::var_os("SHUTTER_NO_AUDIO").is_none(), ..s };
        let mut rec = start(&exe, R(0, 0, 800, 500), None, &s, d.path(), "o'p").unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        rec.pause().unwrap();
        assert!(rec.paused());
        rec.resume().unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let Saved { path: out, note } = rec.stop().unwrap();
        assert_eq!(note, None);
        let i = probe(&exe, &out).unwrap();
        assert!((2.0..4.5).contains(&i.secs) && (i.w, i.h) == (800, 500), "{i:?}");
        // sound must not cost pictures
        assert!(i.fps > 12.0, "{i:?}");
        for fmt in ["gif", "webm"] {
            let part = d.path().join("conv");
            run_ffmpeg(&exe, convert_args(&out, fmt, &part), &part).unwrap();
        }
        std::fs::remove_file(d.path().join("conv")).unwrap();
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 4, "no leftovers");
        // the smallest area
        let rec = start(&exe, R(10, 10, 2, 2), None, &s, d.path(), "tiny").unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        let i = probe(&exe, &rec.stop().unwrap().path).unwrap();
        assert_eq!((i.w, i.h), (16, 16));
        let rec = start(&exe, R(0, 0, 320, 240), None, &s, d.path(), "c").unwrap();
        std::thread::sleep(Duration::from_millis(500));
        rec.cancel();
        assert!(!d.path().join("c.mp4").exists() && !d.path().join("c.mp4.part").exists());
    }

    /// Records for a few seconds what the variables say and prints what came out:
    /// `cargo test measure_recording -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a window to record"]
    fn measure_recording() {
        let var = |k: &str| std::env::var(k).ok();
        let window = var("SHUTTER_HWND").and_then(|v| v.parse().ok());
        let n: Vec<i32> = var("SHUTTER_AREA").unwrap_or("0,0,1280,720".into()).split(',').map(|v| v.parse().unwrap()).collect();
        let r = R(n[0], n[1], n[2] as u32, n[3] as u32);
        let s = Settings { fps: 60, video_quality: "max".into(), system_audio: var("SHUTTER_SOUND").is_some(), ..Settings::default() };
        let mut rec = start(&ffmpeg_exe(), r, window, &s, Path::new(&var("SHUTTER_OUT").unwrap()), &var("SHUTTER_NAME").unwrap()).unwrap();
        println!("RECORDING");
        let way = match rec.input {
            Input::Window(_) => "window",
            Input::Screen(_) => "screen",
            Input::Gdi => "gdi",
        };
        let secs = var("SHUTTER_SECS").and_then(|v| v.parse().ok()).unwrap_or(4.0);
        if var("SHUTTER_PAUSE").is_some() {
            std::thread::sleep(Duration::from_secs_f64(secs / 2.0));
            rec.pause().unwrap();
            rec.resume().unwrap();
            std::thread::sleep(Duration::from_secs_f64(secs / 2.0));
        } else {
            std::thread::sleep(Duration::from_secs_f64(secs));
        }
        let (ended, before) = (rec.has_ended(), rec.elapsed());
        let saved = rec.stop().unwrap();
        println!("{way}: {before:?}, ended by itself {ended}, {:?}, {:?}", probe(&ffmpeg_exe(), &saved.path), saved.note);
    }
}
