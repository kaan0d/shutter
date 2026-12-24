//! Keeps the pictures and videos that Shutter sends and gives each one a link. Files are the only
//! storage: no database, no accounts, one secret key.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::extract::{DefaultBodyLimit, Multipart, Path as Name, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tower::ServiceExt;
use tower_http::services::ServeFile;

const NAME_LEN: usize = 12;
const LETTERS: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const TYPES: [&str; 6] = ["png", "jpg", "gif", "webp", "mp4", "webm"];
/// Uploads stop when the disk has less free space than this: other programs need it too.
const SPARE: u64 = 1 << 30;
/// Uploads that never finished are removed after this.
const STALE: Duration = Duration::from_secs(24 * 60 * 60);

struct Config {
    key: String,
    /// What the links start with, without a slash at the end.
    url: String,
    data: PathBuf,
    max_file: u64,
    max_total: u64,
    /// Files older than this are deleted; None keeps them.
    keep: Option<Duration>,
    pictures: bool,
    videos: bool,
    listen: String,
}

impl Config {
    fn read(value: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        let var = |name: &str| value(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let number = |name: &str, default: u64| match var(name) {
            Some(v) => v.parse::<u64>().map_err(|_| format!("{name} must be a whole number")),
            None => Ok(default),
        };
        let switch = |name: &str| match var(name).as_deref() {
            None | Some("on" | "1" | "true") => Ok(true),
            Some("off" | "0" | "false") => Ok(false),
            _ => Err(format!("{name} must be on or off")),
        };
        let key = var("SHUTTER_KEY").ok_or("SHUTTER_KEY is missing")?;
        if key.len() < 24 {
            return Err("SHUTTER_KEY is too short, make one with: openssl rand -hex 32".into());
        }
        let url = var("SHUTTER_URL").ok_or("SHUTTER_URL is missing, for example https://ss.example.com")?;
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Err("SHUTTER_URL must start with https://".into());
        }
        let days = number("SHUTTER_KEEP_DAYS", 0)?;
        Ok(Config {
            key,
            url: url.trim_end_matches('/').into(),
            data: var("SHUTTER_DATA").unwrap_or_else(|| "/data".into()).into(),
            max_file: number("SHUTTER_MAX_MB", 200)? << 20,
            max_total: number("SHUTTER_MAX_TOTAL_MB", 10_240)? << 20,
            keep: (days > 0).then(|| Duration::from_secs(days * 24 * 60 * 60)),
            pictures: switch("SHUTTER_PICTURES")?,
            videos: switch("SHUTTER_VIDEOS")?,
            listen: var("SHUTTER_LISTEN").unwrap_or_else(|| "127.0.0.1:8080".into()),
        })
    }

    /// The key comes in `Authorization`, with or without "Bearer ". Takes the same time for every
    /// wrong key of the same length.
    fn allows(&self, headers: &HeaderMap) -> bool {
        let given = headers.get(header::AUTHORIZATION).map(HeaderValue::as_bytes).unwrap_or_default();
        let given = given.strip_prefix(b"Bearer ").unwrap_or(given);
        let key = self.key.as_bytes();
        given.len() == key.len() && given.iter().zip(key).fold(0, |all, (a, b)| all | (a ^ b)) == 0
    }
}

/// The value of a line like `NAME=value`.
fn line_value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix(name)?.strip_prefix('=')).map(String::from)
}

