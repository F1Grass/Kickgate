//! Real audio visualizer data.
//!
//! Spotify's web player keeps its sound locked (DRM), so the page itself can't
//! "hear" the song. Instead we listen to what the speakers play (Windows
//! loopback), turn it into frequency levels and send them to the UI ~30 times a
//! second. The UI only uses them while Kickgate is playing.
//!
//! Tried and dropped: Windows "process loopback" (only Kickgate's own sound).
//! Windows mutes DRM-protected audio there, so it only ever delivered silence.
//!
//! Nothing is recorded or saved: each slice of sound is analysed in memory and
//! thrown away immediately.

#[cfg(windows)]
use std::collections::VecDeque;
#[cfg(windows)]
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::AppHandle;
#[cfg(windows)]
use tauri::Emitter;

/// Number of bars the UI draws (must match BANDS in ui/visualizer.js).
pub const BANDS: usize = 48;
const FFT_SIZE: usize = 2048;

static RUNNING: AtomicBool = AtomicBool::new(false);

/// File that exists only while we are starting to listen. If Kickgate crashed
/// during that moment, the file is still there next time and we don't try again.
fn guard_file(app: &AppHandle) -> Option<std::path::PathBuf> {
    use tauri::Manager;
    app.path().app_data_dir().ok().map(|d| d.join("viz-starting"))
}

// async: runs off the main thread, so the window never freezes while Windows answers.
#[tauri::command]
pub async fn viz_start(app: AppHandle) -> Result<(), String> {
    let guard = guard_file(&app);
    if guard.as_ref().is_some_and(|g| g.exists()) {
        return Err("listening to Kickgate's sound crashed last time, so it stays off (delete the file viz-starting in Kickgate's app data folder to try again)".into());
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Ok(()); // already listening
    }
    if let Some(g) = &guard {
        let _ = std::fs::create_dir_all(g.parent().unwrap());
        let _ = std::fs::write(g, b"1");
    }
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    std::thread::spawn(move || {
        if let Err(e) = run(app, &tx) {
            let _ = tx.send(Err(e));
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
    let res = tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| Err("the sound device did not answer".into()))
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    // We got this far without crashing: starting is safe on this computer.
    if let Some(g) = &guard {
        let _ = std::fs::remove_file(g);
    }
    if res.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
    }
    res
}

#[tauri::command]
pub fn viz_stop() {
    RUNNING.store(false, Ordering::SeqCst);
}

#[cfg(windows)]
fn run(app: AppHandle, ready: &std::sync::mpsc::Sender<Result<(), String>>) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::SampleFormat;

    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no speakers or headphones found")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate().0 as f32;
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let buf: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(FFT_SIZE * 2)));

    // Building an *input* stream on an *output* device makes WASAPI use loopback.
    let push = {
        let buf = buf.clone();
        move |mono: &mut dyn Iterator<Item = f32>| {
            let mut b = buf.lock().unwrap();
            b.extend(mono);
            let extra = b.len().saturating_sub(FFT_SIZE);
            b.drain(..extra);
        }
    };
    let err = |e| eprintln!("[viz] stream error: {e}");
    let cfg: cpal::StreamConfig = config.into();
    let stream = match format {
        SampleFormat::F32 => {
            let push = push.clone();
            device.build_input_stream(
                &cfg,
                move |data: &[f32], _: &_| {
                    push(&mut data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32))
                },
                err,
                None,
            )
        }
        SampleFormat::I16 => device.build_input_stream(
            &cfg,
            move |data: &[i16], _: &_| {
                push(&mut data.chunks(channels).map(|f| f.iter().map(|&s| s as f32 / 32768.0).sum::<f32>() / channels as f32))
            },
            err,
            None,
        ),
        other => return Err(format!("unsupported sound format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    let _ = ready.send(Ok(()));
    eprintln!("[viz] listening to the speakers ({rate} Hz, {channels} ch)");

    let mut analyser = Analyser::new(rate);
    let mut samples = vec![0.0f32; FFT_SIZE];
    while RUNNING.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(33));
        {
            let b = buf.lock().unwrap();
            if b.len() < FFT_SIZE {
                continue;
            }
            for (dst, src) in samples.iter_mut().zip(b.iter()) {
                *dst = *src;
            }
        }
        let _ = app.emit("viz-levels", analyser.levels(&samples));
    }
    drop(stream);
    eprintln!("[viz] stopped");
    Ok(())
}

