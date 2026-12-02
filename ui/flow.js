// ---------- Flow, "Why this?" and song genres ----------
// Flow: one big button, endless music for a mood and a style. Everything is
// decided in Rust (src-tauri/src/flow_build.rs + kickgate-core/src/flow.rs);
// this file only draws the Flow screen and keeps the queue topped up.
// Loaded after main.js and uses its helpers (state, real, render, icon...).

ICONS.flow = '<path d="M3 9c3 0 3-3 6-3s3 3 6 3 3-3 6-3"/><path d="M3 15c3 0 3-3 6-3s3 3 6 3 3-3 6-3"/><path d="M3 21c3 0 3-3 6-3s3 3 6 3 3-3 6-3" opacity=".5"/>';
ICONS.radio = '<rect x="3.5" y="8" width="17" height="12" rx="2"/><path d="M7 8 16 3.5"/><circle cx="15.5" cy="14" r="2.5"/><path d="M7 12.5h3M7 15.5h3"/>';
ICONS.dice = '<rect x="4" y="4" width="16" height="16" rx="3"/><circle class="f" cx="9" cy="9" r="1.2"/><circle class="f" cx="15" cy="15" r="1.2"/><circle class="f" cx="15" cy="9" r="1.2"/><circle class="f" cx="9" cy="15" r="1.2"/>';
ICONS.star = '<path d="m12 4 2.4 5 5.4.7-4 3.7 1 5.4L12 16.2l-4.8 2.6 1-5.4-4-3.7 5.4-.7z"/>';
ICONS.starFill = '<path class="f" d="m12 4 2.4 5 5.4.7-4 3.7 1 5.4L12 16.2l-4.8 2.6 1-5.4-4-3.7 5.4-.7z"/>';

// ---------- "Why this?" ----------
// Short reasons from Rust (kickgate-core/src/why.rs and flow.rs) under every
// song Kickgate picked for you: radio, Flow.
const Why = {
  map: new Map(),
  set(id, list) { if (id && list && list.length) this.map.set(id, list); },
  // one short line under a song in the queue
  line(t) {
    const w = t && this.map.get(t.id);
    return w ? `<div class="why" title="Why this? ${esc(w.join(" · "))}">${esc(w[0])}</div>` : "";
  },
  // under the song that is playing: every reason
  now(t) {
    const w = t && this.map.get(t.id);
    return w ? `<div class="why-now" title="Why Kickgate picked this song">${esc(w.join(" · "))}</div>` : "";
  },
};

// ---------- the genre of a song ----------
// Asked from Rust (src-tauri/src/genres.rs: MusicBrainz, then Deezer), once per artist.
const Genre = {
  byTrack: new Map(),
  byArtist: new Map(),
  asking: new Set(),
  get(t) {
    if (!t) return null;
    return this.byTrack.get(t.id) || (t.artists && t.artists[0] && this.byArtist.get(t.artists[0].id)) || null;
  },
  html(list) { return (list || []).map((g) => `<span>${esc(g)}</span>`).join(""); },
  // a small genre line for the song that is playing; fills in when Rust answers
  tag(t) {
    if (!t || !t.uri) return "";
    const g = this.get(t);
    if (!g) this.ask(t);
    return `<div class="tgenre" data-genre-for="${esc(t.id)}">${this.html(g)}</div>`;
  },
  async ask(t) {
    const a = t.artists && t.artists[0];
    if (!tauri || !a || !a.id || this.asking.has(a.id)) return;
    this.asking.add(a.id);
    try {
      const g = await tauri.invoke("song_genre", { artistId: a.id, artistName: a.name, isrc: t.isrc || null });
      this.byArtist.set(a.id, g);
      if (!g.length) return;
      document.querySelectorAll(".tgenre[data-genre-for]").forEach((el) => {
        const cur = state.current;
        if (cur && el.dataset.genreFor === cur.id && cur.artists[0] && cur.artists[0].id === a.id && !this.byTrack.get(cur.id)) el.innerHTML = this.html(g);
      });
    } catch (e) { console.warn("[Kickgate] genre:", e); }
    finally { setTimeout(() => this.asking.delete(a.id), 60000); }
  },
};

// ---------- Flow ----------
const FLOW_KEY = "kickgate-flow";
const MOODS = [
  ["any", "Any mood", "Just you"],
  ["chill", "Chill", "Calm and easy"],
  ["energy", "Energy", "Loud and fast"],
  ["focus", "Focus", "Steady, no distractions"],
  ["party", "Party", "Made to dance"],
  ["discover", "Discover", "Artists new to you"],
];
// the first styles shown in the picker; the search finds every other one
const POPULAR_STYLES = ["pop", "rock", "hip hop", "electronic", "house", "techno", "r&b", "jazz", "indie rock", "lo-fi hip hop", "metal", "drum and bass",
  "k-pop", "reggaeton", "afrobeats", "classical", "ambient", "punk rock", "trap", "synthwave", "soul", "funk", "country", "folk"];