/// The program on Windows has its settings and files in one folder. The first start makes them,
/// with a new key.
fn at_home(home: &Path) -> Result<Config, String> {
    let (file, data) = (home.join("settings.txt"), home.join("files"));
    let bad = |e: std::io::Error| format!("{}: {e}", home.display());
    std::fs::create_dir_all(&data).map_err(bad)?;
    if !file.exists() {
        let mut key = [0u8; 32];
        getrandom::fill(&mut key).map_err(|e| e.to_string())?;
        let key: String = key.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(&file, include_str!("settings.txt").replace("{key}", &key)).map_err(bad)?;
    }
    let text = std::fs::read_to_string(&file).map_err(bad)?;
    let mut c = Config::read(|name| line_value(&text, name)).map_err(|e| format!("{}: {e}", file.display()))?;
    c.data = data;
    println!("Shutter server\n\n  Address   {}\n  Key       in {}\n  Files     {}\n", c.url, file.display(), c.data.display());
    println!("Close this window to stop it. Links only open while it runs.\n");
    Ok(c)
}

type Shared = State<Arc<Config>>;

fn no(code: StatusCode, why: &str) -> Response {
    (code, Json(json!({ "error": why }))).into_response()
}

/// The type of a file from its first bytes; its name and what the sender says do not count.
fn kind(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("mp4"),
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Some("webm"),
        _ => None,
    }
}

/// 12 random letters: about 71 bits, so links cannot be guessed.
fn random_name() -> Result<String, getrandom::Error> {
    let mut name = String::new();
    while name.len() < NAME_LEN {
        let mut b = [0u8; 1];
        getrandom::fill(&mut b)?;
        // 248 is the last multiple of 62: larger bytes would favour some letters
        if b[0] < 248 {
            name.push(LETTERS[b[0] as usize % 62] as char);
        }
    }
    Ok(name)
}

/// Only names this server gives out, so no request can leave the folder.
fn valid(name: &str) -> bool {
    name.split_once('.').is_some_and(|(stem, ext)| {
        stem.len() == NAME_LEN && stem.bytes().all(|c| c.is_ascii_alphanumeric()) && TYPES.contains(&ext)
    })
}

fn used(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum()
}

/// A file that is still coming in; gone when the upload breaks off.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn upload(State(c): Shared, headers: HeaderMap, mut form: Multipart) -> Response {
    if !c.allows(&headers) {
        skip(&mut form).await;
        return no(StatusCode::UNAUTHORIZED, "wrong key");
    }
    match store(&c, &mut form).await {
        Ok(name) => (StatusCode::CREATED, Json(json!({ "url": format!("{}/{name}", c.url) }))).into_response(),
        Err((code, why)) => {
            eprintln!("upload refused: {why}");
            skip(&mut form).await;
            no(code, &why)
        }
    }
}

/// Reads the rest of a refused upload and throws it away. Without this the connection closes while
/// the sender is still sending, and Caddy answers 502 instead of the reason.
/// shortcut: ten seconds at most, so a slow and big upload still ends in a 502.
async fn skip(form: &mut Multipart) {
    let rest = async { while let Ok(Some(_)) = form.next_field().await {} };
    let _ = tokio::time::timeout(Duration::from_secs(10), rest).await;
}

async fn store(c: &Config, form: &mut Multipart) -> Result<String, (StatusCode, String)> {
    let broken = |e: axum::extract::multipart::MultipartError| (StatusCode::BAD_REQUEST, e.body_text());
    let disk = |e: std::io::Error| (StatusCode::INTERNAL_SERVER_ERROR, format!("cannot write: {e}"));
    let mut file = loop {
        match form.next_field().await.map_err(broken)? {
            Some(f) if f.name() == Some("file") => break f,
            Some(_) => {}
            None => return Err((StatusCode::BAD_REQUEST, "no field named file".into())),
        }
    };
    let free = fs4::available_space(&c.data).map_err(disk)?.saturating_sub(SPARE);
    let room = c.max_total.saturating_sub(used(&c.data)).min(free);
    let name = random_name().map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let part = Part(c.data.join(format!("{name}.part")));
    let mut out = tokio::fs::File::create(&part.0).await.map_err(disk)?;
    let (mut size, mut head) = (0u64, Vec::new());
    while let Some(bytes) = file.chunk().await.map_err(broken)? {
        size += bytes.len() as u64;
        if size > c.max_file {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "the file is too large".into()));
        }
        if size > room {
            return Err((StatusCode::INSUFFICIENT_STORAGE, "the storage limit is reached".into()));
        }
        if head.len() < 12 {
            head.extend(bytes.iter().take(12));
        }
        out.write_all(&bytes).await.map_err(disk)?;
    }
    let ext = kind(&head).ok_or((StatusCode::UNSUPPORTED_MEDIA_TYPE, "only pictures and videos".to_string()))?;
    out.sync_all().await.map_err(disk)?;
    drop(out);
    if !(if ["gif", "mp4", "webm"].contains(&ext) { c.videos } else { c.pictures }) {
        return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, format!("{ext} files are switched off")));
    }
    let name = format!("{name}.{ext}");
    std::fs::rename(&part.0, c.data.join(&name)).map_err(disk)?;
    Ok(name)
}

