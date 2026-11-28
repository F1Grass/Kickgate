// Kickgate interface. Uses example data from mock.js for now.
// When running inside the app, Rust functions are called through Tauri;
// when the page is opened in a normal browser (for quick UI work), a JS fallback is used.

const M = window.MOCK;
const tauri = window.__TAURI__ ? window.__TAURI__.core : null;

const state = {
  current: null,
  playing: false,
  position: 0, // ms
  volume: 70,
  queue: [],
  history: [],
  shuffle: false,
  djMode: false, // Auto DJ: every playlist plays as a DJ mix (reordered + blended)
  hideAi: true,
  strict: false,
  liked: new Set(["t1", "t4", "t8"]),
  allowlist: new Set(),
  mix: null,
  mixSource: "p1",
  clientId: "",
  blur: true,
  tint: true,
  viz: true,
};

// ---------- helpers ----------
const $ = (sel) => document.querySelector(sel);
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const fmt = (ms) => { const s = Math.floor(ms / 1000); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };
const artistNames = (t) => t.artists.map((a) => a.name).join(", ");
const keyName = (k) => `${k.number}${k.major ? "B" : "A"}`;

function hue(str) { let h = 2166136261; for (const c of str) { h ^= c.charCodeAt(0); h = Math.imul(h, 16777619); } return (h >>> 0) % 360; }
function cover(seed, label) {
  const h = hue(seed);
  const initials = esc(label.split(/\s+/).slice(0, 2).map((w) => w[0]).join("").toUpperCase());
  return `<div class="cover" style="background:linear-gradient(135deg,hsl(${h} 70% 45%),hsl(${(h + 60) % 360} 65% 25%))">${initials}</div>`;
}

function aiStatus(t) {
  if (t.artists.some((a) => state.allowlist.has(a.id))) return null;
  return t.ai;
}
function isHidden(t) {
  const s = aiStatus(t);
  if (!state.hideAi) return false;
  return s === "blocked" || (s === "suspicious" && state.strict);
}
const visible = (list) => list.filter((t) => !isHidden(t));

function toast(msg) {
  const el = $("#toast");
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => (el.hidden = true), 2200);
}

