//! Scrolling screenshot: grabs an area, turns the mouse wheel, grabs again, and joins the
//! pictures where they overlap.

use std::time::Duration;

use image::RgbImage;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetCursorPos, GetIconInfo, ICONINFO, IDC_ARROW,
    LoadCursorW, SetCursorPos,
};

use crate::capture::Rect;

const MAX_STEPS: usize = 60;
const MAX_HEIGHT: u32 = 30_000;
/// Time a page gets to finish its smooth scrolling.
const SETTLE: Duration = Duration::from_millis(450);

/// The mouse pointer in a picture.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    Hidden,
    Shown,
    /// An arrow: the real pointer still has the cross of our picker.
    Arrow,
}

/// The pixels of `r` on the desktop: rows from the top, blue, green, red and an unused byte.
pub fn pixels(r: Rect, pointer: Pointer) -> Option<Vec<u8>> {
    let (w, h) = (r.w as i32, r.h as i32);
    let mut px = vec![0u8; r.w as usize * r.h as usize * 4];
    // SAFETY: every object is released here; `px` has room for h rows of w 4-byte pixels.
    let ok = unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp.into());
        let copied = BitBlt(dc, 0, 0, w, h, Some(screen), r.x, r.y, SRCCOPY | CAPTUREBLT).is_ok();
        if pointer != Pointer::Hidden {
            draw_pointer(dc, r, pointer);
        }
        SelectObject(dc, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let rows = GetDIBits(dc, bmp, 0, r.h, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        copied && rows == h
    };
    ok.then_some(px)
}

/// Draws the mouse pointer into a picture of `r`. Without one on screen nothing happens.
unsafe fn draw_pointer(dc: HDC, r: Rect, pointer: Pointer) {
    // SAFETY: the pointer belongs to Windows; the two bitmaps of `icon` are ours and released.
    unsafe {
        let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        if GetCursorInfo(&mut c).is_err() || c.flags != CURSOR_SHOWING {
            return;
        }
        if pointer == Pointer::Arrow
            && let Ok(arrow) = LoadCursorW(None, IDC_ARROW)
        {
            c.hCursor = arrow;
        }
        let mut icon = ICONINFO::default();
        if GetIconInfo(c.hCursor.into(), &mut icon).is_ok() {
            let (x, y) = (c.ptScreenPos.x - r.x - icon.xHotspot as i32, c.ptScreenPos.y - r.y - icon.yHotspot as i32);
            let _ = DrawIconEx(dc, x, y, c.hCursor.into(), 0, 0, 0, None, DI_NORMAL);
            let _ = DeleteObject(icon.hbmMask.into());
            let _ = DeleteObject(icon.hbmColor.into());
        }
    }
}

/// The part `r` of `px`, the pixels of `all`. None when `r` is not inside.
pub fn crop(px: &[u8], all: Rect, r: Rect) -> Option<Vec<u8>> {
    if crate::capture::cut_rect(r, all) != Some(r) {
        return None;
    }
    let (x, y) = ((r.x - all.x) as usize * 4, (r.y - all.y) as usize);
    let rows = px.chunks_exact(all.w as usize * 4).skip(y).take(r.h as usize);
    Some(rows.flat_map(|row| &row[x..x + r.w as usize * 4]).copied().collect())
}

/// `pixels` as a picture.
pub fn picture(px: &[u8], w: u32, h: u32) -> RgbImage {
    let mut rgb = vec![0u8; px.len() / 4 * 3];
    for (to, from) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(px.as_chunks::<4>().0) {
        *to = [from[2], from[1], from[0]];
    }
    RgbImage::from_raw(w, h, rgb).expect("three bytes for every pixel")
}

pub fn grab(r: Rect) -> Option<RgbImage> {
    Some(picture(&pixels(r, Pointer::Hidden)?, r.w, r.h))
}

/// One number per pixel row. The edges are left out: the see-through window border on the left,
/// a moving scroll bar on the right.
fn rows(img: &RgbImage) -> Vec<u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let stride = img.width() as usize * 3;
    let edge = if img.width() > 48 { 4 * 3..stride - 24 * 3 } else { 0..stride };
    img.as_raw()
        .chunks(stride)
        .map(|r| {
            let mut h = DefaultHasher::new();
            r[edge.clone()].hash(&mut h);
            h.finish()
        })
        .collect()
}

/// How `b` continues `a`: rows that stand still at the top and bottom (sticky bars), and how far
/// the part between them moved up. None when nothing moved or the pictures do not overlap.
fn shift(a: &[u64], b: &[u64]) -> Option<(usize, usize, usize)> {
    let n = a.len();
    let top = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if top == n {
        return None;
    }
    let foot = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[top..n - foot], &b[top..n - foot]);
    // blank rows match anywhere, so only rows that differ from the one above count
    let best = (1..a.len())
        .map(|d| {
            let pairs = a[d..].iter().zip(b).enumerate();
            let (mut hit, mut all) = (0, 0);
            for (i, (x, y)) in pairs {
                if i > 0 && b[i] != b[i - 1] {
                    all += 1;
                    hit += usize::from(x == y);
                }
            }
            (hit, all, d)
        })
        .filter(|&(hit, all, _)| hit >= 8 && hit * 10 >= all * 8)
        .max_by_key(|&(hit, _, d)| (hit, std::cmp::Reverse(d)))?;
    Some((top, foot, best.2))
}

/// The joined picture, built up one grab at a time.
struct Page {
    raw: Vec<u8>,
    w: u32,
    last: Vec<u64>,
    /// Rows at the end of `raw` that belong to a sticky bottom bar.
    foot: usize,
}

