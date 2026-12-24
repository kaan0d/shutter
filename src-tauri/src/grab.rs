//! Where the pictures of a recording come from: a window by itself (Windows.Graphics.Capture, sent
//! to ffmpeg as raw pictures), or a screen as Windows duplicates it (ffmpeg's `ddagrab`).

use std::fs::File;
use std::io::Write;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Foundation::TimeSpan;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::core::{Interface, Result, factory};

use crate::capture::{Rect, cut_rect, even_down};

/// A still window sends its picture again this often, so that the limits of ffmpeg keep working.
const AGAIN: Duration = Duration::from_millis(250);

fn handle(id: isize) -> HWND {
    HWND(id as *mut _)
}

pub fn exists(id: isize) -> bool {
    // SAFETY: only looks the handle up.
    unsafe { IsWindow(Some(handle(id))).as_bool() }
}

fn item(id: isize) -> Result<GraphicsCaptureItem> {
    // SAFETY: a dead handle only gives an error.
    unsafe { factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(handle(id)) }
}

/// The size of a video of this window; None when Windows cannot capture it.
pub fn window_size(id: isize) -> Option<(u32, u32)> {
    if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
        return None;
    }
    let s = item(id).ok()?.Size().ok()?;
    (s.Width > 1 && s.Height > 1).then(|| (even_down(s.Width as u32), even_down(s.Height as u32)))
}

/// A pipe that holds a whole picture; the usual one passes only 4 KB at a time, too slow for a big
/// window. Returns the end for ffmpeg and the one for `Feed`.
pub fn pipe((w, h): (u32, u32)) -> Result<(OwnedHandle, File)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: the new handles have no other owner.
    unsafe {
        CreatePipe(&mut read, &mut write, None, w * h * 4)?;
        Ok((OwnedHandle::from_raw_handle(read.0), File::from_raw_handle(write.0)))
    }
}

/// Sends the pictures of a window to ffmpeg until it is dropped or the window is closed.
pub struct Feed(Arc<AtomicBool>);

impl Feed {
    pub fn start(id: isize, size: (u32, u32), fps: u8, cursor: bool, to: File) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let end = stop.clone();
        std::thread::spawn(move || {
            if let Err(e) = feed(id, size, fps, cursor, to, &end) {
                eprintln!("shutter: window: {e}");
            }
        });
        Feed(stop)
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn feed(id: isize, size: (u32, u32), fps: u8, cursor: bool, mut to: File, stop: &AtomicBool) -> Result<()> {
    let (mut device, mut context) = (None, None);
    // SAFETY: the out pointers live through the call.
    unsafe {
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let (d, c) = (Some(&raw mut device), Some(&raw mut context));
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION, d, None, c)?;
    }
    let (device, context) = (device.unwrap(), context.unwrap());
    // SAFETY: a live device.
    let shared: IDirect3DDevice =
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? }.cast()?;
    let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
    let item = item(id)?;
    let mut now = item.Size()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&shared, format, 2, now)?;
    let session = pool.CreateCaptureSession(&item)?;
    // older versions of Windows do not know these
    let _ = session.SetIsCursorCaptureEnabled(cursor);
    let _ = session.SetIsBorderRequired(false);
    let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 5_000_000 / i64::from(fps) });
    session.StartCapture()?;

    let step = Duration::from_secs(1) / u32::from(fps);
    let mut image = vec![0u8; (size.0 * size.1 * 4) as usize];
    let mut copy: Option<ID3D11Texture2D> = None;
    let mut sent: Option<Instant> = None;
    let mut due = Instant::now();
    loop {
        let ending = stop.load(Ordering::Relaxed);
        let mut frame = None;
        while let Ok(f) = pool.TryGetNextFrame() {
            frame = Some(f);
        }
        let fresh = frame.is_some();
        if let Some(f) = frame {
            let content = f.ContentSize()?;
            // SAFETY: the texture belongs to the frame, which is alive; the mapped memory is only
            // read until Unmap, inside its own size.
            unsafe {
                let texture: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
                let mut d = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut d);
                if copy.is_none() {
                    let own = D3D11_TEXTURE2D_DESC {
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                        ..d
                    };
                    device.CreateTexture2D(&own, None, Some(&mut copy))?;
                }
                let copy = copy.as_ref().unwrap();
                context.CopyResource(copy, &texture);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let pitch = m.RowPitch as usize;
                let from = std::slice::from_raw_parts(m.pData.cast::<u8>(), pitch * d.Height as usize);
                let seen = (d.Width.min(content.Width.max(1) as u32), d.Height.min(content.Height.max(1) as u32));
                fit(from, pitch, seen, &mut image, size);
                context.Unmap(copy, 0);
            }
            drop(f);
            if content != now && content.Width > 0 && content.Height > 0 {
                now = content;
                copy = None;
                pool.Recreate(&shared, format, 2, now)?;
            }
        }
        if (fresh || sent.is_some_and(|s| ending || s.elapsed() >= AGAIN)) && to.write_all(&image).is_ok() {
            sent = Some(Instant::now());
        } else if fresh {
            break; // ffmpeg has ended
        }
        if ending || !exists(id) {
            break;
        }
        due = (due + step).max(Instant::now());
        std::thread::sleep(due - Instant::now().min(due));
    }
    session.Close()?;
    pool.Close()
}