// ---------- views ----------
const views = {
  home() {
    const hour = new Date().getHours();
    const greet = hour < 12 ? "Good morning" : hour < 18 ? "Good afternoon" : "Good evening";
    const blocked = M.tracks.filter((t) => t.ai === "blocked").length;
    const t = state.current || M.recent[0];
    return `
      <section class="hero glass">
        <div>
          <span class="chip ok">● Premium</span>
          <h1 class="grad" style="margin-top:12px">${greet}, ${esc(M.user.name)}</h1>
          <p class="sub">Real music only. ${blocked} AI songs kept out of your feed this week.</p>
          <div class="hero-actions">
            <button class="btn glow" data-action="play-list" data-id="p4">▶ Play Kickgate Discover</button>
            <button class="btn ghost" data-action="open-dj" data-id="p1">◎ DJ mix Night Drive</button>
          </div>
        </div>
        <a class="hero-viz" href="#/now" title="Now playing">
          <canvas id="viz-hero"></canvas>
          ${cover(t.id, t.name)}
        </a>
      </section>
      <h2>Recently played</h2>
      <div class="row">${M.recent.map(trackCard).join("")}</div>
      <h2>Made for you</h2>
      <div class="row">${M.playlists.map(playlistCard).join("")}</div>
      <h2>Mix it like a DJ</h2>
      <div class="row">${M.playlists.slice(0, 3).map((p) => `
        <div class="card" data-action="open-dj" data-id="${p.id}">
          ${cover(p.id + "dj", "◎ " + p.name)}
          <div class="title">${esc(p.name)} · DJ Mix</div>
          <div class="meta">Blended by tempo, key and energy</div>
        </div>`).join("")}</div>`;
  },

  search(query = "") {
    const q = query.trim().toLowerCase();
    let results = "";
    if (q) {
      const found = visible(M.tracks).filter((t) => (t.name + " " + artistNames(t) + " " + t.album).toLowerCase().includes(q));
      const hiddenCount = M.tracks.filter((t) => isHidden(t) && (t.name + " " + artistNames(t)).toLowerCase().includes(q)).length;
      results = `
        ${hiddenCount ? `<div class="notice">⛨ ${hiddenCount} AI result${hiddenCount > 1 ? "s" : ""} hidden<span class="spacer"></span><a href="#/settings/ai" class="dim">Manage</a></div>` : ""}
        ${found.length ? `<div class="panel glass">${trackTable(found)}</div>` : `<p class="empty">No songs found for “${esc(query)}”.</p>`}`;
    } else {
      const genres = ["Pop", "Hip-Hop", "Electronic", "Rock", "Chill", "Focus", "Workout", "Indie", "Balkan", "Jazz", "Party", "Sleep"];
      results = `<h2>Browse</h2><div class="genres">${genres.map((g) => `<div class="genre" style="background:linear-gradient(135deg,hsl(${hue(g)} 75% 55% / .85),hsl(${(hue(g) + 50) % 360} 70% 30% / .85))">${g}</div>`).join("")}</div>`;
    }
    return `
      <h1 class="grad">Search</h1>
      <p class="sub">Songs, artists and albums. AI songs never show up here.</p>
      <div class="search-wrap glass"><span class="dim">⌕</span><input class="search-box" id="search-input" placeholder="What do you want to listen to?" value="${esc(query)}" autocomplete="off"></div>
      <div id="search-results" style="margin-top:20px">${results}</div>`;
  },

  library() {
    const liked = M.tracks.filter((t) => state.liked.has(t.id));
    return `
      <h1 class="grad">Your Library</h1>
      <p class="sub">${M.playlists.length + 1} playlists · ${liked.length} liked songs</p>
      <h2>Playlists</h2>
      <div class="grid">
        <div class="card" data-action="open-liked">
          <div class="cover" style="aspect-ratio:1;margin-bottom:12px;border-radius:16px;background:linear-gradient(135deg,#b388ff,#ff6bb5 55%,#4df0c4);font-size:44px">♥</div>
          <div class="title">Liked Songs</div>
          <div class="meta">${liked.length} songs</div>
        </div>
        ${M.playlists.map(playlistCard).join("")}
      </div>`;
  },

  playlist(id) {
    const p = id === "liked"
      ? { id: "liked", name: "Liked Songs", owner: "You", tracks: M.tracks.filter((t) => state.liked.has(t.id)) }
      : M.playlists.find((x) => x.id === id);
    if (!p) return `<p class="empty">Playlist not found.</p>`;
    const shown = state.hideAi ? visible(p.tracks) : p.tracks;
    const hidden = p.tracks.length - shown.length;
    const mins = Math.round(shown.reduce((s, t) => s + t.duration_ms, 0) / 60000);
    return `
      <div class="playlist-head glass">
        ${cover(p.id, p.name)}
        <div>
          <div class="kind">Playlist</div>
          <h1 class="grad">${esc(p.name)}</h1>
          <p class="sub">${esc(p.owner)} · ${shown.length} songs · ${mins} min</p>
          <div class="actions">
            <button class="btn glow" data-action="play-list" data-id="${p.id}">▶ Play</button>
            <button class="btn ghost" data-action="dj-play" data-id="${p.id}">◎ Play as DJ mix</button>
            <button class="btn ghost" data-action="open-dj" data-id="${p.id}">See the mix</button>
            <button class="btn ghost" data-action="shuffle-list" data-id="${p.id}">⤮ Shuffle</button>
          </div>
        </div>
      </div>
      ${hidden ? `<div class="notice">⛨ ${hidden} AI song${hidden > 1 ? "s" : ""} hidden from this playlist<span class="spacer"></span><button class="btn ghost" data-action="show-ai">Show anyway</button></div>` : ""}
      ${!state.hideAi && p.tracks.some((t) => aiStatus(t)) ? `<div class="notice">⛨ The AI filter is off. AI songs are shown faded.<span class="spacer"></span><button class="btn ghost" data-action="hide-ai">Hide them</button></div>` : ""}
      <div class="panel glass">${trackTable(shown, p.id)}</div>`;
  },

  dj() {
    const source = playlistById(state.mixSource);
    const mix = state.mix;
    const options = M.playlists.map((p) => `<option value="${p.id}" ${p.id === state.mixSource ? "selected" : ""}>${esc(p.name)}</option>`).join("");
    const items = mix ? mix.order.map((t, i) => {
      const tr = mix.transitions[i];
      const f = t.features;
      return `
        <li>
          <div class="mix-item">
            <span class="num">${i + 1}</span>
            ${cover(t.id, t.name)}
            <div class="info"><div class="tname">${esc(t.name)}</div><div class="tartist">${esc(artistNames(t))}</div></div>
            <div class="tags"><span class="chip">${Math.round(f.bpm)} BPM</span><span class="chip">${keyName(f.key)}</span><span class="chip">⚡ ${Math.round(f.energy * 100)}</span></div>
          </div>
          ${tr ? `<div class="blend">blend ${tr.crossfade_secs.toFixed(1)}s${Math.abs(tr.tempo_ratio - 1) > 0.001 ? ` · tempo ×${tr.tempo_ratio.toFixed(3)}` : ""}</div>` : ""}
        </li>`;
    }).join("") : "";
    return `
      <h1 class="grad">DJ Mix</h1>
      <p class="sub">Kickgate reorders your playlist so every song flows into the next, like a DJ set.</p>
      <div class="dj-panel">
        <div>${mix ? `<ol class="mix-list">${items}</ol>` : `<p class="empty">Planning the mix…</p>`}</div>
        <div class="box glass">
          <h3>Mix settings</h3>
          <label class="field">Playlist</label>
          <select id="mix-source">${options}</select>
          <label class="field">Energy curve</label>
          ${mix ? energySvg(mix.order) : ""}
          <div class="toggle-row" style="border:0;padding-bottom:0">
            <div><b>Beatmatching</b><p>Line up the beats between songs.</p></div>
            <label class="switch"><input type="checkbox" checked disabled><span></span></label>
          </div>
          <div style="display:flex;gap:10px;margin-top:18px">
            <button class="btn glow" data-action="play-mix" ${mix ? "" : "disabled"}>▶ Play mix</button>
            <button class="btn ghost" data-action="replan">↻ Re-plan</button>
          </div>
          <p class="sub" style="margin-top:12px;font-size:12px">${source ? `${visible(source.tracks).length} songs, AI songs already removed.` : ""}</p>
        </div>
      </div>`;
  },

  now() {
    const t = state.current;
    if (!t) {
      return `<div class="np"><div class="np-art"><canvas id="viz-now"></canvas>${cover("idle", "♪")}</div>
        <div><h1 class="grad">Nothing playing</h1><p class="artist">Pick a song or a playlist to start.</p>
        <button class="btn glow" data-action="play-list" data-id="p4">▶ Play Kickgate Discover</button></div></div>`;
    }
    const f = t.features;
    const next = state.queue[0];
    return `
      <div class="np">
        <div class="np-art"><canvas id="viz-now"></canvas>${cover(t.id, t.name)}</div>
        <div>
          <div class="kind dim" style="font-size:11px;letter-spacing:.12em;text-transform:uppercase">Now playing${state.djMode ? " · Auto DJ on" : ""}</div>
          <h1 class="grad">${esc(t.name)}</h1>
          <p class="artist">${esc(artistNames(t))} · ${esc(t.album)}</p>
          <div class="np-stats">
            <span class="chip">${Math.round(f.bpm)} BPM</span><span class="chip">Key ${keyName(f.key)}</span><span class="chip">⚡ Energy ${Math.round(f.energy * 100)}</span>
            <button class="icon-btn like ${state.liked.has(t.id) ? "on" : ""}" data-action="like" data-id="${t.id}" title="Like" style="font-size:20px">${state.liked.has(t.id) ? "♥" : "♡"}</button>
          </div>
          ${next ? `<div class="dim" style="font-size:12px">Up next</div>
            <div class="next-up glass">${cover(next.id, next.name)}<div style="min-width:0"><div class="tname">${esc(next.name)}</div><div class="tartist">${esc(artistNames(next))}</div></div></div>` : ""}
        </div>
      </div>`;
  },

  settings(tab = "account") {
    const tabs = [["account", "Account"], ["playback", "Playback"], ["ai", "AI filter"], ["appearance", "Appearance"]];
    const body = { account: settingsAccount, playback: settingsPlayback, ai: settingsAi, appearance: settingsAppearance }[tab] || settingsAccount;
    return `
      <h1 class="grad">Settings</h1>
      <div class="tabs glass">${tabs.map(([id, label]) => `<a href="#/settings/${id}" class="${id === tab ? "active" : ""}">${label}</a>`).join("")}</div>
      <div class="settings">${body()}</div>`;
  },
};

