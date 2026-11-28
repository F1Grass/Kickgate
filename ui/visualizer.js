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

  function step(now) {
    const fresh = real && now - realAt < 500;
    if (playing && fresh && kickPeak !== null) {
      if (kickPeak < 0.005) {
        // Kickgate is silent: whatever the speakers play comes from other apps
        for (let i = 0; i < BANDS; i++) levels[i] *= 0.85;
        kick *= 0.85;
      } else if (now - othersAt < 1500) fromKickgateLoudness(); // another app is clearly audible too
      else for (let i = 0; i < BANDS; i++) { const t = real[i] || 0; levels[i] += (t - levels[i]) * (t > levels[i] ? 0.6 : 0.2); }
    } else if (playing) {
      if (fresh) {
        // jump up fast on a hit, fall back a little slower (looks like real meters)
        for (let i = 0; i < BANDS; i++) { const t = real[i] || 0; levels[i] += (t - levels[i]) * (t > levels[i] ? 0.6 : 0.2); }
      } else simulate(now);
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

  // Colours: the cover colours from the background (--c1..--c3), made brighter,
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
      const acc = css.getPropertyValue("--accent").trim() || "#c6f45d";
      palette = ["--c1", "--c2", "--c3"].map((k, i) => bright(document.documentElement.style.getPropertyValue(k), [acc, "#ff6bb5", "#4df0c4"][i]));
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
    for (let i = 0; i < n; i++) {
      const v = Math.pow(bandAt(i / (n - 1)), 0.85);
      const bh = Math.max(2 * dpr, v * h * 0.92);
      const x = i * (bw + gap);
      ctx.globalAlpha = 0.55 + v * 0.45;
      ctx.beginPath();
      ctx.roundRect ? ctx.roundRect(x, (h - bh) / 2, bw, bh, Math.min(bw, bh) / 2) : ctx.rect(x, (h - bh) / 2, bw, bh);
      ctx.fill();
      // peak caps: jump up with the bar, hang a moment, then drift down
      if (v >= pk.v[i]) { pk.v[i] = v; pk.hold[i] = 18; } else if (pk.hold[i] > 0) pk.hold[i]--; else pk.v[i] = Math.max(0, pk.v[i] - 0.012);
      const py = (h - Math.max(2 * dpr, pk.v[i] * h * 0.92)) / 2 - 3 * dpr;
      ctx.globalAlpha = 0.9;
      ctx.fillRect(x, py, bw, 1.5 * dpr);
    }
    ctx.globalAlpha = 1;
    ctx.shadowBlur = 0;
  }

  // Big round visualizer for the full-screen view: a ring of rays around the
  // cover that breathes with the bass, slowly turns, and leaves soft trails.
  let spin = 0;
  function drawRadial(c, now) {
    if (!c.clientWidth) return;
    const dpr = fit(c);
    const ctx = c.getContext("2d");
    const { width: w, height: h } = c;
    const cx = w / 2, cy = h / 2;
    const r0 = Math.min(w, h) * 0.2 * (1 + kick * 0.06);
    const maxLen = Math.min(w, h) * 0.24;
    const [c1, c2, c3] = getPalette(now);
    // trails: fade the last frame instead of clearing it
    ctx.globalCompositeOperation = "destination-out";
    ctx.fillStyle = "rgba(0,0,0,0.22)";
    ctx.fillRect(0, 0, w, h);
    ctx.globalCompositeOperation = "source-over"; // (additive blending piled up into a white blob)

    const glow = ctx.createRadialGradient(cx, cy, r0 * 0.8, cx, cy, r0 * (1.9 + kick * 0.6));
    glow.addColorStop(0, "rgba(0,0,0,0)");
    glow.addColorStop(0.2, c1.replace("hsl(", "hsla(").replace(")", " / " + (0.08 + kick * 0.12).toFixed(3) + ")"));
    glow.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = glow;
    ctx.beginPath(); ctx.arc(cx, cy, r0 * 2.6, 0, Math.PI * 2); ctx.fill();

    spin += 0.0012 + kick * 0.004;
    const n = 144;
    const g = ctx.createLinearGradient(0, 0, w, h);
    g.addColorStop(0, c1); g.addColorStop(0.5, c2); g.addColorStop(1, c3);
    ctx.strokeStyle = g;
    ctx.lineCap = "round";
    ctx.lineWidth = Math.max(2 * dpr, ((Math.PI * 2 * r0) / n) * 0.55);
    for (let i = 0; i < n; i++) {
      const k = i < n / 2 ? i : n - 1 - i; // mirror: bass at the top and bottom, treble at the sides
      const v = Math.pow(bandAt(k / (n / 2 - 1)), 0.8);
      const a = (i / n) * Math.PI * 2 - Math.PI / 2 + spin;
      const len = 3 * dpr + v * maxLen;
      const r = r0 + 8 * dpr;
      ctx.beginPath();
      ctx.moveTo(cx + Math.cos(a) * r, cy + Math.sin(a) * r);
      ctx.lineTo(cx + Math.cos(a) * (r + len), cy + Math.sin(a) * (r + len));
      ctx.stroke();
    }
    ctx.globalCompositeOperation = "source-over";
  }

  let last = 0;
  function loop(now) {
    // with reduced motion, update about 8 times a second instead of 60
    if (!reduceMotion || now - last > 120) {
      last = now;
      step(now);
      for (const c of canvases) {
        if (!c.isConnected) { canvases.delete(c); continue; }
        c.dataset.mode === "radial" ? drawRadial(c, now) : drawBars(c, now);
      }
    }
    requestAnimationFrame(loop);
  }
  requestAnimationFrame(loop);

  window.Viz = {
    attach(canvas, mode = "bars") { if (canvas) { canvas.dataset.mode = mode; canvases.add(canvas); } },
    setPlaying(p) { playing = p; },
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
