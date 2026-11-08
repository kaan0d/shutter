//! Capture core: ffmpeg's gdigrab writes an H.264 MP4 or one PNG of a screen area.
//! Pure parts (rectangles, DPI, arguments) are tested; `start` and `shot` spawn ffmpeg.
//! The windows around it (picker, control bar, red frame) are in `ui.rs`.

use std::ffi::OsString;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const APP_NAME: &str = "shutter";
/// Smallest captured side in physical pixels.
pub const MIN_SIDE: u32 = 64;
/// A recording does not start with less free space than this (bytes).
pub const MIN_FREE: u64 = 1 << 30;
/// ffmpeg stops the file itself at this size (bytes).
pub const MAX_BYTES: u64 = 2 << 30;
/// How long `q` gets to finish the file before ffmpeg is killed.
const STOP_WAIT: Duration = Duration::from_secs(20);
/// Red frame: gap between the recorded area and the frame, and the frame's thickness (physical
/// pixels). The gap keeps the frame out of the picture.
pub const FRAME_GAP: u32 = 3;
pub const FRAME_W: u32 = 2;

/// Pixels on the virtual desktop (physical), the unit gdigrab works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(data_dir().join("settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .unwrap_or_default()
            .normalized()
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(data_dir().join("settings.json"), json).map_err(|e| e.to_string())
    }

    pub fn normalized(mut self) -> Self {
        let d = Settings::default();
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
        self.shot_key = self.shot_key.trim().to_string();
        self.video_key = self.video_key.trim().to_string();
        self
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

/// `%LOCALAPPDATA%\capture`: settings, ffmpeg, webview profile.
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_NAME)
}

pub fn ffmpeg_exe() -> PathBuf {
    data_dir().join("ffmpeg").join("ffmpeg.exe")
}

pub enum Known {
    Videos,
    Pictures,
}