function settingsAccount() {
  return `
    <div class="section glass">
      <div class="toggle-row">
        <div class="tcell">${cover("user", M.user.name)}<div><b>${esc(M.user.name)}</b><p>Not connected yet. This is example data.</p></div></div>
        <div style="display:flex;gap:10px;align-items:center"><span class="chip ok">Premium</span><button class="btn" data-action="login">Log in with Spotify</button></div>
      </div>
      <div style="padding:6px 0 18px">
        <label class="field">Your Spotify app Client ID (see docs/START-BG.md, section 4)</label>
        <input class="input" id="client-id" placeholder="e.g. 3f2a…" value="${esc(state.clientId)}">
      </div>
    </div>
    <div class="section glass"><div class="toggle-row"><div><b>About</b><p>Kickgate · open source (GPL-3.0) · streaming only, no downloads.</p></div></div></div>`;
}

function settingsPlayback() {
  return `
    <div class="section glass">
      <div class="toggle-row">
        <div><b>Auto DJ (always on)</b><p>Every playlist you play becomes a DJ mix: songs are reordered to flow, then crossfaded with matched tempo. Same as the ◎ button in the player.</p></div>
        <label class="switch"><input type="checkbox" data-setting="djMode" ${state.djMode ? "checked" : ""}><span></span></label>
      </div>
      <div class="toggle-row">
        <div><b>Audio quality</b><p>Lossless will come later.</p></div>
        <select style="width:200px"><option>Very high (320 kbps)</option><option>High (160 kbps)</option><option>Normal (96 kbps)</option><option disabled>Lossless (coming later)</option></select>
      </div>
    </div>`;
}

