//! The setup file: unpacks the app to a temporary folder and starts it. Its name there holds
//! "setup", so it shows the setup window (see `src-tauri/src/setup.rs`).
#![windows_subsystem = "windows"]

use std::{env, fs, process};
use windows::Win32::Storage::Compression::*;

static APP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app.lzms"));

fn unpack() -> windows::core::Result<Vec<u8>> {
    let mut size = 0;
    // SAFETY: the first call only asks for the size, the second gets a buffer of that size.
    unsafe {
        let mut h = DECOMPRESSOR_HANDLE::default();
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h)?;
        let _ = Decompress(h, Some(APP.as_ptr().cast()), APP.len(), None, 0, Some(&mut size));
        let mut exe = vec![0u8; size];
        Decompress(h, Some(APP.as_ptr().cast()), APP.len(), Some(exe.as_mut_ptr().cast()), size, None)?;
        Ok(exe)
    }
}

fn main() -> std::io::Result<()> {
    let dir = env::temp_dir().join(format!("shutter-setup-{}", process::id()));
    let exe = dir.join("shutter-setup.exe");
    fs::create_dir_all(&dir)?;
    fs::write(&exe, unpack()?)?;
    let end = process::Command::new(&exe).args(env::args_os().skip(1)).status();
    let _ = fs::remove_file(&exe);
    let _ = fs::remove_dir(&dir);
    end.map(drop)
}