const NICHE_STYLES = ["shoegaze", "blackgaze", "city pop", "drift phonk", "midwest emo", "dungeon synth", "amapiano", "chalga", "vaporwave", "math rock", "jungle", "italo-disco"];

const Flow = {
  prefs: (() => {
    const d = { mood: "any", mode: "taste", style: "" };
    try { return { ...d, ...JSON.parse(Store.get(FLOW_KEY) || "{}") }; } catch (_) { return d; }
  })(),
  genres: null, // every genre (Rust: Kickgate's list + MusicBrainz's)
  query: "",
  loading: false,
  recentStyles: [],
  save() { try { Store.set(FLOW_KEY, JSON.stringify(this.prefs)); } catch (_) { /* storage off */ } },
  active() { return !!(state.radio && state.radio.flow && state.current); },
  moodLabel(m) { return (MOODS.find((x) => x[0] === m) || MOODS[0])[1]; },
  label(style) {
    const mood = this.prefs.mood === "any" ? "" : this.moodLabel(this.prefs.mood);
    const what = style || (this.prefs.mode === "taste" ? "your taste" : "");
    return "Flow" + (mood || what ? " · " + [mood, what].filter(Boolean).join(" · ") : "");
  },

  async loadGenres() {
    if (this.genres || !tauri || this.genresAsked) return;
    this.genresAsked = true;
    try { this.genres = await tauri.invoke("genre_list"); } catch (e) { console.warn("[Kickgate] genres:", e); }
    this.genresAsked = false;
    this.drawGenres();
  },

  // asks Rust for the next songs
  async fetch(limit, style) {
    const p = this.prefs;
    if (real.liked && !real.liked.loaded && typeof loadPlaylistTracks === "function") {
      await Promise.race([loadPlaylistTracks(real.liked).catch(() => {}), new Promise((r) => setTimeout(r, 5000))]);
    }
    const req = {
      mood: p.mood,
      style: style || (p.mode === "pick" ? p.style || null : null),
      random: !style && p.mode === "random",
      recentStyles: this.recentStyles,
      liked: ((real.liked && real.liked.tracks) || []).slice(0, 500).map(slimForRust),
      exclude: [...[state.current, ...state.history, ...state.queue].filter(Boolean).map((t) => t.id), ...(real.recentIds || [])],
      allowlist: [...state.allowlist],
      limit,
    };
    const res = await tauri.invoke("flow_next", { req });
    if (res.need_token && !this.warned) { this.warned = true; toast("For Flow in any style, add your free ListenBrainz token in Settings → Playback"); }
    if (res.style && !this.recentStyles.includes(res.style)) this.recentStyles = [res.style, ...this.recentStyles].slice(0, 8);
    res.songs.forEach((r) => { Why.set(r.id, r.why); if (r.genre) Genre.byTrack.set(r.id, [r.genre]); });
    // never queue a song that is playing or already waiting
    const have = new Set([state.current, ...state.queue].filter(Boolean).map((t) => t.id));
    const songs = res.songs.filter((r) => !have.has(r.id)).map((r) => ({
      id: r.id, uri: r.uri, name: r.name, artists: r.artists, album: r.album, duration_ms: r.duration_ms, coverUrl: r.cover_url,
      features: featureMap.get(r.id) || null, ai: r.artists.some((a) => real.blocked.has(a.id)) ? "blocked" : null,
    }));
    return { songs, style: res.style, sources: res.sources };
  },

  // the big button: start Flow, or pause/play while it runs
  async play(fresh = false) {
    if (!realSearch()) { toast(tauri ? "Set up Spotify first: click Set up Spotify on Home" : "Open Kickgate as the app to use Flow"); return; }
    if (!fresh && this.active()) { togglePlay(); return; }
    if (this.loading) return;
    if (typeof WorldRadio !== "undefined") WorldRadio.stop();
    this.loading = true;
    render();
    try {
      await loadTaste();
      const { songs, style, sources } = await this.fetch(12);
      if (!songs.length) { toast("Flow found no songs for this. Try another mood or style"); return; }
      playTrack(songs[0], songs.slice(1));
      state.radio = { flow: true, style, seed: songs[0], label: this.label(style), loading: false, source: sources.join(" + ") };
      renderStage();
    } catch (e) {
      console.warn("[Kickgate] flow:", e);
      toast("Flow could not start: " + String(e));
    } finally {
      this.loading = false;
      render();
    }
  },

  // more songs when the queue runs low, so Flow never ends (called from main.js topUpRadio)
  async topUp() {
    const r = state.radio;
    if (!r || !r.flow || r.loading || state.queue.length > 3) return;
    r.loading = true;
    try {
      const { songs } = await this.fetch(10, r.style);
      if (state.radio === r) state.queue.push(...songs);
    } catch (e) { console.warn("[Kickgate] flow top-up:", e); }
    r.loading = false;
    renderStage();
    if (this.pendingRefill) this.refill();
  },

  // while Flow plays, a new mood or style changes what comes next (the song playing now finishes)
  async refill() {
    const r = state.radio;
    if (!this.active()) return;
    // songs are being fetched right now: change course as soon as they arrive
    if (r.loading) { this.pendingRefill = true; return; }
    this.pendingRefill = false;
    r.loading = true;
    state.queue = [];
    renderStage();
    try {
      const { songs, style } = await this.fetch(12);
      if (state.radio === r) {
        state.queue = songs;
        r.style = style;
        r.label = this.label(style);
        if (!songs.length) toast("Flow found no songs for this. Try another mood or style");
      }
    } catch (e) { console.warn("[Kickgate] flow:", e); toast("Flow could not change: " + String(e)); }
    r.loading = false;
    renderStage();
    render();
    if (this.pendingRefill) this.refill();
  },

  setMood(m) {
    this.prefs.mood = m;
    this.save();
    if (this.active()) this.refill(); else render();
  },
  // "My taste", "Random style" or "Pick a style". While Flow plays, what comes
  // next changes right away (for "Pick a style" once a style is chosen).
  setMode(mode) {
    this.prefs.mode = mode;
    this.save();
    if (mode === "pick") this.loadGenres();
    if (this.active() && (mode !== "pick" || this.prefs.style)) this.refill(); else render();
  },
  // click a style to choose it, click it again (or its ×) to go back to your taste
  setStyle(g) {
    if (this.prefs.mode === "pick" && this.prefs.style === g) return this.clearStyle();
    this.prefs.mode = "pick";
    this.prefs.style = g;
    this.save();
    if (this.active()) this.refill(); else render();
  },
  clearStyle() {
    this.prefs.style = "";
    this.prefs.mode = "taste";
    this.save();
    if (this.active()) this.refill(); else render();
  },

  // the genre list under the search box (drawn alone, so typing keeps focus)
  genreButtons() {
    const q = this.query.trim().toLowerCase();
    const cur = this.prefs.style;
    const btn = (g) => `<button class="style-chip ${g === cur && this.prefs.mode === "pick" ? "on" : ""}" data-action="flow-style" data-id="${esc(g)}">${esc(g)}</button>`;
    if (!q) {
      return `<div class="style-group"><div class="eyebrow">Popular</div><div class="style-chips">${POPULAR_STYLES.map(btn).join("")}</div></div>
        <div class="style-group"><div class="eyebrow">Niche and deep cuts</div><div class="style-chips">${NICHE_STYLES.map(btn).join("")}</div></div>
        <p class="faint" style="font-size:12px;margin:12px 0 0">${this.genres ? `${this.genres.length.toLocaleString("en")} styles. Search for any of them.` : "Loading every style…"}</p>`;
    }
    const all = this.genres || [...POPULAR_STYLES, ...NICHE_STYLES];
    const starts = all.filter((g) => g.startsWith(q));
    const has = all.filter((g) => !g.startsWith(q) && g.includes(q));
    const found = [...starts, ...has].slice(0, 80);
    return found.length
      ? `<div class="style-chips">${found.map(btn).join("")}</div>`
      : `<p class="faint" style="font-size:13px">No style called “${esc(this.query)}”. <button class="text-btn" data-action="flow-style" data-id="${esc(q)}">Try it anyway</button></p>`;
  },
  drawGenres() {
    const box = document.getElementById("flow-genres");
    if (box) box.innerHTML = this.genreButtons();
  },

  view() {
    const p = this.prefs;
    const on = this.active();
    const playing = on && state.playing;
    const modes = [["taste", "My taste", "Songs like the ones you love"], ["random", "Random style", "Kickgate picks a style that suits the mood"], ["pick", "Pick a style", "Any genre, even the niche ones"]];
    if (p.mode === "pick") this.loadGenres();
    return `
      <div class="page-head flow-head">
        <div><h1>Flow</h1><p class="lede">Music that keeps going. It follows your mood and style and learns from what you skip and like.</p></div>
      </div>
      <div class="flow-go">
        <button class="btn primary big" data-action="flow-play" ${this.loading ? "disabled" : ""}>${this.loading ? `<span class="spinner"></span>Finding songs…` : `${icon(playing ? "pause" : "play")}${playing ? "Pause" : on ? "Resume" : "Play Flow"}`}</button>
        <span class="flow-now">${on ? `Playing: <b>${esc(state.radio.label)}</b>` : `Will play: <b>${esc(this.label(p.mode === "pick" ? p.style : ""))}</b>`}</span>
        ${on && state.radio.style && p.mode === "random" ? `<button class="text-btn" data-action="flow-new-style">${icon("dice")} Another style</button>` : ""}
      </div>

      <div class="section">
        ${sectionHead("Mood")}
        <div class="seg-row" role="radiogroup" aria-label="Mood">
          ${MOODS.map(([id, label, sub]) => `<button class="${p.mood === id ? "on" : ""}" role="radio" aria-checked="${p.mood === id}" title="${esc(sub)}" data-action="flow-mood" data-id="${id}">${label}</button>`).join("")}
        </div>
      </div>

      <div class="section">
        ${sectionHead("Style")}
        <div class="seg-row" role="radiogroup" aria-label="Style">
          ${modes.map(([id, label, sub]) => `<button class="${p.mode === id ? "on" : ""}" role="radio" aria-checked="${p.mode === id}" title="${esc(sub)}" data-action="flow-mode" data-id="${id}">${label}</button>`).join("")}
        </div>
        ${p.mode === "pick" ? `
          <div class="style-picker">
            <div class="style-chosen">${p.style
              ? `Chosen: <span class="style-chip on">${esc(p.style)}<button class="chip-x" data-action="flow-style-clear" title="Remove this style (back to your taste)" aria-label="Remove ${esc(p.style)}">${icon("x")}</button></span>`
              : `<span class="faint">Choose a style below. Click it again to remove it.</span>`}</div>
            <label class="search-field style-search">${icon("search")}<input id="flow-genre-q" type="search" placeholder="Search every style: shoegaze, chalga, liquid funk…" value="${esc(this.query)}" autocomplete="off"></label>
            <div id="flow-genres">${this.genreButtons()}</div>
          </div>` : ""}
      </div>`;
  },
};