function settingsAi() {
  const blockedCount = M.tracks.filter((t) => t.ai === "blocked").length;
  return `
    <div class="stats">
      <div class="stat glass"><b>${M.blocklist.length}</b><span>artists on the community blocklist</span></div>
      <div class="stat glass"><b>${blockedCount}</b><span>AI songs hidden from your playlists</span></div>
      <div class="stat glass"><b>${M.suspicious.length}</b><span>suspicious artists to review</span></div>
    </div>
    <div class="section glass">
      <div class="toggle-row">
        <div><b>Hide AI songs</b><p>Remove blocklisted AI songs everywhere: search, playlists, radio and DJ mixes.</p></div>
        <label class="switch"><input type="checkbox" data-setting="hideAi" ${state.hideAi ? "checked" : ""}><span></span></label>
      </div>
      <div class="toggle-row">
        <div><b>Strict mode</b><p>Also hide artists that look AI-generated but are not confirmed yet.</p></div>
        <label class="switch"><input type="checkbox" data-setting="strict" ${state.strict ? "checked" : ""}><span></span></label>
      </div>
    </div>
    <h2>Suspicious artists</h2>
    ${M.suspicious.map((s) => `
      <div class="list-row">
        ${cover(s.id, s.name)}
        <div class="grow"><b>${esc(s.name)}</b><div class="dim" style="font-size:12px">${s.reasons.map(esc).join(" · ")}</div></div>
        <span class="chip warn">${Math.round(s.score * 100)}% likely AI</span>
        ${state.allowlist.has(s.id)
          ? `<span class="chip ok">Marked real</span>`
          : `<button class="btn ghost" data-action="allow" data-id="${s.id}">It's a real artist</button>`}
        <button class="btn ghost" data-action="report" data-id="${s.id}">Report as AI</button>
      </div>`).join("")}
    <h2>Community blocklist</h2>
    ${M.blocklist.map((b) => `
      <div class="list-row">
        ${cover(b.id, b.name)}
        <div class="grow"><b>${esc(b.name)}</b><div class="dim" style="font-size:12px">${b.tracks} songs hidden · <a href="${esc(b.evidence)}" target="_blank" rel="noopener" style="text-decoration:underline">evidence</a></div></div>
        <span class="chip bad">Blocked</span>
        ${state.allowlist.has(b.id) ? `<span class="chip ok">Allowed by you</span>` : `<button class="btn ghost" data-action="allow" data-id="${b.id}">Allow anyway</button>`}
      </div>`).join("")}`;
}

