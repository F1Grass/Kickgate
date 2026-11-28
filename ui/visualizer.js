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

  function step(now) {
    if (playing) {
      if (real && now - realAt < 500) {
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

  function colors(ctx, x0, y0, x1, y1) {
    const css = getComputedStyle(document.documentElement);
    const g = ctx.createLinearGradient(x0, y0, x1, y1);
    g.addColorStop(0, css.getPropertyValue("--accent").trim() || "#b388ff");
    g.addColorStop(0.55, css.getPropertyValue("--hot").trim() || "#ff6bb5");
    g.addColorStop(1, css.getPropertyValue("--accent-2").trim() || "#4df0c4");
    return g;
  }

  function drawBars(c) {
    if (!c.clientWidth || !c.clientHeight) return; // hidden (e.g. compact layout)
    const dpr = fit(c);
    const ctx = c.getContext("2d");
    const { width: w, height: h } = c;
    ctx.clearRect(0, 0, w, h);
    const n = Math.max(16, Math.floor(c.clientWidth / 9));
    const gap = 3 * dpr;
    const bw = (w - gap * (n - 1)) / n;
    const css = getComputedStyle(document.documentElement);
    const accent = css.getPropertyValue("--accent").trim() || "#c6f45d";
    const g = ctx.createLinearGradient(0, 0, 0, h);
    g.addColorStop(0, accent + "33"); g.addColorStop(0.5, accent); g.addColorStop(1, accent + "33");
    ctx.fillStyle = g;
    for (let i = 0; i < n; i++) {
      const v = levels[Math.floor((i / n) * BANDS)];
      const bh = Math.max(2 * dpr, v * h * 0.95);
      const x = i * (bw + gap);
      const y = (h - bh) / 2;
      ctx.beginPath();
      ctx.roundRect ? ctx.roundRect(x, y, bw, bh, Math.max(0, Math.min(bw, bh) / 2)) : ctx.rect(x, y, bw, bh);
      ctx.fill();
    }
  }

  function drawRadial(c) {
    fit(c);
    const ctx = c.getContext("2d");
    const { width: w, height: h } = c;
    const cx = w / 2, cy = h / 2;
    const r0 = Math.min(w, h) * 0.28;
    const maxLen = Math.min(w, h) * 0.2;
    ctx.clearRect(0, 0, w, h);

    // glowing ring that breathes with the kick drum
    const glow = ctx.createRadialGradient(cx, cy, r0 * 0.9, cx, cy, r0 * (1.45 + kick * 0.25));
    glow.addColorStop(0, "rgba(179,136,255,0.35)");
    glow.addColorStop(1, "rgba(179,136,255,0)");
    ctx.fillStyle = glow;
    ctx.beginPath();
    ctx.arc(cx, cy, r0 * 1.8, 0, Math.PI * 2);
    ctx.fill();

    const n = 96;
    ctx.lineCap = "round";
    ctx.lineWidth = Math.max(2, (Math.PI * 2 * r0) / n * 0.5);
    ctx.strokeStyle = colors(ctx, 0, 0, w, h);
    for (let i = 0; i < n; i++) {
      // mirror so the ring is symmetric
      const k = i < n / 2 ? i : n - 1 - i;
      const v = levels[Math.floor((k / (n / 2)) * (BANDS - 1))];
      const a = (i / n) * Math.PI * 2 - Math.PI / 2;
      const len = 4 + v * maxLen;
      const r = r0 + 6 + kick * 6;
      ctx.beginPath();
      ctx.moveTo(cx + Math.cos(a) * r, cy + Math.sin(a) * r);
      ctx.lineTo(cx + Math.cos(a) * (r + len), cy + Math.sin(a) * (r + len));
      ctx.stroke();
    }
  }

  let last = 0;
  function loop(now) {
    // with reduced motion, update about 8 times a second instead of 60
    if (!reduceMotion || now - last > 120) {
      last = now;
      step(now);
      for (const c of canvases) {
        if (!c.isConnected) { canvases.delete(c); continue; }
        c.dataset.mode === "radial" ? drawRadial(c) : drawBars(c);
      }
    }
    requestAnimationFrame(loop);
  }
  requestAnimationFrame(loop);

  window.Viz = {
    attach(canvas, mode = "bars") { if (canvas) { canvas.dataset.mode = mode; canvases.add(canvas); } },
    setPlaying(p) { playing = p; },
    setTrack(f) { if (f) features = { bpm: f.bpm || 120, energy: f.energy ?? 0.6 }; },
    feed(arr) { real = arr; realAt = performance.now(); },
  };
})();