views.flow = () => Flow.view();

// Flow at the top of Home: play, and change mood and style right there
Flow.homeCard = () => {
  if (!realSearch()) return "";
  const on = Flow.active();
  const p = Flow.prefs;
  const playing = on && state.playing;
  const styleVal = p.mode === "pick" && p.style ? "pick" : p.mode === "pick" ? "taste" : p.mode;
  return `<div class="flow-strip">
    <button class="btn primary" data-action="flow-play">${icon(playing ? "pause" : "play")}${playing ? "Pause Flow" : on ? "Resume Flow" : "Play Flow"}</button>
    <label class="sel">Mood <select data-flow="mood">${MOODS.map(([id, label]) => `<option value="${id}" ${p.mood === id ? "selected" : ""}>${label}</option>`).join("")}</select></label>
    <label class="sel">Style <select data-flow="mode">
      <option value="taste" ${styleVal === "taste" ? "selected" : ""}>My taste</option>
      <option value="random" ${styleVal === "random" ? "selected" : ""}>Random</option>
      ${p.style ? `<option value="pick" ${styleVal === "pick" ? "selected" : ""}>${esc(p.style)}</option>` : ""}
      <option value="more">Pick a style…</option></select></label>
    <span class="hint">${on ? esc(state.radio.label) : "Never ends. Learns from your skips."}</span>
  </div>`;
};

document.addEventListener("change", (e) => {
  const k = e.target.dataset && e.target.dataset.flow;
  if (!k) return;
  const v = e.target.value;
  if (k === "mood") Flow.setMood(v);
  else if (v === "more") { Flow.setMode("pick"); location.hash = "#/flow"; }
  else Flow.setMode(v);
});

document.addEventListener("click", (e) => {
  const el = e.target.closest("[data-action]");
  if (!el) return;
  const { action, id } = el.dataset;
  switch (action) {
    case "flow-play": e.stopPropagation(); Flow.play(); break;
    case "flow-mood": Flow.setMood(id); break;
    case "flow-mode": Flow.setMode(id); break;
    case "flow-style": Flow.setStyle(id); break;
    case "flow-style-clear": e.stopPropagation(); Flow.clearStyle(); break;
    case "flow-new-style": Flow.refill(); break;
  }
});

document.addEventListener("input", (e) => {
  if (e.target.id !== "flow-genre-q") return;
  Flow.query = e.target.value;
  Flow.drawGenres();
});

if (route().name === "flow") render();