function settingsAppearance() {
  return `
    <div class="section glass">
      <div class="toggle-row">
        <div><b>Glass blur</b><p>Live blur behind panels. Turn off on slower computers.</p></div>
        <label class="switch"><input type="checkbox" data-setting="blur" ${state.blur ? "checked" : ""}><span></span></label>
      </div>
      <div class="toggle-row">
        <div><b>Background follows the music</b><p>The moving colours take on the colours of the song that is playing.</p></div>
        <label class="switch"><input type="checkbox" data-setting="tint" ${state.tint ? "checked" : ""}><span></span></label>
      </div>
      <div class="toggle-row">
        <div><b>Visualizer</b><p>Show the audio visualizer in the player and on Now playing.</p></div>
        <label class="switch"><input type="checkbox" data-setting="viz" ${state.viz ? "checked" : ""}><span></span></label>
      </div>
    </div>`;
}

function playlistById(id) { return M.playlists.find((p) => p.id === id); }

function trackCard(t) {
  return `
    <div class="card" data-action="play-track" data-id="${t.id}">
      ${cover(t.id, t.name)}
      <div class="title">${esc(t.name)}</div>
      <div class="meta">${esc(artistNames(t))}</div>
      <button class="play-fab" tabindex="-1">▶</button>
    </div>`;
}
function playlistCard(p) {
  return `
    <div class="card" data-action="open-playlist" data-id="${p.id}">
      ${cover(p.id, p.name)}
      <div class="title">${esc(p.name)}</div>
      <div class="meta">${visible(p.tracks).length} songs · ${esc(p.owner)}</div>
      <button class="play-fab dj-fab" data-action="dj-play" data-id="${p.id}" tabindex="-1" title="Play as DJ mix">◎</button>
      <button class="play-fab" data-action="play-list" data-id="${p.id}" tabindex="-1" title="Play">▶</button>
    </div>`;
}

function trackTable(list, contextId = "") {
  return `
    <table class="tracklist">
      <thead><tr><th class="num">#</th><th>Title</th><th>Album</th><th></th><th style="text-align:right">⏱</th></tr></thead>
      <tbody>${list.map((t, i) => {
        const ai = aiStatus(t);
        const playing = state.current && state.current.id === t.id;
        return `
          <tr class="row-t ${playing ? "playing" : ""} ${ai ? "ai" : ""}" data-action="play-track" data-id="${t.id}" data-context="${contextId}">
            <td class="num">${playing && state.playing ? `<span class="eq"><i></i><i></i><i></i></span>` : i + 1}</td>
            <td><div class="tcell">${cover(t.id, t.name)}<div><div class="tname">${esc(t.name)} ${ai === "blocked" ? `<span class="chip bad">AI</span>` : ai === "suspicious" ? `<span class="chip warn">Maybe AI</span>` : ""}</div><div class="tartist">${esc(artistNames(t))}</div></div></div></td>
            <td class="dim">${esc(t.album)}</td>
            <td><button class="icon-btn like ${state.liked.has(t.id) ? "on" : ""}" data-action="like" data-id="${t.id}" title="Like">${state.liked.has(t.id) ? "♥" : "♡"}</button></td>
            <td class="dim" style="text-align:right">${fmt(t.duration_ms)}</td>
          </tr>`;
      }).join("")}</tbody>
    </table>`;
}

