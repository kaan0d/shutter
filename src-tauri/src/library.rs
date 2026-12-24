//! The captures on disk and what the pages do with them, and the settings commands.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use image::DynamicImage;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use serde::Serialize;
use tauri::ipc::{InvokeBody, Request};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::upload::Links;
use crate::capture::{self, Settings};
use crate::i18n::{self, t, tx};
use crate::ui::{self, settings};
use crate::win;

#[derive(Serialize)]
pub struct Item {
    name: String,
    path: String,
    video: bool,
    /// Last write, milliseconds since 1970.
    time: u64,
    bytes: u64,
    /// Pixels of a picture; 0 for videos, see `probe`.
    w: u32,
    h: u32,
    /// Its address on the user's server.
    link: Option<String>,
    /// The server has this file, maybe as it was before an edit.
    shared: bool,
}

#[derive(Serialize)]
pub struct Library {
    items: Vec<Item>,
    /// Free bytes on the drive of the videos.
    free: Option<u64>,
}

fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension().is_some_and(|x| exts.iter().any(|e| x.eq_ignore_ascii_case(e)))
}

pub fn is_video(p: &Path) -> bool {
    has_ext(p, &capture::VIDEO_EXTS)
}

/// All captures of both folders, newest first.
#[tauri::command(async)]
pub fn library(app: AppHandle) -> Result<Library, String> {
    let s = settings(&app);
    let links = Links::load();
    let mut items = Vec::new();
    for (dir, exts, video) in
        [(s.video_dir(), &capture::VIDEO_EXTS, true), (s.shot_dir(), &capture::SHOT_EXTS, false)]
    {
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", tx("err.read_folder", dir.display()))),
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(m) = e.metadata() else { continue };
            if !m.is_file() || !has_ext(&p, exts) || e.file_name().to_string_lossy().starts_with(PART) {
                continue;
            }
            let (w, h) = if video { (0, 0) } else { image::image_dimensions(&p).unwrap_or_default() };
            items.push(Item {
                name: e.file_name().to_string_lossy().into_owned(),
                path: p.to_string_lossy().into_owned(),
                video,
                time: m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64),
                bytes: m.len(),
                w,
                h,
                link: links.of(&p),
                shared: links.any(&p).is_some(),
            });
        }
    }
    items.sort_by_key(|i| std::cmp::Reverse(i.time));
    Ok(Library { items, free: capture::free_bytes(&s.video_dir()) })
}

/// Length, size and frame rate of a video. Remembered, since each look starts ffmpeg.
#[tauri::command(async)]
pub fn probe(app: AppHandle, path: String) -> Result<Option<capture::Info>, String> {
    static SEEN: Mutex<Option<HashMap<(PathBuf, u64), capture::Info>>> = Mutex::new(None);
    let p = own_file(&app, &path)?;
    let key = (p.clone(), p.metadata().map_err(|e| e.to_string())?.len());
    if let Some(i) = SEEN.lock().unwrap().as_ref().and_then(|m| m.get(&key)) {
        return Ok(Some(*i));
    }
    let info = capture::probe(&capture::ffmpeg_exe(), &p);
    if let Some(i) = info {
        SEEN.lock().unwrap().get_or_insert_default().insert(key, i);
    }
    Ok(info)
}

/// Only files inside the capture folders may be used from the pages.
pub fn own_file(app: &AppHandle, path: &str) -> Result<PathBuf, String> {
    let s = settings(app);
    let p = std::fs::canonicalize(path).map_err(|_| t("err.gone"))?;
    let inside = |d: PathBuf| std::fs::canonicalize(d).is_ok_and(|d| p != d && p.starts_with(d));
    if !p.is_file() || ![s.video_dir(), s.shot_dir()].into_iter().any(inside) {
        return Err(t("err.not_ours"));
    }
    // explorer and the share window do not know the \\?\ form
    let plain = p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|s| !s.starts_with("UNC")).map(PathBuf::from);
    Ok(plain.unwrap_or(p))
}

