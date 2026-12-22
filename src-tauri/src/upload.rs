//! Sends captures to a server of the user and gives back a link. Works with `server/` of this
//! project and with other services that take a form with the field `file` and answer with JSON.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, MutexGuard};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Url};

use crate::capture::{self, Settings, data_dir};
use crate::i18n::{t, tx};
use crate::library::own_file;
use crate::{setup, ui, win};

/// The address to send to. The key must not travel in the open, so plain http is only for this
/// computer and the home network. A bare domain means the server of this project.
fn address(text: &str) -> Result<Url, String> {
    let mut u = Url::parse(text).map_err(|_| t("err.upload_url"))?;
    let near = |h: &str| h == "localhost" || h.parse::<Ipv4Addr>().is_ok_and(|a| a.is_loopback() || a.is_private());
    let safe = u.scheme() == "https" || (u.scheme() == "http" && u.host_str().is_some_and(near));
    if !safe || u.host_str().is_none() || !u.username().is_empty() || u.password().is_some() {
        return Err(t("err.upload_url"));
    }
    if u.path() == "/" {
        u.set_path("/upload");
    }
    Ok(u)
}

/// Checked when the settings are saved.
pub fn check(s: &Settings) -> Result<(), String> {
    if !s.upload_url.is_empty() {
        address(&s.upload_url)?;
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if s.upload_header.is_empty() || !s.upload_header.chars().all(plain) { Err(t("err.upload_header")) } else { Ok(()) }
}

/// The line for curl's config, which it reads from stdin: other programs can see a command line.
fn secret_line(header: &str, key: &str) -> String {
    format!("header = \"{header}: {}\"\n", key.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Runs curl with the key and returns the status code and the answer.
fn curl(s: &Settings, dir: &Path, args: &[&str], url: &Url) -> Result<(u16, String), String> {
    let mut c = setup::system("curl.exe");
    c.current_dir(dir)
        // -q: no .curlrc, which could switch off the certificate check
        .args(["-q", "-sS", "--connect-timeout", "20", "--speed-limit", "1", "--speed-time", "60", "-w", "\n%{http_code}", "-K", "-"])
        .args(args)
        .arg(url.as_str())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    capture::join_job(&child);
    if let Some(mut to) = child.stdin.take() {
        let key = win::secret().unwrap_or_default();
        let _ = to.write_all(secret_line(&s.upload_header, &key).as_bytes());
    }
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&o.stdout);
    let (body, code) = text.rsplit_once('\n').unwrap_or_default();
    match code.parse() {
        Ok(code) if code > 0 => Ok((code, body.into())),
        _ => Err(t("err.upload_offline")),
    }
}

/// The link in the answer; `place` is like "url" or "files.0.url", empty for an answer that is
/// only the link.
fn link_in(body: &str, place: &str) -> Option<String> {
    let link = if place.is_empty() {
        body.trim().to_string()
    } else {
        let json: serde_json::Value = serde_json::from_str(body).ok()?;
        json.pointer(&format!("/{}", place.replace('.', "/")))?.as_str()?.to_string()
    };
    let u = Url::parse(&link).ok()?;
    ["http", "https"].contains(&u.scheme()).then(|| u.to_string())
}

/// A copy with a simple name: curl gives some letters in names a meaning.
struct Copy(PathBuf);

impl Copy {
    fn of(file: &Path) -> std::io::Result<Copy> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = data_dir().join("upload");
        std::fs::create_dir_all(&dir)?;
        let ext = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let to = dir.join(format!("{}-{}.{ext}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::copy(file, &to)?;
        Ok(Copy(to))
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn send(s: &Settings, file: &Path) -> Result<String, String> {
    if s.upload_url.is_empty() {
        return Err(t("err.upload_none"));
    }
    let url = address(&s.upload_url)?;
    let copy = Copy::of(file).map_err(|e| tx("err.upload", e))?;
    let name = copy.0.file_name().unwrap_or_default().to_string_lossy();
    let kind = match name.rsplit('.').next().unwrap_or_default() {
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "image/png",
    };
    let (code, body) = curl(s, copy.0.parent().unwrap_or(Path::new(".")), &["-F", &format!("file=@{name};type={kind}")], &url)?;
    match code {
        200..=299 => link_in(&body, &s.upload_link).ok_or_else(|| t("err.upload_answer")),
        401 | 403 => Err(t("err.upload_key")),
        415 => Err(t("err.upload_type")),
        413 => Err(t("err.upload_big")),
        507 => Err(t("err.upload_full")),
        _ => Err(tx("err.upload", format!("HTTP {code}"))),
    }
}

/// Deletes a file on the server. The key only goes to the server from the settings.
fn delete(s: &Settings, link: &str) -> Result<(), String> {
    let link = Url::parse(link).map_err(|e| e.to_string())?;
    if link.origin() != address(&s.upload_url)?.origin() {
        return Err(t("err.upload_other"));
    }
    match curl(s, &data_dir(), &["-X", "DELETE"], &link)?.0 {
        200..=299 | 404 => Ok(()),
        401 | 403 => Err(t("err.upload_key")),
        _ => Err(t("err.upload_keep")),
    }
}

/// The link of a file, and the file's last change: an edited picture needs a new one.
#[derive(Clone, Serialize, Deserialize)]
struct Link {
    url: String,
    time: u64,
}

pub struct Links(BTreeMap<String, Link>);

fn time(p: &Path) -> u64 {
    let t = p.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    t.map_or(0, |t| t.as_millis() as u64)
}

impl Links {
    pub fn load() -> Links {
        let text = std::fs::read(data_dir().join("links.json")).unwrap_or_default();
        Links(serde_json::from_slice(&text).unwrap_or_default())
    }

    pub fn of(&self, p: &Path) -> Option<String> {
        self.0.get(&*p.to_string_lossy()).filter(|l| l.time == time(p)).map(|l| l.url.clone())
    }

    /// The link of a file that may have changed since: the server still has the older picture.
    pub fn any(&self, p: &Path) -> Option<String> {
        self.0.get(&*p.to_string_lossy()).map(|l| l.url.clone())
    }

    /// Changes the list on disk; one at a time.
    fn change(work: impl FnOnce(&mut BTreeMap<String, Link>)) {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = Links::load().0;
        work(&mut all);
        let (file, new) = (data_dir().join("links.json"), data_dir().join("links.new"));
        let json = serde_json::to_vec(&all).unwrap_or_default();
        if let Err(e) = std::fs::write(&new, json).and_then(|()| std::fs::rename(&new, &file)) {
            eprintln!("shutter: links: {e}");
        }
    }

    pub fn renamed(from: &Path, to: &Path) {
        let _one = one();
        Links::change(|all| {
            if let Some(l) = all.remove(&*from.to_string_lossy()) {
                all.insert(to.to_string_lossy().into(), l);
            }
        });
    }
}

/// One upload, removal or rename at a time: a file deleted while it is being sent must not stay
/// on the server.
fn one() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Puts the link of `p` on the clipboard; the file is sent when it has none yet. The older picture
/// of an edited file is deleted, it may show what was made unreadable since.
pub fn link(app: &AppHandle, p: &Path) -> Result<String, String> {
    let _one = one();
    let mut old = None;
    let url = match Links::load().of(p) {
        Some(url) => url,
        None => {
            let (s, time) = (ui::settings(app), time(p));
            if !s.may_upload(crate::library::is_video(p)) {
                return Err(t("err.upload_off"));
            }
            let url = send(&s, p)?;
            old = Links::load().any(p).filter(|o| delete(&s, o).is_err());
            Links::change(|all| drop(all.insert(p.to_string_lossy().into(), Link { url: url.clone(), time })));
            ui::changed(app);
            url
        }
    };
    arboard::Clipboard::new().and_then(|mut c| c.set_text(&url)).map_err(|_| t("err.clipboard"))?;
    old.map_or(Ok(url), |o| Err(tx("err.upload_old", o)))
}

/// For captures without a panel: sends the file if the user wants that for this kind.
pub fn by_itself(app: &AppHandle, p: &Path) {
    if ui::settings(app).uploads_itself(crate::library::is_video(p))
        && let Err(e) = link(app, p)
    {
        ui::fail(app, &e);
    }
}

/// Deletes the file on the server, if it is there.
pub fn unlink(app: &AppHandle, p: &Path) -> Result<(), String> {
    let _one = one();
    if let Some(url) = Links::load().any(p) {
        delete(&ui::settings(app), &url)?;
        Links::change(|all| drop(all.remove(&*p.to_string_lossy())));
        ui::changed(app);
    }
    Ok(())
}

#[tauri::command(async)]
pub fn upload_path(app: AppHandle, path: String) -> Result<String, String> {
    link(&app, &own_file(&app, &path)?)
}

#[tauri::command(async)]
pub fn upload_remove(app: AppHandle, path: String) -> Result<(), String> {
    unlink(&app, &own_file(&app, &path)?)
}

/// Sends a small picture and deletes it again. False when it could not be deleted.
#[tauri::command(async)]
pub fn upload_test(app: AppHandle) -> Result<bool, String> {
    let s = ui::settings(&app);
    let file = data_dir().join("upload-test.png");
    image::RgbImage::from_pixel(16, 16, image::Rgb([32, 33, 36])).save(&file).map_err(|e| e.to_string())?;
    let res = send(&s, &file);
    let _ = std::fs::remove_file(&file);
    Ok(delete(&s, &res?).is_ok())
}

/// Keeps the key in the credential store of Windows; an empty one is removed.
#[tauri::command(async)]
pub fn upload_key(key: String) -> Result<(), String> {
    let key = key.trim();
    if !key.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        return Err(t("err.upload_key_bad"));
    }
    win::set_secret(key).map_err(|e| e.message())
}

/// Everything about uploads that the settings file does not hold.
pub fn forget() {
    let _ = win::set_secret("");
    let _ = std::fs::remove_file(data_dir().join("links.json"));
    let _ = std::fs::remove_dir_all(data_dir().join("upload"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_only_travels_encrypted_or_at_home() {
        for good in ["https://ss.example.com", "http://localhost:8080", "http://127.0.0.1:8090/x", "http://192.168.1.5/upload"] {
            assert!(address(good).is_ok(), "{good}");
        }
        for bad in ["", "ss.example.com", "http://ss.example.com", "http://8.8.8.8/upload", "ftp://ss.example.com", "file:///C:/x", "https://me:pw@ss.example.com"] {
            assert!(address(bad).is_err(), "{bad}");
        }
        assert_eq!(address("https://ss.example.com").unwrap().as_str(), "https://ss.example.com/upload");
        assert_eq!(address("https://ss.example.com/api/upload").unwrap().path(), "/api/upload");
    }

    #[test]
    fn links_are_found_in_the_answer() {
        let l = "https://a.b/x.png";
        assert_eq!(link_in(&format!(r#"{{"url":"{l}"}}"#), "url").as_deref(), Some(l));
        assert_eq!(link_in(&format!(r#"{{"files":[{{"url":"{l}"}}]}}"#), "files.0.url").as_deref(), Some(l));
        assert_eq!(link_in(&format!("{l}\n"), "").as_deref(), Some(l));
        for (body, place) in [(r#"{"url":"javascript:alert(1)"}"#, "url"), (r#"{"a":1}"#, "url"), ("<html>", "url"), ("", "")] {
            assert_eq!(link_in(body, place), None, "{body}");
        }
    }

    #[test]
    fn the_key_cannot_end_its_line() {
        assert_eq!(secret_line("Authorization", r#"a"b\c"#), "header = \"Authorization: a\\\"b\\\\c\"\n");
    }
}
