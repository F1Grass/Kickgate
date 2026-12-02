// Kickgate interface. All music comes from your Spotify account (see webplayer.js).
// Inside the app, Rust functions are called through Tauri; opened in a normal
// browser (for quick UI work), the pages show what they look like without Spotify.

const tauri = window.__TAURI__ ? window.__TAURI__.core : null;
const tauriEvents = window.__TAURI__ ? window.__TAURI__.event : null;

// Real Spotify playback (librespot, in src-tauri/src/player.rs). Only available inside the app.
const real = { account: null, loggingIn: false, web: "off", lastPos: 0, blocked: new Set(), results: { q: "", tracks: [], loading: false, error: "" }, playlists: null, liked: null, libraryError: "", needsReconnect: false, displayName: "", blocklist: [], lbToken: false };
// Real Spotify search works once the web player is connected.
const realSearch = () => !!tauri && !!real.account && real.web === "ready";

// Which player makes the sound: Spotify's web player inside this window when it is ready,
// otherwise librespot (Spotify refuses librespot for many newer accounts).
const engine = {
  play(uri, positionMs = 0) {
    if (WebPlayer.ready) return WebPlayer.play(uri, positionMs).catch((e) => toast(String(e)));
    return call("play_track", { input: uri, positionMs }).catch(() => {});
  },
  pause() { return WebPlayer.ready ? WebPlayer.pause() : call("pause").catch(() => {}); },
  resume() { return WebPlayer.ready ? WebPlayer.resume() : call("resume").catch(() => {}); },
  seek(ms) { return WebPlayer.ready ? WebPlayer.seek(ms) : call("seek", { positionMs: ms }).catch(() => {}); },
  volume(v) { return WebPlayer.ready ? WebPlayer.volume(v) : call("set_volume", { volume: v }).catch(() => {}); },
};
async function call(cmd, args) {
  try { return await tauri.invoke(cmd, args); }
  catch (err) { toast(String(err)); throw err; }
}

const state = {
  current: null,
  playing: false,
  position: 0, // ms
  volume: 100,
  queue: [],
  history: [],
  shuffle: false,
  repeat: false,
  djMode: false, // Auto DJ: every playlist plays in DJ order (tempo, key, energy)
  hideAi: true,
  strict: false,
  liked: new Set(),
  allowlist: new Set(),
  mix: null,
  mixSource: "",
  clientId: "",
  blur: true,
  coverTint: false, // a light wash of the cover's colours behind the page (off by default)
  viz: true,
  homeFilter: "all",
  search: "",
  normalize: false, // "Normalize volume", off by default
  radio: null, // { seed, loading } while playing "songs like this one"
  playerPos: "side", // "side" panel or "bottom" bar
  queueView: "open", // queue in the side panel: "open", "big" (fills the panel) or "closed"
  queuePop: false, // queue pop-up above the bottom bar
};

// Settings you choose are remembered on this computer.
const SETTINGS_KEY = "kickgate-settings";
// DJ Mix is paused for now (Nikolay, 2026-11-28): Spotify forbids apps to mix
// its songs, so the page shows "Coming soon" until mixing your own files is built.
const DJ_SOON = true;
const SAVED = ["volume", "shuffle", "repeat", "djMode", "hideAi", "strict", "coverTint", "viz", "normalize", "playerPos", "queueView"];
try { Object.assign(state, Object.fromEntries(Object.entries(JSON.parse(Store.get(SETTINGS_KEY) || "{}")).filter(([k]) => SAVED.includes(k)))); } catch (_) { /* first start */ }
if (DJ_SOON) state.djMode = false;
// What was playing (song, place in it, what comes next and where it came from)
// is remembered, so Kickgate opens ready to carry on where you stopped.
const SESSION_KEY = "kickgate-session";
const slimSong = (t) => t && ({ id: t.id, uri: t.uri, name: t.name, artists: t.artists, album: t.album, duration_ms: t.duration_ms, coverUrl: t.coverUrl, features: t.features || null, ai: null });
function saveSession() {
  if (!state.current || !state.current.uri) return;
  const data = {
    current: slimSong(state.current), position: state.position, queue: state.queue.slice(0, 100).map(slimSong),
    context: state.context, from: state.from || "",
    radio: state.radio ? { label: state.radio.label || "", source: state.radio.source || "", seed: slimSong(state.radio.seed) } : null,
  };
  try { Store.set(SESSION_KEY, JSON.stringify(data)); } catch (_) { /* storage off */ }
}
function restoreSession() {
  try {
    const d = JSON.parse(Store.get(SESSION_KEY) || "null");
    if (!d || !d.current || !d.current.uri) return;
    state.current = d.current;
    state.position = Math.min(d.position || 0, Math.max(0, (d.current.duration_ms || 0) - 2000));
    state.queue = d.queue || [];
    state.context = d.context || null;
    state.from = d.from || "";
    state.radio = d.radio && d.radio.seed ? { ...d.radio, loading: false } : null;
    state.playing = false;
    real.resume = true; // first Play starts the song at the saved place
  } catch (_) { /* nothing saved */ }
}

function saveSettings() {
  try { Store.set(SETTINGS_KEY, JSON.stringify(Object.fromEntries(SAVED.map((k) => [k, state[k]])))); } catch (_) { /* storage off */ }
}

restoreSession();

// ---------- helpers ----------
const $ = (sel) => document.querySelector(sel);
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const fmt = (ms) => { const s = Math.floor(ms / 1000); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
const artistNames = (t) => t.artists.map((a) => a.name).join(", ");
const keyName = (k) => (k ? `${k.number}${k.major ? "B" : "A"}` : "–");
// Camelot wheel distance; an unknown key counts as an average match
const keyDistance = (a, b) => { if (!a || !b) return 3; const d = ((a.number - b.number) % 12 + 12) % 12; const r = Math.min(d, 12 - d); return a.major === b.major ? r : r === 0 ? 1 : r + 2; };
const playlistById = (id) => (id === "sp-liked" ? real.liked : (real.playlists || []).find((p) => p.id === id) || (real.extra || []).find((p) => p.id === id) || ((real.home && real.home.mixes) || []).find((p) => p.id === id));
// Your Spotify playlists, once they are loaded.
const usingReal = () => realSearch() && !!real.playlists;
const allPlaylists = () => (usingReal() ? real.playlists : []);

function hash(str) { let h = 2166136261; for (const c of str) { h ^= c.charCodeAt(0); h = Math.imul(h, 16777619); } return h >>> 0; }
function hue(str) { return hash(str) % 360; }
function rng(seed) { let a = hash(seed); return () => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }

// ---------- icons (hand-drawn 24px line set) ----------
const ICONS = {
  home: '<path d="M3.5 10.5 12 4l8.5 6.5V19a1 1 0 0 1-1 1H15v-5.5H9V20H4.5a1 1 0 0 1-1-1z"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m20 20-4.2-4.2"/>',
  library: '<path d="M5 4v16M10 4v16M14.5 4.5l5 15"/>',
  disc: '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="2.5"/><path d="M12 3.5a8.5 8.5 0 0 1 8.5 8.5"/>',
  sliders: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>',
  play: '<path class="f" d="M7.5 5.2v13.6a.8.8 0 0 0 1.2.7l11-6.8a.8.8 0 0 0 0-1.4l-11-6.8a.8.8 0 0 0-1.2.7z"/>',
  pause: '<rect class="f" x="6" y="5" width="4" height="14" rx="1"/><rect class="f" x="14" y="5" width="4" height="14" rx="1"/>',
  next: '<path class="f" d="M5.5 6.1v11.8a.7.7 0 0 0 1.1.6l8.6-5.9a.7.7 0 0 0 0-1.2L6.6 5.5a.7.7 0 0 0-1.1.6z"/><path d="M18.5 5.5v13"/>',
  prev: '<path class="f" d="M18.5 6.1v11.8a.7.7 0 0 1-1.1.6l-8.6-5.9a.7.7 0 0 1 0-1.2l8.6-5.9a.7.7 0 0 1 1.1.6z"/><path d="M5.5 5.5v13"/>',
  shuffle: '<path d="M16 4h4v4M4 19 20 4M20 16v4h-4M14.5 14.5 20 20M4 5l5 5"/>',
  repeat: '<path d="M17 3l3 3-3 3"/><path d="M4 11V9a3 3 0 0 1 3-3h13M7 21l-3-3 3-3"/><path d="M20 13v2a3 3 0 0 1-3 3H4"/>',
  heart: '<path d="M12 19.5s-7.5-4.6-7.5-10A4.2 4.2 0 0 1 12 7a4.2 4.2 0 0 1 7.5 2.5c0 5.4-7.5 10-7.5 10z"/>',
  heartFill: '<path class="f" d="M12 19.5s-7.5-4.6-7.5-10A4.2 4.2 0 0 1 12 7a4.2 4.2 0 0 1 7.5 2.5c0 5.4-7.5 10-7.5 10z"/>',
  shield: '<path d="M12 3.5 5 6v5.5c0 4.4 3 7.6 7 9 4-1.4 7-4.6 7-9V6z"/><path d="m9.2 12 2 2 3.8-4"/>',
  volume: '<path d="M4 9.5v5h3.5L12 18V6L7.5 9.5z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/>',
  blend: '<path d="M3 12c2.5 0 3-5 6-5s3.5 10 6 10 3.5-5 6-5"/>',
  user: '<circle cx="12" cy="8.5" r="3.5"/><path d="M5 20a7 7 0 0 1 14 0"/>',
  palette: '<path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.2 0 1.8-.8 1.8-1.7 0-1.3-1-1.6-1-2.6 0-1 .8-1.7 1.8-1.7h2.2a3.7 3.7 0 0 0 3.7-3.7c0-4-3.8-7.3-8.5-7.3z"/><circle cx="7.8" cy="11" r="1"/><circle cx="10.5" cy="7.5" r="1"/><circle cx="15" cy="8" r="1"/>',
  speaker: '<rect x="6" y="3.5" width="12" height="17" rx="2"/><circle cx="12" cy="14" r="3"/><path d="M12 7.5h.01"/>',
  check: '<path d="m5 12.5 4.5 4.5L19 7.5"/>',
  x: '<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>',
  chevron: '<path d="M7 10l5 5 5-5"/>',
  queue: '<path d="M4 6.5h12M4 11.5h12M4 16.5h7"/><path d="M17 13.5v6l4-3z"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  minus: '<path d="M5 12h14"/>',
  ban: '<circle cx="12" cy="12" r="8"/><path d="M6.4 6.4l11.2 11.2"/>',
  pencil: '<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="m13.5 6.5 4 4"/>',
  expand: '<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>',
  dock: '<path d="M6 9l6 6 6-6"/>',
  undock: '<path d="M6 15l6-6 6 6"/>',
  panel: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M15 4v16"/>',
  shrink: '<path d="M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5"/>',
  copy: '<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15V5a1 1 0 0 1 1-1h10"/>',
  more: '<circle class="f" cx="5.5" cy="12" r="1.6"/><circle class="f" cx="12" cy="12" r="1.6"/><circle class="f" cx="18.5" cy="12" r="1.6"/>',
  flag: '<path d="M5.5 21V4.5M5.5 4.5h11l-2 4 2 4h-11"/>',
  eyeOff: '<path d="M3.5 12s3-6 8.5-6c1.6 0 3 .5 4.2 1.2M20.5 12s-3 6-8.5 6c-1.6 0-3-.5-4.2-1.2"/><path d="M4.5 19.5l15-15"/><path d="M9.9 14.1a3 3 0 0 1 4.2-4.2"/>',
  chart: '<path d="M4 20V10M10 20V4M16 20v-7M21 20H3"/>',
  external: '<path d="M14 4h6v6M20 4l-8.5 8.5M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>',
};
function icon(name, extra = "") {
  const body = ICONS[name] || "";
  const filled = body.includes('class="f"');
  return `<svg class="i ${extra}" viewBox="0 0 24 24" aria-hidden="true">${filled ? body.replace(/class="f"/g, 'fill="currentColor" stroke="none"') : body}</svg>`;
}

// ---------- generated cover art ----------
// Until real album art loads from Spotify, every song/playlist gets its own
// abstract artwork generated from its ID, so the same item always looks the same.
function art(seed) {
  const r = rng(seed);
  const h = hue(seed);
  const bg = `hsl(${h} 38% ${14 + r() * 8}%)`;
  const a = `hsl(${(h + 25) % 360} 72% ${55 + r() * 10}%)`;
  const b = `hsl(${(h + 320) % 360} 60% ${42 + r() * 10}%)`;
  const c = `hsl(${(h + 40) % 360} 80% 88%)`;
  const kind = hash(seed + "k") % 6;
  let s = `<rect width="100" height="100" fill="${bg}"/>`;
  if (kind === 0) { // concentric rings
    const cx = 25 + r() * 50, cy = 25 + r() * 50;
    for (let i = 6; i > 0; i--) s += `<circle cx="${cx}" cy="${cy}" r="${i * 13}" fill="${i % 2 ? a : bg}" opacity="${0.35 + i * 0.08}"/>`;
  } else if (kind === 1) { // diagonal stripes
    s += `<g transform="rotate(${-30 - r() * 30} 50 50)">`;
    for (let i = -60; i < 160; i += 14) s += `<rect x="${i}" y="-50" width="${5 + r() * 5}" height="200" fill="${i % 28 ? a : b}"/>`;
    s += `</g>`;
  } else if (kind === 2) { // sun over horizon
    const y = 55 + r() * 15;
    s += `<circle cx="${35 + r() * 30}" cy="${y}" r="${22 + r() * 8}" fill="${a}"/><rect y="${y}" width="100" height="${100 - y}" fill="${b}"/>`;
    for (let i = 0; i < 4; i++) s += `<rect y="${y + 6 + i * 8}" width="100" height="${1.5 + i}" fill="${bg}" opacity=".6"/>`;
  } else if (kind === 3) { // dot grid
    for (let x = 0; x < 6; x++) for (let y = 0; y < 6; y++) {
      const v = r();
      s += `<circle cx="${10 + x * 16}" cy="${10 + y * 16}" r="${2 + v * 6}" fill="${v > 0.7 ? c : v > 0.35 ? a : b}"/>`;
    }
  } else if (kind === 4) { // waves
    for (let i = 0; i < 7; i++) {
      const y = 15 + i * 12, amp = 6 + r() * 8;
      s += `<path d="M-5 ${y} Q20 ${y - amp} 45 ${y} T95 ${y} T145 ${y}" stroke="${i % 2 ? a : c}" stroke-width="${3 + r() * 3}" fill="none" opacity=".9"/>`;
    }
  } else { // blocks
    const x = 30 + r() * 40, y = 30 + r() * 40;
    s += `<rect width="${x}" height="${y}" fill="${a}"/><rect x="${x + 3}" y="${y + 3}" width="${97 - x}" height="${97 - y}" fill="${b}"/><circle cx="${x + (100 - x) / 2}" cy="${y / 2}" r="${Math.min(100 - x, y) / 3}" fill="${c}"/>`;
  }
  return `<svg viewBox="0 0 100 100" preserveAspectRatio="xMidYMid slice" aria-hidden="true">${s}</svg>`;
}
const cover = (seed) => `<div class="cover">${art(seed)}</div>`;
// Real Spotify songs have real artwork; example songs get generated art.
const mixCover = (m) => {
  const covers = [...new Set(m.tracks.map((t) => t.coverUrl).filter(Boolean))].slice(0, 4);
  return covers.length >= 4 ? `<div class="cover mosaic">${covers.map((u) => `<img src="${esc(u)}" alt="" loading="lazy">`).join("")}</div>` : cover(m.id);
};
const coverFor = (t) => t.isMix ? mixCover(t) : (t.coverUrl ? `<div class="cover"><img src="${esc(t.coverUrl)}" alt="" loading="lazy" decoding="async" style="width:100%;height:100%;object-fit:cover;display:block"></div>` : cover(t.id));

// ---------- AI filter ----------
// Every decision is made in Rust (src-tauri/src/filters.rs and
// kickgate-core/src/ai_filter.rs). Rust sends a snapshot: a label for each
// artist it has an opinion about ("blocked" = confirmed AI, "suspicious" =
// maybe AI, "hidden" = you hid it) and the songs you hid. The page only looks
// things up in it.
real.marks = {};
real.hiddenTracks = new Set();
real.snap = null;
function artistMark(t) {
  let worst = null;
  for (const a of t.artists || []) {
    const m = real.marks[a.id];
    if (!m) continue;
    if (m.status === "hidden" || m.status === "blocked") return m;
    worst = worst || m;
  }
  return worst;
}
function aiStatus(t) {
  if (!real.snap) return t.ai; // UI tests in a plain browser
  const m = artistMark(t);
  return m && m.status !== "hidden" ? m.status : null;
}
const aiWhy = (t) => { const m = artistMark(t); return m ? m.why : ""; };
function hiddenByYou(t) {
  if (real.hiddenTracks.has(t.id)) return true;
  const m = artistMark(t);
  return !!m && m.status === "hidden";
}
function isHidden(t) {
  if (hiddenByYou(t)) return true;
  if (!state.hideAi) return false;
  const s = aiStatus(t);
  return s === "blocked" || (s === "suspicious" && state.strict);
}
// A new snapshot from Rust: relabel everything, and move on if the song that
// is playing just got hidden.
function applyFilter(snap) {
  if (!snap) return;
  const first = !real.snap;
  real.snap = snap;
  real.marks = snap.artists || {};
  real.hiddenTracks = new Set(snap.tracks || []);
  real.blocklist = snap.confirmed || [];
  real.blocked = new Set(real.blocklist.map((b) => b.id));
  state.allowlist = new Set((snap.allowlist || []).map((a) => a.id));
  // the switches are saved with the other settings; Rust follows them
  if (first && tauri && (snap.enabled !== state.hideAi || snap.strict !== state.strict)) pushFilterSettings();
  state.queue = state.queue.filter((q) => !isHidden(q));
  if (state.current && isHidden(state.current) && state.playing) {
    toast(`Skipped “${state.current.name}”: ${hiddenByYou(state.current) ? "hidden by you" : "AI song"}`);
    if (state.context) WebPlayer.nextTrack(); else next();
  }
  renderStage();
  render();
}
function pushFilterSettings() {
  if (tauri) tauri.invoke("filter_settings", { enabled: state.hideAi, strict: state.strict }).then(applyFilter).catch((e) => console.warn("[Kickgate] filter:", e));
}
function filterSet(list, id, name, extra, on) {
  if (!tauri) return Promise.resolve();
  return tauri.invoke("filter_set", { list, id, name: name || "", extra: extra || "", on }).then(applyFilter).catch((e) => toast(String(e)));
}
// Automatic check: Rust looks at the artist of the song that is playing (how
// many releases, how fast, known outside streaming?). It checks each artist
// once a month, at most one every 20 seconds, so Spotify's limit is safe.
function aiCheck(t) {
  const a = t && t.uri && t.artists && t.artists[0];
  if (!a || !a.id || !tauri || !real.snap) return;
  tauri.invoke("ai_check_artist", { id: a.id, name: a.name }).then((snap) => { if (snap) applyFilter(snap); }).catch((e) => console.warn("[Kickgate] ai check:", e));
}

// ---- listening stats (counted in Rust: kickgate-core/src/stats.rs) ----
real.stats = {};
real.spotifyTop = {};
const spotifyRange = (r) => (r === "28" ? "short_term" : r === "182" ? "medium_term" : "long_term");
async function loadStats() {
  const range = state.statsRange || "28";
  if (!tauri || loadStats.busy === range) return;
  loadStats.busy = range;
  try {
    real.stats[range] = await tauri.invoke("stats", { days: range === "all" ? null : +range, utcOffsetMin: -new Date().getTimezoneOffset() });
  } catch (e) { console.warn("[Kickgate] stats:", e); real.stats[range] = null; }
  loadStats.busy = null;
  if (route().name === "stats") render();
  const sr = spotifyRange(range);
  if (realSearch() && !real.spotifyTop[sr]) {
    try { real.spotifyTop[sr] = await tauri.invoke("stats_spotify", { range: sr }); if (route().name === "stats") render(); }
    catch (e) { console.warn("[Kickgate] spotify top:", e); }
  }
}

// ---- song menu: hide forever, report as AI ----
function songById(id) {
  return (state.current && state.current.id === id ? state.current : null) || findTrack(id) || state.queue.find((q) => q.id === id) || null;
}
function artistNameById(id) {
  const snap = real.snap || {};
  const lists = [snap.confirmed, snap.suspects, snap.auto, snap.reported, snap.hidden_artists].map((l) => l || []);
  const hit = lists.flat().find((x) => x.id === id) || (real.menuSong && real.menuSong.artists.find((a) => a.id === id));
  return hit ? hit.name : "";
}
function openSongMenu(id) {
  const t = songById(id);
  if (!t) return;
  real.menuSong = t;
  const artists = (t.artists || []).filter((a) => a.id);
  const marked = artists.filter((a) => real.marks[a.id] && real.marks[a.id].status !== "hidden");
  openModal(`
    <h2>${esc(t.name)}</h2>
    <p class="faint" style="margin:-6px 0 14px;font-size:13px">${esc(artistNames(t))}</p>
    <div class="menu-list">
      <button class="menu-item" data-action="hide-song" data-id="${esc(t.id)}">${icon("eyeOff")}<span><b>Hide this song forever</b><small>It never plays again: not in playlists, radio or mixes</small></span></button>
      ${artists.map((a) => `<button class="menu-item" data-action="hide-artist" data-id="${esc(a.id)}">${icon("ban")}<span><b>Hide ${esc(a.name)} forever</b><small>None of their songs play again. Undo in Settings → AI filter</small></span></button>`).join("")}
      ${artists.filter((a) => !marked.includes(a)).map((a) => `<button class="menu-item" data-action="report-start" data-id="${esc(a.id)}">${icon("flag")}<span><b>Report ${esc(a.name)} as AI</b><small>Hidden for you right away, and you can share it with every Kickgate user</small></span></button>`).join("")}
      ${marked.map((a) => `<button class="menu-item" data-action="allow" data-id="${esc(a.id)}">${icon("check")}<span><b>${esc(a.name)} is a real artist</b><small>${esc(real.marks[a.id].why)}. Show their songs anyway</small></span></button>`).join("")}
    </div>
    <div class="modal-actions"><span class="spacer"></span><button class="btn" data-action="close-modal">Close</button></div>`);
}
function openReport(artistId) {
  const t = real.menuSong;
  const a = t && t.artists.find((x) => x.id === artistId);
  if (!a) return;
  openModal(`
    <h2>Report ${esc(a.name)} as AI</h2>
    <p class="faint" style="margin:-6px 0 12px;font-size:13px">Their songs are hidden for you right away. To add them to the shared list for everyone, Kickgate opens a ready-filled report on GitHub (free account needed). Please add a link that shows the music is AI: a bio that says so, an article, a label statement.</p>
    <label class="field"><span>Why do you think it's AI? (optional)</span><textarea id="report-why" maxlength="600" rows="3" placeholder="e.g. Their Spotify bio says the vocals are made with Suno: https://..."></textarea></label>
    <label class="check"><input type="checkbox" id="report-share" checked> Share it with everyone (opens GitHub in your browser)</label>
    <div class="modal-actions"><span class="spacer"></span><button class="btn" data-action="close-modal">Cancel</button><button class="btn primary" data-action="report-send" data-id="${esc(a.id)}">${icon("flag")}Report</button></div>`);
}
function sendReport(artistId) {
  const t = real.menuSong;
  if (!t || !tauri) { closeModal(); return; }
  const reason = ($("#report-why") && $("#report-why").value.trim()) || "";
  const share = !!($("#report-share") && $("#report-share").checked);
  const name = (t.artists.find((x) => x.id === artistId) || {}).name || "";
  closeModal();
  tauri.invoke("filter_report", { song: slimForRust(t), artistId, reason, openIssue: share })
    .then((snap) => { applyFilter(snap); toast(share ? `${name} is hidden. Finish the report in your browser` : `${name} is hidden as AI`); })
    .catch((e) => toast(String(e)));
}
const visible = (list) => list.filter((t) => !isHidden(t));

function toast(msg) {
  const el = $("#toast");
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => (el.hidden = true), 2400);
}