/// Explorer opens files and folders with their default program; no shell sees the name (cmd
/// would run the part after an `&`).
fn explorer(arg: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    std::process::Command::new("explorer").arg(arg).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    explorer(own_file(&app, &path)?)
}

#[tauri::command]
pub fn reveal(app: AppHandle, path: String) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let p = own_file(&app, &path)?;
    // raw: explorer wants the quotes around the path only
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", p.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_dir(app: AppHandle, video: bool) -> Result<(), String> {
    let s = settings(&app);
    let dir = if video { s.video_dir() } else { s.shot_dir() };
    std::fs::create_dir_all(&dir).map_err(|e| tx("err.folder", e))?;
    explorer(dir)
}

/// Moves a capture to the recycle bin; with `server` it is deleted there first.
#[tauri::command(async)]
pub fn delete_path(app: AppHandle, path: String, server: bool) -> Result<(), String> {
    let p = own_file(&app, &path)?;
    if server {
        crate::upload::unlink(&app, &p)?;
    }
    trash::delete(p).map_err(|e| e.to_string())?;
    ui::changed(&app);
    Ok(())
}

/// Gives a capture a new name (without extension) in its folder. Returns the new path.
#[tauri::command(async)]
pub fn rename_path(app: AppHandle, path: String, name: String) -> Result<String, String> {
    let p = own_file(&app, &path)?;
    if name.trim().is_empty() {
        return Err(t("err.name"));
    }
    let to = renamed(&p, &name);
    // a change of upper and lower case only is the same file
    if to.exists() && !to.as_os_str().eq_ignore_ascii_case(p.as_os_str()) {
        return Err(t("err.exists"));
    }
    std::fs::rename(&p, &to).map_err(|e| e.to_string())?;
    Links::renamed(&p, &to);
    ui::changed(&app);
    Ok(to.to_string_lossy().into_owned())
}

fn renamed(p: &Path, name: &str) -> PathBuf {
    let ext = p.extension().unwrap_or_default().to_string_lossy();
    p.with_file_name(format!("{}.{ext}", capture::clean_name(name)))
}

pub fn copy_image(p: &Path) -> Result<(), String> {
    clip_image(image::open(p).map_err(|e| e.to_string())?)
}

fn clip_image(img: DynamicImage) -> Result<(), String> {
    let img = img.into_rgba8();
    let (width, height) = (img.width() as usize, img.height() as usize);
    let data = arboard::ImageData { width, height, bytes: img.into_raw().into() };
    arboard::Clipboard::new().and_then(|mut c| c.set_image(data)).map_err(|e| format!("{}: {e}", t("err.clipboard")))
}

/// Puts the pixels of a screenshot (see `scroll::pixels`) on the clipboard, without packing them first.
pub fn clip_pixels(px: &[u8], w: u32, h: u32) -> Result<(), String> {
    let dib = dib(px, w, h);
    let put = || -> windows::core::Result<()> {
        use windows::Win32::Foundation::{GlobalFree, HANDLE};
        use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
        use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
        use windows::Win32::System::Ole::CF_DIB;
        // SAFETY: the memory has the size of `dib`; Windows owns it once SetClipboardData took it.
        unsafe {
            // another program may be looking at the clipboard right now
            let mut open = OpenClipboard(None);
            for _ in 0..20 {
                if open.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                open = OpenClipboard(None);
            }
            open?;
            let set = || -> windows::core::Result<()> {
                EmptyClipboard()?;
                let mem = GlobalAlloc(GMEM_MOVEABLE, dib.len())?;
                let to = GlobalLock(mem);
                if to.is_null() {
                    let e = windows::core::Error::from_thread();
                    let _ = GlobalFree(Some(mem));
                    return Err(e);
                }
                std::ptr::copy_nonoverlapping(dib.as_ptr(), to.cast::<u8>(), dib.len());
                let _ = GlobalUnlock(mem);
                SetClipboardData(CF_DIB.0.into(), Some(HANDLE(mem.0))).map(drop).inspect_err(|_| {
                    let _ = GlobalFree(Some(mem));
                })
            };
            let res = set();
            let _ = CloseClipboard();
            res
        }
    };
    put().map_err(|e| format!("{}: {e}", t("err.clipboard")))
}

