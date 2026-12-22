//! Text in pictures, read by the PP-OCR models when they are installed, else by the OCR that is
//! part of Windows. Nothing leaves the computer.

use image::{DynamicImage, GrayImage, Luma, imageops};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

use crate::{i18n::t, ppocr};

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

/// Rows that are read at once with the models.
const PART: u32 = 2000;

/// The lines of text in `img`, top to bottom; empty when there are none.
pub fn read(img: &DynamicImage) -> Result<String, String> {
    let Some(engine) = ppocr::Engine::load() else { return read_windows(img) };
    let (gray, img) = (img.to_luma8(), img.to_rgb8());
    let mut out = Vec::new();
    for (y, h) in bands(&gray, PART) {
        let part = imageops::crop_imm(&img, 0, y, img.width(), h).to_image();
        out.extend(in_rows(engine.pieces(&part).map_err(|e| e.to_string())?));
    }
    Ok(out.join("\r\n"))
}

fn read_windows(img: &DynamicImage) -> Result<String, String> {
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
    let mut pieces = Vec::new();
    for l in found.Lines()? {
        let mut p = Piece { text: l.Text()?.to_string(), left: f32::MAX, top: f32::MAX, right: 0.0, bottom: 0.0 };
        for w in l.Words()? {
            let r = w.BoundingRect()?;
            (p.left, p.top) = (p.left.min(r.X), p.top.min(r.Y));
            (p.right, p.bottom) = (p.right.max(r.X + r.Width), p.bottom.max(r.Y + r.Height));
        }
        pieces.push(p);
    }
    Ok(in_rows(pieces))
}

/// What the engine calls a line. In a table that is one cell.
pub struct Piece {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Piece {
    fn height(&self) -> f32 {
        self.bottom - self.top
    }

