//! Real audio visualizer data.
//!
//! Spotify's web player keeps its sound locked (DRM), so the page itself can't
//! "hear" the song. Instead we listen to what the speakers play (Windows
//! loopback), turn it into frequency levels and send them to the UI ~30 times a
//! second, together with how loud Kickgate itself is (Windows' per-app meter),
//! so the UI can ignore sound that comes from other apps.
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

/// One loopback capture on the current default speakers/headphones.
#[cfg(windows)]
struct Capture {
    _stream: cpal::Stream,
    device: String,
    rate: f32,
    buf: Arc<Mutex<VecDeque<f32>>>,
    broken: Arc<AtomicBool>,
}

#[cfg(windows)]
fn open_capture(host: &cpal::Host) -> Result<Capture, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::SampleFormat;

    let device = host.default_output_device().ok_or("no speakers or headphones found")?;
    let name = device.name().unwrap_or_default();
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate().0 as f32;
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let buf: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(FFT_SIZE * 2)));
    let broken = Arc::new(AtomicBool::new(false));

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
    let err = {
        let broken = broken.clone();
        move |e| {
            eprintln!("[viz] stream error: {e}");
            broken.store(true, Ordering::SeqCst); // e.g. the device was unplugged: open the new one
        }
    };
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
    eprintln!("[viz] listening to \"{name}\" ({rate} Hz, {channels} ch)");
    Ok(Capture { _stream: stream, device: name, rate, buf, broken })
}

#[cfg(windows)]
fn run(app: AppHandle, ready: &std::sync::mpsc::Sender<Result<(), String>>) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let host = cpal::default_host();
    let mut cap = open_capture(&host)?;
    let _ = ready.send(Ok(()));

    let mut analyser = Analyser::new(cap.rate);
    let mut samples = vec![0.0f32; FFT_SIZE];
    let mut meter = meter::KickgateMeter::new();
    let mut last_report = std::time::Instant::now();
    let mut last_device_check = std::time::Instant::now();
    let (mut max_kick, mut max_mix, mut max_others) = (0.0f32, 0.0f32, 0.0f32);
    let mut outro = OutroDetector::default();
    while RUNNING.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(33));
        // Switched to headphones/other speakers (or unplugged)? Follow the new default device.
        if cap.broken.load(Ordering::SeqCst) || last_device_check.elapsed() > Duration::from_secs(2) {
            last_device_check = std::time::Instant::now();
            let now = host.default_output_device().and_then(|d| d.name().ok());
            if cap.broken.load(Ordering::SeqCst) || now.as_deref().is_some_and(|n| n != cap.device) {
                eprintln!("[viz] sound output changed to {:?}, switching", now.unwrap_or_default());
                match open_capture(&host) {
                    Ok(c) => {
                        cap = c;
                        analyser = Analyser::new(cap.rate);
                    }
                    Err(e) => eprintln!("[viz] can't open the new device yet: {e}"), // try again in 2 s
                }
            }
        }
        {
            let b = cap.buf.lock().unwrap();
            if b.len() < FFT_SIZE {
                continue;
            }
            for (dst, src) in samples.iter_mut().zip(b.iter()) {
                *dst = *src;
            }
        }
        // loudness of everything the speakers play (last ~33 ms) vs. Kickgate alone
        let tail = (cap.rate as usize / 30).min(FFT_SIZE);
        let mix = samples[FFT_SIZE - tail..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let peaks = meter.peak();
        let kickgate = peaks.map(|p| p.0);
        let others = peaks.map(|p| p.1);
        max_kick = max_kick.max(kickgate.unwrap_or(0.0));
        max_others = max_others.max(others.unwrap_or(0.0));
        max_mix = max_mix.max(mix);
        if last_report.elapsed() > Duration::from_secs(10) {
            eprintln!("[viz] last 10 s: speakers loudest {max_mix:.3}, Kickgate {}, other apps {max_others:.3}", kickgate.map_or("unknown".into(), |_| format!("{max_kick:.3}")));
            max_others = 0.0;
            last_report = std::time::Instant::now();
            max_kick = 0.0;
            max_mix = 0.0;
        }
        if let Some(k) = kickgate {
            if outro.feed(k, std::time::Instant::now()) {
                // the song has gone quiet (its silent ending): the UI can move on now
                let _ = app.emit("song-quiet", ());
            }
        }
        let _ = app.emit(
            "viz-levels",
            serde_json::json!({ "levels": analyser.levels(&samples), "mix": mix, "kickgate": kickgate, "others": others }),
        );
    }
    drop(cap);
    eprintln!("[viz] stopped");
    Ok(())
}

/// How loud Kickgate itself is right now, from Windows' per-app meter (the green
/// bar in the Volume Mixer). Works for DRM audio too, but it is one number, not
/// a spectrum, so the UI uses it to tell Kickgate's sound apart from other apps.
#[cfg(windows)]
mod meter {
    use std::collections::{HashMap, HashSet};
    use std::time::{Duration, Instant};

    use windows::core::Interface;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows::Win32::System::Diagnostics::ToolHelp::*;

