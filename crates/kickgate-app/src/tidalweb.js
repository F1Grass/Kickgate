// Runs inside Tidal's own web player (listen.tidal.com) in Kickgate's hidden
// WebView2. It only presses Tidal's own buttons, the way you would: play a song,
// pause, seek, volume. Tidal's player and the browser's licensed Widevine module
// make the sound; nothing is decrypted, copied or saved.
//
// Ideas and Tidal's internal names follow tidal-hifi (github.com/Mastermindzh/tidal-hifi).
(() => {
  if (window.KGT || window.top !== window) return;
  const send = (m) => { try { window.ipc.postMessage(JSON.stringify(m)); } catch (e) {} };
  const delay = (ms) => new Promise((r) => setTimeout(r, ms));
  // Tidal's web player moved from listen.tidal.com to tidal.com in 2026
  const onTidal = location.host === "listen.tidal.com" || location.host === "tidal.com" || location.host === "www.tidal.com";

  let store = null;
  function findStore() {
    for (const el of document.body ? document.body.querySelectorAll("*") : []) {
      const key = Object.keys(el).find((k) => k.startsWith("__reactFiber"));
      if (!key) continue;
      let f = el[key];
      while (f) {
        const s = f.memoizedProps && f.memoizedProps.store;
        if (s && s.dispatch) return s;
        f = f.return;
      }
    }
    return null;
  }
  const log = (message) => send({ type: "log", message: String(message).slice(0, 600) });
  window.addEventListener("error", (e) => log("js error: " + (e.message || e)));
  // remembers Tidal's own recent actions (names + payload keys) to see how its
  // player starts songs when something doesn't work
  const seen = [];
  function watch(s) {
    if (!s || s.__kg) return s;
    const orig = s.dispatch.bind(s);
    s.dispatch = (a) => {
      try {
        if (a && a.type && !/progress|TIME_UPDATE|SET_CURRENT_TIME/i.test(a.type)) {
          seen.push(a.type + " " + JSON.stringify(a.payload || {}).slice(0, 160));
          if (seen.length > 25) seen.shift();
        }
      } catch (e) {}
      return orig(a);
    };
    s.__kg = true;
    return s;
  }
  const getStore = () => store || (store = watch(findStore()));
  const state = () => { const s = getStore(); try { return s ? s.getState() : null; } catch (e) { return null; } };
  const dispatch = (type, payload) => { const s = getStore(); if (s) s.dispatch({ type, payload }); return !!s; };

  // Tidal switches between several <video> elements; use the one that plays
  function player() {
    const all = Array.from(document.querySelectorAll("video, audio"));
    return all.find((p) => !p.paused && p.duration > 0) || all.find((p) => p.duration > 0) || null;
  }

  const productId = () => { const st = state(); const id = st && st.playbackControls && st.playbackControls.mediaProduct && st.playbackControls.mediaProduct.productId; return id ? String(id) : ""; };

  // Tidal keeps loaded songs in its state; finds one by id (path learned once)
  const loadItem = (id) => dispatch("content/LOAD_SINGLE_MEDIA_ITEM", { id: Number(id), itemType: "track" });
  let itemPath = null;
  let noItemList = false;
  function hasItem(id) {
    const st = state();
    if (!st) return false;
    const key = String(id);
    if (itemPath) {
      let o = st;
      for (const k of itemPath) o = o && o[k];
      return !!(o && o[key]);
    }
    const look = (o, path, depth) => {
      if (!o || typeof o !== "object" || depth > 4) return null;
      if (Object.prototype.hasOwnProperty.call(o, key) && o[key] && typeof o[key] === "object") return path;
      for (const k of Object.keys(o)) {
        if (Array.isArray(o[k])) continue;
        const r = look(o[k], path.concat(k), depth + 1);
        if (r) return r;
      }
      return null;
    };
    for (const root of ["entities", "content"]) {
      const r = look(st[root], [root], 0);
      if (r) { itemPath = r; log("songs live at " + r.join(".")); return true; }
    }
    return false;
  }

  let want = "";       // the Tidal track id Kickgate asked for
  let gen = 0;         // newest play request wins
  let lastPos = 0;
  let lastDur = 0;
  let ended = false;

  let t0 = 0, tSwitched = 0, tPlaying = 0, tSound = 0;
  async function play(id, positionMs) {
    const g = ++gen;
    want = String(id);
    ended = false;
    t0 = Date.now(); tSwitched = tPlaying = tSound = 0;
    log("play " + want + " store=" + !!getStore() + " now=" + productId() + " at " + location.pathname);
    // 1) ask Tidal's player directly to play just this song (a few known shapes)
    // the string-ID shape is the one Tidal's page took on 2026-12-10
    const tries = [
      ["playQueue/ADD_NOW", { context: { type: "UNKNOWN" }, mediaItemIds: [String(id)] }],
      ["playQueue/ADD_NOW", { context: { type: "UNKNOWN" }, mediaItemIds: [Number(id)], fromIndex: 0 }],
      ["playQueue/RESET", { context: { type: "UNKNOWN" }, items: [{ id: Number(id), type: "track" }], currentIndex: 0, autoplay: true }],
    ];
    // Tidal ignores "play now" for a song it hasn't loaded yet (it then keeps the
    // current one), so: ask it to load the song, wait until it has it, then play;
    // if it still keeps the old song, ask again a little later.
    loadItem(id);
    const tLoad = Date.now();
    // (if Tidal's song list can't be found, don't wait for it again)
    for (let k = 0; k < 30 && !noItemList && !hasItem(id); k++) {
      await delay(50);
      if (g !== gen) return;
    }
    if (!itemPath) noItemList = true;
    const loadedIn = Date.now() - tLoad;
    const good = Number(localStorage.getItem("kg-play-way2") || -1);
    const order = tries.map((_, i) => i);
    if (good >= 0 && good < tries.length) { order.splice(order.indexOf(good), 1); order.unshift(good); }
    if (good === 99) order.length = 0; // only the button works
    let attempts = 0;
    for (const i of order) {
      const [t, p] = tries[i];
      for (let again = 0; again < 4 && productId() !== want; again++) {
        attempts++;
        try { dispatch(t, p); } catch (e) { log(t + " threw " + e); }
        for (let k = 0; k < 10; k++) {
          await delay(50);
          if (g !== gen) return;
          if (productId() === want) break;
        }
      }
      log(t + " -> now " + productId() + " (loaded " + hasItem(id) + " after " + loadedIn + " ms, " + attempts + " tries)");
      if (productId() === want) { localStorage.setItem("kg-play-way2", String(i)); break; }
    }
    // 2) otherwise open the song's page and press its play button
    if (productId() !== want) {
      const path = "/track/" + encodeURIComponent(want);
      history.pushState({}, "", path);
      dispatchEvent(new PopStateEvent("popstate", { state: {} }));
      const end = Date.now() + 10000;
      let pressed = false;
      while (Date.now() < end) {
        if (g !== gen) return;
        const b = document.querySelector('[data-test="tracklist-row"][data-track-id="' + CSS.escape(want) + '"] [data-test="play-button"]');
        if (b) { b.click(); pressed = true; break; }
        await delay(250);
      }
      if (!pressed) {
        const rows = Array.from(document.querySelectorAll('[data-test="tracklist-row"]')).slice(0, 3).map((r) => r.getAttribute("data-track-id"));
        const tests = Array.from(new Set(Array.from(document.querySelectorAll("[data-test]")).map((e) => e.getAttribute("data-test")))).slice(0, 60);
        log("no play button at " + location.pathname + " rows=" + JSON.stringify(rows) + " data-test=" + JSON.stringify(tests));
        log("tidal's recent actions: " + JSON.stringify(seen));
        send({ type: "error", message: "Tidal's player didn't start this song" });
        return;
      }
      log("pressed the song's play button");
      localStorage.setItem("kg-play-way2", "99");
    }
    dispatch("playbackControls/PLAY");
    if (positionMs > 0) {
      await delay(800);
      if (g === gen) dispatch("playbackControls/SEEK", positionMs / 1000);
    }
  }

  window.KGT = {
    cmd(c) {
      switch (c.type) {
        case "play": play(c.id, c.position_ms || 0); break;
        case "pause": dispatch("playbackControls/PAUSE"); break;
        case "resume": dispatch("playbackControls/PLAY"); break;
        case "seek": dispatch("playbackControls/SEEK", (c.ms || 0) / 1000); break;
        case "volume": dispatch("playbackControls/SET_VOLUME", { volume: Math.round((c.value || 0) * 100) }); break;
        case "stop": gen++; want = ""; dispatch("playbackControls/PAUSE"); break;
        case "normalize": setNormalize(!!c.on); break;
        // the next songs in Kickgate's queue: load them now so they start at once
        case "preload": (c.ids || []).slice(0, 3).forEach((x) => { if (!hasItem(x)) loadItem(x); }); break;
      }
    },
  };

  // Kickgate's "Normalize volume" setting (off by default) also switches Tidal's
  // own loudness normalization. Tidal's internal names change, so this finds the
  // setting in the page state and the matching action name in Tidal's own scripts.
  const normPaths = () => {
    const st = state();
    const out = [];
    const walk = (o, path, depth) => {
      if (!o || typeof o !== "object" || depth > 4 || out.length > 10) return;
      for (const k of Object.keys(o)) {
        if (k === "entities" || k === "content" || k === "locale") continue;
        const v = o[k];
        if (/normali|loudness/i.test(k) && (typeof v !== "object" || v === null)) out.push([path + k, v]);
        else walk(v, path + k + ".", depth + 1);
      }
    };
    walk(st, "", 0);
    return out;
  };
  const isOn = (v) => !(v === false || v === 0 || v == null || /^(none|off|disabled|false)$/i.test(String(v)));
  let normTypes = null;
  async function actionTypes() {
    if (normTypes) return normTypes;
    const found = new Set();
    for (const sc of Array.from(document.scripts)) {
      try {
        const text = sc.src ? await (await fetch(sc.src)).text() : sc.textContent;
        for (const m of text.matchAll(/["'`]([A-Za-z]+\/[A-Z_]*(?:NORMALI|LOUDNESS)[A-Z_]*)["'`]/g)) found.add(m[1]);
      } catch (e) {}
    }
    normTypes = Array.from(found);
    return normTypes;
  }
  async function setNormalize(on) {
    for (let i = 0; i < 40 && !getStore(); i++) await delay(250);
    const paths = normPaths();
    const now = paths.map(([, v]) => v);
    log("normalize want=" + on + " state=" + JSON.stringify(paths));
    if (paths.length && paths.every(([, v]) => isOn(v) === on)) return;
    const types = await actionTypes();
    log("normalize actions: " + JSON.stringify(types));
    const enumOn = now.find((v) => typeof v === "string" && isOn(v)) || "ALBUM";
    const values = on ? [true, enumOn, "TRACK"] : [false, "NONE", "OFF", "DISABLED"];
    for (const type of types.filter((t) => /SET|TOGGLE|CHANGE|UPDATE/i.test(t))) {
      for (const v of values) {
        for (const payload of [v, { value: v }, { enabled: v }, { mode: v }, { loudnessNormalizationMode: v }]) {
          dispatch(type, payload);
          await delay(50);
          const after = normPaths();
          if (after.length && after.every(([, x]) => isOn(x) === on)) {
            log("normalize set by " + type + " " + JSON.stringify(payload) + " -> " + JSON.stringify(after));
            return;
          }
        }
      }
    }
    log("normalize: could not switch Tidal's setting");
  }

  // Logged in = Tidal's app is running and shows no "Log in" button
  // (Tidal's internal session shape changes, so this looks at the page).
  function loginButton() {
    if (document.querySelector('[data-test*="login-button"], [data-test="login"], a[href*="login.tidal.com"]')) return true;
    for (const b of document.querySelectorAll("button, a")) {
      const t = (b.textContent || "").trim().toLowerCase();
      if (t === "log in" || t === "login" || t === "sign in") return true;
    }
    return false;
  }
  function loggedIn() {
    const st = state();
    if (st && st.session && (st.session.userId || st.session.isLoggedIn)) return true;
    if (document.querySelector('[data-test^="header-profile-menu-button"], [data-test^="profile-image-button"]')) return true;
    return !!st && st.playbackControls !== undefined && document.readyState === "complete" && !loginButton();
  }

  // loads the browser's Widevine module once in the background, so the first
  // song does not wait for it (it only asks whether Widevine is there)
  let drmWarm = false;
  async function warmDrm() {
    if (drmWarm || !navigator.requestMediaKeySystemAccess) return;
    drmWarm = true;
    const t = Date.now();
    try {
      const cfg = [{ initDataTypes: ["cenc"], audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }, { contentType: 'audio/mp4; codecs="flac"' }] }];
      const access = await navigator.requestMediaKeySystemAccess("com.widevine.alpha", cfg);
      await access.createMediaKeys();
      log("drm warm " + (Date.now() - t) + " ms");
    } catch (e) { log("drm warm failed: " + e); }
  }

  let reportedLogin = null;
  const started = Date.now();
  function tick() {
    if (!onTidal) return;
    const li = loggedIn();
    // "logged in" is said at once; "not logged in" only when a Log in button
    // shows, or nothing loaded after 15 s (so no login window flashes at start)
    const sure = li || loginButton() || Date.now() - started > 15000;
    if (li !== reportedLogin && sure) {
      reportedLogin = li;
      if (li) warmDrm();
      send({ type: "page", logged_in: li });
    }
    if (!want) return;
    const st = state();
    const pc = st && st.playbackControls;
    if (!pc) return;
    const id = productId();
    const p = player();
    const pos = p && isFinite(p.currentTime) ? Math.round(p.currentTime * 1000) : 0;
    const dur = Math.round(((pc.playbackContext && pc.playbackContext.actualDuration) || 0) * 1000);
    if (id === want && t0) {
      const now = Date.now();
      if (!tSwitched) tSwitched = now;
      if (!tPlaying && pc.playbackState === "PLAYING") tPlaying = now;
      if (!tSound && p && !p.paused && p.currentTime > 0.05) {
        tSound = now;
        log("timing " + want + ": switched " + (tSwitched - t0) + " ms, playing " + ((tPlaying || now) - t0) + " ms, sound " + (tSound - t0) + " ms, state=" + pc.playbackState);
      }
    }
    if (id === want) {
      lastPos = pos; lastDur = dur;
      // until sound really comes out, Kickgate shows the song as not playing yet
      const paused = pc.playbackState !== "PLAYING" || (t0 && !tSound);
      const ctx = pc.playbackContext || {};
      send({ type: "state", id: want, paused, position_ms: pos, quality: ctx.actualAudioQuality || "", bit_depth: ctx.bitDepth || 0, sample_rate: ctx.sampleRate || 0 });
    } else if (id && !ended && lastDur > 0 && lastPos + 5000 >= lastDur) {
      // Tidal moved on by itself after our song: stop it, Kickgate picks the next one
      ended = true;
      dispatch("playbackControls/PAUSE");
      send({ type: "state", id: want, paused: true, position_ms: 0, quality: "", bit_depth: 0, sample_rate: 0 });
    }
  }
  setInterval(tick, 250);

  // once: where Tidal keeps its quality settings (for Kickgate's quality picker)
  let dumped = false;
  setInterval(() => {
    if (dumped || !onTidal) return;
    const st = state();
    if (!st) return;
    dumped = true;
    const found = [];
    const walk = (o, path, depth) => {
      if (!o || typeof o !== "object" || depth > 4 || found.length > 30) return;
      for (const k of Object.keys(o)) {
        if (k === "entities" || k === "content" || k === "locale") continue;
        const v = o[k];
        if (/quality/i.test(k) && (typeof v !== "object" || v === null)) found.push(path + k + "=" + JSON.stringify(v));
        else walk(v, path + k + ".", depth + 1);
      }
    };
    walk(st, "", 0);
    const ls = Object.keys(localStorage).filter((k) => /quality|stream/i.test(k)).map((k) => k + "=" + String(localStorage.getItem(k)).slice(0, 80));
    log("quality settings: " + JSON.stringify(found) + " localStorage: " + JSON.stringify(ls));
  }, 3000);
  window.KGT.debug = () => log("debug now=" + productId() + " recent=" + JSON.stringify(seen));
  send({ type: "loaded", host: location.host });
})();