/// Puts a picture (4 bytes per pixel, rows of `pitch` bytes) in the middle of one with a fixed size;
/// a bigger one is made smaller. One pixel too much, from an odd size, is cut off.
fn fit(from: &[u8], pitch: usize, (sw, sh): (u32, u32), to: &mut [u8], (w, h): (u32, u32)) {
    let row = w as usize * 4;
    if sw <= w + 1 && sh <= h + 1 {
        let (cw, ch) = (sw.min(w) as usize * 4, sh.min(h) as usize);
        let (x, y) = ((w - sw.min(w)) as usize / 2 * 4, (h as usize - ch) / 2);
        if cw < row || ch < h as usize {
            to.fill(0);
        }
        for n in 0..ch {
            to[(y + n) * row + x..][..cw].copy_from_slice(&from[n * pitch..][..cw]);
        }
        return;
    }
    to.fill(0);
    let k = f64::max(f64::from(sw) / f64::from(w), f64::from(sh) / f64::from(h));
    let (tw, th) = (((f64::from(sw) / k) as usize).clamp(1, w as usize), ((f64::from(sh) / k) as usize).clamp(1, h as usize));
    let (x0, y0) = ((w as usize - tw) / 2 * 4, (h as usize - th) / 2);
    // each new pixel from its four neighbours, in 1/256
    let spots = |n: usize, size: u32| -> Vec<(usize, usize, u32)> {
        let last = size as usize - 1;
        (0..n)
            .map(|i| {
                let at = ((i as f64 + 0.5) * k - 0.5).clamp(0.0, last as f64);
                (at as usize, (at as usize + 1).min(last), (at.fract() * 256.0) as u32)
            })
            .collect()
    };
    let across = spots(tw, sw);
    for (n, (a, b, fy)) in spots(th, sh).into_iter().enumerate() {
        let (up, low) = (&from[a * pitch..], &from[b * pitch..]);
        let line = &mut to[(y0 + n) * row + x0..][..tw * 4];
        for (px, &(l, r, fx)) in line.as_chunks_mut::<4>().0.iter_mut().zip(&across) {
            for c in 0..3 {
                let mix = |s: &[u8]| u32::from(s[l * 4 + c]) * (256 - fx) + u32::from(s[r * 4 + c]) * fx;
                px[c] = ((mix(up) * (256 - fy) + mix(low) * fy) >> 16) as u8;
            }
        }
    }
}

/// The one screen that shows all of an area.
pub struct Screen {
    /// ffmpeg's number of it.
    pub number: u32,
    pub corner: (i32, i32),
}

/// The screen that `r` is on. None when `ddagrab` cannot show all of `r`: a turned screen, one on a
/// second graphics card, or an area on several screens (two at once give 18 pictures a second).
pub fn screen(r: Rect) -> Option<Screen> {
    // SAFETY: plain queries.
    unsafe {
        let card = CreateDXGIFactory1::<IDXGIFactory1>().ok()?.EnumAdapters(0).ok()?;
        (0..).map_while(|n| card.EnumOutputs(n).ok()?.GetDesc().ok().map(|d| (n, d))).find_map(|(number, d)| {
            let b = d.DesktopCoordinates;
            let all = Rect { x: b.left, y: b.top, w: (b.right - b.left) as u32, h: (b.bottom - b.top) as u32 };
            let straight = [DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED].contains(&d.Rotation);
            (straight && cut_rect(r, all) == Some(r)).then_some(Screen { number, corner: (b.left, b.top) })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_changes_size_keeps_the_video_size() {
        let pic = |w: u32, h: u32| vec![200u8; (w * h * 4) as usize];
        let at = |v: &[u8], x: usize, y: usize| v[(y * 8 + x) * 4];
        let mut out = vec![9u8; 8 * 6 * 4];
        fit(&pic(9, 7), 36, (9, 7), &mut out, (8, 6)); // an odd window: one row and column less
        assert!(out.iter().all(|&v| v == 200));
        fit(&pic(4, 2), 16, (4, 2), &mut out, (8, 6)); // smaller: in the middle, black around it
        assert_eq!((at(&out, 1, 2), at(&out, 2, 2), at(&out, 5, 3), at(&out, 6, 3), at(&out, 2, 1)), (0, 200, 200, 0, 0));
        fit(&pic(32, 12), 128, (32, 12), &mut out, (8, 6)); // wider: made smaller, bars above and below
        assert_eq!((at(&out, 0, 0), at(&out, 0, 1), at(&out, 7, 3), at(&out, 0, 5)), (0, 200, 200, 0));
        fit(&pic(500, 1), 2000, (500, 1), &mut out, (8, 6));
    }
}