// ---------- shared pieces ----------
function sectionHead(title, right = "") {
  return `<div class="section-head"><h2>${title}</h2>${right}</div>`;
}

function playlistCard(p) {
  const n = p.real && !p.loaded ? p.total : visible(p.tracks).length;
  return `
    <div class="card" data-action="open-playlist" data-id="${p.id}">
      <div class="art">${coverFor(p)}
        <div class="actions">
          ${p.real || DJ_SOON ? "" : `<button class="dj" data-action="dj-play" data-id="${p.id}" title="Play as DJ mix" aria-label="Play ${esc(p.name)} as DJ mix">${icon("blend")}</button>`}
          <button class="round-play" data-action="play-list" data-id="${p.id}" title="Play" aria-label="Play ${esc(p.name)}">${icon("play")}</button>
        </div>
      </div>
      <div class="name">${esc(p.name)}</div>
      <div class="sub">${esc(p.owner)} · ${n} songs</div>
    </div>`;
}

function quickTile(t) {
  const playing = state.current && state.current.id === t.id;
  return `
    <div class="tile ${playing ? "playing" : ""}" data-action="play-track" data-id="${t.id}">
      ${coverFor(t)}
      <div class="t"><div class="name">${esc(t.name)}</div><div class="sub">${esc(artistNames(t))}</div></div>
      <button class="round-play play" aria-label="Play">${icon(playing && state.playing ? "pause" : "play")}</button>
    </div>`;
}

function trackTable(list, contextId = "") {
  if (!list.length) return `<p class="empty">No songs here yet.${canEdit(playlistById(contextId)) ? " Search for a song and press + to add it." : ""}</p>`;
  const editable = canEdit(playlistById(contextId));
  // Spotify no longer gives tempo/key, so only show those columns once Kickgate knows them
  const feat = list.some((t) => t.features);
  return `
    <table class="tracks">
      <thead><tr>
        <th class="idx">#</th><th>Title</th><th class="col-album">Album</th>
        ${feat ? `<th class="col-num">BPM</th><th class="col-num col-hide-sm">Key</th>` : ""}<th></th><th class="col-num">Time</th>
      </tr></thead>
      <tbody>${list.map((t, i) => {
        const ai = aiStatus(t);
        const playing = state.current && state.current.id === t.id;
        const liked = state.liked.has(t.id);
        return `
          <tr class="${playing ? "playing" : ""} ${ai ? "ai" : ""}" data-action="play-track" data-id="${t.id}" data-context="${contextId}">
            <td class="idx">${playing ? `<span class="eq"><i></i><i></i><i></i></span>` : `<span class="n">${i + 1}</span><span class="playbtn">${icon("play")}</span>`}</td>
            <td><div class="title-cell">${coverFor(t)}<div style="min-width:0">
              <div class="tname">${esc(t.name)} ${ai === "blocked" ? `<span class="chip bad" title="${esc(aiWhy(t))}">AI</span>` : ai === "suspicious" ? `<span class="chip warn" title="${esc(aiWhy(t))}">Maybe AI</span>` : ""}</div>
              <div class="tartist">${esc(artistNames(t))}</div></div></div></td>
            <td class="col-dim col-album">${esc(t.album)}</td>
            ${feat ? `<td class="col-num">${t.features ? Math.round(t.features.bpm) : "–"}</td>
            <td class="col-num col-hide-sm">${t.features ? keyName(t.features.key) : "–"}</td>` : ""}
            <td class="row-actions">${t.uri ? `<button class="icon-btn" data-action="add-to" data-id="${t.id}" title="Add to playlist" aria-label="Add ${esc(t.name)} to a playlist">${icon("plus")}</button>` : ""}${contextId.startsWith("mix-") ? `<button class="icon-btn" data-action="not-for-mix" data-id="${t.id}" data-scope="${esc(contextId.slice(4))}" title="Not for this mix" aria-label="Remove ${esc(t.name)} from this mix">${icon("ban")}</button>` : ""}${editable ? `<button class="icon-btn" data-action="remove-from" data-id="${t.id}" data-context="${contextId}" title="Remove from this playlist" aria-label="Remove ${esc(t.name)} from this playlist">${icon("minus")}</button>` : ""}<button class="icon-btn like ${liked ? "on" : ""}" data-action="like" data-id="${t.id}" aria-label="${liked ? "Unlike" : "Like"}">${icon(liked ? "heartFill" : "heart")}</button><button class="icon-btn" data-action="song-menu" data-id="${t.id}" title="Hide or report as AI" aria-label="More for ${esc(t.name)}">${icon("more")}</button></td>
            <td class="col-num" style="width:64px">${fmt(t.duration_ms)}</td>
          </tr>`;
      }).join("")}</tbody>
    </table>`;
}

function sparkline(values) {
  const w = 160, h = 28, max = Math.max(...values), min = Math.min(...values);
  const pts = values.map((v, i) => `${(i / (values.length - 1)) * w},${h - 3 - ((v - min) / (max - min || 1)) * (h - 6)}`).join(" ");
  return `<svg class="spark" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" aria-hidden="true"><polyline points="${pts}" fill="none" stroke="var(--accent)" stroke-width="1.75" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke"/></svg>`;
}

