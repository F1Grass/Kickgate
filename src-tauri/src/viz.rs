//! Real audio visualizer data.
//!
//! Spotify's web player keeps its sound locked (DRM), so the page itself can't
//! "hear" the song. Instead we ask Windows for a copy of the sound that only
//! Kickgate plays ("process loopback", Windows 10 2004+), turn it into
//! frequency levels and send them to the UI ~30 times a second. Other apps
//! (YouTube, games…) don't move the bars.
//!
//! Nothing is recorded or saved: each slice of sound is analysed in memory and
//! thrown away immediately.

#[cfg(windows)]
use std::collections::VecDeque;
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
    let capture = capture::ProcessLoopback::start().map_err(|e| {
        format!("can't listen to Kickgate's own sound (needs Windows 10 version 2004 or newer): {e}")
    })?;
    let _ = ready.send(Ok(()));
    eprintln!("[viz] listening to Kickgate's own sound only ({} Hz)", capture::RATE);

    let mut analyser = Analyser::new(capture::RATE as f32);
    let mut buf: VecDeque<f32> = VecDeque::from(vec![0.0; FFT_SIZE]);
    let mut samples = vec![0.0f32; FFT_SIZE];
    let mut quiet_since = std::time::Instant::now();
    let mut last_report = std::time::Instant::now();
    let (mut frames_since, mut peak_since) = (0usize, 0.0f32);
    let mut last_emit = std::time::Instant::now();
    while RUNNING.load(Ordering::SeqCst) {
        capture.wait(33); // Windows wakes us when new sound is ready
        let before = buf.len();
        let got = capture.read(&mut buf).map_err(|e| e.to_string())?;
        frames_since += got;
        peak_since = buf.iter().skip(before.min(buf.len())).fold(peak_since, |m, v| m.max(v.abs()));
        if last_report.elapsed() > Duration::from_secs(5) {
            eprintln!("[viz] last 5 s: {frames_since} samples from Kickgate, loudest {peak_since:.3}");
            last_report = std::time::Instant::now();
            frames_since = 0;
            peak_since = 0.0;
        }
        if last_emit.elapsed() < Duration::from_millis(30) {
            continue;
        }
        last_emit = std::time::Instant::now();
        if got > 0 {
            quiet_since = std::time::Instant::now();
        } else if quiet_since.elapsed() > Duration::from_millis(150) {
            // nothing playing: Windows simply sends no sound, so let the bars fall
            buf.extend(std::iter::repeat(0.0).take(capture::RATE as usize / 30));
        }
        let extra = buf.len().saturating_sub(FFT_SIZE);
        buf.drain(..extra);
        for (dst, src) in samples.iter_mut().zip(buf.iter()) {
            *dst = *src;
        }
        let _ = app.emit("viz-levels", analyser.levels(&samples));
    }
    eprintln!("[viz] stopped");
    Ok(())
}

/// Windows "process loopback": hear only the sound made by Kickgate and the
/// processes it started (the WebView2 web player), not the rest of the computer.
#[cfg(windows)]
mod capture {
    use std::collections::VecDeque;
    use std::sync::mpsc;
    use std::time::Duration;

    use windows::core::{implement, Interface, Ref, HRESULT};
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0};
    use windows::Win32::System::Com::{CoInitializeEx, BLOB, COINIT_MULTITHREADED};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    use windows::Win32::System::Variant::VT_BLOB;

    pub const RATE: u32 = 48_000;
    const CHANNELS: u16 = 2;

    // `implement` already makes the object agile (IAgileObject), which Windows requires here.
    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Done(mpsc::Sender<()>);
    impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
        fn ActivateCompleted(&self, _op: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
            let _ = self.0.send(());
            Ok(())
        }
    }

    pub struct ProcessLoopback {
        client: IAudioClient,
        capture: IAudioCaptureClient,
        event: HANDLE,
    }

    impl ProcessLoopback {
        pub fn start() -> windows::core::Result<Self> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
                    ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                    Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                        ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                            TargetProcessId: std::process::id(),
                            ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                        },
                    },
                };
                // ManuallyDrop: PROPVARIANT's Drop calls PropVariantClear, which would try to
                // free our blob pointer (it points at `params` on the stack) and corrupt the heap.
                let prop = core::mem::ManuallyDrop::new(PROPVARIANT {
                    Anonymous: PROPVARIANT_0 {
                        Anonymous: core::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                            vt: VT_BLOB,
                            wReserved1: 0,
                            wReserved2: 0,
                            wReserved3: 0,
                            Anonymous: PROPVARIANT_0_0_0 {
                                blob: BLOB {
                                    cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                                    pBlobData: &mut params as *mut _ as *mut u8,
                                },
                            },
                        }),
                    },
                });
                let (tx, rx) = mpsc::channel();
                let handler: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
                let op = ActivateAudioInterfaceAsync(
                    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                    &IAudioClient::IID,
                    Some(&*prop as *const PROPVARIANT),
                    &handler,
                )?;
                rx.recv_timeout(Duration::from_secs(5)).map_err(|_| windows::core::Error::from(HRESULT(0x8000_000Au32 as i32)))?;
                let mut hr = HRESULT(0);
                let mut iface = None;
                op.GetActivateResult(&mut hr, &mut iface)?;
                hr.ok()?;
                let client: IAudioClient = iface.ok_or_else(|| windows::core::Error::from(HRESULT(0x8000_4005u32 as i32)))?.cast()?;

                // Process loopback can't tell us its format, so we ask for 32-bit float stereo.
                let format = WAVEFORMATEX {
                    wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
                    nChannels: CHANNELS,
                    nSamplesPerSec: RATE,
                    wBitsPerSample: 32,
                    nBlockAlign: CHANNELS * 4,
                    nAvgBytesPerSec: RATE * CHANNELS as u32 * 4,
                    cbSize: 0,
                };
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    // event-driven, like Microsoft's ApplicationLoopback sample
                    AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                    2_000_000, // 200 ms buffer (in 100 ns units)
                    0,
                    &format,
                    None,
                )?;
                let event = CreateEventW(None, false, false, None)?;
                client.SetEventHandle(event)?;
                let capture: IAudioCaptureClient = client.GetService()?;
                client.Start()?;
                Ok(Self { client, capture, event })
            }
        }

        /// Waits until Windows has new sound (or `ms` milliseconds pass).
        pub fn wait(&self, ms: u32) {
            unsafe {
                let _ = WaitForSingleObject(self.event, ms);
            }
        }

        /// Moves new sound (as mono) into `out`. Returns how many samples arrived.
        pub fn read(&self, out: &mut VecDeque<f32>) -> windows::core::Result<usize> {
            let mut total = 0;
            unsafe {
                while self.capture.GetNextPacketSize()? > 0 {
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                    if silent || data.is_null() {
                        out.extend(std::iter::repeat(0.0).take(frames as usize));
                    } else {
                        let s = std::slice::from_raw_parts(data as *const f32, frames as usize * CHANNELS as usize);
                        out.extend(s.chunks(CHANNELS as usize).map(|f| (f[0] + f[1]) * 0.5));
                    }
                    self.capture.ReleaseBuffer(frames)?;
                    total += frames as usize;
                }
            }
            Ok(total)
        }
    }

    impl Drop for ProcessLoopback {
        fn drop(&mut self) {
            unsafe {
                let _ = self.client.Stop();
                let _ = CloseHandle(self.event);
            }
        }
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