    pub struct KickgateMeter {
        meters: Vec<IAudioMeterInformation>,
        others: Vec<IAudioMeterInformation>,
        scanned: Option<Instant>,
        failed: bool,
    }

    impl KickgateMeter {
        pub fn new() -> Self {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            Self { meters: Vec::new(), others: Vec::new(), scanned: None, failed: false }
        }

        /// Peaks 0..1 of (Kickgate's sound, every other app's sound), or None if Windows can't tell us.
        pub fn peak(&mut self) -> Option<(f32, f32)> {
            if self.failed {
                return None;
            }
            // the web player may open its sound session later, so look again now and then
            if self.scanned.map_or(true, |t| t.elapsed() > Duration::from_secs(2)) {
                self.scanned = Some(Instant::now());
                match unsafe { kickgate_meters() } {
                    Ok((mine, others)) => {
                        self.meters = mine;
                        self.others = others;
                    }
                    Err(e) => {
                        eprintln!("[viz] can't read Kickgate's volume meter: {e}");
                        self.failed = true;
                        return None;
                    }
                }
            }
            let peak = |list: &[IAudioMeterInformation]| list.iter().filter_map(|m| unsafe { m.GetPeakValue() }.ok()).fold(0.0, f32::max);
            let mine = peak(&self.meters);
            // Some headsets/sound enhancers (e.g. a USB headset's own audio app) replay
            // everything through their own session, so it shows exactly Kickgate's level.
            // That is a copy of Kickgate, not another app: leave it out.
            let others = self
                .others
                .iter()
                .filter_map(|m| unsafe { m.GetPeakValue() }.ok())
                .filter(|v| !(mine > 0.01 && (v - mine).abs() < 0.004))
                .fold(0.0, f32::max);
            Some((mine, others))
        }
    }

    type Meters = Vec<IAudioMeterInformation>;
    unsafe fn kickgate_meters() -> windows::core::Result<(Meters, Meters)> {
        unsafe {
            let family = process_family(std::process::id());
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            let (mut out, mut others) = (Vec::new(), Vec::new());
            for i in 0..sessions.GetCount()? {
                let session = sessions.GetSession(i)?;
                let Ok(control) = session.cast::<IAudioSessionControl2>() else { continue };
                let Ok(m) = session.cast::<IAudioMeterInformation>() else { continue };
                // pid 0 is Windows' own system sounds session
                match control.GetProcessId().unwrap_or(0) {
                    pid if family.contains(&pid) => out.push(m),
                    _ => others.push(m),
                }
            }
            Ok((out, others))
        }
    }

    /// Kickgate's process id plus all processes it started (the WebView2 web player).
    fn process_family(root: u32) -> HashSet<u32> {
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
                if Process32FirstW(snap, &mut e).is_ok() {
                    loop {
                        children.entry(e.th32ParentProcessID).or_default().push(e.th32ProcessID);
                        if Process32NextW(snap, &mut e).is_err() {
                            break;
                        }
                    }
                }
                let _ = CloseHandle(snap);
            }
        }
        let mut family = HashSet::from([root]);
        let mut todo = vec![root];
        while let Some(p) = todo.pop() {
            for &c in children.get(&p).into_iter().flatten() {
                if c != 0 && family.insert(c) {
                    todo.push(c);
                }
            }
        }
        family
    }
}

/// Notices when Kickgate's song has gone silent after playing (a quiet ending),
/// so the next song can start right away instead of after seconds of silence.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct OutroDetector {
    heard_music: bool,
    quiet_since: Option<std::time::Instant>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl OutroDetector {
    const LOUD: f32 = 0.04;
    const SILENT: f32 = 0.006;
    const HOLD: Duration = Duration::from_millis(1200);

    /// Feed Kickgate's current peak level; true once when the music has stopped.
    pub fn feed(&mut self, peak: f32, now: std::time::Instant) -> bool {
        if peak > Self::LOUD {
            self.heard_music = true;
            self.quiet_since = None;
        } else if peak < Self::SILENT && self.heard_music {
            let since = *self.quiet_since.get_or_insert(now);
            if now.duration_since(since) >= Self::HOLD {
                self.heard_music = false; // once per song
                self.quiet_since = None;
                return true;
            }
        } else {
            self.quiet_since = None;
        }
        false
    }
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
mod outro_tests {
    use super::*;

    #[test]
    fn quiet_after_music_is_reported_once() {
        let mut d = OutroDetector::default();
        let t0 = std::time::Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        assert!(!d.feed(0.0, at(0)), "silence before any music is not an ending");
        assert!(!d.feed(0.3, at(100)));
        assert!(!d.feed(0.001, at(200)));
        assert!(!d.feed(0.001, at(1000)));
        assert!(d.feed(0.001, at(1500)));
        assert!(!d.feed(0.001, at(3000)), "only once");
        // a short quiet bit in the middle of a song is not an ending
        assert!(!d.feed(0.3, at(4000)));
        assert!(!d.feed(0.001, at(4100)));
        assert!(!d.feed(0.2, at(4600)));
        assert!(!d.feed(0.001, at(5000)));
        assert!(!d.feed(0.001, at(5900)));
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