    fn beside(&self, o: &Piece) -> bool {
        let apart = (self.top + self.bottom - o.top - o.bottom).abs() / 2.0;
        // the boxes are a little larger than the text, so neighbours can overlap
        let shared = self.right.min(o.right) - self.left.max(o.left);
        apart < self.height().max(o.height()) / 2.0 && shared < self.height().min(o.height()) * 0.8
    }
}

/// More words than this side by side are text in columns, not the cells of a table.
const CELL_WORDS: usize = 5;

/// The engine reads a table column by column. This puts the cells of a row on one line, with a
/// tab between them, so a table can be pasted into a spreadsheet. Text in columns stays as read.
fn in_rows(pieces: Vec<Piece>) -> Vec<String> {
    let mut rows: Vec<Vec<&Piece>> = Vec::new();
    let mut sorted: Vec<&Piece> = pieces.iter().collect();
    sorted.sort_by(|a, b| (a.top + a.bottom).total_cmp(&(b.top + b.bottom)));
    for p in sorted {
        match rows.last_mut() {
            Some(row) if row.iter().all(|o| o.beside(p)) => row.push(p),
            _ => rows.push(vec![p]),
        }
    }
    let longest = |row: &Vec<&Piece>| row.iter().map(|p| p.text.split_whitespace().count()).max().unwrap_or(0);
    let shared: Vec<usize> = rows.iter().filter(|r| r.len() > 1).map(longest).collect();
    if shared.iter().sum::<usize>() > CELL_WORDS * shared.len() {
        return pieces.into_iter().map(|p| p.text).collect();
    }
    rows.iter_mut()
        .map(|row| {
            row.sort_by(|a, b| a.left.total_cmp(&b.left));
            let mut line = row[0].text.clone();
            for w in row.windows(2) {
                line.push(if w[1].left - w[0].right > w[0].height().max(w[1].height()) { '\t' } else { ' ' });
                line.push_str(&w[1].text);
            }
            line
        })
        .collect()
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

    /// Columns of text, 20 high per line, as the engine gives them: one column after the other.
    fn columns(cols: &[(f32, &[&str])]) -> Vec<Piece> {
        let piece = |x: f32, i: usize, t: &str| Piece {
            text: t.into(),
            left: x,
            top: i as f32 * 20.0 + (i % 2) as f32, // letters without a tail end a little higher
            right: x + t.len() as f32 * 7.0,
            bottom: i as f32 * 20.0 + 13.0,
        };
        cols.iter().flat_map(|(x, c)| c.iter().enumerate().map(move |(i, t)| piece(*x, i, t))).collect()
    }

    #[test]
    fn table_cells_come_in_rows_and_text_columns_stay() {
        let t = columns(&[(0.0, &["Name", "a.pdf", "b.jpg"]), (100.0, &["Size", "1 MB", "8 KB"])]);
        assert_eq!(in_rows(t), ["Name\tSize", "a.pdf\t1 MB", "b.jpg\t8 KB"]);
        let near = columns(&[(0.0, &["GPU"]), (26.0, &["0%"])]);
        assert_eq!(in_rows(near), ["GPU 0%"]);
        let left: &[&str] = &["the first column goes on here", "and ends on this second line"];
        let right: &[&str] = &["while the other column starts", "and has its own second line"];
        assert_eq!(in_rows(columns(&[(0.0, left), (400.0, right)])), [left, right].concat());
        assert!(in_rows(Vec::new()).is_empty());
    }

    /// Both engines, as far as they are installed.
    #[test]
    fn reads_small_screen_text() {
        let img = image::load_from_memory(include_bytes!("../testdata/ocr.png")).unwrap();
        let mut ways: Vec<fn(&DynamicImage) -> Result<String, String>> = Vec::new();
        if engine().is_some() {
            ways.push(read_windows);
        }
        if ppocr::Engine::load().is_some() {
            ways.push(read);
        }
        for read in ways {
            let text = read(&img).unwrap();
            assert!(text.contains("nya 2026") && text.contains("Shutter reads text"), "{text}");
            assert_eq!(text.lines().count(), 2, "{text}");
            assert_eq!(read(&DynamicImage::new_luma8(300, 200)).unwrap(), "");
            assert_eq!(read(&DynamicImage::new_luma8(1, 1)).unwrap(), "");
        }
    }

    /// Fewest edits that turn `a` into `b`, as (wanted, read) pairs; `None` is a missing or extra letter.
    fn edits(a: &[char], b: &[char]) -> Vec<(Option<char>, Option<char>)> {
        let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in 0..=a.len() {
            for j in 0..=b.len() {
                d[i][j] = match (i, j) {
                    (0, _) => j,
                    (_, 0) => i,
                    _ => (d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1])).min(d[i - 1][j] + 1).min(d[i][j - 1] + 1),
                };
            }
        }
        let (mut i, mut j, mut out) = (a.len(), b.len(), Vec::new());
        while i > 0 || j > 0 {
            if i > 0 && j > 0 && d[i][j] == d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]) {
                (i, j) = (i - 1, j - 1);
                if a[i] != b[j] {
                    out.push((Some(a[i]), Some(b[j])));
                }
            } else if i > 0 && d[i][j] == d[i - 1][j] + 1 {
                i -= 1;
                out.push((Some(a[i]), None));
            } else {
                j -= 1;
                out.push((None, Some(b[j])));
            }
        }
        out
    }

    #[test]
    fn edits_are_counted() {
        let e = |a: &str, b: &str| edits(&a.chars().collect::<Vec<_>>(), &b.chars().collect::<Vec<_>>());
        assert_eq!(e("a = b", "a = b"), []);
        assert_eq!(e("In a=1", "ln a1"), [(Some('='), None), (Some('I'), Some('l'))]);
        assert_eq!(e("", "x"), [(None, Some('x'))]);
    }

    /// Measures the engine on `testdata/ocr` (drawn by `scripts/ocr-set.mjs`):
    /// `cargo test measure_ocr -- --ignored --nocapture`. Spacing and line breaks do not count.
    /// "words" ignores the order, so columns that are read one after the other only cost letters.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn measure_ocr() {
        #[derive(serde::Deserialize)]
        struct Case {
            id: String,
            text: String,
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/ocr");
        let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(dir.join("cases.json")).unwrap()).unwrap();
        let plain = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        // per group: letters, wrong letters, words, words found, pictures, perfect pictures
        let mut groups: Vec<(String, [usize; 6])> = Vec::new();
        let mut mixed = std::collections::HashMap::new();
        let start = std::time::Instant::now();
        for c in &cases {
            let got = plain(&read(&image::open(dir.join(format!("{}.png", c.id))).unwrap()).unwrap());
            let want = plain(&c.text);
            let e = edits(&want.chars().collect::<Vec<_>>(), &got.chars().collect::<Vec<_>>());
            let mut left: Vec<&str> = got.split(' ').collect();
            let found = want.split(' ').filter(|w| left.iter().position(|g| g == w).map(|i| left.swap_remove(i)).is_some());
            let row = [want.chars().count(), e.len(), want.split(' ').count(), found.count(), 1, usize::from(e.is_empty())];
            if !e.is_empty() {
                println!("{}\n  want {want}\n  read {got}", c.id);
            }
            for pair in e {
                *mixed.entry(pair).or_insert(0) += 1;
            }
            for name in [c.id.split('-').next().unwrap(), "all"] {
                let at = groups.iter().position(|g| g.0 == name).unwrap_or_else(|| {
                    groups.push((name.into(), [0; 6]));
                    groups.len() - 1
                });
                groups[at].1.iter_mut().zip(row).for_each(|(a, b)| *a += b);
            }
        }
        let time = start.elapsed().as_millis() / cases.len() as u128;
        let models = ppocr::Engine::load().is_some();
        println!("\n{}, {time} ms per picture", if models { "PP-OCR models" } else { "Windows OCR" });
        println!("group     letters wrong   words found   perfect");
        groups.sort_by_key(|g| g.0 == "all");
        for (name, [n, bad, words, found, all, good]) in groups {
            let part = |a: usize, b: usize| 100.0 * a as f64 / b as f64;
            println!("{name:<9} {:>12.1}% {:>12.1}% {good:>5}/{all}", part(bad, n), part(found, words));
        }
        let mut mixed: Vec<_> = mixed.into_iter().collect();
        mixed.sort_by_key(|&(pair, n)| (std::cmp::Reverse(n), pair));
        let show = |c: Option<char>| c.map_or("nothing".into(), |c| format!("{c:?}"));
        for ((want, got), n) in mixed.into_iter().take(20) {
            println!("{n:>3} x {} read as {}", show(want), show(got));
        }
    }
}
