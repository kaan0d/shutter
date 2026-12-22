//! Text in pictures, read by the OCR that is part of Windows. Nothing leaves the computer.

use image::{DynamicImage, GrayImage, Luma, imageops};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

use crate::i18n::t;

/// Screen text is small for the engine: it reads twice the size better.
const ZOOM: u32 = 2;
/// Letters that touch the edge are missed.
const PAD: u32 = 16;

/// The languages of the user in Windows, else any that has OCR installed.
fn engine() -> Option<OcrEngine> {
    OcrEngine::TryCreateFromUserProfileLanguages().ok().or_else(|| {
        let l = OcrEngine::AvailableRecognizerLanguages().ok()?.GetAt(0).ok()?;
        OcrEngine::TryCreateFromLanguage(&l).ok()
    })
}

/// The lines of text in `img`, top to bottom; empty when there are none.
pub fn read(img: &DynamicImage) -> Result<String, String> {
    let engine = engine().ok_or_else(|| t("err.ocr_language"))?;
    let max = OcrEngine::MaxImageDimension().map_err(|e| e.to_string())?;
    let gray = img.to_luma8();
    let zoom = if gray.width() * ZOOM + 2 * PAD <= max { ZOOM } else { 1 };
    let mut out = Vec::new();
    for (y, h) in bands(&gray, (max - 2 * PAD) / zoom) {
        let part = imageops::crop_imm(&gray, 0, y, gray.width(), h).to_image();
        let part = imageops::resize(&part, part.width() * zoom, h * zoom, imageops::FilterType::CatmullRom);
        let mut page = GrayImage::from_pixel(part.width() + 2 * PAD, part.height() + 2 * PAD, *gray.get_pixel(0, y));
        imageops::replace(&mut page, &part, PAD.into(), PAD.into());
        out.extend(lines(&engine, &page).map_err(|e| e.to_string())?);
    }
    Ok(out.join("\r\n"))
}

fn lines(engine: &OcrEngine, page: &GrayImage) -> windows::core::Result<Vec<String>> {
    let w = DataWriter::new()?;
    w.WriteBytes(page.as_raw())?;
    let (width, height) = (page.width() as i32, page.height() as i32);
    let bmp = SoftwareBitmap::CreateCopyFromBuffer(&w.DetachBuffer()?, BitmapPixelFormat::Gray8, width, height)?;
    let found = engine.RecognizeAsync(&bmp)?.join()?;
    found.Lines()?.into_iter().map(|l| Ok(l.Text()?.to_string())).collect()
}

/// Cuts a long page into parts of at most `max` rows, at an empty row when there is one near.
fn bands(img: &GrayImage, max: u32) -> Vec<(u32, u32)> {
    let blank = |y: u32| {
        let Luma([first]) = *img.get_pixel(0, y);
        (0..img.width()).all(|x| img.get_pixel(x, y).0[0].abs_diff(first) < 8)
    };
    let (mut parts, mut at) = (Vec::new(), 0);
    while img.height() - at > max {
        let end = at + max;
        let cut = (end - max / 10..end).rev().find(|&y| blank(y)).unwrap_or(end);
        parts.push((at, cut - at));
        at = cut;
    }
    if img.height() > at {
        parts.push((at, img.height() - at));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_pages_are_cut_between_lines() {
        let img = GrayImage::from_fn(9, 250, |x, y| Luma([if y % 20 < 15 && x % 2 == 0 { 0 } else { 255 }]));
        let b = bands(&img, 100);
        assert_eq!(b.iter().map(|p| p.1).sum::<u32>(), 250);
        assert!(b.iter().all(|p| p.1 <= 100));
        assert!(b[1..].iter().all(|p| p.0 % 20 >= 15), "{b:?}");
        assert_eq!(bands(&img, 250), [(0, 250)]);
    }

    /// Skipped on a computer without an OCR language.
    #[test]
    fn reads_small_screen_text() {
        if engine().is_none() {
            return;
        }
        let img = image::load_from_memory(include_bytes!("../testdata/ocr.png")).unwrap();
        let text = read(&img).unwrap();
        assert!(text.contains("nya 2026") && text.contains("Shutter reads text"), "{text}");
        assert_eq!(text.lines().count(), 2, "{text}");
        assert_eq!(read(&DynamicImage::new_luma8(300, 200)).unwrap(), "");
    }
}
