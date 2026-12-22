//! Updates from the releases of the project page. A newer setup file is downloaded in the
//! background, checked, and installed when the user says so or at the next start. Only the
//! installed copy does this; one that runs from source is left alone.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::capture::data_dir;
use crate::i18n::{t, tx};
use crate::setup::{self, Download};
use crate::ui;

const FILE: &str = "shutter-setup.exe";
/// The first look waits until the start of the computer is over.
const FIRST: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Default, Serialize)]
pub struct State {
    /// "" (nothing done yet), "look", "load", "ready", "latest" or "error".
    step: &'static str,
    /// The newer version, for "load" and "ready".
    version: String,
    /// Percent of the download.
    percent: u64,
    error: String,
    /// False for a copy that runs from source.
    installed: bool,
}

static STATE: Mutex<State> =
    Mutex::new(State { step: "", version: String::new(), percent: 0, error: String::new(), installed: false });

fn say(app: &AppHandle, s: State) {
    *STATE.lock().unwrap() = s.clone();
    let _ = app.emit_to(ui::MAIN, "update", s);
}

/// The version that waits to be installed.
pub fn waiting() -> Option<String> {
    let s = STATE.lock().unwrap();
    (s.step == "ready").then(|| s.version.clone())
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.').map(|n| n.parse().ok());
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

fn newer(version: &str, than: &str) -> bool {
    numbers(version).zip(numbers(than)).is_some_and(|(a, b)| a > b)
}

#[derive(Debug, PartialEq)]
struct Release {
    version: String,
    url: String,
    sha: String,
    bytes: u64,
}

/// Reads GitHub's answer. The file must be ours and come with a checksum.
fn parse(json: &str, from: &str) -> Option<Release> {
    let r: serde_json::Value = serde_json::from_str(json).ok()?;
    let version = r["tag_name"].as_str()?;
    numbers(version)?;
    let file = r["assets"].as_array()?.iter().find(|a| a["name"] == FILE)?;
    let url = file["browser_download_url"].as_str().filter(|u| u.starts_with(from))?;
    let sha = file["digest"].as_str()?.strip_prefix("sha256:")?;
    Some(Release {
        version: version.trim_start_matches('v').into(),
        url: url.into(),
        sha: sha.to_lowercase(),
        bytes: file["size"].as_u64()?,
    })
}

/// The address of the newest release and what its files must start with.
fn source() -> (String, String) {
    let repo = env!("CARGO_PKG_REPOSITORY");
    // a local server for trying it out
    if let Some(a) = std::env::var("SHUTTER_UPDATES").ok().filter(|_| cfg!(debug_assertions)) {
        return (format!("{a}/latest"), a);
    }
    let api = repo.replace("https://github.com/", "https://api.github.com/repos/");
    (format!("{api}/releases/latest"), format!("{repo}/releases/download/"))
}

fn latest() -> Result<Release, String> {
    let (url, from) = source();
    let o = setup::system("curl.exe")
        .args(["-sSL", "--connect-timeout", "20", "--max-time", "60", "-w", "\n%{http_code}", &url])
        .output()
        .map_err(|_| t("update.offline"))?;
    let text = String::from_utf8_lossy(&o.stdout);
    let (json, code) = text.rsplit_once('\n').unwrap_or_default();
    match code {
        "200" => parse(json, &from).ok_or_else(|| t("update.none")),
        "404" => Err(t("update.none")),
        _ => Err(t("update.offline")),
    }
}

fn folder() -> PathBuf {
    data_dir().join("update")
}

/// Written after the setup file is complete.
#[derive(Serialize, Deserialize)]
struct Note {
    version: String,
    sha: String,
}

fn note() -> PathBuf {
    folder().join("ready.json")
}

/// A downloaded setup that is newer than this program and still what it was.
fn ready() -> Option<Note> {
    let n: Note = serde_json::from_slice(&fs::read(note()).ok()?).ok()?;
    let good = newer(&n.version, env!("CARGO_PKG_VERSION")) && setup::sha256(&folder().join(FILE)).ok()? == n.sha;
    good.then_some(n)
}

/// Looks for a newer version and downloads it. Does nothing while that is already going on.
fn check(app: &AppHandle) {
    let base = {
        let mut s = STATE.lock().unwrap();
        if !s.installed || ["look", "load"].contains(&s.step) {
            return;
        }
        s.step = "look";
        State { installed: true, ..State::default() }
    };
    say(app, State { step: "look", ..base.clone() });
    let old = ready().map(|n| n.version);
    let work = || -> Result<State, String> {
        let done = |version| State { step: "ready", version, ..base.clone() };
        let r = match latest() {
            Ok(r) => r,
            // the one that is already here can still be installed
            Err(e) => return old.clone().map(done).ok_or(e),
        };
        if old.as_ref() == Some(&r.version) {
            return Ok(done(r.version));
        }
        if !newer(&r.version, env!("CARGO_PKG_VERSION")) {
            return Ok(State { step: "latest", ..base.clone() });
        }
        let _ = fs::remove_file(note());
        let file = Download { step: "", url: r.url, sha: r.sha.clone(), bytes: r.bytes, to: folder().join(FILE), have: PathBuf::new() };
        let mut last = u64::MAX;
        setup::fetch(&file, |n| {
            let percent = n * 100 / r.bytes.max(1);
            if percent != last {
                last = percent;
                say(app, State { step: "load", version: r.version.clone(), percent, ..base.clone() });
            }
        })?;
        let n = Note { version: r.version.clone(), sha: r.sha };
        fs::write(note(), serde_json::to_vec(&n).map_err(|e| e.to_string())?).map_err(|e| tx("err.folder", e))?;
        Ok(done(r.version))
    };
    let end = work().unwrap_or_else(|error| State { step: "error", error, ..base.clone() });
    let news = Some(&end.version).filter(|v| end.step == "ready" && old.as_ref() != Some(*v)).cloned();
    say(app, end);
    crate::refresh_tray(app);
    if let Some(v) = news.filter(|_| ui::settings(app).notify) {
        ui::notify(app, &tx("update.ready", v), &t("update.ready_hint"));
    }
}

/// Starts the downloaded setup without a window; it ends this program and starts the new one.
fn install(args: &[&str]) -> Result<(), String> {
    ready().ok_or_else(|| t("update.gone"))?;
    // one try: a setup that fails must not run again at every start
    fs::remove_file(note()).map_err(|e| e.to_string())?;
    Command::new(folder().join(FILE)).arg("--silent").args(args).spawn().map(drop).map_err(|e| e.to_string())
}

/// At the start, before anything is shown: installs an update that waits. True when the program
/// is to end now.
pub fn at_start(hidden: bool) -> bool {
    setup::is_installed() && ready().is_some() && install(if hidden { &["--hidden"] } else { &[] }).is_ok()
}

/// Looks for updates as long as the program runs, when the user wants that.
pub fn watch(app: &AppHandle) {
    if !setup::is_installed() {
        return;
    }
    STATE.lock().unwrap().installed = true;
    if !note().exists() {
        let _ = fs::remove_dir_all(folder()); // left by the last update; before a check can fill it
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST);
        loop {
            if ui::settings(&app).auto_update {
                check(&app);
            }
            std::thread::sleep(EVERY);
        }
    });
}