function energySvg(order) {
  const w = 264, h = 96, pad = 6;
  const pts = order.map((t, i) => [pad + (i / Math.max(1, order.length - 1)) * (w - pad * 2), h - pad - t.features.energy * (h - pad * 2)]);
  const line = pts.map((p, i) => `${i ? "L" : "M"}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(" ");
  return `
    <svg class="energy" viewBox="0 0 ${w} ${h}" role="img" aria-label="Energy across the mix">
      ${[0.25, 0.5, 0.75].map((g) => `<line x1="0" x2="${w}" y1="${h * g}" y2="${h * g}" stroke="var(--line)"/>`).join("")}
      <path d="${line} L${pts[pts.length - 1][0]},${h} L${pts[0][0]},${h} Z" fill="var(--accent-soft)"/>
      <path d="${line}" fill="none" stroke="var(--accent)" stroke-width="2" stroke-linejoin="round"/>
      ${pts.map((p) => `<circle cx="${p[0]}" cy="${p[1]}" r="2.5" fill="var(--bg)" stroke="var(--accent)" stroke-width="1.5"/>`).join("")}
    </svg>`;
}

// Shown on Home only until Spotify is fully connected.
function connectCard() {
  if (!tauri || realSearch()) return "";
  const step = real.web === "starting" ? `<span class="muted">Starting the player…</span>`
    : `<button class="btn primary" data-action="setup">${real.account ? "Finish setup" : "Set up Spotify"}</button>`;
  const text = real.notPremium ? "Kickgate needs a Spotify Premium account to play music."
    : !real.account ? "Connect your Spotify Premium account to search and play real music. It takes about 5 minutes."
    : "One more step: connect Kickgate's player to your own Spotify app.";
  return `
    <div class="banner" style="margin-bottom:24px;background:var(--accent-soft)">${icon("speaker")}
      <span style="color:var(--text)">${text}</span><span class="spacer"></span>${step}
    </div>`;
}

// Big empty state used when Spotify is not connected yet.
function emptyState(title, text) {
  return `<div class="empty-state" style="text-align:center;padding:64px 16px;max-width:460px;margin:0 auto">
    <div style="opacity:.6;margin-bottom:12px;display:flex;justify-content:center">${icon("speaker")}</div>
    <h2 style="margin:0 0 8px">${title}</h2><p class="muted" style="margin:0">${text}</p></div>`;
}
const notConnectedText = () => (tauri ? "Set up Spotify first: click Set up Spotify on Home." : "Open Kickgate as the app (cargo tauri dev) to use your Spotify account.");

// ---------- home page: Kickgate's own picks ----------
// Built from your Spotify listening (top songs and artists, recently played,
// Liked Songs). The "Made for you" mixes are put together in Rust
// (kickgate-core/src/home.rs); a simple version runs in plain browsers.
real.home = { state: "idle" };
const homeTracks = new Map();
// Songs from Rust (src-tauri/src/spotify.rs UiTrack) -> the page's song objects.
const fromRust = (t) => ({ ...t, features: featureMap.get(t.id) || null, ai: t.artists.some((a) => real.blocked.has(a.id)) ? "blocked" : null });

// Everything on Home is gathered and decided in Rust (src-tauri/src/home_load.rs).
async function loadHome() {
  const h = real.home;
  if (h.state !== "idle" || !realSearch() || !tauri) return;
  h.state = "loading";
  try {
    const d = await tauri.invoke("home_load", { allowlist: [...state.allowlist] });
    h.onRepeat = d.on_repeat.map(fromRust);
    h.recent = d.recent.map(fromRust);
    h.forgotten = d.forgotten.map(fromRust);
    h.artists = d.artists;
    d.liked_ids.forEach((id) => state.liked.add(id));
    [...h.onRepeat, ...h.recent, ...h.forgotten].forEach((t) => homeTracks.set(t.id, t));
    h.mixes = d.mixes.map((m) => {
      const tracks = m.tracks.map((t) => homeTracks.get(t.id) || fromRust(t));
      tracks.forEach((t) => homeTracks.set(t.id, t));
      return {
        id: "mix-" + m.artist_id, artistId: m.artist_id, isMix: true, loaded: true, name: `${m.artist_name} Mix`, artistName: m.artist_name, owner: "Kickgate",
        description: "Made by Kickgate from what you play: songs by " + m.artist_name + " mixed with others that fit. Similar songs keep playing after the last one.",
        tracks,
      };
    });
  } catch (e) { console.warn("[Kickgate] home:", e); h.mixes = h.mixes || []; }
  h.state = "ready";
  if (route().name === "home") render();
}
function mixCard(m) {
  return `
    <div class="card mix" data-action="open-playlist" data-id="${m.id}">
      <div class="art">${mixCover(m)}<span class="mix-label">${esc(m.artistName)}<small>Mix</small></span>
        <div class="actions"><button class="round-play" data-action="play-list" data-id="${m.id}" title="Play" aria-label="Play ${esc(m.name)}">${icon("play")}</button></div>
      </div>
      <div class="name">${esc(m.name)}</div>
      <div class="sub">${esc([...new Set(m.tracks.slice(1).flatMap((t) => t.artists.map((a) => a.name)).filter((n) => n !== m.artistName))].slice(0, 3).join(", "))} and more</div>
    </div>`;
}
// Plays a mix from a song; when it runs out, similar songs keep coming (radio).
function playMix(m, start = 0) {
  const list = visible(m.tracks);
  if (!list.length) return;
  start = Math.max(0, start);
  playTrack(list[start], list.slice(start + 1));
  state.radio = { seed: list[list.length - 1], label: m.name, mixArtist: m.artistId, isMix: true, loading: false, source: "Kickgate, from what you play" };
  listen.source = "mix";
  renderStage();
}
function songChip(t) {
  const playing = state.current && state.current.id === t.id;
  return `
    <div class="song-chip ${playing ? "playing" : ""}" data-action="home-song" data-id="${t.id}" title="Play, then more like it">
      ${coverFor(t)}<div class="t"><div class="name">${esc(t.name)}</div><div class="sub">${esc(artistNames(t))}</div></div>
      <span class="play">${icon(playing && state.playing ? "pause" : "play")}</span>
    </div>`;
}
function artistBubble(a) {
  return `<button class="artist" data-action="artist-radio" data-id="${a.id}" title="Radio: ${esc(a.name)}">
    ${a.image ? `<img src="${esc(a.image)}" alt="" loading="lazy">` : `<span class="initial">${esc(a.name[0] || "?")}</span>`}<span>${esc(a.name)}</span></button>`;
}

function playlistTile(p) {
  return `
    <div class="tile" data-action="open-playlist" data-id="${p.id}">
      ${coverFor(p)}
      <div class="t"><div class="name">${esc(p.name)}</div><div class="sub">${esc(p.owner)}</div></div>
      <button class="round-play play" data-action="play-list" data-id="${p.id}" aria-label="Play ${esc(p.name)}">${icon("play")}</button>
    </div>`;
}

// ---------- real Spotify search ----------
function spotifyTrack(t) {
  return {
    id: "sp-" + t.id, uri: t.uri, name: t.name,
    artists: t.artists.map((a) => ({ id: a.id, name: a.name })),
    album: t.album ? t.album.name : "", duration_ms: t.duration_ms,
    coverUrl: t.album && t.album.images && t.album.images.length ? (t.album.images[1] || t.album.images[0]).url : null,
    isrc: (t.external_ids && t.external_ids.isrc) || null,
    features: featureMap.get("sp-" + t.id) || null,
    ai: t.artists.some((a) => real.blocked.has(a.id)) ? "blocked" : null,
  };
}

const searchResults = new Map(); // same search again = no new request to Spotify
// Searching goes through Rust (spotify_search in src-tauri/src/spotify.rs), which
// remembers answers for half an hour and follows Spotify's "slow down" rule.
async function runSearch(q) {
  const r = real.results;
  clearTimeout(runSearch.retry);
  const seen = searchResults.get(q.toLowerCase());
  if (seen) { Object.assign(r, { q, loading: false, error: "" }, seen); if (route().name === "search") render(); return; }
  const left = WebPlayer.limitLeft();
  if (left) { searchLimited(q, left); return; }
  r.q = q; r.loading = true; r.error = ""; render();
  try {
    const data = tauri ? await tauri.invoke("spotify_search", { q })
      // Spotify allows at most 10 results per search for new developer apps.
      : await WebPlayer.get(`/search?type=track,playlist&limit=10&market=from_token&q=${encodeURIComponent(q)}`);
    if (r.q !== q) return; // a newer search started
    r.tracks = (data.tracks ? data.tracks.items : []).filter(Boolean).map(spotifyTrack);
    r.playlists = (data.playlists ? data.playlists.items : []).filter(Boolean).map(toPlaylist);
    searchResults.set(q.toLowerCase(), { tracks: r.tracks, playlists: r.playlists });
    checkSaved(r.tracks);
  } catch (e) {
    if (r.q !== q) return;
    const msg = String((e && e.message) || e);
    const lim = /^LIMIT:(\d+)/.exec(msg);
    if (lim || e.status === 429) { searchLimited(q, lim ? WebPlayer.noteLimit(+lim[1], false) : e.retryAfter || 30); return; }
    r.tracks = []; r.playlists = [];
    r.error = msg;
  }
  r.loading = false;
  if (route().name === "search") render();
}
// Spotify asked to slow down: say so, count down, and search again by itself.
function searchLimited(q, secs) {
  const r = real.results;
  Object.assign(r, { q, loading: false, tracks: [], playlists: [], error: "LIMIT", limitUntil: Date.now() + secs * 1000 });
  if (route().name === "search") render();
  clearTimeout(runSearch.retry);
  runSearch.retry = setTimeout(() => { if (real.results.q === q && state.search.trim() === q) runSearch(q); }, secs * 1000 + 300);
  clearInterval(runSearch.tick);
  runSearch.tick = setInterval(() => {
    const el = $("#limit-left");
    const s = Math.max(0, Math.ceil((r.limitUntil - Date.now()) / 1000));
    if (el) el.textContent = s ? `${s} s` : "a moment";
    if (!s || r.error !== "LIMIT") clearInterval(runSearch.tick);
  }, 1000);
}

// ---------- search history (kept only on this computer) ----------
const HISTORY_KEY = "kickgate-search-history";
const HISTORY_MAX = 12;
const searchHistory = (() => {
  try {
    const h = JSON.parse(Store.get(HISTORY_KEY) || "{}");
    return { queries: Array.isArray(h.queries) ? h.queries : [], songs: Array.isArray(h.songs) ? h.songs : [] };
  } catch { return { queries: [], songs: [] }; }
})();
function saveHistory() {
  try { Store.set(HISTORY_KEY, JSON.stringify(searchHistory)); } catch { /* storage off: history lasts until restart */ }
}
function rememberQuery(q) {
  q = (q || "").trim();
  if (!q) return;
  searchHistory.queries = [q, ...searchHistory.queries.filter((x) => x.toLowerCase() !== q.toLowerCase())].slice(0, HISTORY_MAX);
  saveHistory();
}
function rememberSong(t) {
  const { id, uri, name, artists, album, duration_ms, coverUrl } = t;
  searchHistory.songs = [{ id, uri, name, artists, album, duration_ms, coverUrl, features: null, ai: null },
    ...searchHistory.songs.filter((x) => x.id !== id)].slice(0, HISTORY_MAX);
  saveHistory();
}
function searchFor(q) {
  const input = $("#top-search");
  if (input) input.value = q;
  state.search = q;
  if (realSearch()) runSearch(q);
  if (route().name !== "search") location.hash = "#/search"; else render();
}

function historyTile(t) {
  const playing = state.current && state.current.id === t.id;
  return `
    <div class="tile ${playing ? "playing" : ""}" data-action="play-track" data-id="${t.id}" data-context="search-history">
      ${coverFor(t)}
      <div class="t"><div class="name">${esc(t.name)}</div><div class="sub">${esc(artistNames(t))}</div></div>
      <button class="icon-btn" data-action="forget-song" data-id="${t.id}" title="Remove from history" aria-label="Remove ${esc(t.name)} from history">${icon("x")}</button>
    </div>`;
}

function searchHistoryView() {
  if (!searchHistory.queries.length && !searchHistory.songs.length) {
    return `<div class="page-head"><div><h1>Search</h1><p class="lede">Type in the search bar above. Songs by blocklisted AI artists never show up. Your recent searches will show here.</p></div></div>`;
  }
  return `
    <div class="page-head"><div><h1>Search</h1><p class="lede">Your recent searches. They are saved only on this computer.</p></div>
      <button class="btn" data-action="clear-history">Clear history</button></div>
    ${searchHistory.queries.length ? `<div class="section" style="margin-top:0">${sectionHead("Recent searches")}
      <div class="chips history">${searchHistory.queries.map((q, i) => `
        <span class="chip history-chip"><button class="link" data-action="search-again" data-index="${i}">${esc(q)}</button><button class="x" data-action="forget-query" data-index="${i}" aria-label="Remove ${esc(q)}">${icon("x")}</button></span>`).join("")}</div></div>` : ""}
    ${searchHistory.songs.length ? `<div class="section">${sectionHead("Songs you played from search")}<div class="quick">${searchHistory.songs.map(historyTile).join("")}</div></div>` : ""}`;
}

function realSearchView() {
  const r = real.results;
  const shown = visible(r.tracks);
  const hiddenCount = r.tracks.length - shown.length;
  const left = Math.max(0, Math.ceil(((r.limitUntil || 0) - Date.now()) / 1000));
  const body = r.error === "LIMIT" ? `<p class="empty">Spotify asked Kickgate to slow down for a moment (too many requests in a short time).<br>Kickgate will search again by itself in <b id="limit-left">${left ? left + " s" : "a moment"}</b>. No need to type again.</p>`
    : r.error ? `<p class="empty">Search failed: ${esc(r.error)}</p>`
    : r.loading && !r.tracks.length ? `<p class="empty">Searching Spotify…</p>`
    : shown.length ? trackTable(shown, "search") : `<p class="empty">No songs match “${esc(state.search)}”.</p>`;
  return `
    <div class="page-head"><div><div class="eyebrow">Spotify</div><h1>Results for “${esc(state.search)}”</h1></div></div>
    ${hiddenCount ? `<div class="banner">${icon("shield")}${hiddenCount} AI result${hiddenCount > 1 ? "s" : ""} hidden by the AI filter<span class="spacer"></span><a class="link" href="#/settings/ai">Manage</a></div>` : ""}
    <div class="section" style="margin-top:0">${sectionHead("Songs", `<span class="meta">${r.loading ? "searching…" : r.error === "LIMIT" ? "waiting for Spotify…" : shown.length + " found"}</span>`)}${body}</div>
    ${r.playlists && r.playlists.length ? `<div class="section">${sectionHead("Playlists")}<div class="cards">${r.playlists.map((p) => playlistCard(knownPlaylist(p))).join("")}</div></div>` : ""}`;
}

// Finds a song by id in the made-up data, real search results or loaded playlists.
const findTrack = (id) => homeTracks.get(id) || real.results.tracks.find((x) => x.id === id)
  || searchHistory.songs.find((x) => x.id === id)
  || [real.liked, ...(real.playlists || []), ...(real.extra || [])].filter(Boolean).flatMap((p) => p.tracks).find((x) => x.id === id);

// Runs fn with a playlist's songs, loading them from Spotify first if needed.
async function withTracks(id, fn) {
  const p = playlistById(id);
  if (!p) return;
  if (p.real && !p.loaded) { toast("Loading the playlist…"); await loadPlaylistTracks(p); }
  if (p.locked) { playContext(p); return; }
  if (!p.tracks.length) { toast(p.error ? "Could not load the songs" : "This playlist has no playable songs"); return; }
  fn(p.tracks);
}

// ---------- your Spotify library ----------
const bestImage = (images) => (images && images.length ? (images.find((i) => i.width && i.width <= 320) || images[0]).url : null);

async function loadLibrary() {
  if (!realSearch() || real.playlists) return;
  WebPlayer.get("/me").then((me) => { real.meId = me.id; real.displayName = me.display_name || ""; const av = $("#avatar"); if (av && real.displayName) { av.textContent = real.displayName[0].toUpperCase(); av.title = real.displayName; } render(); }).catch(() => {});
  real.libraryError = ""; real.needsReconnect = false;
  try {
    const lists = [];
    let url = "/me/playlists?limit=50";
    while (url && lists.length < 500) {
      const page = await WebPlayer.get(url);
      lists.push(...page.items.filter(Boolean));
      url = page.next;
    }
    real.playlists = lists.map(toPlaylist);
    real.liked = { id: "sp-liked", real: true, loaded: false, tracks: [], name: "Liked Songs", owner: "You", coverUrl: null, total: 0, liked: true };
    WebPlayer.get("/me/tracks?limit=1").then((d) => { real.liked.total = d.total; render(); }).catch(() => {});
  } catch (e) {
    if (e.status === 401 || e.status === 403) real.needsReconnect = true;
    real.libraryError = String(e.message || e);
    console.warn("[Kickgate] library:", real.libraryError);
  }
  render();
}

async function loadPlaylistTracks(p) {
  if (p.loading || p.loaded) return;
  p.loading = true; p.error = "";
  try {
    const items = [];
    let url = p.liked ? "/me/tracks?limit=50" : `/playlists/${p.spotifyId}/items?limit=100`;
    let triedOld = false;
    while (url && items.length < 1000) {
      let page;
      try { page = await WebPlayer.get(url); }
      catch (e) {
        // older API name for the same list
        if (!p.liked && !triedOld && e.status === 404) { triedOld = true; url = `/playlists/${p.spotifyId}/tracks?limit=100`; continue; }
        throw e;
      }
      items.push(...page.items);
      url = page.next;
      p.tracks = items.map((i) => i && (i.track || i.item)).filter((t) => t && t.type === "track" && !t.is_local && t.uri).map(spotifyTrack);
      if (p.liked) p.tracks.forEach((t) => state.liked.add(t.id));
      if (route().name === "playlist") render();
    }
    p.loaded = true;
  } catch (e) {
    // 401 = the login itself is broken. 403 on one playlist only means Spotify
    // won't share that list with personal apps (e.g. playlists made by others),
    // so it must not hide the whole library behind a "Reconnect" banner.
    if (e.status === 401) real.needsReconnect = true;
    p.locked = e.status === 403;
    p.error = p.locked ? "Spotify doesn't show this playlist's songs to personal apps like Kickgate. Press Play once: Kickgate learns the songs from Spotify's queue while it plays and lists them here." : String(e.message || e);
    showSeenSongs(p);
    console.warn(`[Kickgate] playlist "${p.name}": ${e.status || ""} ${e.message || e}`);
  }
  p.loading = false;
  render();
}

// ---------- making and changing playlists ----------
// Spotify's 2026 Web API: POST /me/playlists, /playlists/{id}/items, PUT|DELETE /me/library.
function toPlaylist(p) {
  return {
    id: "spl-" + p.id, spotifyId: p.id, uri: p.uri || "spotify:playlist:" + p.id, real: true, loaded: false, tracks: [],
    name: p.name, description: stripTags(p.description || ""), owner: p.owner ? p.owner.display_name || p.owner.id : "",
    ownerId: p.owner ? p.owner.id : "", collaborative: !!p.collaborative, public: !!p.public,
    coverUrl: bestImage(p.images), total: (p.items || p.tracks || {}).total || 0,
  };
}
const stripTags = (h) => h.replace(/<[^>]*>/g, "").replace(/&amp;/g, "&").replace(/&quot;/g, '"').replace(/&#x27;|&#39;/g, "'");
const canEdit = (p) => !!(p && p.real && !p.liked && real.meId && (p.ownerId === real.meId || p.collaborative));
const isSaved = (p) => (real.playlists || []).some((x) => x.spotifyId === p.spotifyId);
// A playlist from search: reuse the library copy if it's saved, else keep it in real.extra.
function knownPlaylist(p) {
  const mine = (real.playlists || []).find((x) => x.spotifyId === p.spotifyId);
  if (mine) return mine;
  real.extra = real.extra || [];
  const seen = real.extra.find((x) => x.id === p.id);
  if (seen) return seen;
  real.extra.push(p);
  return p;
}
const editablePlaylists = () => (real.playlists || []).filter(canEdit);

// Sends a change to Spotify. Old logins lack the permission to change things:
// then Spotify answers 403 "Insufficient client scope" and we ask for one Reconnect.
async function write(method, path, body) {
  try { return await WebPlayer.send(method, path, body); }
  catch (e) {
    if (e.status === 401 || (e.status === 403 && /scope/i.test(e.message))) {
      real.needsScopes = true;
      toast("Reconnect the web player once so Kickgate may change your playlists");
      render();
    } else toast(String(e.message || e));
    throw e;
  }
}
const scopeBanner = () => real.needsScopes ? `<div class="banner">${icon("shield")}<span style="color:var(--text)">To make and change playlists, Kickgate needs one more permission from Spotify. Reconnect the web player once.</span><span class="spacer"></span><button class="btn primary" data-action="web-login">Reconnect</button></div>` : "";

// Which of these songs are in Liked Songs (up to 40 per request).
async function checkSaved(tracks) {
  const list = tracks.filter((t) => t.uri);
  for (let i = 0; i < list.length; i += 40) {
    const part = list.slice(i, i + 40);
    try {
      const res = await WebPlayer.get(`/me/library/contains?uris=${encodeURIComponent(part.map((t) => t.uri).join(","))}`);
      part.forEach((t, k) => (res[k] ? state.liked.add(t.id) : state.liked.delete(t.id)));
    } catch (_) { return; }
  }
  render(); renderStage();
}

async function toggleLike(id) {
  const t = findTrack(id) || (state.current && state.current.id === id ? state.current : null);
  const on = !state.liked.has(id);
  on ? state.liked.add(id) : state.liked.delete(id);
  renderStage(); render();
  if (!t || !t.uri || !realSearch()) return;
  try {
    await write(on ? "PUT" : "DELETE", `/me/library?uris=${encodeURIComponent(t.uri)}`);
    if (real.liked) {
      real.liked.total += on ? 1 : -1;
      if (real.liked.loaded) real.liked.tracks = on ? [t, ...real.liked.tracks.filter((x) => x.id !== id)] : real.liked.tracks.filter((x) => x.id !== id);
    }
    toast(on ? "Added to Liked Songs" : "Removed from Liked Songs");
  } catch (_) {
    on ? state.liked.delete(id) : state.liked.add(id); // undo
  }
  renderStage(); render();
}

// ---- small pop-up window ----
function openModal(html) {
  closeModal();
  const wrap = document.createElement("div");
  wrap.className = "modal-wrap";
  wrap.innerHTML = `<div class="modal" role="dialog" aria-modal="true">${html}</div>`;
  wrap.addEventListener("mousedown", (e) => { if (e.target === wrap) closeModal(); });
  document.body.appendChild(wrap);
  const first = wrap.querySelector("input, textarea, button");
  if (first) first.focus();
}
function closeModal() { document.querySelectorAll(".modal-wrap").forEach((m) => m.remove()); }

function playlistForm(p, action) {
  return `
    <label class="field"><span>Name</span><input id="pl-name" maxlength="100" value="${esc(p ? p.name : "")}" placeholder="My playlist"></label>
    <label class="field"><span>Description (optional)</span><textarea id="pl-desc" maxlength="300" rows="2">${esc(p ? p.description : "")}</textarea></label>
    <label class="check"><input type="checkbox" id="pl-public" ${p && p.public ? "checked" : ""}> Public (others can find it)</label>
    <div class="modal-actions">
      ${p ? `<button class="btn danger-text" data-action="delete-playlist" data-id="${p.id}">Delete playlist</button><span class="spacer"></span>` : ""}
      <button class="btn" data-action="close-modal">Cancel</button>
      <button class="btn primary" data-action="${action}" ${p ? `data-id="${p.id}"` : ""}>${p ? "Save" : "Create"}</button>
    </div>`;
}
function openNewPlaylist(addTrackId = "") {
  real.pendingAdd = addTrackId || null;
  openModal(`<h2>New playlist</h2>${playlistForm(null, "create-playlist")}`);
}
function openEditPlaylist(id) {
  const p = playlistById(id);
  if (p) openModal(`<h2>Edit playlist</h2>${playlistForm(p, "save-details")}`);
}
const formValues = () => ({
  name: ($("#pl-name").value || "").trim(),
  description: ($("#pl-desc").value || "").trim(),
  public: $("#pl-public").checked,
});

async function createPlaylist() {
  const v = formValues();
  if (!v.name) { $("#pl-name").focus(); toast("Give the playlist a name"); return; }
  try {
    const made = await write("POST", "/me/playlists", v);
    const p = toPlaylist(made);
    p.loaded = true; p.ownerId = p.ownerId || real.meId;
    real.playlists = [p, ...(real.playlists || [])];
    closeModal();
    toast(`Created “${p.name}”`);
    if (real.pendingAdd) { const t = real.pendingAdd; real.pendingAdd = null; await addToPlaylist(t, p.id); }
    else location.hash = `#/playlist/${p.id}`;
    render();
  } catch (_) { /* toast shown */ }
}

async function saveDetails(id) {
  const p = playlistById(id);
  const v = formValues();
  if (!p || !v.name) { toast("Give the playlist a name"); return; }
  try {
    await write("PUT", `/playlists/${p.spotifyId}`, v);
    Object.assign(p, v);
    closeModal(); toast("Saved"); render();
  } catch (_) { /* toast shown */ }
}

async function deletePlaylist(id) {
  const p = playlistById(id);
  if (!p) return;
  try {
    // Deleting your own playlist on Spotify = removing it from your library.
    await write("DELETE", `/me/library?uris=${encodeURIComponent(p.uri)}`);
    real.playlists = real.playlists.filter((x) => x.id !== id);
    closeModal(); toast(`Deleted “${p.name}”`);
    location.hash = "#/library"; render();
  } catch (_) { /* toast shown */ }
}

async function setSaved(id, on) {
  const p = playlistById(id);
  if (!p) return;
  try {
    await write(on ? "PUT" : "DELETE", `/me/library?uris=${encodeURIComponent(p.uri)}`);
    if (on) { real.playlists = [p, ...(real.playlists || []).filter((x) => x.spotifyId !== p.spotifyId)]; real.extra = (real.extra || []).filter((x) => x.id !== id); }
    else { real.playlists = (real.playlists || []).filter((x) => x.spotifyId !== p.spotifyId); real.extra = [...(real.extra || []), p]; }
    toast(on ? `Saved “${p.name}” to your library` : `Removed “${p.name}” from your library`);
    render();
  } catch (_) { /* toast shown */ }
}