function energySvg(order) {
  const w = 280, h = 110, pad = 8;
  const pts = order.map((t, i) => {
    const x = pad + (i / Math.max(1, order.length - 1)) * (w - pad * 2);
    const y = h - pad - t.features.energy * (h - pad * 2);
    return [x, y];
  });
  const line = pts.map((p, i) => `${i ? "L" : "M"}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(" ");
  const area = `${line} L${pts[pts.length - 1][0]},${h - pad} L${pts[0][0]},${h - pad} Z`;
  return `
    <svg class="energy" viewBox="0 0 ${w} ${h}" role="img" aria-label="Energy across the mix">
      <defs><linearGradient id="eg" x1="0" x2="1"><stop offset="0" stop-color="#7c5cff"/><stop offset="1" stop-color="#20d3a4"/></linearGradient>
      <linearGradient id="ef" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="#7c5cff" stop-opacity=".35"/><stop offset="1" stop-color="#7c5cff" stop-opacity="0"/></linearGradient></defs>
      <path d="${area}" fill="url(#ef)"/>
      <path d="${line}" fill="none" stroke="url(#eg)" stroke-width="2.5" stroke-linejoin="round"/>
      ${pts.map((p) => `<circle cx="${p[0]}" cy="${p[1]}" r="3" fill="#fff"/>`).join("")}
    </svg>`;
}

// ---------- DJ planning (Rust when available) ----------
async function planMix(tracks) {
  if (tauri) {
    const res = await tauri.invoke("plan_mix", { tracks });
    const byId = Object.fromEntries(tracks.map((t) => [t.id, t]));
    return { order: res.order.map((id) => byId[id]), transitions: res.transitions };
  }
  return planMixFallback(tracks);
}

// Browser-only copy of the Rust logic in crates/kickgate-core/src/dj.rs (for UI work without the app).
function planMixFallback(tracks) {
  const keyDist = (a, b) => { const d = ((a.number - b.number) % 12 + 12) % 12; const r = Math.min(d, 12 - d); return a.major === b.major ? r : r === 0 ? 1 : r + 2; };
  const bpmDist = (a, b) => Math.min(...[b, b * 2, b / 2].map((c) => Math.abs(a - c) / a * 100));
  const cost = (a, b) => bpmDist(a.bpm, b.bpm) + keyDist(a.key, b.key) * 4 + Math.abs(a.energy - b.energy) * 20;
  const pool = [...tracks];
  const order = [pool.shift()];
  while (pool.length) {
    const from = order[order.length - 1].features;
    let best = 0;
    pool.forEach((t, i) => { if (cost(from, t.features) < cost(from, pool[best].features)) best = i; });
    order.push(pool.splice(best, 1)[0]);
  }
  const transitions = order.slice(1).map((b, i) => {
    const fa = order[i].features, fb = b.features;
    const c = cost(fa, fb);
    const near = [fb.bpm, fb.bpm * 2, fb.bpm / 2].reduce((x, y) => (Math.abs(fa.bpm - y) < Math.abs(fa.bpm - x) ? y : x));
    return { from_id: order[i].id, to_id: b.id, crossfade_secs: Math.min(12, Math.max(4, 12 - c / 4)), tempo_ratio: bpmDist(fa.bpm, fb.bpm) <= 8 ? fa.bpm / near : 1 };
  });
  return { order, transitions };
}

async function replan() {
  const src = playlistById(state.mixSource);
  state.mix = null;
  render();
  state.mix = await planMix(visible(src.tracks));
  render();
}

// ---------- player (simulated until librespot is wired up) ----------
function playTrack(t, upcoming = []) {
  if (isHidden(t)) { toast("This song is hidden by the AI filter"); return; }
  if (state.current) state.history.push(state.current);
  state.current = t;
  state.position = 0;
  state.playing = true;
  state.queue = upcoming.filter((x) => !isHidden(x));
  updatePlayer();
  render();
}
async function playList(list, startIndex = 0, forceDj = false) {
  let vis = visible(list);
  if (!vis.length) return;
  if (state.djMode || forceDj) {
    // Auto DJ: reorder the whole playlist so it flows like a DJ set.
    vis = (await planMix(vis)).order;
    startIndex = 0;
    if (forceDj) toast("Playing as a DJ mix");
  }
  playTrack(vis[startIndex], vis.slice(startIndex + 1));
}
function next() {
  if (!state.queue.length) { state.playing = false; state.position = 0; updatePlayer(); render(); return; }
  const i = state.shuffle ? Math.floor(Math.random() * state.queue.length) : 0;
  const [t] = state.queue.splice(i, 1);
  if (state.current) state.history.push(state.current);
  state.current = t;
  state.position = 0;
  state.playing = true;
  updatePlayer();
  render();
}
function prev() {
  if (state.position > 3000 || !state.history.length) { state.position = 0; updatePlayer(); return; }
  if (state.current) state.queue.unshift(state.current);
  state.current = state.history.pop();
  state.position = 0;
  updatePlayer();
  render();
}

// Moving background colours follow the current song.
function applyTint() {
  const root = document.documentElement.style;
  const t = state.current;
  if (!state.tint || !t) { ["--c1", "--c2", "--c3", "--c4"].forEach((v) => root.removeProperty(v)); return; }
  const h = hue(t.id);
  root.setProperty("--c1", `hsl(${h} 70% 50%)`);
  root.setProperty("--c2", `hsl(${(h + 60) % 360} 70% 52%)`);
  root.setProperty("--c3", `hsl(${(h + 150) % 360} 55% 40%)`);
  root.setProperty("--c4", `hsl(${(h + 220) % 360} 65% 48%)`);
}

function updatePlayer() {
  const t = state.current;
  document.body.classList.toggle("playing", state.playing);
  document.body.classList.toggle("no-blur", !state.blur);
  Viz.setPlaying(state.playing && state.viz);
  if (t) Viz.setTrack(t.features);
  if (updatePlayer.lastId !== (t && t.id)) { updatePlayer.lastId = t && t.id; applyTint(); }
  $("#now").innerHTML = t
    ? `${cover(t.id, t.name)}<div style="min-width:0"><div class="tname">${esc(t.name)}</div><div class="tartist">${esc(artistNames(t))}</div></div>
       <button class="icon-btn like ${state.liked.has(t.id) ? "on" : ""}" data-action="like" data-id="${t.id}">${state.liked.has(t.id) ? "♥" : "♡"}</button>`
    : `<span class="dim">Nothing playing · pick a song</span>`;
  $("#btn-play").textContent = state.playing ? "⏸" : "▶";
  $("#btn-play").title = state.playing ? "Pause" : "Play";
  $("#btn-shuffle").classList.toggle("on", state.shuffle);
  $("#btn-dj").classList.toggle("on", state.djMode);
  const dur = t ? t.duration_ms : 0;
  $("#time-cur").textContent = fmt(state.position);
  $("#time-dur").textContent = fmt(dur);
  $("#seek").value = dur ? Math.round((state.position / dur) * 1000) : 0;
  $("#queue-list").innerHTML = state.queue.length
    ? state.queue.map((q, i) => `<li data-action="jump" data-index="${i}">${cover(q.id, q.name)}<div style="min-width:0"><div class="tname">${esc(q.name)}</div><div class="tartist">${esc(artistNames(q))}</div></div></li>`).join("")
    : `<li class="dim">Queue is empty</li>`;
}

setInterval(() => {
  if (!state.playing || !state.current) return;
  state.position += 1000;
  if (state.position >= state.current.duration_ms) next();
  else updatePlayer();
}, 1000);

// ---------- routing ----------
function route() {
  let [name, arg] = (location.hash.replace(/^#\//, "") || "home").split("/");
  if (name === "filter") { name = "settings"; arg = "ai"; }
  return { name: views[name] || name === "playlist" ? name : "home", arg: arg ? decodeURIComponent(arg) : "" };
}
let searchQuery = "";
function render() {
  const r = route();
  const main = $("#view");
  const scroll = main.scrollTop;
  main.innerHTML = r.name === "playlist" ? views.playlist(r.arg)
    : r.name === "search" ? views.search(searchQuery)
    : r.name === "settings" ? views.settings(r.arg || "account")
    : views[r.name]();
  main.scrollTop = scroll;
  document.querySelectorAll("[data-route]").forEach((a) => a.classList.toggle("active", a.dataset.route === r.name));
  const blocked = M.tracks.filter((t) => t.ai === "blocked").length;
  const shield = $("#shield");
  shield.classList.toggle("off", !state.hideAi);
  shield.textContent = state.hideAi ? `⛨ ${blocked} AI blocked${state.strict ? " · strict" : ""}` : "⛨ AI filter off";
  Viz.attach($("#viz-hero"), "radial");
  Viz.attach($("#viz-now"), "radial");
  if (r.name === "search") {
    const input = $("#search-input");
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
  }
}
window.addEventListener("hashchange", () => {
  $("#view").scrollTop = 0;
  if (route().name === "dj" && !state.mix) replan();
  render();
});

// ---------- events ----------
document.addEventListener("click", (e) => {
  const el = e.target.closest("[data-action]");
  if (!el) return;
  const { action, id } = el.dataset;
  if (el.closest(".play-fab") || action === "like") { e.stopPropagation(); e.preventDefault(); }
  switch (action) {
    case "play-track": {
      const t = M.tracks.find((x) => x.id === id);
      const ctx = el.dataset.context && (el.dataset.context === "liked" ? M.tracks.filter((x) => state.liked.has(x.id)) : playlistById(el.dataset.context)?.tracks);
      if (ctx) { const vis = visible(ctx); playTrack(t, vis.slice(vis.indexOf(t) + 1)); } else playTrack(t);
      break;
    }
    case "play-list": playList(id === "liked" ? M.tracks.filter((x) => state.liked.has(x.id)) : playlistById(id).tracks); break;
    case "shuffle-list": state.shuffle = true; playList(playlistById(id).tracks, 0); toast("Shuffle on"); break;
    case "open-playlist": location.hash = `#/playlist/${id}`; break;
    case "open-liked": location.hash = "#/playlist/liked"; break;
    case "open-dj": state.mixSource = id; state.mix = null; location.hash = "#/dj"; if (route().name === "dj") replan(); break;
    case "play-mix": if (state.mix) { playTrack(state.mix.order[0], state.mix.order.slice(1)); toast("Playing DJ mix"); } break;
    case "replan": replan(); break;
    case "like": state.liked.has(id) ? state.liked.delete(id) : state.liked.add(id); updatePlayer(); render(); break;
    case "toggle-play": if (!state.current) { playList(M.recent); break; } state.playing = !state.playing; updatePlayer(); render(); break;
    case "next": next(); break;
    case "prev": prev(); break;
    case "shuffle": state.shuffle = !state.shuffle; updatePlayer(); break;
    case "dj-mode": state.djMode = !state.djMode; updatePlayer(); render(); toast(state.djMode ? "Auto DJ on: every playlist plays as a DJ mix" : "Auto DJ off"); break;
    case "dj-play": playList(id === "liked" ? M.tracks.filter((x) => state.liked.has(x.id)) : playlistById(id).tracks, 0, true); break;
    case "toggle-queue": $("#queue").hidden = !$("#queue").hidden; break;
    case "jump": { const i = +el.dataset.index; state.queue.splice(0, i); next(); break; }
    case "show-ai": state.hideAi = false; render(); break;
    case "hide-ai": state.hideAi = true; render(); break;
    case "allow": state.allowlist.add(id); toast("Marked as a real artist"); render(); break;
    case "report": toast("Thanks! Reporting will open a blocklist pull request (coming soon)"); break;
    case "login": toast("Spotify login is the next step after the interface"); break;
  }
});