#[tauri::command]
pub fn update_state() -> State {
    STATE.lock().unwrap().clone()
}

#[tauri::command(async)]
pub fn update_check(app: AppHandle) {
    check(&app);
}

#[tauri::command(async)]
pub fn update_install() -> Result<(), String> {
    install(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("v0.10.0", "0.9.9") && newer("1.0.0", "0.99.0"));
        assert!(!newer("0.1.0", "0.1.0") && !newer("0.1.0", "0.2.0"));
        for bad in ["", "1.0", "1.0.0.0", "1.0.0-beta", "x"] {
            assert!(!newer(bad, "0.0.1"), "{bad}");
        }
    }

    #[test]
    fn a_release_needs_our_file_with_a_checksum() {
        let from = "https://github.com/kaan0d/shutter/releases/download/";
        let json = |name: &str, url: &str, digest: &str| {
            format!(r#"{{"tag_name":"v0.2.0","assets":[{{"name":"a.txt"}},{{"name":"{name}","size":7,"digest":{digest},"browser_download_url":"{url}v0.2.0/{name}"}}]}}"#)
        };
        let good = parse(&json(FILE, from, r#""sha256:AB""#), from).unwrap();
        assert_eq!(good, Release { version: "0.2.0".into(), url: format!("{from}v0.2.0/{FILE}"), sha: "ab".into(), bytes: 7 });
        assert_eq!(parse(&json("other.exe", from, r#""sha256:ab""#), from), None);
        assert_eq!(parse(&json(FILE, "https://example.com/", r#""sha256:ab""#), from), None);
        assert_eq!(parse(&json(FILE, from, "null"), from), None);
        assert_eq!(parse("<html>", from), None);
    }

    #[test]
    fn the_addresses_belong_to_the_project() {
        let (api, files) = source();
        assert_eq!(api, "https://api.github.com/repos/kaan0d/shutter/releases/latest");
        assert_eq!(files, "https://github.com/kaan0d/shutter/releases/download/");
    }
}