function openAddTo(trackId) {
  const t = findTrack(trackId) || state.current;
  if (!t || !t.uri) return;
  const lists = editablePlaylists();
  openModal(`<h2>Add to playlist</h2><p class="lede" style="margin-bottom:10px">${esc(t.name)} · ${esc(artistNames(t))}</p>
    <div class="pick-list">
      <button class="pick" data-action="new-playlist" data-add="${t.id}">${icon("plus")}<span>New playlist</span></button>
      ${lists.map((p) => `<button class="pick" data-action="add-to-playlist" data-id="${p.id}" data-track="${t.id}">${coverFor(p)}<span>${esc(p.name)}</span></button>`).join("")}
    </div>
    ${lists.length ? "" : `<p class="faint" style="font-size:13px;margin-top:8px">You don't have playlists you can change yet. Make one first.</p>`}
    <div class="modal-actions"><button class="btn" data-action="close-modal">Close</button></div>`);
}

async function addToPlaylist(trackId, playlistId) {
  const t = findTrack(trackId) || (state.current && state.current.id === trackId ? state.current : null);
  const p = playlistById(playlistId);
  if (!t || !p) return;
  if (p.loaded && p.tracks.some((x) => x.uri === t.uri)) { closeModal(); toast(`Already in “${p.name}”`); return; }
  try {
    await write("POST", `/playlists/${p.spotifyId}/items`, { uris: [t.uri] });
    if (p.loaded) p.tracks = [...p.tracks, t];
    p.total += 1;
    closeModal(); toast(`Added to “${p.name}”`); render();
  } catch (_) { /* toast shown */ }
}

async function removeFromPlaylist(trackId, playlistId) {
  const p = playlistById(playlistId);
  const t = p && p.tracks.find((x) => x.id === trackId);
  if (!t) return;
  try {
    await write("DELETE", `/playlists/${p.spotifyId}/items`, { items: [{ uri: t.uri }] });
    p.tracks = p.tracks.filter((x) => x.uri !== t.uri);
    p.total = Math.max(0, p.total - 1);
    toast(`Removed from “${p.name}”`); render();
  } catch (_) { /* toast shown */ }
}

// ---- playlists Spotify won't show us: let Spotify play them ----
function playContext(p, offset = 0) {
  if (!WebPlayer.ready) { toast("The web player isn't ready yet"); return; }
  WebPlayer.unlock();
  state.radio = null;
  state.queue = [];
  state.context = { uri: p.uri, name: p.name, id: p.id };
  state.from = p.name;
  real.resume = false;
  state.playing = true;
  WebPlayer.play({ context: p.uri, offset }).catch((e) => toast(String(e)));
  toast(`Playing “${p.name}” (Spotify picks the order)`);
  syncPlayer(); render();
}
const fromSdkTrack = (tr) => ({
  id: "sp-" + (tr.id || tr.uri.split(":").pop()), uri: tr.uri, name: tr.name,
  artists: (tr.artists || []).map((a) => ({ id: (a.uri || "").split(":").pop(), name: a.name })),
  album: tr.album ? tr.album.name : "", duration_ms: tr.duration_ms,
  coverUrl: tr.album && tr.album.images && tr.album.images.length ? tr.album.images[0].url : null, features: null, ai: null,
});
function onContextState(s) {
  const tr = s.track_window && s.track_window.current_track;
  if (!tr) return;
  if (!state.current || state.current.uri !== tr.uri) {
    if (state.current) state.history.push(state.current);
    state.current = fromSdkTrack(tr);
    state.queue = (s.track_window.next_tracks || []).map(fromSdkTrack);
    learnSongs(state.context, [state.current, ...state.queue]);
    // Spotify plays its own playlist: skip AI songs and songs you hid as they come up
    if (isHidden(state.current)) {
      toast(`Skipped “${state.current.name}”: ${hiddenByYou(state.current) ? "hidden by you" : "AI song"}`);
      WebPlayer.nextTrack();
    }
    readSpotifyQueue();
    checkSaved([state.current]);
    render();
  }
  state.playing = !s.paused;
  state.position = s.position;
  syncPlayer();
}

// Playlists Spotify won't list for us (made by others): while one plays, Kickgate
// reads what's coming up in Spotify's queue and remembers those songs, so the
// playlist page fills up the more you listen. Kept on this computer only.
const SEEN_KEY = "kickgate-seen-playlist-songs";
let seenSongs = {};
try { seenSongs = JSON.parse(Store.get(SEEN_KEY) || "{}") || {}; } catch (_) { seenSongs = {}; }
const slimTrack = (t) => ({ id: t.id, uri: t.uri, name: t.name, artists: t.artists, album: t.album, duration_ms: t.duration_ms, coverUrl: t.coverUrl, features: null, ai: null });
function learnSongs(ctx, tracks) {
  const p = ctx && playlistById(ctx.id);
  if (!p || !p.locked) return;
  const list = seenSongs[p.spotifyId] || (seenSongs[p.spotifyId] = []);
  const known = new Set(list.map((t) => t.uri));
  let added = 0;
  for (const t of tracks) {
    if (!t || !t.uri || !t.uri.startsWith("spotify:track:") || known.has(t.uri)) continue;
    if (p.total && list.length >= p.total) break; // past the end Spotify adds its own picks
    list.push(slimTrack(t)); known.add(t.uri); added++;
  }
  if (!added) return;
  try { Store.set(SEEN_KEY, JSON.stringify(seenSongs)); } catch (_) { /* storage full: still shown this session */ }
  showSeenSongs(p);
  if (route().name === "playlist") render();
}
function showSeenSongs(p) {
  const seen = p && p.spotifyId && seenSongs[p.spotifyId];
  if (p && p.locked && seen && seen.length) p.tracks = seen;
}
let queueReadAt = 0;
async function readSpotifyQueue() {
  const ctx = state.context;
  if (!ctx || Date.now() - queueReadAt < 4000) return;
  queueReadAt = Date.now();
  try {
    const d = await WebPlayer.get("/me/player/queue");
    if (state.context !== ctx) return;
    const next = (d.queue || []).filter((t) => t && t.type === "track").map(spotifyTrack);
    if (next.length) { state.queue = next; renderStage(); }
    learnSongs(ctx, [d.currently_playing && d.currently_playing.type === "track" ? spotifyTrack(d.currently_playing) : null, ...next]);
  } catch (e) { console.warn("[Kickgate] queue:", e.status || "", e.message || e); }
}

function realLibraryView() {
  if (real.needsReconnect) return `
    <div class="page-head"><div><h1>Library</h1></div></div>
    <div class="banner">${icon("shield")}<span style="color:var(--text)">Kickgate needs permission to read your playlists. Reconnect the web player once.</span><span class="spacer"></span>
      <button class="btn primary" data-action="web-login">Reconnect</button></div>`;
  if (!real.playlists) {
    loadLibrary();
    return `<div class="page-head"><div><h1>Library</h1></div></div><p class="empty">${real.libraryError ? "Could not load your playlists: " + esc(real.libraryError) : "Loading your playlists from Spotify…"}</p>`;
  }
  const lists = [real.liked, ...real.playlists];
  return `
    <div class="page-head"><div><h1>Library</h1><p class="lede">${real.playlists.length} playlists · ${real.liked.total} liked songs</p></div>
      <button class="btn primary" data-action="new-playlist">${icon("plus")}New playlist</button></div>
    ${scopeBanner()}
    <div class="cards">${lists.map(playlistCard).join("")}</div>`;
}

// ---------- views ----------
const views = {
  home() {
    const hour = new Date().getHours();
    const greet = hour < 5 ? "Good night" : hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening";
    const name = real.displayName ? `, ${esc(real.displayName.split(" ")[0])}` : "";
    const lists = allPlaylists();
    const head = `
      <div class="page-head">
        <div><div class="eyebrow">${new Date().toLocaleDateString("en-GB", { weekday: "long", day: "numeric", month: "long" })}</div>
        <h1>${greet}${name}.</h1></div>
      </div>
      ${connectCard()}`;
    if (!usingReal()) return head + (realSearch() ? `<p class="empty">Loading your playlists from Spotify…</p>` : emptyState("Your music lives here", notConnectedText()));
    loadHome();
    const h = real.home;
    const songRow = (title, list, sub = "") => list && list.length ? `<div class="section">${sectionHead(title, sub)}<div class="songs-grid">${visible(list).slice(0, 15).map(songChip).join("")}</div></div>` : "";
    return head + `
      ${Flow.homeCard()}
      <div class="shelves">
      ${h.state === "loading" ? `<div class="section">${sectionHead("Made for you")}<div class="cards">${Array.from({ length: 4 }, () => `<div class="card skeleton"><div class="art"><div class="cover"></div></div><div class="name">&nbsp;</div></div>`).join("")}</div></div>` : ""}
      ${h.mixes && h.mixes.length ? `<div class="section">${sectionHead("Made for you", `<span class="meta">From what you play</span>`)}<div class="cards">${h.mixes.map(mixCard).join("")}</div></div>` : ""}
      ${songRow("On repeat", h.onRepeat, `<span class="meta">Your most played lately</span>`)}
      ${songRow("Jump back in", h.recent)}
      ${h.artists && h.artists.length ? `<div class="section">${sectionHead("Your top artists", `<span class="meta">Press one for a radio</span>`)}<div class="artists">${h.artists.slice(0, 10).map(artistBubble).join("")}</div></div>` : ""}
      ${songRow("Forgotten favourites", h.forgotten, `<span class="meta">Liked songs you haven't played in a while</span>`)}
      ${lists.length > 5 ? `<div class="section">${sectionHead("Your playlists", `<a href="#/library">Show all</a>`)}<div class="cards">${lists.slice(5, 17).map(playlistCard).join("")}</div></div>` : ""}
      </div>`;
  },

  search() {
    if (realSearch() && state.search.trim()) return realSearchView();
    if (!realSearch()) return emptyState("Search Spotify", notConnectedText());
    return searchHistoryView();
  },

  library() {
    if (realSearch()) return realLibraryView();
    return emptyState("Your library", notConnectedText());
  },

  playlist(id) {
    const p = playlistById(id);
    if (!p) return `<p class="empty">Playlist not found.</p>`;
    if (p.real && !p.loaded && !p.error) { loadPlaylistTracks(p); } // don't retry a playlist Spotify refused
    const shown = visible(p.tracks);
    const hidden = p.tracks.length - shown.length;
    const mins = Math.round(shown.reduce((s, t) => s + t.duration_ms, 0) / 60000);
    const bpms = shown.filter((t) => t.features).map((t) => t.features.bpm);
    return `
      <div class="pl-head">
        ${coverFor(p)}
        <div style="min-width:0">
          <div class="eyebrow">${p.isMix ? "Made for you" : "Playlist"}</div>
          <h1>${esc(p.name)}</h1>
          <div class="pl-meta"><span>${esc(p.owner)}</span><span class="dot"></span><span>${p.locked ? p.total : shown.length} songs</span>${p.locked ? "" : `<span class="dot"></span><span>${mins} min</span>`}
            ${bpms.length ? `<span class="dot"></span><span>${Math.round(Math.min(...bpms))}–${Math.round(Math.max(...bpms))} BPM</span>` : ""}</div>
        </div>
      </div>
      <div class="toolbar">
        <button class="btn primary" data-action="play-list" data-id="${p.id}">${icon("play")}Play</button>
        ${p.real || p.isMix || DJ_SOON ? "" : `<button class="btn" data-action="dj-play" data-id="${p.id}">${icon("blend")}Play as DJ mix</button>`}
        ${p.locked ? "" : `<button class="icon-btn" data-action="shuffle-list" data-id="${p.id}" title="Shuffle play" aria-label="Shuffle play">${icon("shuffle")}</button>`}
        <span class="spacer"></span>
        ${canEdit(p) ? `<button class="btn" data-action="edit-playlist" data-id="${p.id}">${icon("pencil")}Edit</button>` : ""}
        ${p.spotifyId && !canEdit(p) ? (isSaved(p)
          ? `<button class="btn" data-action="unsave-playlist" data-id="${p.id}">${icon("check")}Saved</button>`
          : `<button class="btn" data-action="save-playlist" data-id="${p.id}">${icon("plus")}Save to library</button>`) : ""}
        ${p.real || p.isMix ? "" : `<a class="btn" href="#/dj" data-action="open-dj" data-id="${p.id}">See the mix</a>`}
      </div>
      ${hidden ? `<div class="banner">${icon("shield")}${hidden} AI song${hidden > 1 ? "s" : ""} hidden from this playlist<span class="spacer"></span><button class="link" data-action="show-ai">Show</button></div>` : ""}
      ${!state.hideAi && p.tracks.some((t) => aiStatus(t)) ? `<div class="banner">${icon("shield")}The AI filter is off, so AI songs are shown faded<span class="spacer"></span><button class="link" data-action="hide-ai">Hide them</button></div>` : ""}
      ${scopeBanner()}
      ${p.description ? `<p class="lede" style="margin:-4px 0 12px">${esc(p.description)}</p>` : ""}
      ${p.real && p.loading && !p.tracks.length ? `<p class="empty">Loading songs from Spotify…</p>` : p.locked && p.tracks.length ? `${p.total && p.tracks.length >= p.total ? "" : `<p class="faint" style="font-size:12px;margin:0 0 8px">Kickgate has seen ${p.tracks.length} of ${p.total || "?"} songs while this played. The rest show up as you keep listening.</p>`}${trackTable(windowed(state.hideAi ? shown : p.tracks, p.id), p.id)}${moreRows(state.hideAi ? shown : p.tracks, p.id)}` : p.locked ? `<div class="locked-empty">${icon("disc")}<b>Play it once to see the songs</b><p>Spotify keeps this playlist's song list to itself. Press Play: Kickgate picks the songs up from Spotify's queue while it plays and lists them here.</p><button class="btn primary" data-action="play-list" data-id="${p.id}">${icon("play")}Play</button></div>` : p.error ? `<p class="empty">${esc(p.error)}</p>` : trackTable(windowed(state.hideAi ? shown : p.tracks, p.id), p.id)}${moreRows(state.hideAi ? shown : p.tracks, p.id)}`;
  },

  dj() {
    if (DJ_SOON) return `<div class="soon">${icon("disc")}<div class="eyebrow">DJ Mix</div><h1>Coming soon</h1><p class="lede">Real DJ mixing with your own music files: songs that overlap, matched tempo and smooth blends. Spotify doesn't allow apps to mix its songs, so this comes with your own files.</p></div>`;
    const lists = djLists();
    if (!lists.length) return `<div class="page-head"><div><div class="eyebrow">DJ Mix</div><h1>DJ Mix</h1><p class="lede">Connect Spotify to mix your playlists.</p></div></div>`;
    if (!state.mixSource) { state.mixSource = lists[0].id; setTimeout(replan); }
    const source = playlistById(state.mixSource);
    const mix = state.mix;
    const options = lists.map((p) => `<option value="${esc(p.id)}" ${p.id === state.mixSource ? "selected" : ""}>${esc(p.name)}</option>`).join("");
    const known = mix ? mix.order.filter((t) => t.features) : [];
    const bpms = known.map((t) => t.features.bpm);
    const totalMin = mix ? Math.round(mix.order.reduce((s, t) => s + (t.duration_ms || 0), 0) / 60000) : 0;
    const rows = mix ? mix.order.map((t, i) => {
      const f = t.features;
      return `
        <li>
          <div class="mix-row ${state.current && state.current.id === t.id ? "playing" : ""}" data-action="play-mix-from" data-index="${i}">
            <span class="n">${i + 1}</span>${coverFor(t)}
            <div style="min-width:0"><div class="tname" style="font-weight:600">${esc(t.name)}</div><div class="faint" style="font-size:12px">${esc(artistNames(t))}</div></div>
            <div class="chips">${f ? `<span class="chip num">${Math.round(f.bpm)} BPM</span>${f.key ? `<span class="chip">${keyName(f.key)}</span>` : ""}` : `<span class="chip faint">no tempo yet</span>`}</div>
          </div>
        </li>`;
    }).join("") : "";
    return `
      <div class="page-head">
        <div><div class="eyebrow">DJ Mix</div><h1>${esc(source ? source.name : "DJ Mix")}</h1>
        <p class="lede">Reordered so every song flows into the next by tempo, key and energy.</p></div>
        <div class="toolbar" style="margin:0">
          <button class="btn primary" data-action="play-mix" ${mix && mix.order.length ? "" : "disabled"}>${icon("play")}Play mix</button>
        </div>
      </div>
      <div class="dj-layout">
        <div>${mix ? (mix.order.length ? `<ol class="mix">${rows}</ol>` : `<p class="empty">No songs in this playlist.</p>`)
          : `<p class="empty">${state.mixLoading ? `Finding tempo and key of the songs… ${esc(state.mixProgress || "")}` : "Pick a playlist."}</p>`}</div>
        <div class="side-card">
          <h3>Mix</h3>
          <div class="faint" style="font-size:12px">${mix ? `${mix.order.length} songs · ${totalMin} min${known.length < mix.order.length ? ` · tempo known for ${known.length}` : ""}${bpms.length ? ` · ${Math.round(Math.min(...bpms))}–${Math.round(Math.max(...bpms))} BPM` : ""}` : ""}</div>
          <label class="field" for="mix-source">Playlist</label>
          <select id="mix-source">${options}</select>
          ${known.length > 1 ? `<label class="field">Energy across the mix</label>${energySvg(known)}` : ""}
          <div class="setting" style="border:0;padding-bottom:0">
            <div><div class="s-title">Auto DJ</div><div class="s-desc">Play every playlist in this order.</div></div>
            <label class="switch"><input type="checkbox" data-setting="djMode" ${state.djMode ? "checked" : ""}><span></span></label>
          </div>
          <p class="dj-note">Tempo and key come from ReccoBeats and Deezer (open music data). Songs from Spotify play one after another without blending: Spotify's rules don't allow apps to mix or overlap their songs. Real mixing is coming for your own music files.</p>
        </div>
      </div>`;
  },

  stats() {
    const range = state.statsRange || "28";
    const ranges = [["28", "4 weeks"], ["182", "6 months"], ["365", "Year"], ["all", "All time"]];
    const d = real.stats[range];
    const sp = real.spotifyTop[spotifyRange(range)];
    if (!(range in real.stats)) loadStats();
    const head = `<div class="page-head"><div><h1>Your stats</h1><p class="lede">Any day of the year, no waiting for Wrapped. Counted by Kickgate from what you play here, kept on your computer.</p></div></div>
      <div class="chips" style="margin-bottom:20px">${ranges.map(([id, label]) => `<button class="chip ${id === range ? "accent" : ""}" data-action="stats-range" data-id="${id}">${label}</button>`).join("")}</div>`;
    if (!d) return head + `<p class="empty">${range in real.stats && !loadStats.busy ? "Couldn't count your stats." : "Counting…"}</p>`;
    const hours = d.by_hour, maxH = Math.max(1, ...hours);
    const days = d.by_weekday, maxD = Math.max(1, ...days);
    const skipRate = d.plays ? Math.round((d.skips / d.plays) * 100) : 0;
    const hm = (m) => (m >= 120 ? `${Math.round(m / 60)}<small>h</small>` : `${m}<small>min</small>`);
    const topRow = (r, i, sub) => `<li class="top-row"><span class="n">${i + 1}</span>${r.cover ? `<div class="cover"><img src="${esc(r.cover)}" alt="" loading="lazy"></div>` : cover(r.id)}<div class="t"><div class="name">${esc(r.name)}</div><div class="sub">${esc(sub(r))}</div></div></li>`;
    const plays = (r) => `${r.plays} play${r.plays === 1 ? "" : "s"} · ${r.minutes} min`;
    const mine = d.plays ? `
      <div class="stats" style="margin-bottom:24px">
        <div class="stat"><div class="label">Listening time</div><div class="value">${hm(d.minutes)}</div></div>
        <div class="stat"><div class="label">Songs</div><div class="value">${d.songs}<small>${d.plays} plays</small></div></div>
        <div class="stat"><div class="label">Artists</div><div class="value">${d.artists}</div></div>
        <div class="stat"><div class="label">Streak</div><div class="value">${d.streak_days}<small>days · best ${d.best_streak_days}</small></div></div>
        <div class="stat"><div class="label">Skipped early</div><div class="value">${skipRate}<small>%</small></div></div>
      </div>
      <div class="stats-cols">
        <div><div class="group-title">Top songs</div><ol class="top-list">${d.tracks.map((r, i) => topRow(r, i, (x) => `${x.artist} · ${plays(x)}`)).join("")}</ol></div>
        <div><div class="group-title">Top artists</div><ol class="top-list">${d.artist_rows.map((r, i) => topRow(r, i, plays)).join("")}</ol></div>
      </div>
      <div class="stats-cols">
        <div><div class="group-title">When you listen</div><div class="bars">${hours.map((m, h) => `<i style="height:${Math.round((m / maxH) * 100)}%" title="${h}:00 · ${m} min"></i>`).join("")}</div><div class="bars-axis"><span>0:00</span><span>6:00</span><span>12:00</span><span>18:00</span><span>23:00</span></div></div>
        <div><div class="group-title">Days of the week</div><div class="bars week">${days.map((m, i) => `<i style="height:${Math.round((m / maxD) * 100)}%" title="${m} min"></i>`).join("")}</div><div class="bars-axis"><span>Mon</span><span>Tue</span><span>Wed</span><span>Thu</span><span>Fri</span><span>Sat</span><span>Sun</span></div></div>
      </div>` : `<p class="empty">Nothing counted for this period yet. Kickgate counts every song you play from now on.</p>`;
    const spotify = sp && (sp.tracks.length || sp.artists.length) ? `
      <div class="group-title" style="margin-top:32px">What Spotify counted (all your devices)</div>
      <div class="stats-cols">
        <div><ol class="top-list">${sp.tracks.map((r, i) => topRow(r, i, (x) => x.artist)).join("")}</ol></div>
        <div><ol class="top-list">${sp.artists.map((r, i) => topRow(r, i, () => "Artist")).join("")}</ol></div>
      </div>` : "";
    return head + mine + spotify;
  },

  settings(tab) {
    const tabs = [["account", "Account", "user"], ["playback", "Playback", "speaker"], ["ai", "AI filter", "shield"], ["appearance", "Appearance", "palette"]];
    const current = tabs.some(([id]) => id === tab) ? tab : "account";
    const body = { account: settingsAccount, playback: settingsPlayback, ai: settingsAi, appearance: settingsAppearance }[current];
    return `
      <div class="page-head"><div><h1>Settings</h1></div></div>
      <div class="settings">
        <nav class="side-nav">${tabs.map(([id, label, ic]) => `<a href="#/settings/${id}" class="${id === current ? "active" : ""}">${icon(ic)}${label}</a>`).join("")}</nav>
        <div>${body()}</div>
      </div>`;
  },
};

