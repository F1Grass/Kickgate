// Spotify's official web player (Web Playback SDK), running inside the Kickgate window.
// Spotify refuses librespot's audio keys for many newer accounts, so this is how
// Kickgate plays music for them. It needs Widevine, which Windows' WebView2 has.
const WebPlayer = (() => {
  let player = null;
  let deviceId = null;
  let token = null;
  let tokenUntil = 0;

  async function getToken() {
    if (token && Date.now() < tokenUntil - 60000) return token;
    const t = await window.__TAURI__.core.invoke("web_token");
    console.info("[Kickgate] web player token from", t.source);
    token = t.access_token;
    tokenUntil = Date.now() + t.expires_in_secs * 1000;
    return token;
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
    if (player) return deviceId;
    if (!navigator.requestMediaKeySystemAccess) throw new Error("This window has no DRM support (EME)");
    try {
      await navigator.requestMediaKeySystemAccess("com.widevine.alpha", [{
        audioCapabilities: [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }],
      }]);
    } catch (_) {
      throw new Error("Widevine (Spotify's protection module) is not available in this window");
    }
    await loadSdk();
    player = new Spotify.Player({
      name: "Kickgate",
      volume: 0.7,
      getOAuthToken: (cb) => getToken().then(cb).catch((e) => handlers.error(String(e))),
    });
    for (const kind of ["initialization_error", "authentication_error", "account_error", "playback_error"]) {
      player.addListener(kind, ({ message }) => handlers.error(`${kind.replace("_", " ")}: ${message}`));
    }
    player.addListener("player_state_changed", (s) => s && handlers.state(s));
    const ready = new Promise((resolve, reject) => {
      player.addListener("ready", ({ device_id }) => { deviceId = device_id; resolve(device_id); });
      player.addListener("not_ready", () => { deviceId = null; });
      setTimeout(() => reject(new Error("Spotify's web player did not start within 20 seconds")), 20000);
    });
    if (!(await player.connect())) throw new Error("Spotify's web player could not connect");
    return ready;
  }

  async function api(method, path, body) {
    const res = await fetch("https://api.spotify.com/v1" + path, {
      method,
      headers: { Authorization: "Bearer " + (await getToken()), "Content-Type": "application/json" },
      body: body ? JSON.stringify(body) : undefined,
    });
    if (!res.ok) throw new Error(`Spotify said ${res.status}: ${(await res.text()).slice(0, 200)}`);
  }

  return {
    start,
    get ready() { return !!deviceId; },
    // Autoplay rules: call from a click so the browser allows sound.
    unlock() { if (player && player.activateElement) player.activateElement(); },
    play: (uri, positionMs = 0) =>
      api("PUT", `/me/player/play?device_id=${encodeURIComponent(deviceId)}`, { uris: [uri], position_ms: positionMs }),
    pause: () => player.pause(),
    resume: () => player.resume(),
    seek: (ms) => player.seek(ms),
    volume: (v) => player.setVolume(v),
  };
})();
