// Copies console warnings/errors and blocked requests to the terminal (debugging).
(() => {
  const core = window.__TAURI__ && window.__TAURI__.core;
  if (!core) return;
  const send = (level, args) => {
    const message = args.map((a) => (a instanceof Error ? a.stack || a.message : typeof a === "string" ? a : JSON.stringify(a))).join(" ");
    core.invoke("ui_log", { level, message }).catch(() => {});
  };
  for (const level of ["info", "warn", "error"]) {
    const orig = console[level].bind(console);
    console[level] = (...args) => { orig(...args); send(level, args); };
  }
  window.addEventListener("error", (e) => send("error", [e.message, e.filename + ":" + e.lineno]));
  window.addEventListener("unhandledrejection", (e) => send("error", ["unhandled:", String(e.reason)]));
  document.addEventListener("securitypolicyviolation", (e) => send("csp", [e.violatedDirective, e.blockedURI]));
  send("info", ["page origin " + location.origin + ", secure " + window.isSecureContext]);
})();

// Spotify's official web player (Web Playback SDK), running inside the Kickgate window.
// Spotify refuses librespot's audio keys for many newer accounts, so this is how
// Kickgate plays music for them. It needs Widevine, which Windows' WebView2 has.
const WebPlayer = (() => {
  let player = null;
  let deviceId = null;
  let token = null;
  let tokenUntil = 0;

  let pending = null; // one token request at a time
  async function getToken() {
    if (token && Date.now() < tokenUntil - 60000) return token;
    if (!pending) {
      pending = window.__TAURI__.core.invoke("web_token").then((t) => {
        console.info("[Kickgate] web player token from", t.source);
        token = t.access_token;
        tokenUntil = Date.now() + t.expires_in_secs * 1000;
        return token;
      }).finally(() => { pending = null; });
    }
    return pending;
  }

  function loadSdk() {
    return new Promise((resolve, reject) => {
      if (window.Spotify) return resolve();
      window.onSpotifyWebPlaybackSDKReady = resolve;
      const s = document.createElement("script");
      s.src = "https://sdk.scdn.co/spotify-player.js";
      s.onerror = () => reject(new Error("Could not load Spotify's web player"));
      document.head.appendChild(s);
    });
  }

  // handlers: { state(sdkState), error(message) }
  async function start(handlers) {
    if (player && deviceId) return deviceId;
    if (player) { player.disconnect(); player = null; }
    token = null; // a new login may have changed the token
    await getToken(); // fails fast with a clear message if the login has no web permission
    if (!navigator.requestMediaKeySystemAccess) throw new Error("This window has no DRM support (EME)");
    try {
      await navigator.requestMediaKeySystemAccess("com.widevine.alpha", [{
        audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }],
      }]);
    } catch (_) {
      throw new Error("Widevine (Spotify's protection module) is not available in this window");
    }
    console.info("[Kickgate] Widevine OK, loading Spotify SDK");
    await loadSdk();
    console.info("[Kickgate] SDK loaded, connecting");
    player = new Spotify.Player({
      name: "Kickgate",
      volume: 1.0,
      getOAuthToken: (cb) => {
        console.info("[Kickgate] SDK asked for a token");
        getToken().then(cb).catch((e) => handlers.error("token: " + e));
      },
    });
    for (const kind of ["initialization_error", "authentication_error", "account_error", "playback_error"]) {
      player.addListener(kind, ({ message }) => {
        // harmless: a pause/seek arrived while Spotify had no song loaded (e.g. between songs)
        if (/no list was loaded/i.test(message)) { console.info("[Kickgate] ignored:", message); return; }
        console.error("[Kickgate]", kind, message);
        handlers.error(`${kind.replace("_", " ")}: ${message}`);
      });
    }
    player.addListener("player_state_changed", (s) => s && handlers.state(s));
    const ready = new Promise((resolve, reject) => {
      player.addListener("ready", ({ device_id }) => { deviceId = device_id; transferred = false; console.info("[Kickgate] web player ready"); resolve(device_id); });
      player.addListener("not_ready", ({ device_id }) => { console.warn("[Kickgate] not_ready", device_id); deviceId = null; });
      player.addListener("autoplay_failed", () => console.warn("[Kickgate] autoplay_failed"));
      setTimeout(() => reject(new Error("Spotify's web player did not start within 20 seconds")), 20000);
    });
    const connected = await player.connect();
    console.info("[Kickgate] connect() returned", connected);
    if (!connected) throw new Error("Spotify's web player could not connect");
    return ready;
  }

  // Spotify's "slow down" answer (429) counts for the whole app: after one, reading
  // calls wait as long as Spotify asked instead of asking again and again
  // (each extra ask makes the wait longer). Rust is told too (src-tauri/src/sp_limit.rs).
  let pausedUntil = 0;
  const limitLeft = () => Math.max(0, Math.ceil((pausedUntil - Date.now()) / 1000));
  function noteLimit(secs, tellRust = true) {
    const s = Math.min(600, Math.max(1, Math.round(secs) || 30));
    pausedUntil = Math.max(pausedUntil, Date.now() + s * 1000);
    if (tellRust && window.__TAURI__) window.__TAURI__.core.invoke("spotify_limit_hit", { secs: s }).catch(() => {});
    return s;
  }
  async function failed(res) {
    const err = new Error(`Spotify said ${res.status}: ${(await res.text()).slice(0, 200)}`);
    err.status = res.status;
    if (res.status === 429) err.retryAfter = noteLimit(parseInt(res.headers.get("Retry-After"), 10) || 30);
    return err;
  }
  function limited() {
    const err = new Error("Spotify asked Kickgate to slow down for a moment");
    err.status = 429;
    err.retryAfter = limitLeft();
    return err;
  }

  async function api(method, path, body) {
    const res = await fetch("https://api.spotify.com/v1" + path, {
      method,
      headers: { Authorization: "Bearer " + (await getToken()), "Content-Type": "application/json" },
      body: body ? JSON.stringify(body) : undefined,
    });
    if (!res.ok) throw await failed(res);
    const text = await res.text();
    try { return text ? JSON.parse(text) : null; } catch { return null; }
  }

  // GET from the Spotify Web API with the user's token, returns JSON.
  async function get(path) {
    if (limitLeft()) throw limited();
    const url = path.startsWith("https://") ? path : "https://api.spotify.com/v1" + path;
    const res = await fetch(url, { headers: { Authorization: "Bearer " + (await getToken()) } });
    if (!res.ok) throw await failed(res);
    return res.json();
  }

  const wait = (ms) => new Promise((r) => setTimeout(r, ms));

  // Right after "ready", Spotify's servers may not know the new player yet ("Device not found").
  // Make it the active device first, then retry a few times.
  let transferred = false;
  // uri = one song, or { context: "spotify:playlist:…", offset: n } to let Spotify play a whole playlist.
  async function play(uri, positionMs = 0) {
    const body = typeof uri === "string"
      ? { uris: [uri], position_ms: positionMs }
      : { context_uri: uri.context, offset: typeof uri.offset === "string" ? { uri: uri.offset } : { position: uri.offset || 0 }, position_ms: positionMs };
    for (let attempt = 0; attempt < 6; attempt++) {
      try {
        if (!transferred) {
          await api("PUT", "/me/player", { device_ids: [deviceId], play: false });
          transferred = true;
        }
        return await api("PUT", `/me/player/play?device_id=${encodeURIComponent(deviceId)}`, body);
      } catch (e) {
        if (e.status !== 404 || attempt === 5) throw e;
        console.warn("[Kickgate] device not known yet, retrying", attempt + 1);
        transferred = false;
        await wait(1000 * (attempt + 1));
      }
    }
  }

  return {
    start,
    get ready() { return !!deviceId; },
    // Autoplay rules: call from a click so the browser allows sound.
    unlock() { if (player && player.activateElement) player.activateElement(); },
    play,
    // POST/PUT/DELETE to the Spotify Web API (playlists, Liked Songs…), returns JSON or null.
    send: api,
    nextTrack: () => player.nextTrack(),
    previousTrack: () => player.previousTrack(),
    resetToken() { token = null; },
    get,
    limitLeft, // seconds Spotify still wants us to wait (0 = go ahead)
    noteLimit,
    pause: () => player.pause(),
    resume: () => player.resume(),
    seek: (ms) => player.seek(ms),
    volume: (v) => player.setVolume(v),
  };
})();
