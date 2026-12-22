//! Install, update and uninstall. The setup is the app itself: a copy with "setup" in its file
//! name shows this window instead, puts itself in place and fetches ffmpeg and the text models.
//! Everything is per user, so no administrator rights are needed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use std::os::windows::process::CommandExt;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Wry};
use windows::Security::Cryptography::{Core::HashAlgorithmProvider, CryptographicBuffer};

use crate::capture::{self, Known, Settings, data_dir, known_dir};
use crate::i18n::{self, t, tx};
use crate::win;

// the scripts for developers hold the addresses and checksums
const FFMPEG: &str = include_str!("../../scripts/get-ffmpeg.ps1");
const MODELS: &str = include_str!("../../scripts/get-ocr.ps1");
const FFMPEG_BYTES: u64 = 167_778_744;
const MODEL_BYTES: [(&str, u64); 2] = [("det", 9_929_594), ("rec", 21_234_383)];

/// Set when the program is to be deleted after this process has ended.
static REMOVE: AtomicBool = AtomicBool::new(false);

fn uninstalling() -> bool {
    std::env::args().any(|a| a == "--uninstall")
}

/// Started by an update: no window, no questions.
fn silent() -> bool {
    std::env::args().any(|a| a == "--silent")
}

/// Whether this program is the installed copy.
pub fn is_installed() -> bool {
    std::env::current_exe().and_then(fs::canonicalize).ok().zip(fs::canonicalize(exe()).ok()).is_some_and(|(a, b)| a == b)
}

/// Whether this start is for the setup window.
pub fn wanted() -> bool {
    let named = |p: PathBuf| p.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("setup"));
    uninstalling() || std::env::current_exe().is_ok_and(named)
}

fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from)
}

fn home() -> PathBuf {
    local().join("Programs").join("Shutter")
}

fn exe() -> PathBuf {
    home().join("shutter.exe")
}

fn start_link() -> PathBuf {
    known_dir(Known::Programs).join("Shutter.lnk")
}

fn desktop_link() -> PathBuf {
    known_dir(Known::Desktop).join("Shutter.lnk")
}