/// The picture format every program can paste: a 40 byte header, then rows of blue, green, red from
/// the bottom up, each filled up to four bytes.
fn dib(px: &[u8], w: u32, h: u32) -> Vec<u8> {
    let row = (w as usize * 3).next_multiple_of(4);
    let mut out = Vec::with_capacity(40 + row * h as usize);
    for v in [40, w, h, 1 | 24 << 16, 0, (row * h as usize) as u32, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.resize(40 + row * h as usize, 0);
    for (to, from) in out[40..].chunks_exact_mut(row).zip(px.chunks_exact(w as usize * 4).rev()) {
        for (to, from) in to.as_chunks_mut::<3>().0.iter_mut().zip(from.as_chunks::<4>().0) {
            *to = [from[0], from[1], from[2]];
        }
    }
    out
}

/// A picture goes to the clipboard as a picture, a video as a file.
#[tauri::command(async)]
pub fn copy_path(app: AppHandle, path: String) -> Result<(), String> {
    let p = own_file(&app, &path)?;
    if !is_video(&p) {
        return copy_image(&p);
    }
    arboard::Clipboard::new()
        .and_then(|mut c| c.set().file_list(&[p]))
        .map_err(|e| format!("{}: {e}", t("err.clipboard")))
}

/// Copies a capture to a place the user picks. False when they cancel.
#[tauri::command(async)]
pub fn save_as(app: AppHandle, path: String) -> Result<bool, String> {
    let p = own_file(&app, &path)?;
    let ext = p.extension().unwrap_or_default().to_string_lossy().into_owned();
    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let to = app.dialog().file().set_file_name(name).add_filter(ext.to_uppercase(), &[&ext]).blocking_save_file();
    let Some(to) = to.and_then(|f| f.into_path().ok()) else { return Ok(false) };
    // copying a file onto itself would empty it
    if std::fs::canonicalize(&to).ok() != std::fs::canonicalize(&p).ok() {
        std::fs::copy(&p, &to).map_err(|e| tx("err.save", e))?;
    }
    Ok(true)
}

/// Opens the share window of Windows for a capture.
#[tauri::command(async)]
pub fn share_path(app: AppHandle, path: String) -> Result<(), String> {
    use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::{IStorageItem, StorageFile};
    use windows::Win32::UI::Shell::IDataTransferManagerInterop;
    use windows::core::{AgileReference, HSTRING, Interface, factory};
    use windows_collections::IIterable;

    let p = own_file(&app, &path)?;
    let title = HSTRING::from(p.file_name().unwrap_or_default());
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_os_str()))
        .and_then(|f| f.join())
        .and_then(|f| AgileReference::new(&f)) // it is used on another thread
        .map_err(|e| e.message())?;
    ui::show_main(&app); // the share window belongs to a window that is in front
    let app2 = app.clone();
    app.run_on_main_thread(move || {
        let show = || -> windows::core::Result<()> {
            let Some(h) = app2.get_webview_window(ui::MAIN).as_ref().and_then(ui::hwnd) else { return Ok(()) };
            let interop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
            // SAFETY: our own window, on the thread that owns it.
            let manager: DataTransferManager = unsafe { interop.GetForWindow(h)? };
            let token = std::sync::Arc::new(std::sync::OnceLock::new());
            let mine = token.clone();
            let handler = TypedEventHandler::new(
                move |m: windows::core::Ref<DataTransferManager>, a: windows::core::Ref<DataRequestedEventArgs>| {
                    let data = a.ok()?.Request()?.Data()?;
                    data.Properties()?.SetTitle(&title)?;
                    let items: IIterable<IStorageItem> = vec![Some(file.resolve()?.cast()?)].into();
                    data.SetStorageItemsReadOnly(&items)?;
                    // one share per request: the next one brings its own file
                    if let Some(t) = mine.get() {
                        m.ok()?.RemoveDataRequested(*t)?;
                    }
                    Ok(())
                },
            );
            let _ = token.set(manager.DataRequested(&handler)?);
            // SAFETY: as above.
            unsafe { interop.ShowShareUIForWindow(h) }
        };
        if let Err(e) = show() {
            ui::warn(&app2, &t("err.share"), &e.message());
        }
    })
    .map_err(|e| e.to_string())
}

