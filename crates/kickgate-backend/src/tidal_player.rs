//! Plays Tidal songs. Unlike Spotify (whose own web player makes the sound),
//! here Kickgate gets the audio file itself and plays it with rodio. That is
//! what makes lossless possible and, later, real DJ Mix (two songs at once on
//! the same mixer: crossfade, tempo matching).
//!
//! Rules (docs/PLAYBACK.md): the song is downloaded into memory only, played,
//! and dropped. Nothing is written to disk. Only unprotected audio is played
//! (see kickgate-core/src/tidal.rs): nothing is ever decrypted.
//!
//! The sound runs on its own thread; the rest of the app sends it commands and
//! hears back through the listener set with [`set_listener`], in the same shape
//! as Spotify's player reports (song URI, paused, position).

use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use kickgate_core::source::tidal_track_id;

use crate::Ctx;

/// Biggest song accepted (a 10-minute Hi-Res FLAC is ~150 MB).
const MAX_BYTES: usize = 400 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    /// Same meaning as Spotify's player state. At the end of a song:
    /// paused = true and position 0.
    State { uri: String, paused: bool, position_ms: u32 },
    /// Getting the song from Tidal (can take a few seconds for lossless).
    Loading { uri: String },
    /// The song plays; `quality` is Tidal's name, e.g. "LOSSLESS".
    Started { uri: String, quality: String },
    Error(String),
}

type Listener = Box<dyn Fn(PlayerEvent) + Send + Sync>;
static LISTENER: OnceLock<Listener> = OnceLock::new();
static TX: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();
/// Rises with every new "play"; a download that finishes after a newer
/// "play" is thrown away.
static GEN: AtomicU64 = AtomicU64::new(0);

enum Cmd {
    Load { uri: String, bytes: Vec<u8>, hint: &'static str, position_ms: u32, generation: u64, quality: String },
    Pause,
    Resume,
    Seek(u32),
    Volume(f32),
    Stop,
}

/// Who hears what the player does (the app window). Set once at start.
pub fn set_listener(f: impl Fn(PlayerEvent) + Send + Sync + 'static) {
    let _ = LISTENER.set(Box::new(f));
}

fn emit(e: PlayerEvent) {
    if let Some(l) = LISTENER.get() {
        l(e);
    }
}

fn send(c: Cmd) {
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("tidal-audio".into()).spawn(move || audio_thread(rx)).expect("audio thread");
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap().send(c);
}

/// Starts a `tidal:track:<id>` song at `position_ms`.
pub fn play(ctx: &Ctx, uri: String, position_ms: u32) {
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    send(Cmd::Stop);
    let ctx = ctx.clone();
    ctx.clone().spawn(async move {
        emit(PlayerEvent::Loading { uri: uri.clone() });
        match fetch(&ctx, &uri).await {
            Ok((bytes, hint, quality)) => {
                if GEN.load(Ordering::SeqCst) == generation {
                    send(Cmd::Load { uri, bytes, hint, position_ms, generation, quality });
                }
            }
            Err(e) => {
                if GEN.load(Ordering::SeqCst) == generation {
                    emit(PlayerEvent::Error(e));
                }
            }
        }
    });
}

pub fn pause() {
    send(Cmd::Pause);
}
pub fn resume() {
    send(Cmd::Resume);
}
pub fn seek(position_ms: u32) {
    send(Cmd::Seek(position_ms));
}
/// 0.0 ..= 1.0
pub fn set_volume(v: f32) {
    send(Cmd::Volume(v.clamp(0.0, 1.0)));
}
/// Stops and forgets the song (e.g. when a Spotify song starts).
pub fn stop() {
    GEN.fetch_add(1, Ordering::SeqCst);
    if TX.get().is_some() {
        send(Cmd::Stop);
    }
}

fn audio_client() -> reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| reqwest::Client::builder().connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(30)).build().unwrap_or_default())
        .clone()
}

