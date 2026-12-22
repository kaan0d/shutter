//! Sound of a recording: the default microphone and / or what the speakers play (WASAPI), mixed
//! to 48 kHz stereo and written to a raw file (s16le). ffmpeg joins it with the video afterwards:
//! fed live, a sound that comes a little late makes ffmpeg hold back and drop pictures.
//!
//! The speakers give no data while nothing plays, so the mix is paced by the clock and gaps are
//! filled with silence; that keeps sound and picture together.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioCaptureClient, IAudioClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};

pub const RATE: u32 = 48_000;
/// The mix runs this far behind the clock, so late packets still find their place.
const LAG: Duration = Duration::from_millis(80);
/// A source whose queue grows past this has drifted and is cut back (samples, both channels).
const MAX_QUEUE: usize = RATE as usize * 2 / 2;

/// A running mix. Dropping it ends the thread and removes the file.
pub struct Audio {
    pub file: PathBuf,
    /// When the first sample was heard, in seconds since 1970.
    pub started: f64,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<std::io::Result<()>>>,
}

struct Source {
    mic: bool,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    queue: VecDeque<i16>,
}

impl Source {
    fn open(speakers: bool) -> windows::core::Result<Self> {
        // SAFETY: plain WASAPI set-up on this thread; `fmt` outlives Initialize.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = all.GetDefaultAudioEndpoint(if speakers { eRender } else { eCapture }, eConsole)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = WAVEFORMATEX {
                wFormatTag: 1, // PCM
                nChannels: 2,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 4,
                nBlockAlign: 4,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if speakers {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 5_000_000, 0, &fmt, None)?;
            let capture = client.GetService()?;
            Ok(Source { mic: !speakers, client, capture, queue: VecDeque::new() })
        }
    }

    fn read(&mut self) -> windows::core::Result<()> {
        // SAFETY: the buffer is valid for `frames` frames of 4 bytes until ReleaseBuffer.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = frames as usize * 2;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    self.queue.extend(std::iter::repeat_n(0, n));
                } else {
                    self.queue.extend(std::slice::from_raw_parts(data as *const i16, n));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        if self.queue.len() > MAX_QUEUE {
            self.queue.drain(..self.queue.len() - MAX_QUEUE / 4);
        }
        Ok(())
    }
}

fn frames(t: Duration) -> u64 {
    t.as_micros() as u64 * u64::from(RATE) / 1_000_000
}

/// Speakers send nothing while they are quiet. The first sound after that was heard just now, so
/// silence goes before it until the queue reaches `ahead`, the samples between the mix and now.
fn place(queue: &mut VecDeque<i16>, ahead: usize) {
    if !queue.is_empty() {
        for _ in queue.len()..ahead {
            queue.push_front(0);
        }
    }
}

/// Takes `n` samples from every queue and adds them up; a short queue counts as silence.
fn mix(queues: &mut [&mut VecDeque<i16>], n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n * 2);
    for _ in 0..n {
        let sum: i32 = queues.iter_mut().map(|q| i32::from(q.pop_front().unwrap_or(0))).sum();
        out.extend((sum.clamp(i16::MIN.into(), i16::MAX.into()) as i16).to_le_bytes());
    }
    out
}

/// Opens the devices and starts writing `file`; `muted` silences the microphone. The error is the text key of what failed.
pub fn start(mic: bool, speakers: bool, muted: Arc<AtomicBool>, file: &Path) -> Result<Audio, &'static str> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let (path, halt) = (file.to_path_buf(), stop.clone());
    let thread = std::thread::spawn(move || {
        // SAFETY: COM for this thread only, which owns every audio object.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut sources = Vec::new();
        for (wanted, is_speakers, err) in [(mic, false, "err.mic"), (speakers, true, "err.speakers")] {
            if wanted {
                // SAFETY: Start on a client that has just been initialized on this thread.
                match Source::open(is_speakers).and_then(|s| unsafe { s.client.Start() }.map(|()| s)) {
                    Ok(s) => sources.push(s),
                    Err(e) => {
                        let _ = tx.send(Err(err));
                        return Err(std::io::Error::other(e));
                    }
                }
            }
        }
        let out = File::create(&path).inspect_err(|_| {
            let _ = tx.send(Err("err.audio"));
        })?;
        let _ = tx.send(Ok(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()));
        run(BufWriter::new(out), sources, &muted, &halt)
    });
    let started = rx.recv().unwrap_or(Err("err.audio"))?;
    Ok(Audio { file: file.into(), started, stop, thread: Some(thread) })
}

fn run(mut out: impl Write, mut sources: Vec<Source>, muted: &AtomicBool, stop: &AtomicBool) -> std::io::Result<()> {
    let t0 = Instant::now();
    let mut written = 0u64; // frames
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        for s in &mut sources {
            let idle = s.queue.is_empty();
            let _ = s.read(); // an unplugged device goes silent, the recording goes on
            if idle {
                place(&mut s.queue, (frames(t0.elapsed()) - written) as usize * 2);
            }
            if s.mic && muted.load(Ordering::Relaxed) {
                s.queue.make_contiguous().fill(0); // the sound still waiting goes too
            }
        }
        let due = frames(t0.elapsed().saturating_sub(LAG));
        let n = (due - written) as usize * 2;
        let mut queues: Vec<_> = sources.iter_mut().map(|s| &mut s.queue).collect();
        out.write_all(&mix(&mut queues, n))?;
        written = due;
    }
    out.flush()
}

impl Audio {
    /// Ends the mix; the file is complete afterwards.
    pub fn finish(&mut self) -> std::io::Result<()> {
        std::thread::sleep(LAG); // the end of the sound is still on its way
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().map_or(Ok(()), |t| t.join().unwrap_or_else(|_| Err(std::io::Error::other("audio thread"))))
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_adds_clamps_and_fills_with_silence() {
        let mut a = VecDeque::from([100i16, 30_000, 5]);
        let mut b = VecDeque::from([-50i16, 30_000]);
        let out: Vec<i16> =
            mix(&mut [&mut a, &mut b], 4).chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(out, [50, i16::MAX, 5, 0]);
        assert!(a.is_empty() && b.is_empty());
    }

    #[test]
    fn sound_after_a_quiet_time_lands_at_its_own_time() {
        let mut q = VecDeque::from([7, 8]);
        place(&mut q, 6);
        assert_eq!(q, [0, 0, 0, 0, 7, 8]);
        place(&mut q, 2);
        assert_eq!(q.len(), 6, "nothing is taken away");
        let mut quiet = VecDeque::new();
        place(&mut quiet, 6);
        assert!(quiet.is_empty());
    }

    /// The real microphone (skipped without one); nothing that is said gets stored.
    #[test]
    fn a_muted_microphone_writes_only_silence() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.pcm");
        let Ok(mut a) = start(true, false, Arc::new(AtomicBool::new(true)), &f) else { return };
        std::thread::sleep(Duration::from_millis(500));
        a.finish().unwrap();
        let raw = std::fs::read(&f).unwrap();
        assert!(raw.len() > RATE as usize && raw.iter().all(|&b| b == 0), "{} bytes", raw.len());
        eprintln!("microphone opened, {} silent bytes", raw.len());
    }
}
