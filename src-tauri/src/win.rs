//! The windows of other programs: what the picker can choose from. And the app's own places in
//! Windows: start with Windows, shortcuts, the list of installed programs.

use std::path::Path;

use serde::Serialize;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowTextW, IsIconic, IsWindowVisible, SetForegroundWindow,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, w};

use crate::capture::{APP_NAME, Rect};

/// Smaller ones are helpers of a program, not windows to pick.
pub const MIN_SIDE: u32 = 64;

#[derive(Debug, Clone, Serialize)]
pub struct Window {
    pub id: isize,
    pub title: String,
    #[serde(flatten)]
    pub rect: Rect,
}

fn handle(id: isize) -> HWND {
    HWND(id as *mut _)
}

/// The visible outline of a window, without its shadow.
pub fn rect(id: isize) -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: `r` is a RECT as the attribute requires; a dead handle only gives an error.
    unsafe {
        let size = size_of::<RECT>() as u32;
        DwmGetWindowAttribute(handle(id), DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size).ok()?;
    }
    Some(Rect { x: r.left, y: r.top, w: (r.right - r.left).max(0) as u32, h: (r.bottom - r.top).max(0) as u32 })
}

/// On screen, not minimized.
pub fn is_open(id: isize) -> bool {
    // SAFETY: only asks about the handle.
    unsafe { IsWindowVisible(handle(id)).as_bool() && !IsIconic(handle(id)).as_bool() }
}

pub fn activate(id: isize) {
    // SAFETY: a dead handle only gives an error.
    unsafe {
        let _ = SetForegroundWindow(handle(id));
    }
}

/// Windows a user would call windows, topmost first; `skip` is our own when it is being hidden.
pub fn list(skip: Option<isize>) -> Vec<Window> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the vector below, alive during EnumWindows; the calls only read `h`.
        unsafe {
            let mut cloaked = 0u32; // suspended store apps and windows on other desktops
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let tool = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && cloaked == 0 && !tool {
                let mut text = [0u16; 256];
                let n = GetWindowTextW(h, &mut text) as usize;
                let id = h.0 as isize;
                if let Some(rect) = rect(id).filter(|r| n > 0 && r.w >= MIN_SIDE && r.h >= MIN_SIDE) {
                    let out = &mut *(out.0 as *mut Vec<Window>);
                    out.push(Window { id, title: String::from_utf16_lossy(&text[..n]), rect });
                }
            }
        }
        true.into()
    }
    let mut out: Vec<Window> = Vec::new();
    // SAFETY: see `each`.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut out as isize));
    }
    // the desktop itself is a window of explorer with this title
    out.retain(|w| Some(w.id) != skip && w.title != "Program Manager");
    out
}

/// Adds or removes the app from the programs that start with Windows.
pub fn set_autostart(on: bool, exe: &Path) -> Result<(), String> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let name = HSTRING::from(APP_NAME);
    if on {
        return set_text(key, &name, &format!("\"{}\" --hidden", exe.display())).map_err(|e| e.message());
    }
    // SAFETY: plain call with valid strings.
    let res = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &name) };
    if res == ERROR_SUCCESS || res == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(res.to_hresult().message()) }
}

fn set_text(key: PCWSTR, name: &HSTRING, text: &str) -> windows::core::Result<()> {
    let value: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the data is `value`, zero-terminated, with its size in bytes.
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(value.as_ptr().cast()), value.len() as u32 * 2).ok()
    }
}

const UNINSTALL: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Shutter");

/// Puts the app in the list of installed programs; `kb` is its size.
pub fn register(home: &Path, exe: &Path, kb: u32) -> windows::core::Result<()> {
    for (name, text) in [
        ("DisplayName", "Shutter".into()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        ("Publisher", "Shutter".into()),
        ("DisplayIcon", exe.display().to_string()),
        ("InstallLocation", home.display().to_string()),
        ("UninstallString", format!("\"{}\" --uninstall", exe.display())),
    ] {
        set_text(UNINSTALL, &name.into(), &text)?;
    }
    for (name, n) in [("EstimatedSize", kb), ("NoModify", 1), ("NoRepair", 1)] {
        // SAFETY: a DWORD value points to four bytes.
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, UNINSTALL, &HSTRING::from(name), REG_DWORD.0, Some((&raw const n).cast()), 4)
                .ok()?;
        }
    }
    Ok(())
}

pub fn unregister() {
    // SAFETY: deletes only our own key; a missing one is fine.
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL);
    }
}

/// The name of the upload key in the credential store of Windows.
const SECRET: PCWSTR = w!("Shutter upload key");

/// Stores the upload key, readable only for this user; an empty one is deleted.
pub fn set_secret(key: &str) -> windows::core::Result<()> {
    if key.is_empty() {
        // SAFETY: a plain call; a missing entry is fine.
        let _ = unsafe { CredDeleteW(SECRET, CRED_TYPE_GENERIC, None) };
        return Ok(());
    }
    let mut bytes = key.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: windows::core::PWSTR(SECRET.0.cast_mut()),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: `cred` points to `bytes` and a constant, both outlive the call, which only reads.
    unsafe { CredWriteW(&cred, 0) }
}

pub fn secret() -> Option<String> {
    let mut cred = std::ptr::null_mut();
    // SAFETY: on success `cred` points to one entry, which is copied and then freed once.
    unsafe {
        CredReadW(SECRET, CRED_TYPE_GENERIC, None, &mut cred).ok()?;
        let c = &*cred;
        let bytes = if c.CredentialBlobSize == 0 { &[] } else { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize) };
        let key = String::from_utf8(bytes.to_vec()).ok();
        CredFree(cred.cast());
        key
    }
}

/// Writes a shortcut file to `exe`.
pub fn shortcut(link: &Path, exe: &Path) -> windows::core::Result<()> {
    // SAFETY: COM is started on this thread first; the strings outlive the calls.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetWorkingDirectory(&HSTRING::from(exe.parent().unwrap_or(exe)))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)
    }
}