const toggle = (key, title, desc, disabled = false) => `
  <div class="setting">
    <div><div class="s-title">${title}</div><div class="s-desc">${desc}</div></div>
    <label class="switch"><input type="checkbox" data-setting="${key}" ${state[key] ? "checked" : ""} ${disabled ? "disabled" : ""} aria-label="${title}"><span></span></label>
  </div>`;

function settingsAccount() {
  return `
    <div class="group-title">Spotify account</div>
    <div class="group">
      ${real.account
        ? `<div class="person">${cover("user-" + real.account.username)}<div class="grow"><div class="s-title">${esc(real.displayName || real.account.username)}</div><div class="s-desc">Connected · ${esc(real.account.country)}</div></div>
            <span class="chip accent">Premium</span><button class="btn" data-action="logout">Log out</button></div>`
        : `<div class="person">${cover("user")}<div class="grow"><div class="s-title">Not connected</div><div class="s-desc">${tauri ? "Log in to play real music. Spotify Premium is required." : "Logging in works only inside the app (cargo tauri dev)."}</div></div>
            <button class="btn primary" data-action="setup">Set up Spotify</button></div>`}
      <div class="setting" style="display:block">
        <label class="field" for="client-id" style="margin-top:0">Your Spotify app Client ID</label>
        <input class="input" id="client-id" placeholder="Paste it here" value="${esc(state.clientId)}">
        <div style="display:flex;gap:8px;margin-top:8px;align-items:center">
          <button class="btn primary" data-action="web-login" ${tauri ? "" : "disabled"}>Connect web player</button>
          <button class="btn" data-action="setup">Setup guide</button>
          <span class="s-desc">Player: ${esc(real.web === "ready" ? "Spotify web player" : real.web)}</span>
        </div>
        <div class="s-desc" style="margin-top:6px">Each user needs their own free Spotify developer app (redirect URI http://127.0.0.1:8898/login, Web Playback SDK ticked). The setup guide shows every click.</div>
      </div>
    </div>
    <div class="group-title">About</div>
    <div class="group"><div class="setting"><div><div class="s-title">Kickgate ${state.version ? "v" + esc(state.version) : "0.1.0"}</div><div class="s-desc">Open source under GPL-3.0. Streaming only, songs are never saved to disk.</div></div></div></div>`;
}

function settingsPlayback() {
  const learned = real.learned;
  if (tauri && !settingsPlayback.asked) {
    settingsPlayback.asked = true;
    tauri.invoke("rec_summary").then((r) => { real.learned = r; render(); }).catch(() => {});
  }
  return `
    <div class="group-title">Your taste</div>
    <div class="group">
      <div class="setting">
        <div><div class="s-title">What Kickgate learned from you</div>
          <div class="s-desc">${learned ? `${learned.listens} songs listened · ${learned.disliked} removed from mixes. ` : ""}Kickgate notices which songs you finish, skip and like, and uses it for your radio and mixes. Kept on this computer only.</div></div>
        <button class="btn" data-action="rec-forget" ${learned && !learned.listens && !learned.disliked ? "disabled" : ""}>Start over</button>
      </div>
    </div>
    <div class="group-title">Radio</div>
    <div class="group">
      <div class="setting" style="display:block">
        <div class="s-title">ListenBrainz token ${real.lbToken ? `<span class="chip accent">${icon("check")}Saved</span>` : ""}</div>
        <div class="s-desc" style="margin:4px 0 8px">Kickgate's radio picks similar songs from ListenBrainz, an open, non-commercial music database, so Spotify does not decide what plays next.
          Make a free account at listenbrainz.org, open Settings there and copy your <b>User token</b>.</div>
        <div style="display:flex;gap:8px">
          <input class="input" id="lb-token" type="password" placeholder="${real.lbToken ? "Saved. Paste a new one to replace it" : "Paste your ListenBrainz token"}" autocomplete="off">
          <button class="btn primary" data-action="lb-save">Save</button>
        </div>
      </div>
    </div>
    <div class="group-title">Sound</div>
    <div class="group">
      ${toggle("normalize", "Normalize volume", "Make quiet and loud songs play at a similar volume. Off by default, so songs sound the way they were mastered. Works with Kickgate's built-in player (from the next start); Spotify's web player, which most accounts use, does not allow it.")}
    </div>
    ${DJ_SOON ? "" : `<div class="group-title">DJ</div>
    <div class="group">
      ${toggle("djMode", "Auto DJ", "Every playlist you play becomes a DJ mix: songs are reordered so tempo, key and energy flow, and silent endings are skipped. Same as the Auto DJ button in the player.")}
    </div>`}
`;
}

function settingsAi() {
  const snap = real.snap || { confirmed: real.blocklist, suspects: [], reported: [], hidden_artists: [], hidden_tracks: [], allowlist: [], auto: [], checked: 0 };
  const row = (title, desc, button) => `<div class="setting"><div class="grow"><div class="s-title">${title}</div>${desc ? `<div class="s-desc">${desc}</div>` : ""}</div>${button}</div>`;
  const allowBtn = (id) => (state.allowlist.has(id) ? `<button class="btn" data-action="unallow" data-id="${esc(id)}">Undo “real artist”</button>` : `<button class="btn" data-action="allow" data-id="${esc(id)}">Real artist</button>`);
  const evidence = (b) => `<button class="link" data-action="evidence" data-id="${esc(b.id)}" style="text-decoration:underline">evidence</button>${b.note ? ` · ${esc(b.note)}` : ""}`;
  const section = (title, items, render, empty) => `<div class="group-title">${title}</div><div class="group">${items.length ? items.map(render).join("") : `<div class="setting"><div class="s-desc">${empty}</div></div>`}</div>`;
  return `
    <div class="stats" style="margin-bottom:24px">
      <div class="stat"><div class="label">Confirmed AI artists</div><div class="value">${snap.confirmed.length}</div></div>
      <div class="stat"><div class="label">Likely AI (strict)</div><div class="value">${snap.suspects.length + snap.auto.length}</div></div>
      <div class="stat"><div class="label">Reported by you</div><div class="value">${snap.reported.length}</div></div>
      <div class="stat"><div class="label">Hidden by you</div><div class="value">${snap.hidden_artists.length + snap.hidden_tracks.length}</div></div>
    </div>
    <div class="group-title">Filter</div>
    <div class="group">
      ${toggle("hideAi", "Hide AI songs", "Remove songs by confirmed AI artists everywhere: search, playlists, radio and mixes. Spotify playlists skip them as they come up.")}
      ${toggle("strict", "Strict mode", "Also hide artists that look AI-generated but are not confirmed: the community's “likely AI” list and artists Kickgate's automatic check finds suspicious.")}
    </div>
    <p class="faint" style="font-size:12px;margin:8px 2px 0">To report a song, press <b>⋯</b> next to it and choose “Report as AI”. ${snap.from_github ? "The community list is up to date with GitHub." : "The community list is the one that came with this version (GitHub couldn't be reached)."} Kickgate has checked ${snap.checked} artist${snap.checked === 1 ? "" : "s"} automatically so far.</p>
    ${section("Reported by you", snap.reported, (r) => row(`${esc(r.name)} <span class="chip bad">AI</span>`, r.extra ? `Reported from “${esc(r.extra)}”` : "", `<button class="btn" data-action="unreport" data-id="${esc(r.id)}">Undo</button>`), "Nothing yet. Songs you report as AI are hidden for you right away.")}
    ${section("Hidden artists", snap.hidden_artists, (r) => row(esc(r.name), "", `<button class="btn" data-action="unhide-artist" data-id="${esc(r.id)}">Show again</button>`), "No hidden artists.")}
    ${section("Hidden songs", snap.hidden_tracks, (r) => row(esc(r.name), esc(r.extra), `<button class="btn" data-action="unhide-song" data-id="${esc(r.id)}">Show again</button>`), "No hidden songs.")}
    ${section("Found by the automatic check", snap.auto, (r) => row(`${esc(r.name)} <span class="chip warn">Maybe AI</span>`, esc(r.reasons.join(", ")), allowBtn(r.id)), "Nothing suspicious yet. While you listen, Kickgate checks each new artist once: how many songs they put out, how fast, and whether they exist outside streaming. Suspicious artists show up here.")}
    ${snap.allowlist.length ? section("Marked as real by you", snap.allowlist, (r) => row(esc(r.name), "", `<button class="btn" data-action="unallow" data-id="${esc(r.id)}">Undo</button>`), "") : ""}
    ${section(`Community list: confirmed AI (${snap.confirmed.length})`, snap.confirmed, (b) => row(`${esc(b.name)} <span class="chip bad">AI</span>`, evidence(b), allowBtn(b.id)), "The blocklist is empty for now. Anyone can add AI artists with evidence: see CONTRIBUTING.md.")}
    ${section(`Community list: likely AI (${snap.suspects.length})`, snap.suspects, (b) => row(`${esc(b.name)} <span class="chip warn">Maybe AI</span>`, evidence(b), allowBtn(b.id)), "None.")}`;
}

function settingsAppearance() {
  return `
    <div class="group-title">Layout</div>
    <div class="group">
      <div class="setting">
        <div><div class="s-title">Panel on the right</div><div class="s-desc">The big cover and what plays next. The bar at the bottom is always there.</div></div>
        <div class="seg" role="group" aria-label="Panel on the right">${[["side", "Show"], ["bottom", "Hide"]].map(([v, l]) => `<button class="${state.playerPos === v ? "on" : ""}" data-action="player-pos" data-id="${v}" aria-pressed="${state.playerPos === v}">${l}</button>`).join("")}</div>
      </div>
    </div>
    <div class="group-title">Effects</div>
    <div class="group">
      ${toggle("coverTint", "Light tint from the cover", "A faint wash of the album cover's colours at the top of the page.")}
      ${toggle("viz", "Visualizer", "Show the audio visualizer in the player. On Windows it follows the real music by listening to your speakers while Kickgate plays (nothing is recorded or saved), so other sounds playing at the same time move it too.")}
    </div>`;
}

// ---------- the player panel on the right ----------