document.addEventListener("change", (e) => {
  const s = e.target.dataset.setting;
  if (s) { state[s] = e.target.checked; if (s === "hideAi" || s === "strict") state.mix = null; if (s === "tint") applyTint(); if (s === "viz") $("#viz-dock").style.visibility = state.viz ? "" : "hidden"; render(); updatePlayer(); }
  if (e.target.id === "mix-source") { state.mixSource = e.target.value; replan(); }
});

document.addEventListener("input", (e) => {
  if (e.target.id === "search-input") { searchQuery = e.target.value; render(); }
  if (e.target.id === "seek" && state.current) { state.position = Math.round((e.target.value / 1000) * state.current.duration_ms); $("#time-cur").textContent = fmt(state.position); }
  if (e.target.id === "volume") state.volume = +e.target.value;
  if (e.target.id === "client-id") state.clientId = e.target.value.trim();
});

document.addEventListener("keydown", (e) => {
  if (e.code === "Space" && !["INPUT", "SELECT", "TEXTAREA"].includes(document.activeElement.tagName)) {
    e.preventDefault();
    $("#btn-play").click();
  }
});

// ---------- start ----------
async function start() {
  if (tauri) {
    try {
      const info = await tauri.invoke("app_info");
      state.version = info.version;
    } catch (err) { console.error(err); }
  }
  Viz.attach($("#viz-dock"), "bars");
  if (route().name === "dj") replan();
  render();
  updatePlayer();
}
start();