async fn show(State(c): Shared, Name(name): Name<String>, req: Request) -> Response {
    if !valid(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(res) = ServeFile::new(c.data.join(name)).oneshot(req).await;
    let mut res = res.into_response();
    for (key, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // ask every time: a deleted file must not live on in browsers or at Cloudflare
        (header::CACHE_CONTROL, "private, no-cache"),
        (header::HeaderName::from_static("x-robots-tag"), "noindex"),
    ] {
        res.headers_mut().insert(key, HeaderValue::from_static(value));
    }
    res
}

async fn remove(State(c): Shared, Name(name): Name<String>, headers: HeaderMap) -> Response {
    if !c.allows(&headers) {
        return no(StatusCode::UNAUTHORIZED, "wrong key");
    }
    if !valid(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match std::fs::remove_file(c.data.join(name)) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND.into_response(),
        Err(e) => no(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// Deletes files that are past their time. Anything this server did not write stays.
fn clean(c: &Config, now: SystemTime) {
    for f in std::fs::read_dir(&c.data).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let part = name.strip_suffix(".part").is_some_and(|n| valid(&format!("{n}.png")));
        let limit = if part { Some(STALE) } else { c.keep.filter(|_| valid(&name)) };
        let age = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok());
        if limit.zip(age).is_some_and(|(limit, age)| age > limit) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Takes the folder over, but never one with other files: names that look like ours would be public
/// and could be cleaned away.
fn claim(dir: &Path) -> Result<(), String> {
    let mark = dir.join(".shutter-server");
    let foreign = |n: &str| !valid(n) && !n.ends_with(".part");
    let files = std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    if !mark.exists() && files.flatten().any(|f| foreign(&f.file_name().to_string_lossy())) {
        return Err(format!("{} has other files in it, use an empty folder", dir.display()));
    }
    std::fs::write(&mark, "").map_err(|e| format!("cannot write to {}: {e}", dir.display()))
}

fn app(c: Arc<Config>) -> Router {
    Router::new()
        .route("/", get(|| async { "Shutter server\n" }))
        .route("/upload", post(upload))
        .route("/{name}", get(show).delete(remove))
        .layer(DefaultBodyLimit::disable()) // `store` counts the bytes
        .with_state(c)
}

async fn stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        // docker and systemd stop a program with this one
        let mut term = signal(SignalKind::terminate()).expect("signal");
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    // without settings from outside, Windows users start it with a double click
    let home = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows) && std::env::var_os("SHUTTER_KEY").is_none());
    let c = match &home {
        Some(dir) => at_home(&Path::new(dir).join("shutter-server")),
        None => Config::read(|name| std::env::var(name).ok()),
    };
    let Err(e) = (match c {
        Ok(c) => run(c).await,
        Err(e) => Err(e),
    }) else {
        return std::process::ExitCode::SUCCESS;
    };
    eprintln!("{e}");
    if home.is_some() {
        println!("\nPress Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    std::process::ExitCode::FAILURE
}

async fn run(c: Config) -> Result<(), String> {
    let c = Arc::new(c);
    claim(&c.data)?;
    let cleaner = c.clone();
    tokio::spawn(async move {
        let mut hour = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            hour.tick().await;
            clean(&cleaner, SystemTime::now());
        }
    });
    let listen = &c.listen;
    let socket = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("{listen}: {e}"))?;
    println!("listening on {listen}, links start with {}", c.url);
    axum::serve(socket, app(c.clone())).with_graceful_shutdown(stop()).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};

    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and the rest of it";

    fn config(dir: &Path) -> Config {
        Config { key: KEY.into(), url: "https://ss.example.com".into(), data: dir.into(), max_file: 1000, max_total: 1500, keep: None, pictures: true, videos: true, listen: String::new() }
    }

    async fn ask(c: Config, req: Request) -> (StatusCode, HeaderMap, Vec<u8>) {
        let r = app(Arc::new(c)).oneshot(req).await.unwrap();
        (r.status(), r.headers().clone(), to_bytes(r.into_body(), 1 << 20).await.unwrap().to_vec())
    }

    fn send(key: &str, field: &str, file: &[u8]) -> Request {
        let head = format!("--XX\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"../../a.html\"\r\n\r\n");
        let body = [head.as_bytes(), file, b"\r\n--XX--\r\n"].concat();
        Request::post("/upload").header("authorization", key).header("content-type", "multipart/form-data; boundary=XX").body(Body::from(body)).unwrap()
    }

    fn call(method: &str, path: &str, key: &str) -> Request {
        Request::builder().method(method).uri(path).header("authorization", key).body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn a_picture_gets_a_link_and_can_be_removed() {
        let d = tempfile::tempdir().unwrap();
        let (code, _, body) = ask(config(d.path()), send(&format!("Bearer {KEY}"), "file", PNG)).await;
        assert_eq!(code, StatusCode::CREATED);
        let url = serde_json::from_slice::<serde_json::Value>(&body).unwrap()["url"].as_str().unwrap().to_string();
        let path = url.strip_prefix("https://ss.example.com").unwrap();
        assert!(valid(&path[1..]) && path.ends_with(".png"), "{path}");

        let (code, head, body) = ask(config(d.path()), call("GET", path, "")).await;
        assert_eq!((code, body.as_slice()), (StatusCode::OK, PNG));
        assert_eq!((&head["content-type"], &head["x-content-type-options"]), (&"image/png".parse().unwrap(), &"nosniff".parse().unwrap()));
        // players ask for parts of a video
        let mut part = call("GET", path, "");
        part.headers_mut().insert("range", "bytes=1-3".parse().unwrap());
        let (code, _, body) = ask(config(d.path()), part).await;
        assert_eq!((code, body.as_slice()), (StatusCode::PARTIAL_CONTENT, &b"PNG"[..]));

        assert_eq!(ask(config(d.path()), call("DELETE", path, "wrong")).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(ask(config(d.path()), call("DELETE", path, KEY)).await.0, StatusCode::NO_CONTENT);
        assert_eq!(ask(config(d.path()), call("GET", path, "")).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn bad_uploads_leave_nothing_behind() {
        let d = tempfile::tempdir().unwrap();
        let big = [PNG, &[0; 1000]].concat();
        for (key, field, file, want) in [
            ("", "file", PNG, StatusCode::UNAUTHORIZED),
            ("0123456789abcdef0123456789abcdeX", "file", PNG, StatusCode::UNAUTHORIZED),
            (KEY, "other", PNG, StatusCode::BAD_REQUEST),
            (KEY, "file", b"<html><script>", StatusCode::UNSUPPORTED_MEDIA_TYPE),
            (KEY, "file", b"", StatusCode::UNSUPPORTED_MEDIA_TYPE),
            (KEY, "file", &big, StatusCode::PAYLOAD_TOO_LARGE),
        ] {
            assert_eq!(ask(config(d.path()), send(key, field, file)).await.0, want, "{field}");
        }
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        std::fs::write(d.path().join("full"), [0; 1490]).unwrap();
        assert_eq!(ask(config(d.path()), send(KEY, "file", PNG)).await.0, StatusCode::INSUFFICIENT_STORAGE);
    }

    #[tokio::test]
    async fn only_our_own_names_are_served() {
        let d = tempfile::tempdir().unwrap();
        for f in ["secret.txt", "AAAAAAAAAAAA.part", "AAAAAAAAAAAA.html"] {
            std::fs::write(d.path().join(f), "x").unwrap();
        }
        for path in ["/secret.txt", "/AAAAAAAAAAAA.part", "/AAAAAAAAAAAA.html", "/..%2Fsecret.txt", "/%2e%2e%2f%2e%2e%2fetc%2fpasswd"] {
            assert_eq!(ask(config(d.path()), call("GET", path, KEY)).await.0, StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[tokio::test]
    async fn pictures_and_videos_can_be_switched_off() {
        let d = tempfile::tempdir().unwrap();
        const MP4: &[u8] = b"\0\0\0\x18ftypisom and more";
        for (pictures, videos, file, ok) in
            [(false, true, PNG, false), (false, true, MP4, true), (true, false, PNG, true), (true, false, MP4, false), (true, false, b"GIF89a and more", false)]
        {
            let (code, ..) = ask(Config { pictures, videos, ..config(d.path()) }, send(KEY, "file", file)).await;
            assert_eq!(code, if ok { StatusCode::CREATED } else { StatusCode::UNSUPPORTED_MEDIA_TYPE });
        }
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2);
    }

    #[test]
    fn the_first_start_on_windows_makes_safe_settings() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("shutter-server");
        let c = at_home(&home).unwrap();
        assert!(c.key.len() == 64 && c.listen == "127.0.0.1:8090" && c.pictures && c.videos && c.data == home.join("files"));
        assert_eq!(at_home(&home).unwrap().key, c.key, "the second start keeps the key");
        assert_ne!(at_home(&d.path().join("other")).unwrap().key, c.key);
        let file = home.join("settings.txt");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("VIDEOS=on", "VIDEOS=off").replace('\n', "\r\n")).unwrap();
        assert!(!at_home(&home).unwrap().videos);
        std::fs::write(&file, text.replace("VIDEOS=on", "VIDEOS=maybe")).unwrap();
        assert!(at_home(&home).is_err());
    }

    #[test]
    fn a_folder_with_other_files_is_refused() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("Screenshot12.png"), "x").unwrap();
        std::fs::write(d.path().join("holiday photo.png"), "x").unwrap();
        assert!(claim(d.path()).is_err());
        std::fs::remove_file(d.path().join("holiday photo.png")).unwrap();
        claim(d.path()).unwrap();
        std::fs::write(d.path().join("notes.txt"), "x").unwrap();
        claim(d.path()).unwrap();
    }

    #[test]
    fn only_old_files_of_ours_are_cleaned() {
        let d = tempfile::tempdir().unwrap();
        for f in ["AAAAAAAAAAAA.png", "BBBBBBBBBBBB.part", "notes.txt"] {
            std::fs::write(d.path().join(f), "x").unwrap();
        }
        let left = || std::fs::read_dir(d.path()).unwrap().count();
        let day = Duration::from_secs(24 * 60 * 60);
        let c = Config { keep: Some(day * 7), ..config(d.path()) };
        clean(&c, SystemTime::now());
        assert_eq!(left(), 3);
        clean(&c, SystemTime::now() + day * 2);
        assert_eq!(left(), 2, "the broken upload");
        clean(&Config { keep: None, ..config(d.path()) }, SystemTime::now() + day * 900);
        assert_eq!(left(), 2, "kept for ever");
        clean(&c, SystemTime::now() + day * 8);
        assert!(d.path().join("notes.txt").exists() && left() == 1);
    }
}