function renderStage() {
  const t = state.current;
  const st = $("#stage");
  st.classList.toggle("is-empty", !t);
  st.classList.toggle("q-big", state.queueView === "big");
  st.classList.toggle("q-closed", state.queueView === "closed");
  st.classList.toggle("q-pop", state.queuePop);
  renderBar();
  if (!t) {
    st.innerHTML = `<p class="stage-none">Nothing playing.<br>Pick a song or a playlist.</p>`;
    return;
  }
  const liked = state.liked.has(t.id);
  const queue = state.queue.slice(0, state.queueView === "big" || state.queuePop ? 100 : 30);
  const editable = !state.context; // Spotify decides the order of its own playlists
  const from = state.from || (state.radio && state.radio.label) || (state.radio ? `Radio · ${state.radio.seed.name}` : "");
  const album = typeof t.album === "string" ? t.album : "";
  st.innerHTML = `
    <div class="stage-art"><div class="art-box">${coverFor(t)}<button class="icon-btn full-btn" data-action="np-open" title="Full screen (F)" aria-label="Full screen">${icon("expand")}</button></div></div>
    <div class="stage-meta">
      <div class="stage-from">${esc(from || (state.playing ? "Now playing" : "Paused"))}</div>
      <div class="tname">${esc(t.name)}</div>
      <div class="tartist">${esc(artistNames(t))}${album ? ` · ${esc(album)}` : ""}</div>
      ${Genre.tag(t)}
      <div class="stage-actions">
        <button class="icon-btn like ${liked ? "on" : ""}" data-action="like" data-id="${t.id}" title="${liked ? "Remove from Liked Songs" : "Add to Liked Songs"}" aria-label="${liked ? "Unlike" : "Like"}">${icon(liked ? "heartFill" : "heart")}</button>
        ${t.uri ? `<button class="icon-btn" data-action="add-to" data-id="${t.id}" title="Add to playlist" aria-label="Add to playlist">${icon("plus")}</button>` : ""}
        ${mixScope() && t.uri ? `<button class="icon-btn" data-action="not-for-mix" data-id="${t.id}" title="Not for this mix: skip it and never play it here again" aria-label="Not for this mix">${icon("ban")}</button>` : ""}
        ${t.uri ? `<button class="icon-btn" data-action="song-menu" data-id="${t.id}" title="Hide or report as AI" aria-label="Hide or report as AI">${icon("more")}</button>` : ""}
        ${DJ_SOON ? "" : `<button class="autodj ${state.djMode ? "on" : ""}" data-action="dj-mode" aria-pressed="${state.djMode}" title="Play every playlist as a DJ mix">${icon("blend")}Auto DJ</button>`}
      </div>
    </div>
    ${Why.now(t)}
    ${aiStatus(t) ? `<div class="stage-ai"><span class="chip ${aiStatus(t) === "blocked" ? "bad" : "warn"}">${aiStatus(t) === "blocked" ? "AI" : "Maybe AI"}</span><span class="faint">${esc(aiWhy(t))}</span></div>` : ""}
    <div class="upnext">
      <div class="upnext-head"><b class="q-title" data-action="q-view" data-id="${state.queueView === "closed" ? "open" : "closed"}">${icon("chevron")}${state.context ? `Up next · Spotify's order` : "Up next"}</b><span class="faint q-count">${state.radio && state.radio.loading && !state.queue.length ? "finding…" : state.queue.length ? `${state.queue.length}` : ""}</span>
        <span class="q-tools">${editable && state.queue.length ? `<button class="link" data-action="q-clear" title="Remove every song from the queue">Clear</button>` : ""}
          <button class="icon-btn q-side-only" data-action="q-view" data-id="${state.queueView === "big" ? "open" : "big"}" title="${state.queueView === "big" ? "Show the cover again" : "Make the queue bigger"}" aria-label="Queue size">${icon(state.queueView === "big" ? "shrink" : "expand")}</button>
          <button class="icon-btn q-pop-only" data-action="q-pop" title="Close" aria-label="Close the queue">${icon("x")}</button></span></div>
      ${state.radio && state.radio.source ? `<div class="q-source">From ${esc(state.radio.source)}</div>` : ""}
      <ol>${queue.length ? queue.map((q, i) => {
        return `<li class="q-row" data-action="jump" data-index="${i}" ${editable ? 'draggable="true"' : ""}>${coverFor(q)}<div class="t"><div class="name">${esc(q.name)}</div><div class="sub">${esc(artistNames(q))}</div>${Why.line(q)}</div>${editable ? `<button class="icon-btn q-x" data-action="q-remove" data-index="${i}" title="Remove from the queue" aria-label="Remove ${esc(q.name)} from the queue">${icon("x")}</button>` : ""}${mixScope() ? `<button class="icon-btn q-ban" data-action="not-for-mix" data-id="${q.id}" title="Not for this mix" aria-label="Remove ${esc(q.name)} from this mix">${icon("ban")}</button>` : ""}</li>`;
      }).join("") : `<li class="faint q-none">Nothing queued.</li>`}</ol>
    </div>`;
  renderFull();
  updateProgress();
}

// The bar along the bottom: song, controls, progress and volume. Always there
// while something is loaded; the panel on the right can be hidden.
function renderBar() {
  const t = state.current;
  const bar = $("#bar");
  document.body.classList.toggle("no-song", !t);
  if (!t) { bar.innerHTML = ""; return; }
  const liked = state.liked.has(t.id);
  const panel = state.playerPos !== "bottom";
  bar.innerHTML = `
    <div class="bar-song">
      <div class="stage-mini-art">${coverFor(t)}</div>
      <div class="t"><div class="tname">${esc(t.name)}</div><div class="tartist">${esc(artistNames(t))}</div></div>
      <button class="icon-btn like ${liked ? "on" : ""}" data-action="like" data-id="${t.id}" aria-label="${liked ? "Unlike" : "Like"}">${icon(liked ? "heartFill" : "heart")}</button>
    </div>
    <div class="bar-mid">
      <div class="transport">
        <button class="icon-btn ${state.shuffle ? "on" : ""}" data-action="shuffle" title="Shuffle" aria-label="Shuffle" aria-pressed="${state.shuffle}">${icon("shuffle")}</button>
        <button class="icon-btn keep" data-action="prev" title="Previous" aria-label="Previous">${icon("prev")}</button>
        <button class="play-main" data-action="toggle-play" id="btn-play" aria-label="${state.playing ? "Pause" : "Play"}">${icon(state.playing ? "pause" : "play")}</button>
        <button class="icon-btn keep" data-action="next" title="Next" aria-label="Next">${icon("next")}</button>
        <button class="icon-btn ${state.repeat ? "on" : ""}" data-action="repeat" title="Repeat this song" aria-label="Repeat song" aria-pressed="${state.repeat}">${icon("repeat")}</button>
      </div>
      <div class="scrub"><span id="t-cur">0:00</span><div class="seek-wrap ${state.viz ? "viz-on" : ""}">${state.viz ? `<canvas class="seek-viz" id="viz-stage" aria-hidden="true"></canvas>` : ""}<input type="range" id="seek" min="0" max="1000" value="0" aria-label="Seek"></div><span id="t-dur">${fmt(t.duration_ms)}</span></div>
    </div>
    <div class="bar-end">
      ${panel ? "" : `<button class="icon-btn ${state.queuePop ? "on" : ""}" data-action="q-pop" title="Up next" aria-label="Up next" aria-pressed="${state.queuePop}">${icon("queue")}</button>`}
      <button class="icon-btn ${panel ? "on" : ""}" data-action="player-pos" data-id="${panel ? "bottom" : "side"}" title="${panel ? "Hide the panel on the right" : "Show the panel on the right"}" aria-label="Panel on the right" aria-pressed="${panel}">${icon("panel")}</button>
      <button class="icon-btn" data-action="np-open" title="Full screen (F)" aria-label="Full screen">${icon("expand")}</button>
      <div class="vol">${icon("volume")}<input type="range" id="volume" min="0" max="100" value="${state.volume}" aria-label="Volume" style="--p:${state.volume}%"></div>
    </div>`;
  Viz.attach($("#viz-stage"), "seek");
}

// ---------- full-screen player ----------
// Big cover, song, controls and what's next, like a TV view. In the app it uses
// real fullscreen (Rust: native.rs), so the Windows taskbar hides too. "Ring"
// swaps the cover for the round visualizer. Controls fade out when the mouse rests.
const np = { open: false, mode: "cover", idleTimer: 0, busy: null, deferred: false };
const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
const EASE = "cubic-bezier(.22,.9,.24,1)";
const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
// Waits until the window has stopped changing size (going in or out of real
// fullscreen takes Windows a few frames), so nothing jumps mid-animation.
async function windowSettled(maxMs = 600) {
  const t0 = performance.now();
  let w = innerWidth, h = innerHeight, still = 0;
  while (performance.now() - t0 < maxMs && still < 4) {
    await frame();
    if (innerWidth === w && innerHeight === h) still++; else { still = 0; w = innerWidth; h = innerHeight; }
  }
}
const stageCover = () => [...document.querySelectorAll(".stage-art .cover, .stage-mini-art .cover")].find((c) => c.offsetWidth);
// transform that moves/scales box b onto box a (both from getBoundingClientRect)
const flip = (a, b) => `translate(${a.left - b.left}px, ${a.top - b.top}px) scale(${a.width / b.width}, ${a.height / b.height})`;

async function openFull(mode = np.mode) {
  np.mode = mode;
  if (np.busy) await np.busy; // still closing: finish that first
  if (np.open) { renderFull(); npWake(); return; }
  np.open = true;
  let done;
  np.busy = new Promise((r) => (done = r));
  const el = document.createElement("div");
  el.className = "np entering";
  el.setAttribute("role", "dialog");
  el.setAttribute("aria-label", "Now playing");
  document.body.appendChild(el);
  el.addEventListener("mousemove", npWake);
  el.addEventListener("click", npWake);
  const from = stageCover();
  const r0 = from && from.getBoundingClientRect();
  // 1. the dark backdrop fades in first and hides the window while it goes fullscreen
  if (!calm()) await el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, easing: "ease-out" }).finished.catch(() => {});
  el.classList.remove("entering");
  try { tauri ? await tauri.invoke("set_fullscreen", { on: true }) : await document.documentElement.requestFullscreen(); } catch (_) { /* stays a full-window view */ }
  await windowSettled();
  if (!np.open) { done(); np.busy = null; return; }
  // 2. then the content: the cover glides up from the player, the rest rises in
  renderFull(true);
  if (!calm()) {
    const anims = [];
    const art = el.querySelector(".np-art");
    const fromNow = stageCover();
    const ra = (fromNow && fromNow.getBoundingClientRect()) || r0;
    if (ra && ra.width && art) {
      const r1 = art.getBoundingClientRect();
      anims.push(art.animate([{ transformOrigin: "0 0", transform: flip(ra, r1), opacity: 0.6 }, { transformOrigin: "0 0", transform: "none", opacity: 1 }], { duration: 560, easing: EASE }));
    } else if (art) anims.push(art.animate([{ opacity: 0, transform: "scale(.92)" }, { opacity: 1, transform: "none" }], { duration: 420, easing: EASE }));
    el.querySelectorAll(".np-top, .np-info, .np-bar").forEach((n, i) =>
      anims.push(n.animate([{ opacity: 0, transform: "translateY(16px)" }, { opacity: 1, transform: "none" }], { duration: 460, delay: 120 + i * 70, easing: EASE, fill: "backwards" })));
    const ring = el.querySelector(".np-ring");
    if (ring) anims.push(ring.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 500, delay: 200, easing: "ease-out", fill: "backwards" }));
    await Promise.all(anims.map((a) => a.finished.catch(() => {})));
  }
  done(); np.busy = null;
  if (np.deferred) renderFull(); // something changed while it animated
  npWake();
}
async function closeFull() {
  if (!np.open) return;
  if (np.busy) await np.busy; // let the opening finish so the two don't fight
  if (!np.open) return;
  np.open = false;
  clearTimeout(np.idleTimer);
  let done;
  np.busy = new Promise((r) => (done = r));
  const el = $(".np");
  if (el) {
    el.style.pointerEvents = "none";
    el.classList.remove("rest");
    // 1. controls and text fade away; the backdrop keeps covering the window
    if (!calm()) {
      const parts = [...el.querySelectorAll(".np-top, .np-info, .np-bar, .np-ring")];
      await Promise.all(parts.map((n) => n.animate([{ opacity: getComputedStyle(n).opacity }, { opacity: 0, transform: n.classList.contains("np-ring") ? "none" : "translateY(10px)" }], { duration: 160, easing: "ease-in", fill: "forwards" }).finished.catch(() => {})));
    }
  }
  // 2. leave fullscreen while still covered, wait for the window to settle
  try { tauri ? await tauri.invoke("set_fullscreen", { on: false }) : document.fullscreenElement && (await document.exitFullscreen()); } catch (_) { /* ignore */ }
  await windowSettled();
  // 3. the cover glides back into the player while the backdrop fades out
  if (el) {
    if (!calm()) {
      const art = el.querySelector(".np-art");
      const to = stageCover();
      // only the backdrop (.np::before) fades, so the flying cover stays solid
      const anims = [el.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 420, easing: "ease-in-out", fill: "forwards", pseudoElement: "::before" })];
      if (art && to) {
        const r1 = art.getBoundingClientRect(), r2 = to.getBoundingClientRect();
        to.style.visibility = "hidden"; // the flying cover lands exactly where this one sits
        anims.push(art.animate([{ transformOrigin: "0 0", transform: "none" }, { transformOrigin: "0 0", transform: flip(r2, r1) }], { duration: 420, easing: EASE, fill: "forwards" }));
        await anims[1].finished.catch(() => {});
        to.style.visibility = "";
      }
      await anims[0].finished.catch(() => {});
    }
    el.remove();
  }
  done(); np.busy = null;
}
function npWake() {
  const el = $(".np");
  if (!el) return;
  el.classList.remove("rest");
  clearTimeout(np.idleTimer);
  np.idleTimer = setTimeout(() => { if (!el.matches(":hover .np-bar:hover, :focus-within")) el.classList.add("rest"); }, 3000);
}
function renderFull(force) {
  const el = $(".np"), t = state.current;
  if (!el || (!np.open && !force)) return;
  // re-drawing while the cover flies would cut the animation short: do it after
  if (np.busy && !force) { np.deferred = true; return; }
  np.deferred = false;
  if (!t) { closeFull(); return; }
  const liked = state.liked.has(t.id);
  const nextUp = state.queue[0];
  // where the music comes from: the playlist, the Flow/mix name, or the radio's first song
  const from = state.context ? state.context.name : state.from || (state.radio ? state.radio.label || `Radio · ${state.radio.seed.name}` : "");
  const pct = t.duration_ms ? (state.position / t.duration_ms) * 100 : 0;
  el.dataset.mode = np.mode;
  el.innerHTML = `
    <canvas class="np-ring" aria-hidden="true"></canvas>
    <div class="np-top">
      <div class="np-from">${from ? `<span class="eyebrow">Playing from</span><b>${esc(from)}</b>` : ""}</div>
      <div class="np-top-actions">
        <button class="btn ${np.mode === "ring" ? "on" : ""}" data-action="np-mode" title="Switch between the cover and the visualizer">${icon("disc")}${np.mode === "ring" ? "Cover" : "Visualizer"}</button>
        <button class="icon-btn" data-action="np-close" title="Exit full screen (Esc)" aria-label="Exit full screen">${icon("shrink")}</button>
      </div>
    </div>
    <div class="np-main">
      <div class="np-art">${coverFor(t)}</div>
      <div class="np-info">
        <div class="np-title">${esc(t.name)}</div>
        <div class="np-artist">${esc(artistNames(t))}</div>
        <div class="np-actions">
          <button class="icon-btn like ${liked ? "on" : ""}" data-action="like" data-id="${t.id}" aria-label="${liked ? "Unlike" : "Like"}">${icon(liked ? "heartFill" : "heart")}</button>
          ${t.uri ? `<button class="icon-btn" data-action="add-to" data-id="${t.id}" title="Add to playlist" aria-label="Add to playlist">${icon("plus")}</button>` : ""}
        </div>
      </div>
    </div>
    <div class="np-bar">
      <div class="scrub"><span id="np-cur">${fmt(state.position)}</span><input type="range" id="np-seek" min="0" max="1000" value="${Math.round(pct * 10)}" style="--p:${pct}%" aria-label="Seek"><span>${fmt(t.duration_ms)}</span></div>
      <div class="np-controls">
        <div class="np-next">${nextUp ? `${coverFor(nextUp)}<div><span class="eyebrow">Up next</span><div class="tname">${esc(nextUp.name)}</div></div>` : ""}</div>
        <div class="transport">
          <button class="icon-btn ${state.shuffle ? "on" : ""}" data-action="shuffle" aria-label="Shuffle" aria-pressed="${state.shuffle}">${icon("shuffle")}</button>
          <button class="icon-btn keep" data-action="prev" aria-label="Previous">${icon("prev")}</button>
          <button class="play-main" data-action="toggle-play" aria-label="${state.playing ? "Pause" : "Play"}">${icon(state.playing ? "pause" : "play")}</button>
          <button class="icon-btn keep" data-action="next" aria-label="Next">${icon("next")}</button>
          <button class="icon-btn ${state.repeat ? "on" : ""}" data-action="repeat" aria-label="Repeat song" aria-pressed="${state.repeat}">${icon("repeat")}</button>
        </div>
        <div class="vol">${icon("volume")}<input type="range" id="np-volume" min="0" max="100" value="${state.volume}" aria-label="Volume" style="--p:${state.volume}%"></div>
      </div>
    </div>`;
  if (np.mode === "ring") Viz.attach(el.querySelector(".np-ring"), "radial");
}

function updateProgress() {
  const t = state.current;
  const dur = t ? t.duration_ms : 0;
  const pct = dur ? (state.position / dur) * 100 : 0;
  const seek = $("#seek");
  if (seek && !seek.matches(":active")) { seek.value = Math.round(pct * 10); seek.style.setProperty("--p", pct + "%"); }
  const cur = $("#t-cur");
  if (cur) cur.textContent = fmt(state.position);
  const ns = $("#np-seek");
  if (ns && !ns.matches(":active")) { ns.value = Math.round(pct * 10); ns.style.setProperty("--p", pct + "%"); }
  const nc = $("#np-cur");
  if (nc) nc.textContent = fmt(state.position);
  Viz.poke(); // the pulsing progress bar redraws even while paused
}

// Background colours follow the current song.
function applyTint() {
  const root = document.documentElement.style;
  const t = state.current;
  document.body.classList.toggle("tinted", !!(state.coverTint && t));
  if (!state.coverTint || !t) { ["--c1", "--c2", "--c3"].forEach((v) => root.removeProperty(v)); return; }
  const set = ([a, b, c]) => {
    root.setProperty("--c1", a); root.setProperty("--c2", b); root.setProperty("--c3", c);
  };
  const cached = coverColors.get(t.coverUrl || t.id);
  if (cached) { set(cached); return; }
  // until the cover is read (or if it can't be), use colours made from the song id
  const h = hue(t.id);
  set([`hsl(${h} 55% 30%)`, `hsl(${(h + 50) % 360} 50% 26%)`, `hsl(${(h + 320) % 360} 45% 24%)`]);
  if (t.coverUrl) readCoverColors(t.coverUrl).then((cols) => {
    if (cols && state.current === t && state.coverTint) set(cols);
  });
}

// ---- background colours from the album cover ----
const coverColors = new Map();
async function readCoverColors(url) {
  if (coverColors.has(url)) return coverColors.get(url);
  try {
    const img = new Image();
    img.crossOrigin = "anonymous"; // Spotify's image servers allow this, so we may read the pixels
    img.src = url;
    await img.decode();
    const c = document.createElement("canvas");
    c.width = c.height = 32;
    const ctx = c.getContext("2d", { willReadFrequently: true });
    ctx.drawImage(img, 0, 0, 32, 32);
    const px = ctx.getImageData(0, 0, 32, 32).data;
    // group pixels by hue, weighted by how colourful they are; keep the 3 strongest groups
    const bins = Array.from({ length: 24 }, () => ({ w: 0, h: 0, s: 0, l: 0 }));
    let grey = { w: 0, l: 0 };
    for (let i = 0; i < px.length; i += 4) {
      const [h, s, l] = rgbToHsl(px[i], px[i + 1], px[i + 2]);
      if (s < 0.18 || l < 0.08 || l > 0.92) { grey.w++; grey.l += l; continue; }
      const b = bins[Math.floor(h / 15) % 24];
      const w = s * (1 - Math.abs(l - 0.5));
      b.w += w; b.h += h * w; b.s += s * w; b.l += l * w;
    }
    const top = bins.filter((b) => b.w > 0.5).sort((a, b) => b.w - a.w).slice(0, 3)
      .map((b) => ({ h: b.h / b.w, s: b.s / b.w, l: b.l / b.w }));
    let cols;
    if (!top.length) cols = null; // black-and-white cover: keep the default colours
    else {
      while (top.length < 3) top.push({ ...top[0], h: (top[0].h + 25 * top.length) % 360 });
      // dark enough that white text stays readable
      cols = top.map((c, i) => `hsl(${Math.round(c.h)} ${Math.round(Math.min(70, c.s * 100))}% ${Math.round(Math.min(34, Math.max(18, c.l * 50)) - i * 3)}%)`);
    }
    coverColors.set(url, cols);
    return cols;
  } catch (e) {
    coverColors.set(url, null);
    return null;
  }
}
function rgbToHsl(r, g, b) {
  r /= 255; g /= 255; b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min, s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h * 60, s, l];
}

function syncPlayer() {
  trackListen();
  clearTimeout(syncPlayer.save); syncPlayer.save = setTimeout(saveSession, 1500);
  document.body.classList.toggle("playing", state.playing);
  document.body.classList.toggle("player-bottom", state.playerPos === "bottom");
  const radioOn = typeof WorldRadio !== "undefined" && WorldRadio.playing; // ui/worldradio.js
  Viz.setPlaying((state.playing || radioOn) && state.viz);
  if (state.current) Viz.setTrack(state.current.features);
  applyTint();
  renderStage();
}

// ---------- DJ planning (Rust when available) ----------
async function planMix(tracks) {
  if (!tracks.length) return { order: [], transitions: [] };
  if (tauri) {
    const res = await tauri.invoke("plan_mix", { tracks });
    const byId = Object.fromEntries(tracks.map((t) => [t.id, t]));
    return { order: res.order.map((id) => byId[id]), transitions: res.transitions };
  }
  return planMixFallback(tracks);
}

// Browser-only copy of the Rust logic in crates/kickgate-core/src/dj.rs (for UI work without the app).
function planMixFallback(tracks) {
  const keyDist = keyDistance;
  const bpmDist = (a, b) => Math.min(...[b, b * 2, b / 2].map((c) => Math.abs(a - c) / a * 100));
  const cost = (a, b) => bpmDist(a.bpm, b.bpm) + keyDist(a.key, b.key) * 4 + Math.abs(a.energy - b.energy) * 20;
  const pool = tracks.filter((t) => t.features), unknown = tracks.filter((t) => !t.features);
  if (!pool.length) return { order: unknown, transitions: [] };
  const order = [pool.shift()];
  while (pool.length) {
    const from = order[order.length - 1].features;
    let best = 0;
    pool.forEach((t, i) => { if (cost(from, t.features) < cost(from, pool[best].features)) best = i; });
    order.push(pool.splice(best, 1)[0]);
  }
  const known = order.length;
  order.push(...unknown);
  const transitions = order.slice(1, known).map((b, i) => {
    const fa = order[i].features, fb = b.features;
    const c = cost(fa, fb);
    const near = [fb.bpm, fb.bpm * 2, fb.bpm / 2].reduce((x, y) => (Math.abs(fa.bpm - y) < Math.abs(fa.bpm - x) ? y : x));
    return { from_id: order[i].id, to_id: b.id, crossfade_secs: Math.min(12, Math.max(4, 12 - c / 4)), tempo_ratio: bpmDist(fa.bpm, fb.bpm) <= 8 ? fa.bpm / near : 1 };
  });
  return { order, transitions };
}

// Tempo, key and energy come from Rust (src-tauri/src/features.rs: ReccoBeats,
// then Deezer), which remembers them on this computer.
var featureMap = new Map(); // var: spotifyTrack may run before this line
const featuresAsked = new Set();
async function loadFeatures(tracks) {
  tracks.forEach((t) => { if (!t.features && featureMap.has(t.id)) t.features = featureMap.get(t.id); });
  const need = tracks.filter((t) => t.uri && !t.features && !featuresAsked.has(t.id));
  if (!need.length || !tauri) return;
  need.forEach((t) => featuresAsked.add(t.id));
  for (let i = 0; i < need.length; i += 200) {
    const part = need.slice(i, i + 200);
    const got = await tauri.invoke("track_features", { songs: part.map((t) => ({ id: t.id, isrc: t.isrc || null, name: t.name, artist: (t.artists[0] && t.artists[0].name) || null })) })
      .catch((e) => { console.warn("[Kickgate] tempo lookup:", e); return {}; });
    for (const [id, f] of Object.entries(got)) featureMap.set(id, f);
    part.forEach((t) => { if (featureMap.has(t.id)) t.features = featureMap.get(t.id); });
    if (state.mixLoading) { state.mixProgress = Math.min(need.length, i + 200) + " / " + need.length; render(); }
  }
}
const djLists = () => [real.liked, ...(real.playlists || []), ...((real.home && real.home.mixes) || [])].filter((p) => p && !p.locked);
async function replan() {
  if (!state.mixSource && djLists().length) state.mixSource = djLists()[0].id;
  const src = playlistById(state.mixSource);
  if (state.mixLoading && replan.src === src) return; // already working on it
  replan.src = src;
  state.mix = null;
  if (!src) { render(); return; }
  state.mixLoading = true; state.mixProgress = "";
  render();
  if (src.real && !src.loaded) await loadPlaylistTracks(src).catch(() => {});
  const vis = visible(src.tracks).slice(0, 300);
  await loadFeatures(vis);
  if (replan.src !== src) return; // another playlist was picked meanwhile
  state.mix = await planMix(vis);
  state.mixLoading = false;
  render();
}

// Auto DJ: songs from Spotify play one after another, never blended or
// overlapped (Spotify's Developer Policy forbids apps to mix their songs).
// What Auto DJ does: the order (tempo, key, energy) and skipping a silent ending.
// Rust heard the song go silent near its end: move on instead of playing silence.
function onSongQuiet() {
  const t = state.current;
  if (!state.djMode || !t || !t.uri || !state.playing || state.context || state.repeat || !state.queue.length) return;
  if (t.duration_ms - state.position > 30000) return; // a quiet bit in the middle, not the end
  console.info("[Kickgate] song went quiet, skipping its silent ending");
  next(true);
}

// ---------- playback (simulated until librespot is wired up) ----------
function playTrack(t, upcoming = []) {
  if (t && t.uri && realSearch()) checkSaved([t]);
  if (isHidden(t)) { toast("This song is hidden by the AI filter"); return; }
  state.radio = null;
  state.context = null;
  state.from = "";
  real.resume = false;
  if (t.uri) { WebPlayer.unlock(); engine.play(t.uri); }
  if (state.current && state.current !== t) state.history.push(state.current);
  state.current = t;
  state.position = 0;
  state.playing = true;
  state.queue = upcoming.filter((x) => !isHidden(x));
  state.unshuffled = null;
  if (state.shuffle) shuffleQueue();
  syncPlayer();
  render();
}
// ---------- true shuffle ----------
// The order is decided in Rust (kickgate-core/src/shuffle.rs): truly random,
// every song once, never the same artist twice in a row when it can help it.
// The queue shows the real order, so "Up next" is what plays next.
async function shuffledOrder(list) {
  if (!tauri) { const a = list.slice(); for (let i = a.length - 1; i > 0; i--) { const j = Math.floor(Math.random() * (i + 1)); [a[i], a[j]] = [a[j], a[i]]; } return a; }
  const ids = await tauri.invoke("shuffle_order", { items: list.map((t) => ({ id: t.id, artist: (t.artists && t.artists[0] && t.artists[0].id) || "" })) });
  const byId = new Map(list.map((t) => [t.id, t]));
  return ids.map((id) => byId.get(id)).filter(Boolean);
}
async function shuffleQueue() {
  if (state.context || state.radio || state.queue.length < 2) return;
  const before = state.queue.slice();
  const order = await shuffledOrder(before).catch(() => null);
  if (!order || !state.shuffle || state.radio || state.context) return;
  const left = new Set(state.queue.map((t) => t.id)); // songs may have played meanwhile
  state.unshuffled = state.unshuffled || before;
  state.queue = order.filter((t) => left.has(t.id));
  saveSession();
  renderStage();
}
function unshuffleQueue() {
  if (!state.unshuffled) return;
  const left = new Set(state.queue.map((t) => t.id));
  state.queue = state.unshuffled.filter((t) => left.has(t.id));
  state.unshuffled = null;
  renderStage();
}
// ---------- learning from how you listen ----------
// Every song you hear is reported to Rust (src-tauri/src/storage.rs): how long you
// listened, whether you skipped it, finished it or like it, and (for radio songs)
// why it was picked. kickgate-core/src/taste.rs learns your taste from that.
const listen = { t: null, played: 0, lastPos: 0, ended: "other", source: "", why: null };
real.why = {}; // track id -> why the radio picked it
real.disliked = new Set(); // "artistId|trackId": songs removed from a mix or radio
const mixScope = () => (state.radio && !state.context ? state.radio.mixArtist || null : null);
function trackListen() {
  const cur = state.current;
  if (listen.t && listen.t !== cur) finishListen();
  if (cur && !listen.t) {
    aiCheck(cur);
    Object.assign(listen, { t: cur, played: 0, lastPos: 0, ended: "other", why: real.why[cur.id] || null,
      source: state.context ? "playlist" : state.radio ? (state.radio.isMix ? "mix" : "radio") : "other" });
  }
  if (listen.t === cur) listen.lastPos = Math.max(listen.lastPos, state.position || 0);
}
function finishListen() {
  const t = listen.t;
  listen.t = null;
  if (!t || !t.uri || !tauri || real.resume) return;
  const dur = t.duration_ms || 0;
  // Spotify playlists don't tell us why a song changed; reaching the end means it finished
  const ended = listen.ended === "other" && dur && listen.lastPos >= dur - 4000 ? "end" : listen.ended;
  const event = {
    track_id: t.id, artists: (t.artists || []).map((a) => a.id).filter(Boolean),
    played_ms: Math.min(listen.played, dur || listen.played), duration_ms: dur, ended,
    liked: state.liked.has(t.id), at: 0, source: listen.source, signals: listen.why,
  };
  tauri.invoke("rec_event", { event }).catch((e) => console.warn("[Kickgate] learn:", e));
  tauri.invoke("stats_note", { song: slimForRust(t) }).catch((e) => console.warn("[Kickgate] stats:", e));
}
window.addEventListener("beforeunload", () => finishListen());

// "Not for this mix": the song leaves the mix or radio you're in (also for the
// next time), and everywhere else it simply comes up less often.
function notForMix(id, scope) {
  if (!scope) return;
  const t = findTrack(id) || state.queue.find((q) => q.id === id) || (state.current && state.current.id === id ? state.current : null);
  if (!t) return;
  real.disliked.add(scope + "|" + id);
  if (tauri) tauri.invoke("rec_dislike", { trackId: id, artists: t.artists.map((a) => a.id), mixArtist: scope, on: true })
    .then((gone) => { if (gone) toast(`“${t.name}” is hidden everywhere for 30 days (removed 3 times)`); })
    .catch((e) => console.warn(e));
  const mix = ((real.home && real.home.mixes) || []).find((m) => m.artistId === scope);
  if (mix) mix.tracks = mix.tracks.filter((x) => x.id !== id);
  const here = mixScope() === scope;
  if (here) state.queue = state.queue.filter((q) => q.id !== id);
  toast(`Removed from ${mix ? `“${mix.name}”` : "this radio"}. It will come up less elsewhere too`);
  if (here && state.current && state.current.id === id) next();
  else { renderStage(); render(); }
}

// ---------- song radio ----------
// Plays songs in the same style after a song (decided in Rust: src-tauri/src/radio_build.rs and kickgate-core/src/radio.rs).
// Everything is decided in Rust (src-tauri/src/radio_build.rs): it asks
// ListenBrainz, Spotify's radio and Spotify search, looks at your playlists and
// what Kickgate learned about you, and sends back the songs to play.
const slimForRust = (t) => ({ id: t.id, uri: t.uri || "", name: t.name, artists: t.artists, album: typeof t.album === "string" ? t.album : "", duration_ms: t.duration_ms || 0, coverUrl: t.coverUrl || null });
async function buildRadio(seed, limit, anchor = null) {
  if (!tauri) return { songs: [], sources: [], why: {} };
  const lists = (real.playlists || []).slice(0, 12);
  await Promise.race([Promise.all(lists.filter((p) => !p.loaded).map((p) => loadPlaylistTracks(p).catch(() => {}))), new Promise((r) => setTimeout(r, 5000))]);
  const req = {
    seed: slimForRust(seed),
    anchor: anchor && anchor.uri ? slimForRust(anchor) : null,
    playlists: lists.filter((p) => p.loaded).map((p) => ({ tracks: p.tracks.map(slimForRust) })),
    liked: ((real.liked && real.liked.tracks) || []).slice(0, 500).map(slimForRust),
    topArtists: [...(real.topArtists || [])],
    exclude: [...[state.current, ...state.history, ...state.queue].filter(Boolean).map((t) => t.id), ...(real.recentIds || [])],
    allowlist: [...state.allowlist],
    seedArtist: mixScope(),
    limit,
  };
  const res = await tauri.invoke("radio_build", { req });
  res.songs.forEach((r) => Why.set(r.id, r.why)); // "Why this?" (kickgate-core/src/why.rs)
  if (res.need_token && !buildRadio.warned) { buildRadio.warned = true; toast("For better radio, add your free ListenBrainz token in Settings → Playback"); }
  const songs = res.songs.map((r) => ({
    id: r.id, uri: r.uri, name: r.name, artists: r.artists, album: r.album, duration_ms: r.duration_ms, coverUrl: r.cover_url,
    features: featureMap.get(r.id) || null, ai: r.artists.some((a) => real.blocked.has(a.id)) ? "blocked" : null,
  }));
  return { songs, sources: res.sources, why: Object.fromEntries(res.songs.map((r) => [r.id, r.signals])) };
}

async function startRadio(seed) {
  if (!realSearch() || !seed || !seed.uri) return;
  state.radio = { seed, mixArtist: seed.artists[0] && seed.artists[0].id, loading: true };
  state.queue = [];
  renderStage();
  try {
    await loadTaste();
    const { songs, sources, why } = await buildRadio(seed, 20);
    Object.assign(real.why, why);
    if (!state.radio || state.radio.seed !== seed) return; // something else started playing
    state.queue = songs;
    state.radio.source = sources.length ? sources.join(" + ") : "your Liked Songs (no style data for this artist yet)";
    if (!songs.length) toast("Could not find similar songs");
  } catch (e) {
    console.warn("[Kickgate] radio:", e);
    toast("Could not find similar songs");
  }
  if (state.radio && state.radio.seed === seed) state.radio.loading = false;
  renderStage();
}

// Your Spotify listening stats, used by the radio: most played artists and
// recently played songs. Loaded once; needs the newer web player permissions.
async function loadTaste() {
  if (real.tasteLoaded) return;
  real.tasteLoaded = true;
  real.topArtists = new Set();
  real.recentIds = [];
  const [top, recent] = await Promise.all([
    WebPlayer.get("/me/top/artists?limit=50&time_range=medium_term").catch((e) => { console.warn("[Kickgate] top artists:", e.message); return null; }),
    WebPlayer.get("/me/player/recently-played?limit=50").catch((e) => { console.warn("[Kickgate] recently played:", e.message); return null; }),
  ]);
  if (top) (top.items || []).forEach((a) => real.topArtists.add(a.id));
  if (recent) real.recentIds = (recent.items || []).filter((i) => i.track).map((i) => "sp-" + i.track.id);
  if (!top && !recent && !loadTaste.warned) { loadTaste.warned = true; toast("For a better radio, reconnect the web player in Settings (new permission)"); }
}

// When the radio queue runs low, add more songs like the one playing now,
// kept in the style of the song the radio started from (so it doesn't drift).
async function topUpRadio() {
  const r = state.radio;
  if (r && r.flow) return Flow.topUp(); // Flow keeps its own mood and style (ui/flow.js)
  if (!r || r.loading || state.queue.length > 3 || !state.current || !state.current.uri) return;
  r.loading = true;
  try {
    const { songs, why } = await buildRadio(state.current, 15, r.seed);
    Object.assign(real.why, why);
    if (state.radio === r) state.queue.push(...songs);
  } catch (e) { console.warn("[Kickgate] radio top-up:", e); }
  r.loading = false;
  renderStage();
}

async function playList(list, startIndex = 0, forceDj = false) {
  let vis = visible(list);
  if (!vis.length) return;
  let plan = null;
  if (!DJ_SOON && (state.djMode || forceDj)) {
    await loadFeatures(vis);
    if (vis.filter((t) => t.features).length >= 3) {
      plan = await planMix(vis); // Auto DJ: reorder so it flows like a DJ set
      vis = plan.order;
      startIndex = 0;
      if (forceDj) toast("Playing as a DJ mix");
    } else if (forceDj) toast("Not enough tempo data for these songs yet, playing normally");
  }
  if (state.shuffle && !plan && startIndex === 0 && vis.length > 1) vis = await shuffledOrder(vis).catch(() => vis); // start on a random song too
  playTrack(vis[startIndex], vis.slice(startIndex + 1));
}
function next(auto = false) {
  if (!state.current) return;
  if (listen.t === state.current) listen.ended = auto ? "end" : "next";
  if (state.context) { if (!auto) WebPlayer.nextTrack(); return; } // Spotify plays the playlist
  if (auto && state.repeat) { state.position = 0; if (state.current.uri) engine.play(state.current.uri); updateProgress(); return; }
  if (!state.queue.length) {
    // Out of songs: Flow fetches more of the same; anything else keeps going with songs like the last one (like a radio).
    if (state.radio && state.radio.flow && !state.radio.loading) { const cur = state.current; Flow.topUp().then(() => { if (state.current === cur && state.queue.length) next(); }); }
    else if (realSearch() && state.current.uri && !(state.radio && state.radio.loading)) {
      const seed = state.current;
      startRadio(seed).then(() => { if (state.current === seed && state.queue.length) next(); });
    }
    state.playing = false; state.position = 0; syncPlayer(); render(); return;
  }
  const [t] = state.queue.splice(0, 1); // with shuffle on the queue is already in random order
  state.history.push(state.current);
  state.current = t;
  state.position = 0;
  state.playing = true;
  if (t.uri) engine.play(t.uri);
  else if (tauri && real.account) engine.pause();
  topUpRadio();
  syncPlayer();
  render();
}
function prev() {
  if (!state.current) return;
  if (state.context) { WebPlayer.previousTrack(); return; }
  if (state.position > 3000 || !state.history.length) { state.position = 0; if (state.current.uri) engine.seek(0); updateProgress(); return; }
  state.queue.unshift(state.current);
  state.current = state.history.pop();
  state.position = 0;
  state.playing = true; // the previous song starts playing, even if this one was paused
  real.resume = false;
  if (state.current.uri) engine.play(state.current.uri);
  syncPlayer();
  render();
}

function togglePlay() {
  if (!state.current) return;
  if (real.resume && state.current.uri && !state.playing) {
    // carry on from where the last session stopped
    if (!WebPlayer.ready) { toast("The web player isn't ready yet"); return; }
    real.resume = false;
    WebPlayer.unlock();
    state.playing = true;
    if (state.context) WebPlayer.play({ context: state.context.uri, offset: state.current.uri }, state.position).catch((e) => toast(String(e)));
    else engine.play(state.current.uri, state.position);
    syncPlayer(); render();
    return;
  }
  state.playing = !state.playing;
  if (state.current.uri) state.playing ? engine.resume() : engine.pause();
  syncPlayer();
  render();
}

setInterval(() => {
  trackListen();
  if (!state.playing || !state.current) return;
  if (listen.t === state.current) listen.played += 1000;
  state.position += 1000;
  if (state.position % 5000 < 1000) saveSession();
  if (state.position >= state.current.duration_ms) {
    if (!state.current.uri) next(true);
    else if (state.context) { state.position = state.current.duration_ms; updateProgress(); }
    else {
      // Real songs: the web player usually tells us when the song ended. If it
      // stays quiet for 3 seconds after the end, move on anyway.
      state.position = state.current.duration_ms; updateProgress();
      real.overrun = (real.overrun || 0) + 1;
      if (real.overrun >= 3) { real.overrun = 0; console.info("[Kickgate] song ended (no end event), playing next"); next(true); }
    }
  } else updateProgress();
}, 1000);

// ---------- routing ----------
function route() {
  let [name, arg] = (location.hash.replace(/^#\//, "") || "home").split("/");
  if (name === "filter") { name = "settings"; arg = "ai"; }
  if (name === "now") name = "home";
  if (!views[name]) name = "home";
  return { name, arg: arg ? decodeURIComponent(arg) : "" };
}

function renderNav(active) {
  const items = [["home", "Home"], ["flow", "Flow"], ["search", "Search"], ["radio", "Radio"], ["stats", "Stats"], ["dj", "DJ Mix"]];
  $("#nav").innerHTML = items.map(([id, label]) => `<a href="#/${id}" class="${id === active ? "active" : ""}" ${id === active ? 'aria-current="page"' : ""}>${label}${id === "dj" ? `<span class="soon-tag">soon</span>` : ""}</a>`).join("");
  document.querySelectorAll(".top-actions [data-route]").forEach((a) => a.classList.toggle("on", a.dataset.route === active));
  renderSideLists(active);
  const blocked = real.blocklist.length;
  const shield = $("#shield");
  shield.classList.toggle("off", !state.hideAi);
  shield.innerHTML = `${icon("shield")}<span>${state.hideAi ? `AI filter on${blocked ? ` · ${blocked}` : ""}${state.strict ? " · strict" : ""}` : "AI filter off"}</span>`;
}
// Your playlists, always in reach on the left (the Library page shows them as covers).
function renderSideLists(active) {
  const box = $("#side-lists");
  if (!box) return;
  const r = route();
  const on = (id) => (r.name === "playlist" && r.arg === id ? "active" : "");
  const row = (p) => `<a href="#/playlist/${esc(p.id)}" class="${on(p.id)}" title="${esc(p.name)}"><span class="n">${esc(p.name)}</span>${p.total ? `<span class="c">${p.total}</span>` : ""}</a>`;
  const lists = usingReal() ? real.playlists : [];
  box.innerHTML = `
    <div class="side-head"><a href="#/library" class="${active === "library" ? "active" : ""}">Library</a>${usingReal() ? `<button class="icon-btn" data-action="new-playlist" title="New playlist" aria-label="New playlist">${icon("plus")}</button>` : ""}</div>
    ${real.liked ? row(real.liked) : ""}
    ${lists.map(row).join("")}
    ${!usingReal() ? `<p class="side-empty">${realSearch() ? "Loading your playlists…" : "Your playlists show up here once Spotify is connected."}</p>` : ""}`;
}

// Long lists (Liked Songs can be 1000+ songs) are shown 150 rows at a time;
// more appear as you scroll down, so the page stays quick.
const ROWS_STEP = 150;
const rowsShown = {};
const windowed = (list, id) => list.slice(0, rowsShown[id] || ROWS_STEP);
const moreRows = (list, id) => (list.length > (rowsShown[id] || ROWS_STEP) ? `<div class="more-rows faint" style="padding:16px;text-align:center;font-size:12px">Scroll for more songs…</div>` : "");
let moreQueued = false;
document.addEventListener("scroll", (e) => {
  const v = e.target;
  if (moreQueued || !v || v.id !== "view" || !v.querySelector(".more-rows")) return;
  if (v.scrollTop + v.clientHeight < v.scrollHeight - 800) return;
  const r = route();
  if (r.name !== "playlist") return;
  moreQueued = true;
  requestAnimationFrame(() => { rowsShown[r.arg] = (rowsShown[r.arg] || ROWS_STEP) + ROWS_STEP; moreQueued = false; render(); });
}, true);

function render() {
  const r = route();
  const main = $("#view");
  const scroll = main.scrollTop;
  main.innerHTML = r.name === "playlist" ? views.playlist(r.arg) : r.name === "settings" ? views.settings(r.arg) : views[r.name]();
  main.scrollTop = scroll;
  renderNav(r.name);
}

window.addEventListener("hashchange", () => {
  if (route().name === "stats") real.stats = {}; // count again with the newest listens
  $("#view").scrollTop = 0;
  if (!DJ_SOON && route().name === "dj" && !state.mix && !state.mixLoading) replan();
  render();
});

// ---------- events ----------
document.addEventListener("click", (e) => {
  const el = e.target.closest("[data-action]");
  if (!el) return;
  const { action, id } = el.dataset;
  if (["like", "dj-play", "play-list"].includes(action) && el.closest(".card, tr, .tile")) { e.stopPropagation(); e.preventDefault(); }
  switch (action) {
    case "search-again": searchFor(searchHistory.queries[+el.dataset.index] || ""); break;
    case "forget-query": e.stopPropagation(); searchHistory.queries.splice(+el.dataset.index, 1); saveHistory(); render(); break;
    case "forget-song": e.stopPropagation(); searchHistory.songs = searchHistory.songs.filter((x) => x.id !== id); saveHistory(); render(); break;
    case "clear-history": searchHistory.queries = []; searchHistory.songs = []; saveHistory(); render(); toast("Search history cleared"); break;
    case "play-track": {
      const t = findTrack(id);
      if (!t) break;
      if (state.current && state.current.id === id) { togglePlay(); break; }
      if (el.dataset.context === "search") { rememberQuery(state.search); rememberSong(t); playTrack(t); startRadio(t); break; }
      if (el.dataset.context === "search-history") { rememberSong(t); playTrack(t); startRadio(t); render(); break; }
      const lp = el.dataset.context && playlistById(el.dataset.context);
      if (lp && lp.locked) { playContext(lp, t.uri); break; }
      if (lp && lp.isMix) { playMix(lp, visible(lp.tracks).indexOf(t)); break; }
      const ctx = lp && lp.tracks;
      if (ctx) { const vis = visible(ctx); playTrack(t, vis.slice(vis.indexOf(t) + 1)); state.from = lp.name; renderStage(); }
      else playTrack(t);
      break;
    }
    case "play-list": { const m = playlistById(id); if (m && m.isMix) { playMix(m); toast(`Playing ${m.name}`); break; } withTracks(id, async (t) => { await playList(t); if (m && !state.context) { state.from = m.name; saveSession(); renderStage(); } }); break; }
    case "dj-play": withTracks(id, (t) => playList(t, 0, true)); break;
    case "shuffle-list": state.shuffle = true; saveSettings(); withTracks(id, (t) => playList(t)); toast("Shuffle on: truly random, every song once"); break;
    case "open-playlist": location.hash = `#/playlist/${id}`; break;
    case "open-dj": e.preventDefault(); state.mixSource = id; state.mix = null; if (route().name === "dj") replan(); else location.hash = "#/dj"; break;
    case "play-mix": if (state.mix && state.mix.order.length) { playTrack(state.mix.order[0], state.mix.order.slice(1)); state.from = "DJ mix"; renderStage(); toast("Playing DJ mix"); } break;
    case "play-mix-from": if (state.mix) { const i = +el.dataset.index; playTrack(state.mix.order[i], state.mix.order.slice(i + 1)); state.from = "DJ mix"; renderStage(); } break;
    case "replan": replan(); break;
    case "home-filter": state.homeFilter = id; render(); break;
    case "like": toggleLike(id); break;
    case "q-remove": e.stopPropagation(); state.queue.splice(+el.dataset.index, 1); renderStage(); break;
    case "q-clear": state.queue = []; if (state.radio) state.radio.loading = false; renderStage(); break;
    case "q-view": state.queueView = id; saveSettings(); renderStage(); break;
    case "q-pop": state.queuePop = !state.queuePop; renderStage(); break;
    case "not-for-mix": e.stopPropagation(); notForMix(id, el.dataset.scope || mixScope()); break;
    case "new-playlist": openNewPlaylist(el.dataset.add || ""); break;
    case "create-playlist": createPlaylist(); break;
    case "edit-playlist": openEditPlaylist(id); break;
    case "save-details": saveDetails(id); break;
    case "delete-playlist": openModal(`<h2>Delete “${esc(playlistById(id).name)}”?</h2><p class="lede">It disappears from your Spotify library. Spotify keeps it for a while, so it can be restored on spotify.com if you change your mind.</p>
      <div class="modal-actions"><button class="btn" data-action="close-modal">Cancel</button><button class="btn danger" data-action="confirm-delete" data-id="${id}">Delete</button></div>`); break;
    case "confirm-delete": deletePlaylist(id); break;
    case "save-playlist": setSaved(id, true); break;
    case "unsave-playlist": setSaved(id, false); break;
    case "add-to": openAddTo(id); break;
    case "add-to-playlist": addToPlaylist(el.dataset.track, id); break;
    case "remove-from": removeFromPlaylist(id, el.dataset.context); break;
    case "close-modal": closeModal(); break;
    case "toggle-play": togglePlay(); break;
    case "viz-full": openFull("ring"); break;
    case "np-open": openFull("cover"); break;
    case "home-song": { const t = findTrack(id); if (!t) break; if (state.current && state.current.id === id) { togglePlay(); break; } playTrack(t); startRadio(t); break; }
    case "artist-radio": {
      const pool = [...homeTracks.values()].filter((t) => t.artists.some((a) => a.id === id));
      const t = pool[0];
      if (!t) { toast("Play something by this artist first"); break; }
      playTrack(t); startRadio(t); break;
    }
    case "player-pos": {
      const go = () => { state.playerPos = id; state.queuePop = false; saveSettings(); syncPlayer(); render(); };
      // smooth morph between the two layouts where the browser supports it
      document.startViewTransition && !matchMedia("(prefers-reduced-motion: reduce)").matches ? document.startViewTransition(go) : go();
      break;
    }
    case "np-close": e.stopPropagation(); closeFull(); break;
    case "np-mode": e.stopPropagation(); np.mode = np.mode === "ring" ? "cover" : "ring"; renderFull(); break;
    case "next": next(); break;
    case "prev": prev(); break;
    case "shuffle":
      state.shuffle = !state.shuffle; saveSettings();
      if (state.shuffle) { shuffleQueue(); if (state.context) toast("Spotify picks the order of this playlist"); else if (state.radio) toast("Shuffle is on for your next playlist; radio keeps its order"); }
      else unshuffleQueue();
      renderStage(); break;
    case "repeat": state.repeat = !state.repeat; saveSettings(); renderStage(); toast(state.repeat ? "Repeating this song" : "Repeat off"); break;
    case "dj-mode": state.djMode = !state.djMode; saveSettings(); renderStage(); render(); toast(state.djMode ? "Auto DJ on: every playlist plays as a DJ mix" : "Auto DJ off"); break;
    case "jump": { if (state.context) { toast("Spotify picks the order for this playlist"); break; } const i = +el.dataset.index; state.history.push(state.current); state.queue.splice(0, i); const [t] = state.queue.splice(0, 1); state.current = t; state.position = 0; state.playing = true; if (t.uri) engine.play(t.uri); topUpRadio(); syncPlayer(); render(); break; }
    case "show-ai": state.hideAi = false; saveSettings(); pushFilterSettings(); render(); break;
    case "hide-ai": state.hideAi = true; saveSettings(); pushFilterSettings(); render(); break;
    case "allow": closeModal(); filterSet("allow", id, artistNameById(id), "", true).then(() => toast("Marked as a real artist: their songs show again")); break;
    case "unallow": filterSet("allow", id, "", "", false); break;
    case "song-menu": e.stopPropagation(); openSongMenu(id); break;
    case "hide-song": { const t = real.menuSong; closeModal(); if (t) filterSet("hidden_track", t.id, t.name, artistNames(t), true).then(() => toast(`“${t.name}” is hidden forever`)); break; }
    case "hide-artist": { const t = real.menuSong; const a = t && t.artists.find((x) => x.id === id); closeModal(); if (a) filterSet("hidden_artist", a.id, a.name, "", true).then(() => toast(`${a.name} is hidden forever`)); break; }
    case "unhide-song": filterSet("hidden_track", id, "", "", false).then(() => toast("Song shows again")); break;
    case "unhide-artist": filterSet("hidden_artist", id, "", "", false).then(() => toast("Artist shows again")); break;
    case "unreport": filterSet("report", id, "", "", false).then(() => toast("Report removed")); break;
    case "report-start": openReport(id); break;
    case "report-send": sendReport(id); break;
    case "evidence": if (tauri) call("open_evidence", { artistId: id }).catch(() => {}); break;
    case "stats-range": state.statsRange = id; loadStats(); render(); break;
    case "login": case "setup": Setup.open(real.account && !real.notPremium ? "client" : "welcome"); break;
    case "web-login": webLogin(); break;
    case "rec-forget": {
      if (!tauri) break;
      if (el.dataset.sure !== "1") { el.dataset.sure = "1"; el.textContent = "Sure? Click again"; break; }
      tauri.invoke("rec_forget").then(() => { real.learned = { listens: 0, disliked: 0 }; real.disliked.clear(); toast("Kickgate forgot what it learned. It starts learning again from now"); render(); }).catch((err) => toast(String(err)));
      break;
    }
    case "lb-save": {
      const v = $("#lb-token").value.trim();
      call("lb_set_token", { token: v }).then(() => { real.lbToken = !!v; toast(v ? "ListenBrainz token saved" : "ListenBrainz token removed"); render(); }).catch(() => {});
      break;
    }
    case "logout": call("spotify_logout").then(() => { real.account = null; real.notPremium = false; toast("Logged out"); render(); }).catch(() => {}); break;
  }
});

