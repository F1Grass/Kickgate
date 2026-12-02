//! The visualizer: on Windows the backend listens to the speakers and sends
//! real levels (kickgate-backend viz.rs); elsewhere, or until they come, the
//! bars pulse gently on a steady beat. Only runs while the setting is on.

use std::time::Instant;

use super::*;

const BANDS: usize = kickgate_backend::viz::BANDS;

#[derive(Default)]
pub(crate) struct Viz {
    levels: Vec<f32>,
    noise: Vec<f32>,
    real: Option<(Instant, Vec<f32>)>,
    timer: Option<slint::Timer>,
    started: Option<Instant>,
    seed: u32,
    listening: bool,
    quiet: bool,
}

impl Viz {
    fn rand(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / (1u32 << 24) as f32
    }

    /// One frame (30 per second). `playing` = something is playing now.
    fn step(&mut self, playing: bool) {
        if self.levels.len() != BANDS {
            self.levels = vec![0.0; BANDS];
            self.noise = vec![0.5; BANDS];
        }
        let now = self.started.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
        let real = self.real.as_ref().filter(|(at, _)| at.elapsed().as_millis() < 400).map(|(_, l)| l.clone());
        for i in 0..BANDS {
            let target = if !playing {
                0.0
            } else if let Some(l) = &real {
                l.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0)
            } else {
                // steady 120 BPM pulse: bass on the beat, hi-hats between
                let beat = now * 2.0;
                let kick = (-(beat % 1.0) * 7.0).exp();
                let hat = (-((beat + 0.5) % 1.0) * 12.0).exp();
                let x = i as f32 / (BANDS - 1) as f32;
                let r = self.rand();
                self.noise[i] += (r - self.noise[i]) * 0.08;
                let body = (1.0 - x).powf(0.7) * 0.55 + 0.12;
                let low = if x < 0.18 { kick * (1.0 - x / 0.18) * 0.7 } else { 0.0 };
                let high = if x > 0.6 { hat * (x - 0.6) * 0.9 } else { 0.0 };
                ((body * (0.5 + self.noise[i] * 0.7) + low + high) * 0.75).min(1.0)
            };
            let cur = self.levels[i];
            // quick to rise, slow to fall: the bars breathe instead of flicker
            let speed = if target > cur { 0.5 } else { 0.14 };
            self.levels[i] = cur + (target - cur) * speed;
        }
    }

    /// What the bars show: neighbours blended (smoother shape), halved to 24 bands and
    /// mirrored, so the bass sits in the middle and the highs fade out to both sides.
    fn shown(&self) -> Vec<f32> {
        let n = self.levels.len();
        if n == 0 {
            return vec![];
        }
        let at = |i: isize| self.levels[i.clamp(0, n as isize - 1) as usize];
        let smooth: Vec<f32> = (0..n as isize).map(|i| at(i - 1) * 0.25 + at(i) * 0.5 + at(i + 1) * 0.25).collect();
        let half: Vec<f32> = smooth.chunks(2).map(|c| c.iter().copied().fold(0.0, f32::max)).collect();
        half.iter().rev().chain(half.iter()).copied().collect()
    }
}

impl App {
    /// Turns the visualizer on or off (the Visualizer setting).
    pub(super) fn viz_set(&mut self, on: bool) {
        if !on {
            self.viz.timer = None;
            if self.viz.listening {
                kickgate_backend::viz::viz_stop();
                self.viz.listening = false;
            }
            self.ui.set_viz_levels(ModelRc::default());
            return;
        }
        if self.viz.timer.is_some() {
            return;
        }
        if !self.demo && !self.viz.listening {
            self.viz.listening = true;
            let ctx = self.ctx.clone();
            self.ctx.spawn(async move {
                if let Err(e) = kickgate_backend::viz::viz_start(ctx).await {
                    // not on Windows, or no sound device: the bars pulse on their own
                    eprintln!("[viz] {e}");
                }
            });
        }
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(33), || with_app(move |app| app.viz_frame()));
        self.viz.timer = Some(t);
    }

    /// Real levels from the backend (about 30 per second).
    pub fn viz_feed(&mut self, payload: serde_json::Value) {
        if let Some(l) = payload.get("levels").and_then(|l| l.as_array()) {
            let levels: Vec<f32> = l.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect();
            self.viz.real = Some((Instant::now(), levels));
        }
    }

    fn viz_frame(&mut self) {
        let playing = self.queue.playing || self.world.playing;
        // the bars are only seen in the side panel and the full screen view
        if !self.ui.get_panel_open() && !self.ui.get_full_open() {
            return;
        }
        self.viz.step(playing);
        let quiet = self.viz.levels.iter().all(|v| *v < 0.005);
        if quiet && self.viz.quiet {
            return; // nothing moves: don't redraw
        }
        self.viz.quiet = quiet;
        self.ui.set_viz_levels(ModelRc::new(VecModel::from(self.viz.shown())));
    }
}