impl Page {
    fn new(first: RgbImage) -> Self {
        Page { last: rows(&first), w: first.width(), raw: first.into_raw(), foot: 0 }
    }

    /// False when `next` adds nothing.
    fn add(&mut self, next: &RgbImage) -> bool {
        let sums = rows(next);
        let Some((_, foot, d)) = shift(&self.last, &sums) else { return false };
        let stride = self.w as usize * 3;
        let foot = foot.max(self.foot);
        let end = sums.len() - foot;
        // the bottom bar moves to the new end
        self.raw.truncate(self.raw.len() - foot * stride);
        let new = end.saturating_sub(d);
        self.raw.extend_from_slice(&next.as_raw()[new * stride..]);
        self.foot = foot;
        self.last = sums;
        true
    }

    fn height(&self) -> u32 {
        (self.raw.len() / (self.w as usize * 3)) as u32
    }
}

fn wheel(notches: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { mouseData: (-120 * notches) as u32, dwFlags: MOUSEEVENTF_WHEEL, ..Default::default() },
        },
    };
    // SAFETY: one well-formed input record.
    unsafe {
        SendInput(&[input], size_of::<INPUT>() as i32);
    }
}

/// Scrolls the content under `r` to its end (or until Esc) and returns the whole page.
pub fn run(r: Rect) -> Option<RgbImage> {
    let mut back = POINT::default();
    // SAFETY: cursor calls with a valid pointer.
    unsafe {
        let _ = GetCursorPos(&mut back);
        GetAsyncKeyState(VK_ESCAPE.0.into()); // forget an earlier press
    }
    // SAFETY: a plain call. Repeated each step: a moved mouse would scroll something else.
    let aim = || unsafe { SetCursorPos(r.x + r.w as i32 / 2, r.y + r.h as i32 / 2) };
    let _ = aim();
    std::thread::sleep(SETTLE);
    let mut page = Page::new(grab(r)?);
    // a short area must not be scrolled past itself: a notch is about 100 px
    let notches = (r.h as i32 / 300).clamp(1, 4);
    for _ in 0..MAX_STEPS {
        let _ = aim();
        wheel(notches);
        std::thread::sleep(SETTLE);
        // SAFETY: reads a key state.
        let esc = unsafe { GetAsyncKeyState(VK_ESCAPE.0.into()) } != 0;
        let Some(next) = grab(r) else { break };
        if !page.add(&next) || esc || page.height() >= MAX_HEIGHT {
            break;
        }
    }
    // SAFETY: puts the cursor back.
    unsafe {
        let _ = SetCursorPos(back.x, back.y);
    }
    let h = page.height();
    RgbImage::from_raw(page.w, h, page.raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tall page whose rows are all different, seen through a window with sticky bars.
    fn view(at: u32, h: u32, bars: u32) -> RgbImage {
        RgbImage::from_fn(60, h, |x, y| {
            if x == 0 {
                image::Rgb([y as u8, 0, 0]) // window border: stands still
            } else if y < bars || y >= h - bars {
                image::Rgb([255, y.min(h - y) as u8, 9])
            } else {
                let v = (at + y) * 37 + x;
                image::Rgb([(v % 251) as u8, ((at + y) % 256) as u8, ((at + y) / 256) as u8])
            }
        })
    }

    #[test]
    fn joins_overlapping_views() {
        for bars in [0, 12] {
            let mut p = Page::new(view(0, 200, bars));
            assert!(p.add(&view(90, 200, bars)));
            assert!(p.add(&view(150, 200, bars)));
            assert!(!p.add(&view(150, 200, bars)), "no movement ends it");
            assert_eq!(p.height(), 350);
            let whole = RgbImage::from_raw(60, 350, p.raw).unwrap();
            let want = view(0, 350, bars);
            assert!((0..350).all(|y| (1..60).all(|x| whole.get_pixel(x, y) == want.get_pixel(x, y))), "bars {bars}");
        }
    }

    #[test]
    fn unrelated_pictures_are_not_joined() {
        let mut p = Page::new(view(0, 200, 0));
        assert!(!p.add(&view(5000, 200, 0)));
    }

    #[test]
    fn crops_on_a_desktop_that_starts_left_of_zero() {
        let all = Rect { x: -1, y: 0, w: 3, h: 2 };
        let px: Vec<u8> = (0..6).flat_map(|n| [n; 4]).collect();
        let one = |x, y| crop(&px, all, Rect { x, y, w: 1, h: 1 });
        assert_eq!((one(-1, 0), one(1, 1), one(2, 0)), (Some(vec![0; 4]), Some(vec![5; 4]), None));
        assert_eq!(crop(&px, all, Rect { x: 0, y: 0, w: 2, h: 2 }).unwrap(), [[1; 4], [2; 4], [4; 4], [5; 4]].concat());
    }

    #[test]
    fn colours_are_in_the_right_order() {
        assert_eq!(picture(&[1, 2, 3, 0, 4, 5, 6, 0], 2, 1).into_raw(), [3, 2, 1, 6, 5, 4]);
    }

    #[test]
    fn grabs_the_real_screen() {
        let i = grab(Rect { x: 0, y: 0, w: 64, h: 48 }).unwrap();
        assert_eq!((i.width(), i.height()), (64, 48));
        for p in [Pointer::Shown, Pointer::Arrow] {
            assert_eq!(pixels(Rect { x: 0, y: 0, w: 64, h: 48 }, p).unwrap().len(), 64 * 48 * 4);
        }
    }
}