document.addEventListener("change", (e) => {
  const s = e.target.dataset.setting;
  if (s) {
    state[s] = e.target.checked;
    saveSettings();
    if (s === "hideAi" || s === "strict") { state.mix = null; pushFilterSettings(); if (route().name === "dj") replan(); }
    if (s === "normalize" && tauri) call("set_normalize", { on: state.normalize }).catch(() => {});
    if (s === "viz" || s === "djMode") listenToSpeakers(needSpeakers());
    syncPlayer();
    render();
  }
  if (e.target.id === "mix-source") { state.mixSource = e.target.value; replan(); }
  if ((e.target.id === "seek" || e.target.id === "np-seek") && state.current && state.current.uri) engine.seek(state.position);
});

document.addEventListener("input", (e) => {
  const el = e.target;
  if (el.id === "top-search") {
    state.search = el.value;
    if (realSearch()) {
      clearTimeout(runSearch.timer);
      const q = el.value.trim();
      // wait until typing pauses, and skip 1-letter searches: Spotify limits how many we may do
      // wait until typing pauses, so "metallica" is one search, not five
      if (q.length >= 2) runSearch.timer = setTimeout(() => runSearch(q), 750);
    }
    if (route().name !== "search") location.hash = "#/search"; else render();
  }
  if ((el.id === "seek" || el.id === "np-seek") && state.current) {
    state.position = Math.round((el.value / 1000) * state.current.duration_ms);
    el.style.setProperty("--p", el.value / 10 + "%");
    updateProgress();
  }
  if (el.id === "volume" || el.id === "np-volume") {
    state.volume = +el.value;
    clearTimeout(saveSettings.t); saveSettings.t = setTimeout(saveSettings, 400);
    el.style.setProperty("--p", el.value + "%");
    if (tauri && real.account) engine.volume(state.volume / 100);
  }
  if (el.id === "client-id") state.clientId = el.value.trim();
});

