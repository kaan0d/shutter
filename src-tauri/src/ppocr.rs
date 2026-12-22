//! Reads text with the PP-OCRv6 models, run by the ONNX runtime that is part of Windows
//! (Windows ML). The setup or `scripts/get-ocr.ps1` fetches the two model files.

use image::{RgbImage, imageops};
use windows::AI::MachineLearning::{
    LearningModel, LearningModelBinding, LearningModelDevice, LearningModelDeviceKind, LearningModelSession, TensorFloat,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::core::{HSTRING, Interface, Result};
use windows_collections::IIterable;

use crate::capture::part;
use crate::ocr::Piece;

/// Above this many pixels the picture is not enlarged: the time grows with it.
const LARGE: u32 = 1_500_000;
const PAD: u32 = 16;
/// The line reader takes lines of this height.
const LINE: u32 = 48;

/// One loaded model.
struct Net {
    session: LearningModelSession,
    input: HSTRING,
    output: HSTRING,
}

impl Net {
    fn load(mut file: Vec<u8>) -> Result<Self> {
        // The files say format 10 and Windows takes up to 9. The newer format only adds number
        // types that these models do not use.
        if file.starts_with(&[8, 10]) {
            file[1] = 9;
        }
        let mem = InMemoryRandomAccessStream::new()?;
        let w = DataWriter::CreateDataWriter(&mem)?;
        w.WriteBytes(&file)?;
        w.StoreAsync()?.join()?;
        let model = LearningModel::LoadFromStream(&RandomAccessStreamReference::CreateFromStream(&mem)?)?;
        let cpu = LearningModelDevice::Create(LearningModelDeviceKind::Cpu)?;
        Ok(Net {
            session: LearningModelSession::CreateFromModelOnDevice(&model, &cpu)?,
            input: model.InputFeatures()?.GetAt(0)?.Name()?,
            output: model.OutputFeatures()?.GetAt(0)?.Name()?,
        })
    }

    /// The numbers the model gives for a picture.
    fn run(&self, img: &RgbImage) -> Result<Vec<f32>> {
        let (w, h) = img.dimensions();
        // one plane per colour, blue first, -1..=1
        let mut x = Vec::with_capacity((w * h * 3) as usize);
        for c in [2, 1, 0] {
            x.extend(img.as_raw()[c..].iter().step_by(3).map(|&v| f32::from(v) / 127.5 - 1.0));
        }
        let shape = IIterable::<i64>::from(vec![1, 3, h.into(), w.into()]);
        let bind = LearningModelBinding::CreateFromSession(&self.session)?;
        bind.Bind(&self.input, &TensorFloat::CreateFromArray(&shape, &x)?)?;
        let out = self.session.Evaluate(&bind, &HSTRING::new())?.Outputs()?.Lookup(&self.output)?;
        let out = out.cast::<TensorFloat>()?.GetAsVectorView()?;
        let mut y = vec![0.0; out.Size()? as usize];
        out.GetMany(0, &mut y)?;
        Ok(y)
    }
}

pub struct Engine {
    find: Net,
    read: Net,
    letters: Vec<String>,
}

impl Engine {
    /// None when the models are not installed or do not load.
    pub fn load() -> Option<Self> {
        let file = |n: &str| std::fs::read(part(n)).ok();
        let (find, read) = (file(r"ocr\det.onnx")?, file(r"ocr\rec.onnx")?);
        let load = || {
            let read = Net::load(read)?;
            let all = read.session.Model()?.Metadata()?.Lookup(&HSTRING::from("character"))?.to_string();
            // number 0 is "no letter", the last one is the space
            let mut letters = vec![String::new()];
            letters.extend(all.lines().map(String::from));
            letters.push(" ".into());
            Ok(Engine { find: Net::load(find)?, read, letters })
        };
        load().map_err(|e: windows::core::Error| eprintln!("shutter: ocr models: {e}")).ok()
    }

    pub fn pieces(&self, img: &RgbImage) -> Result<Vec<Piece>> {
        let zoom = if img.width() * img.height() > LARGE { 1.0 } else { 1.5 };
        let big = |n: u32| ((n as f32 * zoom) as u32).max(1);
        let img = imageops::resize(img, big(img.width()), big(img.height()), imageops::FilterType::CatmullRom);
        // the model wants sides that 32 divides
        let side = |n: u32| (n + 2 * PAD).next_multiple_of(32);
        let mut page = RgbImage::from_pixel(side(img.width()), side(img.height()), *img.get_pixel(0, 0));
        imageops::replace(&mut page, &img, PAD.into(), PAD.into());
        let mut out = Vec::new();
        for [x, y, w, h] in boxes(&self.find.run(&page)?, page.width() as usize) {
            let line = imageops::crop_imm(&page, x, y, w, h).to_image();
            let width = (LINE * w).div_ceil(h).max(8);
            let line = imageops::resize(&line, width, LINE, imageops::FilterType::Triangle);
            // shorter strips are read faster but less well
            let mut strip = RgbImage::from_pixel(width.max(320), LINE, image::Rgb([128; 3]));
            imageops::replace(&mut strip, &line, 0, 0);
            let text = zeros(self.letters(&self.read.run(&strip)?));
            if !text.trim().is_empty() {
                let (left, top) = (x as f32, y as f32);
                out.push(Piece { text: text.trim().into(), left, top, right: left + w as f32, bottom: top + h as f32 });
            }
        }
        Ok(by_column(out))
    }

    /// The best letter of every step; a letter that goes on over several steps counts once.
    fn letters(&self, steps: &[f32]) -> String {
        let mut last = 0;
        let mut text = String::new();
        for step in steps.chunks_exact(self.letters.len()) {
            let best = (1..step.len()).fold(0, |b, i| if step[i] > step[b] { i } else { b });
            if best != last {
                text += &self.letters[best];
            }
            last = best;
        }
        text
    }
}

/// Column after column, left to right, each from top to bottom.
fn by_column(mut pieces: Vec<Piece>) -> Vec<Piece> {
    pieces.sort_by(|a, b| a.left.total_cmp(&b.left));
    let mut columns: Vec<(f32, Vec<Piece>)> = Vec::new();
    for p in pieces {
        match columns.last_mut() {
            Some((right, c)) if p.left < *right => {
                *right = right.max(p.right);
                c.push(p);
            }
            _ => columns.push((p.right, vec![p])),
        }
    }
    columns.iter_mut().for_each(|(_, c)| c.sort_by(|a, b| a.top.total_cmp(&b.top)));
    columns.into_iter().flat_map(|(_, c)| c).collect()
}

/// The text lines as x, y, width, height, top to bottom, from the map that says how likely each
/// pixel belongs to one. The map marks only the core of a line, so the boxes are grown.
fn boxes(map: &[f32], width: usize) -> Vec<[u32; 4]> {
    let height = map.len() / width;
    let mut seen = vec![false; map.len()];
    let mut out = Vec::new();
    for start in 0..map.len() {
        if seen[start] || map[start] <= 0.3 {
            continue;
        }
        seen[start] = true;
        let (mut x0, mut x1, mut y0, mut y1) = (width, 0, height, 0);
        let (mut todo, mut sum, mut n) = (vec![start], 0.0, 0.0);
        while let Some(at) = todo.pop() {
            let (x, y) = (at % width, at / width);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x + 1), y0.min(y), y1.max(y + 1));
            (sum, n) = (sum + map[at], n + 1.0);
            for ny in y.saturating_sub(1)..(y + 2).min(height) {
                for nx in x.saturating_sub(1)..(x + 2).min(width) {
                    let next = ny * width + nx;
                    if !seen[next] && map[next] > 0.3 {
                        seen[next] = true;
                        todo.push(next);
                    }
                }
            }
        }
        let (w, h) = (x1 - x0, y1 - y0);
        if w.min(h) < 3 || sum / n < 0.5 {
            continue;
        }
        let grow = (w * h) as f32 * 1.6 / (2 * (w + h)) as f32;
        let grow = grow.round() as usize;
        let (x0, y0) = (x0.saturating_sub(grow), y0.saturating_sub(grow));
        let (x1, y1) = ((x1 + grow).min(width), (y1 + grow).min(height));
        out.push([x0, y0, x1 - x0, y1 - y0].map(|v| v as u32));
    }
    out
}