/// Shows the main window with a picture in the editor (from the panel after a capture).
#[tauri::command(async)]
pub fn open_editor(app: AppHandle, path: String) -> Result<(), String> {
    let p = own_file(&app, &path)?;
    ui::show_main(&app);
    app.emit_to(ui::MAIN, "edit", p).map_err(|e| e.to_string())
}

pub fn write_image(img: &DynamicImage, jpg: Option<u8>, out: &Path) -> Result<(), String> {
    let save = || -> Result<(), String> {
        std::fs::create_dir_all(out.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
        let f = std::fs::File::create(out).map_err(|e| e.to_string())?;
        let w = std::io::BufWriter::new(f);
        match jpg {
            None => {
                // as small as the default, in half the time
                let png = PngEncoder::new_with_quality(w, CompressionType::Level(4), FilterType::Sub);
                img.write_with_encoder(png).map_err(|e| e.to_string())
            }
            Some(q) => {
                image::codecs::jpeg::JpegEncoder::new_with_quality(w, q)
                    .encode_image(&img.to_rgb8())
                    .map_err(|e| e.to_string())
            }
        }
    };
    save().map_err(|e| tx("err.save", e))
}

fn raw_body<'a>(req: &'a Request<'_>) -> Result<&'a [u8], String> {
    match req.body() {
        InvokeBody::Raw(b) => Ok(b),
        InvokeBody::Json(_) => Err(t("err.image")),
    }
}

/// Saves the part of a video between two times next to it. Returns the new file.
#[tauri::command(async)]
pub fn trim_video(app: AppHandle, path: String, start: f64, end: f64) -> Result<String, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let p = own_file(&app, &path)?;
    let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if !["mp4", "webm"].contains(&ext.as_str()) {
        return Err(t("err.trim"));
    }
    let dir = p.parent().unwrap_or(Path::new("."));
    let part = dir.join(format!("{PART}trim.{ext}"));
    capture::trim(&capture::ffmpeg_exe(), &p, start, end, &part)?;
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().replace('{', "(");
    let out = dir.join(format!("{}.{ext}", capture::unique_stem(dir, &format!("{stem}-{}", t("trim.suffix")), &ext)));
    std::fs::rename(&part, &out).map_err(|e| tx("err.save", e))?;
    ui::changed(&app);
    Ok(out.to_string_lossy().into_owned())
}

/// Files that are still being written; the library leaves them out.
const PART: &str = ".shutter-";

/// The edited picture (PNG bytes). Header `x-path` is the edited file as an ASCII JSON string,
/// `x-copy: 1` writes a new file next to it. Returns the path written.
#[tauri::command(async)]
pub fn save_image(app: AppHandle, req: Request<'_>) -> Result<String, String> {
    let head = |k: &str| req.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let path: String = serde_json::from_str(head("x-path")).map_err(|e| e.to_string())?;
    let p = own_file(&app, &path)?;
    if is_video(&p) {
        return Err(t("err.image"));
    }
    let img = image::load_from_memory(raw_body(&req)?).map_err(|_| t("err.image"))?;
    let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let dir = p.parent().unwrap_or(Path::new("."));
    let out = if head("x-copy") == "1" {
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().replace('{', "(");
        dir.join(format!("{}.{ext}", capture::unique_stem(dir, &format!("{stem}-{}", t("edit.suffix")), &ext)))
    } else {
        p.clone()
    };
    // a failed write must not cost the old file
    let part = dir.join(format!("{PART}edit.{ext}"));
    let quality = (ext != "png").then(|| settings(&app).jpg_quality);
    let res = write_image(&img, quality, &part).and_then(|()| std::fs::rename(&part, &out).map_err(|e| tx("err.save", e)));
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    res?;
    ui::changed(&app);
    Ok(out.to_string_lossy().into_owned())
}