/// Downloads the song into memory.
async fn fetch(ctx: &Ctx, uri: &str) -> Result<(Vec<u8>, &'static str, String), String> {
    let id = tidal_track_id(uri).ok_or("not a Tidal song")?;
    let (stream, quality) = crate::tidal::stream(ctx, id).await?;
    let url = stream.urls.first().ok_or("Tidal gave no audio address")?;
    let mut r = audio_client().get(url).send().await.map_err(|e| format!("Tidal song download failed: {}", crate::why(&e)))?;
    if !r.status().is_success() {
        return Err(format!("Tidal song download failed ({})", r.status().as_u16()));
    }
    let mut bytes = Vec::with_capacity(r.content_length().unwrap_or(0).min(MAX_BYTES as u64) as usize);
    while let Some(chunk) = r.chunk().await.map_err(|e| format!("Tidal song download failed: {}", crate::why(&e)))? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err("This Tidal song is too big".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let hint = if stream.codec.contains("flac") || stream.mime.contains("flac") { "flac" } else { "m4a" };
    Ok((bytes, hint, quality))
}

fn audio_thread(rx: mpsc::Receiver<Cmd>) {
    let mut out: Option<rodio::OutputStream> = None;
    let mut sink: Option<rodio::Sink> = None;
    let mut uri = String::new();
    let mut ended = true;
    let mut volume = 1.0f32;
    let report = |sink: &rodio::Sink, uri: &str| {
        emit(PlayerEvent::State { uri: uri.to_string(), paused: sink.is_paused(), position_ms: sink.get_pos().as_millis().min(u32::MAX as u128) as u32 });
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(Cmd::Load { uri: u, bytes, hint, position_ms, generation, quality }) => {
                if generation != GEN.load(Ordering::SeqCst) {
                    continue;
                }
                if out.is_none() {
                    match rodio::OutputStreamBuilder::open_default_stream() {
                        Ok(mut s) => {
                            s.log_on_drop(false);
                            out = Some(s);
                        }
                        Err(e) => {
                            emit(PlayerEvent::Error(format!("No speakers found: {e}")));
                            continue;
                        }
                    }
                }
                let Some(o) = out.as_ref() else { continue };
                let len = bytes.len() as u64;
                let dec = rodio::Decoder::builder().with_data(Cursor::new(bytes)).with_byte_len(len).with_seekable(true).with_hint(hint).build();
                let dec = match dec {
                    Ok(d) => d,
                    Err(e) => {
                        emit(PlayerEvent::Error(format!("This Tidal song could not be played: {e}")));
                        continue;
                    }
                };
                if let Some(old) = sink.take() {
                    old.stop();
                }
                let s = rodio::Sink::connect_new(o.mixer());
                s.set_volume(volume);
                s.append(dec);
                if position_ms > 0 {
                    let _ = s.try_seek(Duration::from_millis(position_ms as u64));
                }
                s.play();
                uri = u;
                ended = false;
                emit(PlayerEvent::Started { uri: uri.clone(), quality });
                report(&s, &uri);
                sink = Some(s);
            }
            Ok(Cmd::Pause) => {
                if let Some(s) = &sink {
                    s.pause();
                    report(s, &uri);
                }
            }
            Ok(Cmd::Resume) => {
                if let Some(s) = &sink {
                    s.play();
                    report(s, &uri);
                }
            }
            Ok(Cmd::Seek(ms)) => {
                if let Some(s) = &sink {
                    let _ = s.try_seek(Duration::from_millis(ms as u64));
                    report(s, &uri);
                }
            }
            Ok(Cmd::Volume(v)) => {
                volume = v;
                if let Some(s) = &sink {
                    s.set_volume(v);
                }
            }
            Ok(Cmd::Stop) => {
                if let Some(s) = sink.take() {
                    s.stop();
                }
                ended = true;
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(s) = &sink {
                    if ended {
                        continue;
                    }
                    if s.empty() {
                        // the song ran out: tell it like Spotify does
                        ended = true;
                        emit(PlayerEvent::State { uri: uri.clone(), paused: true, position_ms: 0 });
                    } else {
                        report(s, &uri);
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    /// The same decoder setup as the audio thread reads FLAC and AAC from memory
    /// and can seek. Set KICKGATE_TEST_AUDIO to a folder with t.flac / t.m4a.
    #[test]
    fn decodes_from_memory() {
        use rodio::Source;
        let Ok(dir) = std::env::var("KICKGATE_TEST_AUDIO") else { return };
        for (name, hint) in [("t.flac", "flac"), ("t.m4a", "m4a")] {
            let bytes = std::fs::read(format!("{dir}/{name}")).unwrap();
            let len = bytes.len() as u64;
            let mut dec = rodio::Decoder::builder().with_data(std::io::Cursor::new(bytes)).with_byte_len(len).with_seekable(true).with_hint(hint).build().unwrap();
            assert!(dec.total_duration().map_or(true, |d| d.as_secs() >= 4), "{name}");
            dec.try_seek(std::time::Duration::from_secs(2)).unwrap();
            assert!(dec.next().is_some(), "{name}");
        }
    }
}