/// The zero with a dot or a line in it, as in code fonts, looks like a theta.
fn zeros(text: String) -> String {
    let greek = |c: char| c != 'θ' && ('\u{370}'..='\u{3ff}').contains(&c);
    if text.contains(greek) { text } else { text.replace('θ', "0") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theta_is_a_zero_outside_of_greek() {
        assert_eq!(zeros("count = θ".into()), "count = 0");
        assert_eq!(zeros("θάλασσα".into()), "θάλασσα");
    }

    #[test]
    fn text_columns_are_read_one_after_the_other() {
        let p = |text: &str, left: f32, top: f32| Piece { text: text.into(), left, top, right: left + 90.0, bottom: top + 10.0 };
        let got = by_column(vec![p("a1", 0.0, 0.0), p("b1", 200.0, 1.0), p("a2", 5.0, 20.0), p("b2", 199.0, 20.0)]);
        assert_eq!(got.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["a1", "a2", "b1", "b2"]);
    }

    #[test]
    fn boxes_are_found_and_grown() {
        let mut map = vec![0.0; 100 * 40];
        for y in 10..16 {
            map[y * 100 + 20..y * 100 + 60].fill(0.9);
            map[y * 100 + 75..y * 100 + 95].fill(0.35); // too unsure
        }
        map[30 * 100 + 5] = 0.9; // a speck
        assert_eq!(boxes(&map, 100), [[16, 6, 48, 14]]);
        assert!(boxes(&[0.0; 64], 8).is_empty());
    }
}
