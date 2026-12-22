//! Packs the release build of the app into this one.

use std::{env, fs, path::Path};
use windows::Win32::Storage::Compression::*;

fn main() {
    let app = "../src-tauri/target/release/shutter.exe";
    println!("cargo::rerun-if-changed={app}");
    let exe = fs::read(app).expect("build the app first: cargo build --release in src-tauri");
    let mut packed = vec![0u8; exe.len() + 4096];
    let mut n = 0;
    // SAFETY: the sizes belong to the buffers; the handle is used only here.
    unsafe {
        let mut h = COMPRESSOR_HANDLE::default();
        CreateCompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h).unwrap();
        // one block for everything packs best
        let block = 64u32 << 20;
        SetCompressorInformation(h, COMPRESS_INFORMATION_CLASS_BLOCK_SIZE, (&raw const block).cast(), 4).unwrap();
        Compress(h, Some(exe.as_ptr().cast()), exe.len(), Some(packed.as_mut_ptr().cast()), packed.len(), &mut n).unwrap();
    }
    packed.truncate(n);
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("app.lzms"), packed).unwrap();

    // the version has one place, the app
    let app = "../src-tauri/Cargo.toml";
    println!("cargo::rerun-if-changed={app}");
    let toml = fs::read_to_string(app).unwrap();
    let version = toml.lines().find_map(|l| l.strip_prefix("version = ")).unwrap().trim_matches('"').to_string();
    let packed = version.split('.').fold(0, |v, n| v << 16 | n.parse::<u64>().unwrap()) << 16;

    let mut res = tauri_winres::WindowsResource::new();
    res.set("ProductVersion", &version).set("FileVersion", &version);
    res.set_version_info(tauri_winres::VersionInfo::PRODUCTVERSION, packed);
    res.set_version_info(tauri_winres::VersionInfo::FILEVERSION, packed);
    res.set_icon("../src-tauri/icons/icon.ico").set("ProductName", "Shutter").set("FileDescription", "Shutter setup");
    res.compile().unwrap();
}
