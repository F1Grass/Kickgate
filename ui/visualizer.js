// Audio visualizer.
// Inside the Windows app, Rust listens to the speakers and sends real frequency
// levels (0..1) about 30 times a second through `Viz.feed(levels)` (src-tauri/src/viz.rs).
// Without that (other systems, or a browser), it falls back to a simulated
// spectrum that pulses on the beat using the song's BPM and energy.

(function () {
  const BANDS = 48;
  const levels = new Float32Array(BANDS);
  const noise = new Float32Array(BANDS).map(() => Math.random());
  let real = null; // last real spectrum from the backend, if any
  let realAt = 0;
  let mixPeak = 0; // how loud the speakers are right now (all apps)
  let kickPeak = null; // how loud Kickgate alone is (Windows per-app meter), null = unknown
  let othersPeak = 0; // how loud every other app is (same meters)
  let othersAt = -1e9; // last time another app made sound
  let env = 0, envAvg = 0; // Kickgate's loudness, fast and slow
  let prevPeak = 0;
  let playing = false;
  let features = { bpm: 120, energy: 0.6 };
  let kick = 0;
  const canvases = new Set();
  const reduceMotion = window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches;

  function simulate(now) {
    const beat = ((now / 1000) * features.bpm) / 60;
    const phase = beat % 1;
    const off = (beat + 0.5) % 1;
    const kickEnv = Math.exp(-phase * 7);
    const hatEnv = Math.exp(-off * 12);
    kick = kickEnv;
    const e = 0.45 + features.energy * 0.55;
    for (let i = 0; i < BANDS; i++) {
      const x = i / (BANDS - 1);
      noise[i] += (Math.random() - noise[i]) * 0.08;
      const body = Math.pow(1 - x, 0.7) * 0.55 + 0.12;
      const low = x < 0.18 ? kickEnv * (1 - x / 0.18) * 0.7 : 0;
      const high = x > 0.6 ? hatEnv * (x - 0.6) * 0.9 : 0;
      const mid = Math.sin(now / 900 + i * 0.5) * 0.08 + 0.08;
      const target = Math.min(1, (body * (0.5 + noise[i] * 0.7) + low + high + mid) * e);
      levels[i] += (target - levels[i]) * 0.35;
    }
  }

  // Bars driven only by Kickgate's own loudness: used when another app is also
  // making sound, so its spectrum can't be trusted. Beats come from loudness jumps.
  function fromKickgateLoudness() {
    const p = kickPeak || 0;
    env += (p - env) * (p > env ? 0.6 : 0.15);
    envAvg += (env - envAvg) * 0.02;
    if (env > envAvg * 1.25 && env > 0.05) kick = Math.max(kick, Math.min(1, (env - envAvg) * 4));
    kick *= 0.86;
    const e = Math.min(1, env * 1.8);
    const flicker = Math.min(1, Math.abs(p - prevPeak) * 6); // quick changes = hi-hats, snares
    prevPeak = p;
    for (let i = 0; i < BANDS; i++) {
      const x = i / (BANDS - 1);
      noise[i] += (Math.random() - noise[i]) * 0.12;
      const body = Math.pow(1 - x, 0.9) * 0.45 + 0.08;
      const low = x < 0.25 ? kick * (1 - x / 0.25) * 0.9 : 0; // bass on the left jumps on beats
      const high = x > 0.55 ? flicker * (x - 0.55) * 1.6 * noise[i] : 0; // treble on the right flickers
      const target = Math.min(1, (body * (0.4 + noise[i] * 0.6)) * e + (low + high) * e);
      levels[i] += (target - levels[i]) * (target > levels[i] ? 0.6 : 0.2);
    }
  }

  // With the real spectrum, find the beat from the bass: a jump above its recent
  // average is a kick. (Before, `kick` only moved with the simulated spectrum, so
  // the beat glow did nothing while real music played.)
  let bassAvg = 0;
  function beatFromLevels() {
    let bass = 0;
    for (let i = 0; i < 6; i++) bass += levels[i];
    bass /= 6;
    bassAvg += (bass - bassAvg) * 0.04;
    if (bass > bassAvg * 1.15 && bass > 0.08) kick = Math.max(kick, Math.min(1, (bass - bassAvg) * 3.5));
    kick *= 0.87;
  }
  function followReal() {
    // jump up fast on a hit, fall back a little slower (looks like real meters)
    for (let i = 0; i < BANDS; i++) { const t = real[i] || 0; levels[i] += (t - levels[i]) * (t > levels[i] ? 0.6 : 0.2); }
    beatFromLevels();
  }

  function step(now) {
    const fresh = real && now - realAt < 500;
    if (playing && fresh && kickPeak !== null) {
      if (kickPeak < 0.005) {
        // Kickgate is silent: whatever the speakers play comes from other apps
        for (let i = 0; i < BANDS; i++) levels[i] *= 0.85;
        kick *= 0.85;
      } else if (now - othersAt < 1500) fromKickgateLoudness(); // another app is clearly audible too
      else followReal();
    } else if (playing) {
      if (fresh) followReal();
      else simulate(now);
    } else {
      kick *= 0.9;
      for (let i = 0; i < BANDS; i++) levels[i] *= 0.9;
    }
  }

  function fit(c) {
    const dpr = window.devicePixelRatio || 1;
    const w = Math.round(c.clientWidth * dpr), h = Math.round(c.clientHeight * dpr);
    if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
    return dpr;
  }

  // Colours: the cover colours (--c1..--c3, made brighter) when the cover tint is on,
  // read again every second so they follow the song.
  let palette = ["#c6f45d", "#ff6bb5", "#4df0c4"], paletteAt = 0;
  function bright(v, fallback) {
    const m = /hsl\(\s*([\d.]+)[ ,]+([\d.]+)%[ ,]+([\d.]+)%/.exec(v || "");
    return m ? `hsl(${m[1]} ${Math.max(60, +m[2])}% 62%)` : fallback;
  }
  function getPalette(now) {
    if (now - paletteAt > 1000) {
      paletteAt = now;
      const css = getComputedStyle(document.documentElement);
      // "Light tint from the cover" on: the cover's colours. Off: the app's own (--viz-1..3 in style.css).
      const app = [1, 2, 3].map((i) => css.getPropertyValue("--viz-" + i).trim() || "#e8e2d6");
      const tint = document.body.classList.contains("tinted");
      palette = ["--c1", "--c2", "--c3"].map((k, i) => (tint ? bright(document.documentElement.style.getPropertyValue(k), app[i]) : app[i]));
    }
    return palette;
  }

  // Little caps that sit on top of each bar and fall slowly: the satisfying part.
  const peaksFor = new WeakMap();
  function peaks(c, n) {
    let p = peaksFor.get(c);
    if (!p || p.v.length !== n) { p = { v: new Float32Array(n), hold: new Float32Array(n) }; peaksFor.set(c, p); }
    return p;
  }
  const bandAt = (f) => { // smooth value between bands
    const x = f * (BANDS - 1), i = Math.floor(x), t = x - i;
    return levels[i] * (1 - t) + (levels[Math.min(BANDS - 1, i + 1)] || 0) * t;
  };

  function drawBars(c, now) {
    if (!c.clientWidth || !c.clientHeight) return; // hidden (e.g. compact layout)
    const dpr = fit(c);
    const ctx = c.getContext("2d");
    const { width: w, height: h } = c;
    ctx.clearRect(0, 0, w, h);
    const n = Math.max(16, Math.floor(c.clientWidth / 7));
    const gap = 2 * dpr;
    const bw = (w - gap * (n - 1)) / n;
    const [c1, c2, c3] = getPalette(now);
    const g = ctx.createLinearGradient(0, 0, w, 0); // bass → treble
    g.addColorStop(0, c1); g.addColorStop(0.5, c2); g.addColorStop(1, c3);
    const pk = peaks(c, n);
    ctx.shadowColor = c1;
    ctx.shadowBlur = (4 + kick * 14) * dpr; // glows on the beat
    ctx.fillStyle = g;
    // one path for all bars and one for all caps: two draw calls a frame instead of 2 per bar
    const bars = new Path2D(), caps = new Path2D();
    for (let i = 0; i < n; i++) {
      const v = Math.pow(bandAt(i / (n - 1)), 0.85);
      const bh = Math.max(2 * dpr, v * h * 0.92);
      const x = i * (bw + gap);
      bars.roundRect ? bars.roundRect(x, (h - bh) / 2, bw, bh, Math.min(bw, bh) / 2) : bars.rect(x, (h - bh) / 2, bw, bh);
      // peak caps: jump up with the bar, hang a moment, then drift down
      if (v >= pk.v[i]) { pk.v[i] = v; pk.hold[i] = 18; } else if (pk.hold[i] > 0) pk.hold[i]--; else pk.v[i] = Math.max(0, pk.v[i] - 0.012);
      const py = (h - Math.max(2 * dpr, pk.v[i] * h * 0.92)) / 2 - 3 * dpr;
      caps.rect(x, py, bw, 1.5 * dpr);
    }
    ctx.globalAlpha = 0.9;
    ctx.fill(bars);
    ctx.shadowBlur = 0;
    ctx.globalAlpha = 0.8;
    ctx.fill(caps);
    ctx.globalAlpha = 1;
  }

  // The progress bar itself pulses: a row of thin bars across the seek bar.
  // Bars left of the play position are coloured (and glow on the beat), the rest
  // are dim. The spectrum is mirrored: bass at both outer ends, treble in the
  // middle, so neighbouring bars move together like real music instead
  // of flickering at random, and the whole bar moves, not just the left side.
  // Each bar is smoothed on its own (fast up, slower down) to stop jitter.
  const seekSmooth = new WeakMap();
  function drawSeek(c, now) {
    if (!c.clientWidth || !c.clientHeight) return; // hidden (e.g. compact layout)
    const dpr = fit(c);
    const ctx = c.getContext("2d");
    const { width: w, height: h } = c;
    ctx.clearRect(0, 0, w, h);
    const input = c.parentElement && c.parentElement.querySelector("input[type=range]");
    // no seek bar (live radio): the whole row is coloured
    const p = input ? Math.max(0, Math.min(1, input.value / (+input.max || 1000))) : 1;
    const bw = 2 * dpr, stepX = 4 * dpr;
    const n = Math.max(12, Math.floor((w + stepX - bw) / stepX));
    const offset = (w - (n - 1) * stepX - bw) / 2;
    const px = p * w;
    const [c1, c2, c3] = getPalette(now);
    const played = new Path2D(), rest = new Path2D();
    const minH = 3 * dpr;
    let sm = seekSmooth.get(c);
    if (!sm || sm.length !== n) { sm = new Float32Array(n); seekSmooth.set(c, sm); }
    for (let i = 0; i < n; i++) {
      const d = Math.abs((i / (n - 1)) * 2 - 1); // 0 in the middle, 1 at the ends
      const b = (1 - d) * 0.8; // bass at both ends, treble in the middle (skip the almost silent top band)
      const t = Math.min(1, Math.pow(bandAt(b) * (1 + b * 0.9), 0.8) * 0.9 + kick * 0.1 * d);
      sm[i] += (t - sm[i]) * (t > sm[i] ? 0.55 : 0.18);
      const bh = Math.max(minH, sm[i] * h);
      const x = offset + i * stepX;
      const path = x + bw / 2 <= px ? played : rest;
      path.roundRect ? path.roundRect(x, (h - bh) / 2, bw, bh, bw / 2) : path.rect(x, (h - bh) / 2, bw, bh);
    }
    ctx.fillStyle = "rgba(255,255,255,.2)";
    ctx.fill(rest);
    const g = ctx.createLinearGradient(0, 0, Math.max(px, 1), 0);
    g.addColorStop(0, c1); g.addColorStop(0.5, c2); g.addColorStop(1, c3);
    ctx.shadowColor = c1;
    ctx.shadowBlur = (3 + kick * 10) * dpr; // glows on the beat
    ctx.fillStyle = g;
    ctx.fill(played);
    ctx.shadowBlur = 0;
  }

  // Big round visualizer for the full-screen view: a ring of rays around the
  // cover that breathes with the bass and slowly turns. Each ray leaves a faint
  // tip that sinks back slowly (cheap "trails": the canvas is cleared every frame,
  // so nothing old stays painted behind).
  let spin = 0;
  const RAYS = 120;
  const tips = new Float32Array(RAYS);
  function drawRadial(c, now) {
    if (!c.clientWidth) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 1.25); // a full-screen canvas at 2x is 4x the work
    const w = Math.round(c.clientWidth * dpr), h = Math.round(c.clientHeight * dpr);
    if (c.width !== w || c.height !== h) { c.width = w; c.height = h; }
    const ctx = c.getContext("2d");
    ctx.clearRect(0, 0, w, h);
    let cx = w / 2, cy = h / 2;
    const m = Math.min(w, h);
    let r0 = m * 0.2 * (1 + kick * 0.06);
    // sit the ring right around the round cover, wherever the layout put it
    const art = c.parentElement && c.parentElement.querySelector(".np-art");
    if (art && art.offsetWidth) {
      const a = art.getBoundingClientRect(), cr = c.getBoundingClientRect();
      cx = (a.left + a.width / 2 - cr.left) * dpr;
      cy = (a.top + a.height / 2 - cr.top) * dpr;
      r0 = (Math.min(a.width, a.height) / 2 + 4) * dpr * (1 + kick * 0.05);
    }
    const maxLen = m * 0.24;
    const [c1, c2, c3] = getPalette(now);

    // soft glow behind the ring, brighter on the beat
    const glow = ctx.createRadialGradient(cx, cy, r0 * 0.9, cx, cy, r0 * (1.9 + kick * 0.6));
    glow.addColorStop(0, "rgba(0,0,0,0)");
    glow.addColorStop(0.15, c1.replace("hsl(", "hsla(").replace(")", " / " + (0.18 + kick * 0.25).toFixed(3) + ")"));
    glow.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = glow;
    ctx.fillRect(cx - r0 * 2.6, cy - r0 * 2.6, r0 * 5.2, r0 * 5.2);

    spin += 0.0012 + kick * 0.004;
    const paint = ctx.createConicGradient ? ctx.createConicGradient(spin - Math.PI / 2, cx, cy) : ctx.createLinearGradient(0, 0, w, h);
    paint.addColorStop(0, c1); paint.addColorStop(0.25, c2); paint.addColorStop(0.5, c3); paint.addColorStop(0.75, c2); paint.addColorStop(1, c1);
    const r = r0 + 8 * dpr;
    const rays = new Path2D(), tipPath = new Path2D();
    for (let i = 0; i < RAYS; i++) {
      const k = i < RAYS / 2 ? i : RAYS - 1 - i; // mirror: bass at the top, treble at the bottom-sides
      const v = Math.pow(bandAt(k / (RAYS / 2 - 1)), 0.8);
      tips[i] = v >= tips[i] ? v : Math.max(v, tips[i] - 0.008);
      const a = (i / RAYS) * Math.PI * 2 - Math.PI / 2 + spin;
      const ca = Math.cos(a), sa = Math.sin(a);
      const len = 3 * dpr + v * maxLen;
      rays.moveTo(cx + ca * r, cy + sa * r);
      rays.lineTo(cx + ca * (r + len), cy + sa * (r + len));
      const tl = 3 * dpr + tips[i] * maxLen + 6 * dpr;
      tipPath.moveTo(cx + ca * tl + ca * r, cy + sa * tl + sa * r);
      tipPath.lineTo(cx + ca * (tl + 3 * dpr) + ca * r, cy + sa * (tl + 3 * dpr) + sa * r);
    }
    ctx.strokeStyle = paint;
    ctx.lineCap = "round";
    ctx.lineWidth = Math.max(2 * dpr, ((Math.PI * 2 * r0) / RAYS) * 0.5);
    ctx.stroke(rays);
    ctx.globalAlpha = 0.55;
    ctx.stroke(tipPath);
    ctx.globalAlpha = 1;
  }

  let last = 0, restedAt = null, dirty = true; // dirty: draw once more even when resting
  function loop(now) {
    // with reduced motion, update about 8 times a second instead of 60
    // paused and already flat: nothing changes, so don't redraw 60 times a second
    let resting = !playing && kick < 0.002 && levels.every((v) => v < 0.002);
    if (resting && restedAt === null) restedAt = now;
    if (!resting) restedAt = null;
    const idle = resting && now - restedAt > 1500; // let the peak caps finish falling first
    if ((!idle || dirty) && (!reduceMotion || dirty || now - last > 120)) {
      last = now;
      dirty = false;
      step(now);
      const full = [...canvases].some((c) => c.dataset.mode === "radial" && c.isConnected);
      for (const c of canvases) {
        if (!c.isConnected) { canvases.delete(c); continue; }
        if (full && c.dataset.mode !== "radial") continue;
        c.dataset.mode === "radial" ? drawRadial(c, now) : c.dataset.mode === "seek" ? drawSeek(c, now) : drawBars(c, now);
      }
    }
    requestAnimationFrame(loop);
  }
  requestAnimationFrame(loop);

  window.Viz = {
    attach(canvas, mode = "bars") { if (canvas) { canvas.dataset.mode = mode; canvases.add(canvas); dirty = true; } },
    setPlaying(p) { playing = p; dirty = true; },
    poke() { dirty = true; },
    setTrack(f) { if (f) features = { bpm: f.bpm || 120, energy: f.energy ?? 0.6 }; },
    // From Rust (src-tauri/src/viz.rs): { levels, mix, kickgate } or a plain levels array.
    feed(d) {
      if (Array.isArray(d)) real = d;
      else {
        real = d.levels; mixPeak = d.mix || 0; kickPeak = d.kickgate ?? null; othersPeak = d.others || 0;
        // another app only counts when it's loud enough to change the picture:
        // a faint notification or an idle tab under Kickgate's music doesn't
        if (othersPeak > 0.03 && othersPeak > (kickPeak || 0) * 0.35) othersAt = performance.now();
      }
      realAt = performance.now();
    },
  };
})();