/// The edited picture (PNG bytes) to the clipboard.
#[tauri::command(async)]
pub fn copy_image_data(req: Request<'_>) -> Result<(), String> {
    clip_image(image::load_from_memory(raw_body(&req)?).map_err(|_| t("err.image"))?)
}

/// Puts the text in `img` on the clipboard and returns it; empty when there is none.
pub fn clip_text(img: &DynamicImage) -> Result<String, String> {
    let text = crate::ocr::read(img)?;
    if !text.is_empty() {
        arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(&text))
            .map_err(|e| format!("{}: {e}", t("err.clipboard")))?;
    }
    Ok(text)
}

fn need_text(img: &DynamicImage) -> Result<(), String> {
    if clip_text(img)?.is_empty() { Err(t("toast.no_text")) } else { Ok(()) }
}

/// The text in a saved picture to the clipboard.
#[tauri::command(async)]
pub fn copy_text(app: AppHandle, path: String) -> Result<(), String> {
    need_text(&image::open(own_file(&app, &path)?).map_err(|_| t("err.image"))?)
}

/// The text in the edited picture (PNG bytes) to the clipboard.
#[tauri::command(async)]
pub fn copy_text_data(req: Request<'_>) -> Result<(), String> {
    need_text(&image::load_from_memory(raw_body(&req)?).map_err(|_| t("err.image"))?)
}

/// The project page.
#[tauri::command]
pub fn open_repo() -> Result<(), String> {
    explorer(env!("CARGO_PKG_REPOSITORY"))
}

/// How to set up a server for links.
#[tauri::command]
pub fn open_server_help() -> Result<(), String> {
    explorer(concat!(env!("CARGO_PKG_REPOSITORY"), "/tree/main/server"))
}