/// The text between the quotes after `before`.
fn quoted(script: &'static str, before: &str) -> &'static str {
    script.split_once(before).and_then(|(_, s)| s.strip_prefix('\'')?.split('\'').next()).expect("script")
}

pub struct Download {
    /// Text key of the step.
    pub step: &'static str,
    pub url: String,
    pub sha: String,
    pub bytes: u64,
    pub to: PathBuf,
    /// The same file from the developer scripts, copied when it is there.
    pub have: PathBuf,
}

// shortcut: a file that is there counts as good, so a newer ffmpeg or model needs a check of its version here
/// What is not in the program folder yet.
fn downloads(models: bool) -> Vec<Download> {
    let mut all = vec![Download {
        step: "setup.get_ffmpeg",
        url: quoted(FFMPEG, "$url = ").into(),
        sha: quoted(FFMPEG, "$sha = ").into(),
        bytes: FFMPEG_BYTES,
        to: home().join(capture::FFMPEG),
        have: data_dir().join(capture::FFMPEG),
    }];
    for (name, bytes) in MODEL_BYTES.into_iter().filter(|_| models) {
        let file = format!(r"ocr\{name}.onnx");
        all.push(Download {
            step: "setup.get_models",
            url: format!("{}/{name}/PP-OCRv6_{name}_small.onnx", quoted(MODELS, "$from = ")),
            sha: quoted(MODELS, &format!("    {name} = ")).into(),
            bytes,
            to: home().join(&file),
            have: data_dir().join(&file),
        });
    }
    all.retain(|d| !d.to.is_file());
    all
}

#[derive(Serialize)]
struct Info {
    lang: &'static str,
    version: &'static str,
    uninstall: bool,
    /// Already here, so this is an update.
    installed: bool,
    place: PathBuf,
    /// Bytes to download, without and for the text models.
    base: u64,
    models: u64,
    desktop: bool,
    autostart: bool,
    /// The screenshot shortcut, for the last sentence.
    key: String,
}

#[tauri::command]
fn setup_info() -> Info {
    let s = Settings::load();
    let bytes = |models| downloads(models).iter().filter(|d| !d.have.is_file()).map(|d| d.bytes).sum::<u64>();
    Info {
        lang: i18n::current(),
        version: env!("CARGO_PKG_VERSION"),
        uninstall: uninstalling(),
        installed: exe().is_file(),
        place: home(),
        base: bytes(false),
        models: bytes(true) - bytes(false),
        desktop: desktop_link().is_file(),
        autostart: s.autostart,
        key: s.shot_key,
    }
}

#[derive(Clone, Serialize)]
struct Progress {
    step: &'static str,
    done: u64,
    total: u64,
}

/// The size of the installed files, for the list of programs.
fn size_kb() -> u32 {
    let mut files = vec![exe(), home().join(capture::FFMPEG)];
    files.extend(MODEL_BYTES.map(|(n, _)| home().join(format!(r"ocr\{n}.onnx"))));
    (files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum::<u64>() / 1024) as u32
}

pub fn system(name: &str) -> Command {
    let mut c = Command::new(PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join(name));
    c.creation_flags(capture::CREATE_NO_WINDOW);
    c
}

/// Asks a running Shutter to end, through the installed copy; it saves a recording first.
fn quit_running() {
    if exe().is_file() {
        let _ = Command::new(exe()).arg("--quit").status();
    }
}

/// Runs `work` until it succeeds: a program that is ending still holds its file.
fn patiently(work: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..50 {
        if work().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    work()
}

pub fn sha256(p: &Path) -> Result<String, String> {
    use std::io::Read;
    let hash = || -> windows::core::Result<String> {
        let h = HashAlgorithmProvider::OpenAlgorithm(&"SHA256".into())?.CreateHash()?;
        let mut f = fs::File::open(p)?;
        let mut buf = vec![0; 1 << 20];
        loop {
            match f.read(&mut buf)? {
                0 => break,
                n => h.Append(&CryptographicBuffer::CreateFromByteArray(&buf[..n])?)?,
            }
        }
        Ok(CryptographicBuffer::EncodeToHexString(&h.GetValueAndReset()?)?.to_string())
    };
    hash().map_err(|e| e.to_string())
}

pub fn fetch(d: &Download, mut progress: impl FnMut(u64)) -> Result<(), String> {
    let dir = d.to.parent().expect("a file in a folder");
    let io = |e: std::io::Error| tx("err.folder", e);
    fs::create_dir_all(dir).map_err(io)?;
    let part = d.to.with_extension("part");
    // curl and tar are part of Windows 10 and 11
    let mut curl = system("curl.exe");
    curl.args(["-fsSL", "--retry", "2", "--connect-timeout", "20", "-o"]).arg(&part).arg(&d.url);
    let mut curl = curl.spawn().map_err(|_| t("setup.offline"))?;
    capture::join_job(&curl); // closing the window ends the download
    let ok = loop {
        if let Some(end) = curl.try_wait().map_err(|e| e.to_string())? {
            break end.success();
        }
        progress(fs::metadata(&part).map_or(0, |m| m.len()));
        std::thread::sleep(Duration::from_millis(150));
    };
    if !ok || sha256(&part)? != d.sha {
        let _ = fs::remove_file(&part);
        return Err(t("setup.offline"));
    }
    progress(d.bytes);
    if !d.url.ends_with(".zip") {
        return fs::rename(&part, &d.to).map_err(io);
    }
    // unpacked next to its place first: half a file must not look installed
    let new = dir.join("new");
    fs::create_dir_all(&new).map_err(io)?;
    let name = d.to.file_name().expect("a file").to_string_lossy();
    let mut tar = system("tar.exe");
    // names without a folder: tar cannot open a path with letters from outside the system language
    tar.current_dir(dir).arg("-xf").arg(part.file_name().expect("a file"));
    tar.args(["-C", "new", "--strip-components=2", &format!("*/bin/{name}")]);
    let ok = tar.status().is_ok_and(|s| s.success());
    let moved = fs::rename(new.join(&*name), &d.to);
    let _ = fs::remove_dir(&new);
    let _ = fs::remove_file(&part);
    if ok { moved.map_err(io) } else { Err(t("setup.unpack")) }
}

#[tauri::command(async)]
fn setup_install(app: AppHandle, models: bool, desktop: bool, autostart: bool) -> Result<(), String> {
    install(models, desktop, autostart, |step, done, total| drop(app.emit("progress", Progress { step, done, total })))
}

fn install(models: bool, desktop: bool, autostart: bool, say: impl Fn(&'static str, u64, u64)) -> Result<(), String> {
    let (copies, todo): (Vec<_>, Vec<_>) = downloads(models).into_iter().partition(|d| d.have.is_file());
    let total = todo.iter().map(|d| d.bytes).sum();
    say("setup.copy", 0, total);

    quit_running();
    let io = |e: std::io::Error| tx("err.folder", e);
    fs::create_dir_all(home()).map_err(io)?;
    // read and write, not copy: the mark "from the internet" stays behind
    let me = std::env::current_exe().and_then(fs::read).map_err(io)?;
    // written next to it first: a full disk must not cost the program that works
    let new = home().join("shutter.new");
    fs::write(&new, &me).map_err(io)?;
    patiently(|| fs::rename(&new, exe())).map_err(|_| {
        let _ = fs::remove_file(&new);
        t("setup.in_use")
    })?;

    quit_running(); // one that runs from another folder

    let shell = |e: windows::core::Error| e.message();
    win::shortcut(&start_link(), &exe()).map_err(shell)?;
    if desktop {
        win::shortcut(&desktop_link(), &exe()).map_err(shell)?;
    } else {
        let _ = fs::remove_file(desktop_link());
    }
    // before the downloads, so that a setup that stops there can be removed
    win::register(&home(), &exe(), size_kb()).map_err(shell)?;
    win::set_autostart(autostart, &exe())?;
    let mut s = Settings::load();
    if s.autostart != autostart {
        s.autostart = autostart;
        s.save()?;
    }

    for d in copies {
        fs::create_dir_all(d.to.parent().expect("a file in a folder")).map_err(io)?;
        fs::copy(&d.have, &d.to).map_err(io)?;
    }
    let mut before = 0;
    for d in todo {
        fetch(&d, |n| say(d.step, before + n.min(d.bytes), total))?;
        before += d.bytes;
    }
    win::register(&home(), &exe(), size_kb()).map_err(shell)
}

#[tauri::command]
fn setup_open(app: AppHandle) -> Result<(), String> {
    Command::new(exe()).current_dir(home()).spawn().map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

#[tauri::command(async)]
fn setup_uninstall(settings: bool) -> Result<(), String> {
    quit_running();
    let gone = |r: std::io::Result<()>| match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    for part in ["ffmpeg", "ocr"] {
        patiently(|| gone(fs::remove_dir_all(home().join(part)))).map_err(|e| tx("err.folder", e))?;
    }
    let _ = fs::remove_dir_all(data_dir().join("update"));
    if settings {
        let _ = fs::remove_file(data_dir().join("settings.json"));
        crate::upload::forget();
    }
    let _ = fs::remove_file(start_link());
    let _ = fs::remove_file(desktop_link());
    win::set_autostart(false, &exe())?;
    win::unregister();
    REMOVE.store(true, Ordering::Relaxed);
    Ok(())
}

/// A program cannot delete itself, so a hidden command line does it once this one has ended. The
/// folders that may hold anything else are only removed when they are empty.
fn remove_later() {
    let (exe, home, data) = (exe(), home(), data_dir());
    let (view, cache) = (data.join("webview"), local().join("com.kaan.shutter"));
    let line = format!(
        "/d /c for /l %i in (1,1,20) do @(ping -n 2 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\" & rmdir /s /q \"{}\" & rmdir /s /q \"{}\" & rmdir \"{}\" & if not exist \"{}\" if not exist \"{}\" exit)",
        exe.display(), home.display(), view.display(), cache.display(), data.display(), exe.display(), cache.display(),
    );
    let _ = system("cmd.exe").raw_arg(line).current_dir(std::env::temp_dir()).spawn();
}

/// Installs over the old version with the choices made then, and starts the program again.
fn update() {
    let models = MODEL_BYTES.iter().all(|(n, _)| home().join(format!(r"ocr\{n}.onnx")).is_file());
    let res = install(models, desktop_link().is_file(), Settings::load().autostart, |_, _, _| ());
    let mut c = Command::new(exe());
    c.current_dir(home()).args(std::env::args().filter(|a| a == "--hidden"));
    let _ = c.arg(if res.is_ok() { "--updated" } else { "--update-failed" }).spawn();
}

pub fn run(mut ctx: tauri::Context<Wry>) {
    i18n::set(&Settings::load().lang);
    if silent() {
        return update();
    }
    let w = &mut ctx.config_mut().app.windows[0];
    w.url = tauri::WebviewUrl::App("setup.html".into());
    (w.width, w.height, w.min_width, w.min_height) = (540.0, 440.0, None, None);
    w.resizable = false;
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![setup_info, setup_install, setup_open, setup_uninstall])
        .setup(|app| {
            if let Some(w) = app.get_webview_window("main") {
                w.show()?;
                w.set_focus()?;
            }
            Ok(())
        })
        .build(ctx)
        .expect("the setup failed to start")
        .run(|_, ev| {
            if matches!(ev, RunEvent::Exit) && REMOVE.load(Ordering::Relaxed) {
                remove_later();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_checksums_come_from_the_scripts() {
        let mut all = vec![(quoted(FFMPEG, "$url = "), quoted(FFMPEG, "$sha = "))];
        for (name, _) in MODEL_BYTES {
            all.push((quoted(MODELS, "$from = "), quoted(MODELS, &format!("    {name} = "))));
        }
        for (url, sha) in all {
            assert!(url.starts_with("https://"), "{url}");
            assert!(sha.len() == 64 && sha.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')), "{sha}");
        }
    }

    #[test]
    fn sha256_matches_a_known_value() {
        let f = tempfile::NamedTempFile::new().unwrap();
        fs::write(f.path(), "abc").unwrap();
        assert_eq!(sha256(f.path()).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    /// The whole way of a download, from a local file: checksum, unpacking, nothing left behind.
    #[test]
    fn a_zip_is_checked_and_unpacked() {
        let dir = tempfile::tempdir().unwrap();
        let (zip, to) = (dir.path().join("a.zip"), dir.path().join("ffmpeg ğЖ日").join("ffmpeg.exe"));
        fs::create_dir_all(dir.path().join("build/bin")).unwrap();
        fs::write(dir.path().join("build/bin/ffmpeg.exe"), "program").unwrap();
        fs::write(dir.path().join("build/readme.txt"), "text").unwrap();
        assert!(system("tar.exe").current_dir(dir.path()).args(["-a", "-cf", "a.zip", "build"]).status().unwrap().success());
        let sha = sha256(&zip).unwrap();
        let url = format!("file:///{}", zip.display().to_string().replace('\\', "/"));
        let mut d = Download { step: "", url, sha: "0".into(), bytes: 7, to: to.clone(), have: PathBuf::new() };
        assert!(fetch(&d, |_| ()).is_err());
        assert!(!to.exists());
        d.sha = sha;
        let mut last = 0;
        fetch(&d, |n| last = n).unwrap();
        assert_eq!((fs::read_to_string(&to).unwrap().as_str(), last), ("program", 7));
        assert_eq!(fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
    }
}