#[cfg(not(windows))]
fn run(_app: AppHandle, _ready: &std::sync::mpsc::Sender<Result<(), String>>) -> Result<(), String> {
    Err("listening to the speakers works only on Windows for now".into())
}

/// Turns a slice of sound into BANDS levels between 0 and 1.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Analyser {
    window: Vec<f32>,
    /// FFT bin range (start, end) for each band, log-spaced 40 Hz..16 kHz.
    bands: Vec<(usize, usize)>,
    /// Loudest recent level, so quiet and loud songs both fill the bars.
    peak: f32,
}

impl Analyser {
    pub fn new(rate: f32) -> Self {
        let window = (0..FFT_SIZE)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (FFT_SIZE - 1) as f32).cos())
            .collect();
        let bin = |f: f32| ((f * FFT_SIZE as f32 / rate).round() as usize).clamp(1, FFT_SIZE / 2 - 1);
        let (lo, hi) = (40.0f32, 16_000.0f32.min(rate / 2.0 - 1.0));
        let mut bands = Vec::with_capacity(BANDS);
        for i in 0..BANDS {
            let f0 = lo * (hi / lo).powf(i as f32 / BANDS as f32);
            let f1 = lo * (hi / lo).powf((i + 1) as f32 / BANDS as f32);
            let (a, b) = (bin(f0), bin(f1));
            bands.push((a, b.max(a + 1)));
        }
        Self { window, bands, peak: 0.05 }
    }

    pub fn levels(&mut self, samples: &[f32]) -> Vec<f32> {
        let mut re: Vec<f32> = samples.iter().zip(&self.window).map(|(s, w)| s * w).collect();
        let mut im = vec![0.0f32; FFT_SIZE];
        fft(&mut re, &mut im);
        let mut out: Vec<f32> = self
            .bands
            .iter()
            .enumerate()
            .map(|(i, &(a, b))| {
                let m = (a..b).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt()).fold(0.0f32, f32::max);
                // high frequencies are naturally quieter; tilt them up a bit
                m * (1.0 + i as f32 / BANDS as f32 * 2.0)
            })
            .collect();
        let loudest = out.iter().cloned().fold(0.0f32, f32::max);
        self.peak = (self.peak * 0.995).max(loudest).max(0.05);
        for v in &mut out {
            // compress so quiet details still show, then 0..1
            *v = (*v / self.peak).clamp(0.0, 1.0).powf(0.6);
        }
        out
    }
}

/// In-place radix-2 FFT (length must be a power of two).
#[cfg_attr(not(windows), allow(dead_code))]
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_tone_lights_up_the_low_bars() {
        let rate = 48_000.0;
        let mut a = Analyser::new(rate);
        let tone: Vec<f32> = (0..FFT_SIZE).map(|i| (2.0 * std::f32::consts::PI * 80.0 * i as f32 / rate).sin()).collect();
        let l = a.levels(&tone);
        let low = l[..8].iter().cloned().fold(0.0, f32::max);
        let high = l[BANDS - 12..].iter().cloned().fold(0.0, f32::max);
        assert!(low > 0.9, "low {low}");
        assert!(high < 0.4, "high {high}");
    }

    #[test]
    fn silence_is_flat() {
        let mut a = Analyser::new(44_100.0);
        assert!(a.levels(&vec![0.0; FFT_SIZE]).iter().all(|&v| v < 0.01));
    }
}