#[derive(Serialize)]
pub struct Full {
    settings: Settings,
    defaults: Settings,
    shot_default: PathBuf,
    video_default: PathBuf,
    /// The language in use, "en" or "tr".
    lang: &'static str,
    version: &'static str,
    ffmpeg: bool,
    /// Whether a key for the uploads is stored; the key itself never goes to a page.
    upload_key: bool,
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> Full {
    Full {
        settings: settings(&app),
        defaults: Settings::default(),
        shot_default: capture::default_shot_dir(),
        video_default: capture::default_video_dir(),
        lang: i18n::current(),
        version: env!("CARGO_PKG_VERSION"),
        ffmpeg: capture::ffmpeg_exe().is_file(),
        upload_key: win::secret().is_some(),
    }
}

/// Saves and applies the settings. Returns the shortcuts that could not be registered.
#[tauri::command]
pub fn save_settings(app: AppHandle, settings: Settings) -> Result<Vec<String>, String> {
    let s = settings.normalized();
    if has_twin(&s.keys()) {
        return Err(t("err.key_twice"));
    }
    for d in [s.shot_dir(), s.video_dir()] {
        if bad_dir(&d) {
            return Err(tx("err.bad_folder", d.display()));
        }
    }
    crate::upload::check(&s)?;
    let old = ui::settings(&app);
    if s.autostart != old.autostart {
        let exe = std::env::current_exe().map_err(|e| tx("err.autostart", e))?;
        win::set_autostart(s.autostart, &exe).map_err(|e| tx("err.autostart", e))?;
    }
    s.save()?;
    i18n::set(&s.lang);
    let relang = s.lang != old.lang;
    *app.state::<Mutex<Settings>>().lock().unwrap() = s;
    allow_dirs(&app);
    if relang {
        crate::refresh_tray(&app);
    }
    let _ = app.emit("settings", ());
    Ok(crate::apply_hotkeys(&app))
}

fn has_twin(keys: &[&String]) -> bool {
    keys.iter().enumerate().any(|(i, k)| !k.is_empty() && keys[..i].iter().any(|o| o.eq_ignore_ascii_case(k)))
}

/// A drive root or a system folder: the page may delete inside the capture folders, so these never qualify.
fn bad_dir(d: &Path) -> bool {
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
pub fn pick_dir(app: AppHandle, start: String) -> Option<String> {
    let mut d = app.dialog().file();
    if !start.is_empty() {
        d = d.set_directory(start);
    }
    d.blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().into_owned())
}

/// The pages may show files from the capture folders; nothing else.
pub fn allow_dirs(app: &AppHandle) {
    let s = settings(app);
    for d in [s.shot_dir(), s.video_dir()] {
        let _ = std::fs::create_dir_all(&d);
        let _ = app.asset_protocol_scope().allow_directory(&d, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renaming_keeps_folder_and_extension() {
        assert_eq!(renamed(Path::new(r"C:\a\b.png"), "x.y"), Path::new(r"C:\a\x.y.png"));
        assert_eq!(renamed(Path::new(r"C:\a\b.png"), r"..\evil"), Path::new(r"C:\a\.._evil.png"));
    }

    #[test]
    fn clipboard_rows_are_filled_up_and_upside_down() {
        // 1 x 2 pixels: the upper one 1 2 3, the lower one 4 5 6
        let d = dib(&[1, 2, 3, 0, 4, 5, 6, 0], 1, 2);
        assert_eq!(d[..16], [40, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 24, 0]);
        assert_eq!(d[40..], [4, 5, 6, 0, 1, 2, 3, 0]);
    }

    /// The steps of a screenshot of the first screen:
    /// `cargo test --release measure_shot -- --ignored --nocapture`.
    #[test]
    #[ignore = "measures"]
    fn measure_shot() {
        use image::ImageEncoder;
        let (w, h) = (2560, 1440);
        let time = |name: &str, f: &mut dyn FnMut() -> usize| {
            let mut all: Vec<_> = (0..7).map(|_| (std::time::Instant::now(), f()).0.elapsed()).collect();
            all.sort();
            println!("{name}: {:?}, {} bytes", all[3], f());
        };
        time("compositor", &mut || unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_ok().into());
        let mut px = Vec::new();
        time("grab", &mut || {
            px = crate::scroll::pixels(capture::Rect { x: 0, y: 0, w, h }, crate::scroll::Pointer::Shown).unwrap();
            px.len()
        });
        time("clipboard format", &mut || dib(&px, w, h).len());
        time("colours", &mut || crate::scroll::picture(&px, w, h).len());
        let img = crate::scroll::picture(&px, w, h);
        for c in [CompressionType::Fast, CompressionType::Level(4), CompressionType::Default] {
            for f in [FilterType::Adaptive, FilterType::Sub] {
                time(&format!("png {c:?} {f:?}"), &mut || {
                    let mut out = Vec::new();
                    PngEncoder::new_with_quality(&mut out, c, f).write_image(&img, w, h, image::ExtendedColorType::Rgb8).unwrap();
                    out.len()
                });
            }
        }
    }

    #[test]
    fn equal_shortcuts_are_found() {
        let k = ["Ctrl+A", "", "", "ctrl+a"].map(String::from);
        assert!(has_twin(&[&k[0], &k[3]]) && !has_twin(&[&k[0], &k[1], &k[2]]));
    }

    #[test]
    fn system_folders_are_refused() {
        assert!(bad_dir(Path::new(r"C:\")) && bad_dir(&PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("x")));
        assert!(!bad_dir(Path::new(r"D:\shots")));
    }
}