fn known_dir(k: Known) -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Pictures, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };
    let (id, fallback) = match k {
        Known::Videos => (&FOLDERID_Videos, "Videos"),
        Known::Pictures => (&FOLDERID_Pictures, "Pictures"),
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

/// Fills a name template: {tarih} 2026-11-08, {saat} 142530, {yıl} {ay} {gün}, {sayaç} `n`.
/// Characters Windows does not allow in a file name become `_`.
pub fn render_name(template: &str, t: &Now, n: u32) -> String {
    let name = template
        .replace("{tarih}", &format!("{:04}-{:02}-{:02}", t.year, t.month, t.day))
        .replace("{saat}", &format!("{:02}{:02}{:02}", t.hour, t.minute, t.second))
        .replace("{yıl}", &format!("{:04}", t.year))
        .replace("{ay}", &format!("{:02}", t.month))
        .replace("{gün}", &format!("{:02}", t.day))
        .replace("{sayaç}", &n.to_string());
    let clean: String = name
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_end_matches('.').trim().to_string();
    if clean.is_empty() { "capture".into() } else { clean }
}

/// A file name (no extension) from `template` that is not taken in `dir`: with {sayaç} the first
/// free number, otherwise "-2", "-3" ... after a clash.
pub fn unique_stem(dir: &Path, template: &str, ext: &str) -> String {
    let t = now();
    let counted = template.contains("{sayaç}");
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

/// `r` cut to `bounds`, sides even, at least `MIN_SIDE`; None when nothing usable is left.
pub fn fit_rect(r: Rect, bounds: Rect) -> Option<Rect> {
    let x0 = r.x.max(bounds.x);
    let y0 = r.y.max(bounds.y);
    let x1 = r.right().min(bounds.right());
    let y1 = r.bottom().min(bounds.bottom());
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (w, h) = (even_down((x1 - x0) as u32), even_down((y1 - y0) as u32));
    (w >= MIN_SIDE && h >= MIN_SIDE).then_some(Rect { x: x0, y: y0, w, h })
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

/// ffmpeg arguments (without the program name) for recording `r` into `out`.
pub fn build_args(r: Rect, s: &Settings, out: &Path) -> Vec<OsString> {
    let s = s.clone().normalized();
    let mut a = input_args(r, Some(s.fps), s.cursor);
    // output side: the safety limits end the file cleanly on their own
    a.extend(["-t".into(), s.max_secs().to_string().into()]);
    a.extend(["-fs".into(), MAX_BYTES.to_string().into()]);
    a.extend(["-an", "-c:v", "libopenh264", "-b:v"].map(OsString::from));
    a.push(format!("{}k", bitrate_bps(r.w, r.h, s.fps, &s.video_quality) / 1000).into());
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

/// Where the control bar goes: outside the red frame, below the area, else above, right, left.
/// `bounds` is the screen the area is on; None when it fits nowhere.
pub fn place_bar(region: Rect, bar: (u32, u32), bounds: Rect) -> Option<(i32, i32)> {
    let gap = (FRAME_GAP + FRAME_W + 8) as i32;
    let (bw, bh) = (bar.0 as i32, bar.1 as i32);
    let cx = (region.x + region.w as i32 / 2 - bw / 2)
        .clamp(bounds.x, (bounds.right() - bw).max(bounds.x));
    let cy = region.y;
    let cands = [
        (cx, region.bottom() + gap),
        (cx, region.y - gap - bh),
        (region.right() + gap, cy),
        (region.x - gap - bw, cy),
    ];
    cands.into_iter().find(|&(x, y)| {
        x >= bounds.x && y >= bounds.y && x + bw <= bounds.right() && y + bh <= bounds.bottom()
    })
}

/// Fallback when the bar fits outside nowhere (a whole-screen recording): bottom centre inside
/// the area. The bar window is excluded from capture, so it does not show up in the video.
pub fn place_bar_inside(region: Rect, bar: (u32, u32)) -> (i32, i32) {
    let (bw, bh) = (bar.0 as i32, bar.1 as i32);
    let x = (region.x + (region.w as i32 - bw) / 2).max(region.x);
    let y = (region.bottom() - bh - 24).max(region.y);
    (x, y)
}

/// The red frame's window: `r` grown by gap and thickness on every side, and the hole (relative
/// to that window) that is cut out so the window never covers the recorded area.
pub fn frame_window(r: Rect) -> (Rect, Rect) {
    let g = FRAME_GAP as i32;
    let m = g + FRAME_W as i32;
    let outer = Rect {
        x: r.x - m,
        y: r.y - m,
        w: r.w + 2 * m as u32,
        h: r.h + 2 * m as u32,
    };
    let hole = Rect {
        x: FRAME_W as i32,
        y: FRAME_W as i32,
        w: r.w + 2 * g as u32,
        h: r.h + 2 * g as u32,
    };
    (outer, hole)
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

fn join_job(child: &Child) {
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
        std::fs::create_dir_all(d).map_err(|e| format!("klasör açılamadı: {e}"))?;
    }
    let o = ffmpeg_cmd(ffmpeg)
        .args(shot_args(r, cursor, jpg, out))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg başlamadı: {e}"))?;
    if o.status.success() && out.metadata().is_ok_and(|m| m.len() > 0) {
        return Ok(());
    }
    let _ = std::fs::remove_file(out);
    Err(String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("ffmpeg hata verdi").to_string())
}

/// A running recording.
pub struct Recording {
    child: Child,
    stdin: Option<ChildStdin>,
    started: Instant,
    part: PathBuf,
    dest: PathBuf,
    tail: Arc<Mutex<Vec<String>>>,
    done: bool,
}

/// Starts recording `r` into `<dir>\<stem>.mp4` (written as `.part` and renamed when it is
/// finished). Refuses with too little free space.
pub fn start(ffmpeg: &Path, r: Rect, s: &Settings, dir: &Path, stem: &str) -> Result<Recording, String> {
    if r.w < MIN_SIDE || r.h < MIN_SIDE {
        return Err("alan çok küçük".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("klasör açılamadı: {e}"))?;
    if free_bytes(dir).is_some_and(|f| f < MIN_FREE) {
        return Err("diskte 1 GB'dan az yer var".into());
    }
    let dest = dir.join(format!("{stem}.mp4"));
    let part = dir.join(format!("{stem}.mp4.part"));
    let mut child = ffmpeg_cmd(ffmpeg)
        .args(build_args(r, s, &part))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg başlamadı: {e}"))?;
    join_job(&child);
    let tail = Arc::new(Mutex::new(Vec::<String>::new()));
    if let Some(stderr) = child.stderr.take() {
        let tail = tail.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap();
                t.push(l.trim().to_string());
                if t.len() > 4 {
                    t.remove(0);
                }
            }
        });
    }
    let stdin = child.stdin.take();
    Ok(Recording {
        child,
        stdin,
        started: Instant::now(),
        part,
        dest,
        tail,
        done: false,
    })
}

impl Recording {
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Bytes written so far.
    pub fn size(&self) -> u64 {
        std::fs::metadata(&self.part).map_or(0, |m| m.len())
    }

    /// ffmpeg has ended on its own (time or size limit reached, or it failed).
    pub fn has_ended(&mut self) -> bool {
        self.child.try_wait().ok().flatten().is_some()
    }

    fn last_error(&self) -> String {
        self.tail.lock().unwrap().last().cloned().unwrap_or_default()
    }

    /// Asks ffmpeg to finish with `q`; kills it after `STOP_WAIT`. True when it ended by itself.
    fn finish_child(&mut self) -> bool {
        if let Some(mut si) = self.stdin.take() {
            let _ = si.write_all(b"q");
            let _ = si.flush();
        }
        let t0 = Instant::now();
        while t0.elapsed() < STOP_WAIT {
            if self.child.try_wait().ok().flatten().is_some() {
                self.done = true;
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.done = true;
        false
    }

    /// Ends the recording and moves the file into place. A killed file has no index at the end
    /// and is removed.
    pub fn stop(mut self) -> Result<PathBuf, String> {
        let clean = self.finish_child();
        std::thread::sleep(Duration::from_millis(50)); // let the stderr reader drain
        if !clean {
            // the file has no index and may not play, but it is the recording: keep it
            return Err(format!("ffmpeg kapanmadı; yarım dosya saklandı: {}", self.part.display()));
        }
        if self.size() == 0 {
            let _ = std::fs::remove_file(&self.part);
            return Err(self.last_error());
        }
        std::fs::rename(&self.part, &self.dest).map_err(|e| e.to_string())?;
        Ok(self.dest.clone())
    }

    /// Ends the recording and throws the file away.
    pub fn cancel(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.done = true;
        let _ = std::fs::remove_file(&self.part);
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_file(&self.part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: fn(i32, i32, u32, u32) -> Rect = |x, y, w, h| Rect { x, y, w, h };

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
        assert_eq!(fit_rect(R(2500, 0, 200, 100), screen), None);
        assert_eq!(fit_rect(R(2400, 0, 400, 100), screen), Some(R(2400, 0, 160, 100)));
        assert_eq!(fit_rect(R(0, 0, 63, 200), screen), None);
        assert_eq!(fit_rect(R(5000, 0, 200, 200), screen), None);
        let left = R(-1920, 0, 1920, 1080);
        assert_eq!(fit_rect(R(-1000, 100, 640, 360), left), Some(R(-1000, 100, 640, 360)));
    }

    fn strings(a: Vec<OsString>) -> Vec<String> {
        a.iter().map(|x| x.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn video_args_have_offsets_limits_and_order() {
        let out = Path::new(r"C:\My Videos\a.mp4.part");
        let a = strings(build_args(R(-1920, 40, 640, 360), &Settings::default(), out));
        let has = |w: &[&str]| a.windows(w.len()).any(|x| x == w);
        assert!(has(&["-f", "gdigrab", "-framerate", "15"]));
        assert!(has(&["-draw_mouse", "1", "-offset_x", "-1920", "-offset_y", "40"]));
        assert!(has(&["-video_size", "640x360", "-i", "desktop"]));
        assert!(has(&["-t", "600", "-fs", "2147483648"]));
        assert!(has(&["-c:v", "libopenh264", "-b:v", "1000k"]));
        assert!(!a.contains(&"-nostdin".to_string()), "stdin carries q");
        assert_eq!(a.last().unwrap(), r"C:\My Videos\a.mp4.part");
        let pos = |k: &str| a.iter().position(|x| x == k).unwrap();
        assert!(pos("-offset_x") < pos("-i") && pos("-i") < pos("-t") && pos("-t") < pos("-c:v"));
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
    fn bar_stays_outside_the_frame_and_inside_the_screen() {
        let screen = R(0, 0, 1920, 1080);
        let bar = (300, 48);
        let region = R(500, 300, 640, 360);
        assert_eq!(place_bar(region, bar, screen), Some((670, 673)));
        let low = R(500, 700, 640, 340);
        let (_, y) = place_bar(low, bar, screen).unwrap();
        assert!(y + 48 <= 700 - (FRAME_GAP + FRAME_W) as i32);
        assert_eq!(place_bar(screen, bar, screen), None);
        let tall = R(0, 0, 400, 1080);
        for r in [region, low, tall] {
            let (x, y) = place_bar(r, bar, screen).unwrap();
            let (outer, _) = frame_window(r);
            let overlap = x < outer.right() && x + 300 > outer.x && y < outer.bottom() && y + 48 > outer.y;
            assert!(!overlap, "{r:?}");
        }
        let (x, y) = place_bar_inside(screen, bar);
        assert!(x >= 0 && y >= 0 && x + 300 <= 1920 && y + 48 <= 1080);
    }

    #[test]
    fn frame_surrounds_the_area_without_touching_it() {
        let r = R(100, 100, 640, 360);
        let (outer, hole) = frame_window(r);
        assert_eq!(outer, R(95, 95, 650, 370));
        let (hx, hy) = (outer.x + hole.x, outer.y + hole.y);
        assert_eq!((hx, hy), (97, 97));
        assert_eq!(hx + hole.w as i32, r.right() + FRAME_GAP as i32);
        assert_eq!(hy + hole.h as i32, r.bottom() + FRAME_GAP as i32);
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
        let rec = start(&exe, R(0, 0, 320, 240), &s, d.path(), "t").unwrap();
        std::thread::sleep(Duration::from_secs(2));
        let out = rec.stop().unwrap();
        assert_eq!(out, d.path().join("t.mp4"));
        assert!(!d.path().join("t.mp4.part").exists());
        assert!(out.metadata().unwrap().len() > 1000);
        let rec = start(&exe, R(0, 0, 320, 240), &s, d.path(), "c").unwrap();
        std::thread::sleep(Duration::from_millis(500));
        rec.cancel();
        assert!(!d.path().join("c.mp4").exists() && !d.path().join("c.mp4.part").exists());
    }
}
