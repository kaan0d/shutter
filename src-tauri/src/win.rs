//! The windows of other programs: what the picker can choose from. And starting with Windows.

use serde::Serialize;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowTextW, IsIconic, IsWindowVisible, SetForegroundWindow,
    WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, w};

use crate::capture::{APP_NAME, MIN_SIDE, Rect};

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
pub fn set_autostart(on: bool) -> Result<(), String> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let name = HSTRING::from(APP_NAME);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut value: Vec<u16> = format!("\"{}\" --hidden", exe.display()).encode_utf16().collect();
    value.push(0);
    // SAFETY: the data is `value`, zero-terminated, with its size in bytes.
    let res = unsafe {
        if on {
            RegSetKeyValueW(HKEY_CURRENT_USER, key, &name, REG_SZ.0, Some(value.as_ptr().cast()), value.len() as u32 * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &name)
        }
    };
    if res == ERROR_SUCCESS || (!on && res == ERROR_FILE_NOT_FOUND) { Ok(()) } else { Err(res.to_hresult().message()) }
}