document.addEventListener("keydown", (e) => {
  const typing = ["INPUT", "SELECT", "TEXTAREA"].includes(document.activeElement.tagName);
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") { e.preventDefault(); $("#top-search").focus(); }
  else if (e.code === "Space" && !typing) { e.preventDefault(); togglePlay(); }
  else if (e.key === "Escape" && document.querySelector(".modal-wrap")) closeModal();
  else if (e.key === "Escape" && np.open) closeFull();
  else if ((e.key === "f" || e.key === "F" || e.key === "F11") && !typing && !e.ctrlKey && !e.metaKey && (state.current || (typeof WorldRadio !== "undefined" && WorldRadio.station))) { e.preventDefault(); np.open ? closeFull() : openFull(); }
  else if (e.key === "Escape" && document.activeElement.id === "top-search") document.activeElement.blur();
  else if (e.key === "Enter" && document.activeElement.id === "pl-name") { const b = document.querySelector('.modal [data-action="create-playlist"], .modal [data-action="save-details"]'); if (b) b.click(); }
  else if (e.key === "Enter" && document.activeElement.id === "top-search") rememberQuery(document.activeElement.value);
});

// Events from the Rust player keep the interface in sync with what you actually hear.
// The visualizer follows the real sound: Rust listens to the speakers (see src-tauri/src/viz.rs).
// Rust listens to the speakers for the visualizer and to hear when a song goes quiet (Auto DJ).
const needSpeakers = () => !!(state.viz || state.djMode);
function listenToSpeakers(on) {
  if (!tauri) return;
  if (!on) { tauri.invoke("viz_stop").catch(() => {}); return; }
  tauri.invoke("viz_start")
    .then(() => console.info("[Kickgate] visualizer follows the real sound"))
    .catch((err) => console.warn("[Kickgate] visualizer can't hear the sound, using the simulated one:", err));
}

function listenToPlayer() {
  if (!tauriEvents) return;
  tauriEvents.listen("viz-levels", ({ payload }) => Viz.feed(payload));
  tauriEvents.listen("song-quiet", onSongQuiet);
  tauriEvents.listen("player", ({ payload: ev }) => {
    const cur = state.current;
    if (!cur || !cur.uri || (ev.uri && ev.uri !== cur.uri)) return;
    if (ev.kind === "playing") { state.playing = true; state.position = ev.position_ms; syncPlayer(); }
    else if (ev.kind === "paused") { state.playing = false; state.position = ev.position_ms; syncPlayer(); }
    else if (ev.kind === "position") { state.position = ev.position_ms; updateProgress(); }
    else if (ev.kind === "end_of_track") next(true);
    else if (ev.kind === "unavailable") { toast("Spotify refused to play this song on this account"); next(true); }
  });
}

async function webLogin() {
  try { await call("web_login", { clientId: state.clientId }); toast("Web player connected, starting it…"); if (!(await Setup.afterLogin())) { real.notPremium = true; Setup.open("premium"); } }
  catch (_) { /* toast already shown */ }
}

// Starts Spotify's web player after login. If it fails, librespot is used instead.
async function startWebPlayer() {
  if (!tauri || real.web === "starting" || WebPlayer.ready) return;
  real.web = "starting"; render();
  try {
    await WebPlayer.start({ state: onWebState, error: (m) => { console.warn("[Kickgate]", m); if (/^account error/i.test(m)) { real.notPremium = true; Setup.open("premium"); render(); } else toast("Web player: " + m); } });
    real.web = "ready";
    toast("Spotify web player is ready");
    if (state.search.trim()) runSearch(state.search.trim());
    loadLibrary();
  } catch (e) {
    real.web = "failed: " + (e && e.message ? e.message : e);
    console.warn("[Kickgate]", real.web);
    toast("Web player " + real.web);
  }
  render();
}

function onWebState(s) {
  if (state.context) { onContextState(s); return; }
  const cur = state.current;
  if (!cur || !cur.uri) return;
  const tr = s.track_window && s.track_window.current_track;
  const id = cur.uri.split(":").pop();
  const same = (x) => x && (x.uri === cur.uri || x.id === id || (x.linked_from && x.linked_from.uri === cur.uri));
  if (tr && !same(tr)) return;
  // The song ended: it stops at 0 right after being close to the end. The web
  // player sends few updates, so also trust our own clock for "close to the end".
  if (real.lastUri !== cur.uri) { real.lastUri = cur.uri; real.lastPos = 0; } // new song
  const nearEnd = Math.max(real.lastPos, state.position) > cur.duration_ms - 4000;
  if (s.paused && (s.position === 0 || s.position >= cur.duration_ms - 1500) && nearEnd) { real.lastPos = 0; real.overrun = 0; console.info("[Kickgate] song ended, playing next"); next(true); return; }
  real.lastPos = s.position;
  real.overrun = 0;
  state.playing = !s.paused;
  state.position = s.position;
  syncPlayer();
}

// No browser right-click menu outside text fields (Rust also turns it off in WebView2).
document.addEventListener("contextmenu", (e) => { if (!e.target.closest("input, textarea")) e.preventDefault(); });
document.addEventListener("dragstart", (e) => { if (e.target.tagName === "IMG") e.preventDefault(); });

// Reorder the queue by dragging songs.
let qDrag = null;
const qRow = (e) => e.target.closest && e.target.closest(".upnext .q-row[draggable]");
document.addEventListener("dragstart", (e) => {
  const r = qRow(e);
  if (!r) return;
  qDrag = +r.dataset.index;
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", String(qDrag));
  requestAnimationFrame(() => r.classList.add("dragging"));
});
document.addEventListener("dragover", (e) => {
  const r = qRow(e);
  if (qDrag === null || !r) return;
  e.preventDefault();
  const after = e.clientY > r.getBoundingClientRect().top + r.offsetHeight / 2;
  document.querySelectorAll(".q-row.drop-before, .q-row.drop-after").forEach((x) => x.classList.remove("drop-before", "drop-after"));
  r.classList.add(after ? "drop-after" : "drop-before");
});
document.addEventListener("drop", (e) => {
  const r = qRow(e);
  if (qDrag === null || !r) return;
  e.preventDefault();
  let to = +r.dataset.index + (r.classList.contains("drop-after") ? 1 : 0);
  const [song] = state.queue.splice(qDrag, 1);
  if (to > qDrag) to--;
  state.queue.splice(to, 0, song);
  qDrag = null;
  renderStage();
});
document.addEventListener("dragend", () => {
  qDrag = null;
  document.querySelectorAll(".q-row.dragging, .q-row.drop-before, .q-row.drop-after").forEach((x) => x.classList.remove("dragging", "drop-before", "drop-after"));
});

// ---------- start ----------
async function start() {
  document.querySelectorAll("[data-icon]").forEach((el) => (el.outerHTML = icon(el.dataset.icon)));
  if (tauri) {
    try { state.version = (await tauri.invoke("app_info")).version; } catch (err) { console.error(err); }
    tauri.invoke("get_normalize").then((on) => { state.normalize = on; }).catch(() => {});
    tauri.invoke("lb_has_token").then((has) => { real.lbToken = has; }).catch(() => {});
    tauri.invoke("filter_snapshot").then(applyFilter).catch((err) => console.warn(err));
    // newest community list from GitHub (new AI artists without a new app version)
    tauri.invoke("blocklist_refresh").then(applyFilter).catch((err) => console.warn("[Kickgate] blocklist update:", err));
    tauri.invoke("rec_disliked").then((list) => list.forEach((d) => real.disliked.add(d.mix_artist + "|" + d.track_id))).catch(() => {});
    listenToPlayer();
    if (needSpeakers()) listenToSpeakers(true);
    // Set up before (own Spotify app saved)? Then log in silently. If not, show the setup wizard.
    tauri.invoke("setup_status").then(async (st) => {
      if (st.connected) {
        state.clientId = st.client_id;
        if (!(await Setup.afterLogin())) { real.notPremium = true; Setup.open("premium"); }
        return;
      }
      // older login (librespot only): keep it, the wizard then only asks for the Client ID
      const acc = await tauri.invoke("spotify_restore").catch((err) => { console.warn(err); return null; });
      if (acc) { real.account = acc; render(); }
      Setup.open(acc ? "client" : "welcome");
    }).catch((err) => console.warn(err));
  }
  else if (location.hash === "#/setup") Setup.open(); // preview the wizard in a normal browser
  if (!DJ_SOON && route().name === "dj") replan();
  syncPlayer();
  render();
}
start();
