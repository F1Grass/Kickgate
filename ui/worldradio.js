// ---------- worldwide online radio ----------
// About 50,000 free internet radio stations from every country, listed by
// Radio Browser (radio-browser.info). Rust searches the list
// (src-tauri/src/world_radio.rs); this page plays the stream with a normal
// audio element. Radio and Spotify never play at the same time: starting one
// stops the other. Loaded after main.js and flow.js.

const RADIO_FAVS_KEY = "kickgate-radio-favs";
const RADIO_TAGS = ["pop", "rock", "jazz", "classical", "electronic", "hip hop", "chillout", "dance", "lounge", "metal", "lo-fi", "country", "folk", "80s", "90s", "news", "talk", "ambient", "reggae", "latin"];

const WorldRadio = {
  audio: Object.assign(new Audio(), { preload: "none" }),
  station: null,
  playing: false,
  buffering: false,
  q: { name: "", country: "", tag: "" },
  results: null,
  loading: false,
  error: "",
  countries: null,
  favs: (() => { try { return JSON.parse(Store.get(RADIO_FAVS_KEY) || "[]"); } catch (_) { return []; } })(),

  saveFavs() { try { Store.set(RADIO_FAVS_KEY, JSON.stringify(this.favs.slice(0, 100))); } catch (_) { /* storage off */ } },
  isFav(id) { return this.favs.some((s) => s.id === id); },
  toggleFav(st) {
    if (this.isFav(st.id)) this.favs = this.favs.filter((s) => s.id !== st.id);
    else this.favs.unshift(st);
    this.saveFavs();
    this.draw();
  },
  find(id) { return (this.results || []).find((s) => s.id === id) || this.favs.find((s) => s.id === id) || (this.station && this.station.id === id ? this.station : null); },

  play(st, list) {
    if (!st) return;
    if (list) this.list = list; // the list it was picked from, for previous / next station
    if (this.station && this.station.id === st.id && this.playing) { this.pause(); return; }
    // Spotify pauses while the radio plays
    if (state.playing && state.current) {
      state.playing = false;
      if (state.current.uri) engine.pause();
      syncPlayer();
      renderStage();
    }
    this.station = st;
    this.playing = true;
    this.buffering = true;
    this.audio.src = st.stream;
    this.audio.volume = Math.min(1, Math.max(0, state.volume / 100));
    this.audio.play().catch((e) => {
      console.warn("[Kickgate] radio stream:", e);
      if (this.station === st) { this.stop(); toast(`“${st.name}” is not playing right now. Try another station`); }
    });
    if (tauri) tauri.invoke("radio_click", { id: st.id }).catch(() => {});
    this.draw();
  },
  pause() { this.audio.pause(); this.playing = false; this.draw(); },
  resume() { if (this.station) this.play(this.station); },
  stop() {
    if (!this.station) return;
    this.audio.pause();
    this.audio.removeAttribute("src");
    this.audio.load();
    this.station = null;
    this.playing = false;
    this.buffering = false;
    this.draw();
  },

  async search() {
    if (!tauri) { this.error = "Open Kickgate as the app to listen to radio."; this.draw(); return; }
    const ask = { ...this.q };
    this.loading = true;
    this.error = "";
    this.drawResults();
    try {
      const list = await tauri.invoke("radio_stations", { query: ask });
      if (JSON.stringify(ask) !== JSON.stringify(this.q)) return; // a newer search is on its way
      this.results = list;
    } catch (e) {
      this.error = String(e);
      this.results = [];
    }
    this.loading = false;
    this.drawResults();
  },
  async loadCountries() {
    if (this.countries || this.countriesAsked || !tauri) return;
    this.countriesAsked = true;
    try { this.countries = await tauri.invoke("radio_countries"); } catch (e) { console.warn("[Kickgate] radio countries:", e); this.countriesAsked = false; }
    const sel = document.getElementById("wr-country");
    if (sel) sel.outerHTML = this.countrySelect();
  },

  stationCard(st) {
    const on = this.station && this.station.id === st.id;
    const sub = [st.country, ...st.tags.slice(0, 2)].filter(Boolean).join(" · ");
    return `<div class="station ${on ? "on" : ""} ${on && this.playing ? "playing" : ""}" data-action="wr-play" data-id="${esc(st.id)}" title="${esc(st.name)}">
      <div class="logo">${st.favicon ? `<img src="${esc(st.favicon)}" alt="" loading="lazy" referrerpolicy="no-referrer" onerror="this.remove()">` : ""}<span>${esc((st.name[0] || "?").toUpperCase())}</span></div>
      <div class="t"><div class="name">${esc(st.name)}</div><div class="sub">${esc(sub)}</div></div>
      ${on && this.playing ? `<span class="live-dot" aria-label="Playing"></span>` : ""}
      <button class="icon-btn ${this.isFav(st.id) ? "on" : ""}" data-action="wr-fav" data-id="${esc(st.id)}" title="${this.isFav(st.id) ? "Remove from your stations" : "Save to your stations"}" aria-label="Save station">${icon(this.isFav(st.id) ? "starFill" : "star")}</button>
    </div>`;
  },
  countrySelect() {
    const list = this.countries || [];
    return `<select id="wr-country" aria-label="Country"><option value="">All countries</option>${list.map((c) => `<option value="${esc(c.code)}" ${c.code === this.q.country ? "selected" : ""}>${esc(c.name)} (${c.stations.toLocaleString("en")})</option>`).join("")}</select>`;
  },
  resultsHtml() {
    if (this.error) return `<p class="empty">${esc(this.error)}</p>`;
    if (this.loading && !this.results) return `<p class="empty">Tuning in…</p>`;
    if (!this.results) return "";
    if (!this.results.length) return `<p class="empty">No stations found. Try another name, country or style.</p>`;
    return `<div class="stations">${this.results.map((s) => this.stationCard(s)).join("")}</div>`;
  },
  drawResults() {
    const box = document.getElementById("wr-results");
    if (box) { box.innerHTML = this.resultsHtml(); box.classList.toggle("loading", this.loading); }
  },
  // redraws the parts that show what is playing, without touching the search box
  draw() {
    this.drawLive();
    if (route().name !== "radio") return;
    this.drawResults();
    const favs = document.getElementById("wr-favs");
    if (favs) favs.innerHTML = this.favsHtml();
  },
  favsHtml() {
    return this.favs.length ? `${sectionHead("Your stations")}<div class="stations">${this.favs.map((s) => this.stationCard(s)).join("")}</div>` : "";
  },

  view() {
    if (!this.results && !this.loading) this.search();
    this.loadCountries();
    const title = this.q.name ? `“${esc(this.q.name)}”` : this.q.tag ? esc(this.q.tag) : "Most listened";
    return `
      <div class="page-head"><div><div class="eyebrow">Worldwide radio</div><h1>Radio from everywhere</h1>
        <p class="lede">Free live stations from every country, listed by the community at radio-browser.info.</p></div></div>
      <div class="wr-search">
        <label class="search-field">${icon("search")}<input id="wr-name" type="search" placeholder="Station name" value="${esc(this.q.name)}" autocomplete="off"></label>
        ${this.countrySelect()}
      </div>
      <div class="style-chips wr-tags">${RADIO_TAGS.map((t) => `<button class="style-chip ${this.q.tag === t ? "on" : ""}" data-action="wr-tag" data-id="${t}">${t}</button>`).join("")}</div>
      <div class="section" id="wr-favs">${this.favsHtml()}</div>
      <div class="section">${sectionHead(title)}<div id="wr-results">${this.resultsHtml()}</div></div>`;
  },

  // the "live" pill in the top bar, visible on every page while radio plays
  drawLive() {
    let pill = document.getElementById("live-radio");
    if (!this.station) { if (pill) pill.remove(); return; }
    if (!pill) {
      pill = document.createElement("div");
      pill.id = "live-radio";
      pill.className = "live-pill";
      const actions = document.querySelector(".top-actions");
      if (actions) actions.prepend(pill); else document.body.append(pill);
    }
    const st = this.station;
    pill.classList.toggle("paused", !this.playing);
    pill.innerHTML = `<button class="icon-btn" data-action="wr-toggle" aria-label="${this.playing ? "Pause radio" : "Play radio"}">${icon(this.playing ? "pause" : "play")}</button>
      <a href="#/radio" class="t" title="${esc(st.name)}"><span class="live-tag">${this.buffering && this.playing ? "…" : "LIVE"}</span>${esc(st.name)}</a>
      <button class="icon-btn" data-action="wr-stop" title="Stop the radio" aria-label="Stop the radio">${icon("x")}</button>`;
  },
};

views.radio = () => WorldRadio.view();

// While a station is on, the player shows the station (logo, name, country and
// style, LIVE) with the same pulsing visualizer as songs, instead of the paused
// Spotify song. When the radio stops, the normal player comes back.
WorldRadio.cover = function (st, cls = "") {
  return `<div class="cover radio-cover ${cls}">${st.favicon ? `<img src="${esc(st.favicon)}" alt="" referrerpolicy="no-referrer" onerror="this.remove()">` : ""}<span>${esc((st.name[0] || "?").toUpperCase())}</span></div>`;
};
WorldRadio.stageHtml = function () {
  const st = this.station;
  const sub = [st.country, ...(st.tags || []).slice(0, 3)].filter(Boolean).join(" · ");
  const status = this.playing ? (this.buffering ? "Tuning in…" : "Live radio") : "Radio paused";
  return `
    <div class="stage-top">
      <div class="eyebrow">${status} · <span style="color:var(--accent)">Worldwide radio</span></div>
      <span class="stage-top-actions"><button class="icon-btn dock-btn" data-action="player-pos" data-id="bottom" title="Move the player to the bottom" aria-label="Move the player to the bottom">${icon("dock")}</button></span>
    </div>
    <div class="stage-art"><div class="art-box">${st.favicon ? `<img class="art-glow" src="${esc(st.favicon)}" alt="" aria-hidden="true" referrerpolicy="no-referrer" onerror="this.remove()">` : ""}${this.cover(st)}<button class="icon-btn full-btn" data-action="np-open" title="Full screen (F)" aria-label="Full screen">${icon("expand")}</button></div></div>
    <div class="stage-mini-art">${this.cover(st)}</div>
    <div class="stage-meta">
      <div class="t"><div class="tname">${esc(st.name)}</div><div class="tartist">${esc(sub || "Internet radio")}</div></div>
      <button class="icon-btn ${this.isFav(st.id) ? "on" : ""}" data-action="wr-fav" data-id="${esc(st.id)}" title="${this.isFav(st.id) ? "Remove from your stations" : "Save to your stations"}" aria-label="Save station">${icon(this.isFav(st.id) ? "starFill" : "star")}</button>
    </div>
    <div class="scrub"><span class="live-tag ${this.playing && !this.buffering ? "" : "off"}">LIVE</span><div class="seek-wrap ${state.viz ? "viz-on" : ""}">${state.viz ? `<canvas class="seek-viz" id="viz-stage" aria-hidden="true"></canvas>` : `<div class="radio-line"></div>`}</div><span></span></div>
    <div class="transport">
      <button class="icon-btn" data-action="wr-stop" title="Stop the radio" aria-label="Stop the radio">${icon("x")}</button>
      <button class="icon-btn keep" data-action="wr-prev" title="Previous station" aria-label="Previous station">${icon("prev")}</button>
      <button class="play-main" data-action="wr-toggle" id="btn-play" aria-label="${this.playing ? "Pause radio" : "Play radio"}">${icon(this.playing ? "pause" : "play")}</button>
      <button class="icon-btn keep" data-action="wr-next" title="Next station" aria-label="Next station">${icon("next")}</button>
      <a class="icon-btn" href="#/radio" title="More stations" aria-label="More stations">${icon("radio")}</a>
    </div>
    <button class="icon-btn undock-btn" data-action="player-pos" data-id="side" title="Open the player panel" aria-label="Open the player panel">${icon("undock")}</button>
    <button class="icon-btn full-btn-bar" data-action="np-open" title="Full screen (F)" aria-label="Full screen">${icon("expand")}</button>
    <button class="icon-btn queue-btn-bar ${state.queuePop ? "on" : ""}" data-action="q-pop" title="Next stations" aria-label="Next stations" aria-pressed="${state.queuePop}">${icon("queue")}</button>
    <div class="vol">${icon("volume")}<input type="range" id="volume" min="0" max="100" value="${state.volume}" aria-label="Volume" style="--p:${state.volume}%"></div>
    ${this.upNextHtml()}`;
};
// Full screen for the radio: the station logo in the middle (with the ring
// visualizer around it in "Visualizer" mode), name, country and style, LIVE.
WorldRadio.fullHtml = function () {
  const st = this.station;
  const sub = [st.country, ...(st.tags || []).slice(0, 3)].filter(Boolean).join(" · ");
  const live = this.playing && !this.buffering;
  const nextUp = this.neighbours().next[0];
  return `
    <canvas class="np-ring" aria-hidden="true"></canvas>
    <div class="np-top">
      <div class="np-from"><span class="eyebrow">Playing from</span><b>Worldwide radio</b></div>
      <div class="np-top-actions">
        <button class="btn ${np.mode === "ring" ? "on" : ""}" data-action="np-mode" title="Switch between the logo and the visualizer">${icon("disc")}${np.mode === "ring" ? "Logo" : "Visualizer"}</button>
        <button class="icon-btn" data-action="np-close" title="Exit full screen (Esc)" aria-label="Exit full screen">${icon("shrink")}</button>
      </div>
    </div>
    <div class="np-main">
      <div class="np-art">${this.cover(st)}</div>
      <div class="np-info">
        <div class="np-title">${esc(st.name)}</div>
        <div class="np-artist">${esc(sub || "Internet radio")}</div>
        <div class="np-actions">
          <button class="icon-btn ${this.isFav(st.id) ? "on" : ""}" data-action="wr-fav" data-id="${esc(st.id)}" title="${this.isFav(st.id) ? "Remove from your stations" : "Save to your stations"}" aria-label="Save station">${icon(this.isFav(st.id) ? "starFill" : "star")}</button>
        </div>
      </div>
    </div>
    <div class="np-bar">
      <div class="scrub"><span class="live-tag ${live ? "" : "off"}">${this.playing && this.buffering ? "…" : "LIVE"}</span><div class="seek-wrap ${state.viz ? "viz-on" : ""}">${state.viz ? `<canvas class="seek-viz" aria-hidden="true"></canvas>` : `<div class="radio-line"></div>`}</div><span></span></div>
      <div class="np-controls">
        <div class="np-next">${nextUp ? `${this.cover(nextUp)}<div><span class="eyebrow">Next station</span><div class="tname">${esc(nextUp.name)}</div></div>` : ""}</div>
        <div class="transport">
          <button class="icon-btn" data-action="wr-stop" title="Stop the radio" aria-label="Stop the radio">${icon("x")}</button>
          <button class="icon-btn keep" data-action="wr-prev" title="Previous station" aria-label="Previous station">${icon("prev")}</button>
          <button class="play-main" data-action="wr-toggle" aria-label="${this.playing ? "Pause radio" : "Play radio"}">${icon(this.playing ? "pause" : "play")}</button>
          <button class="icon-btn keep" data-action="wr-next" title="Next station" aria-label="Next station">${icon("next")}</button>
          <button class="icon-btn" data-action="wr-more" title="More stations" aria-label="More stations">${icon("radio")}</button>
        </div>
        <div class="vol">${icon("volume")}<input type="range" id="np-volume" min="0" max="100" value="${state.volume}" aria-label="Volume" style="--p:${state.volume}%"></div>
      </div>
    </div>`;
};
// Previous / next station from the list it was picked from (your stations or
// the search results), going round at the ends.
WorldRadio.neighbours = function () {
  const list = (this.list || []).filter(Boolean);
  const i = this.station ? list.findIndex((s) => s.id === this.station.id) : -1;
  if (i < 0 || list.length < 2) return { list, i, next: [] };
  const next = [];
  for (let k = 1; k < Math.min(list.length, 31); k++) next.push(list[(i + k) % list.length]);
  return { list, i, next };
};
WorldRadio.skip = function (dir) {
  const { list, i } = this.neighbours();
  if (i < 0 || list.length < 2) { toast("Pick stations from a list to skip between them"); return; }
  this.play(list[(i + dir + list.length) % list.length]);
};
// "Up next" in the player: the next stations in the list
WorldRadio.upNextHtml = function () {
  const { next } = this.neighbours();
  return `<div class="upnext">
      <div class="upnext-head"><b class="q-title">Next stations</b></div>
      <ol>${next.length ? next.map((s) => `<li class="q-row" data-action="wr-play-next" data-id="${esc(s.id)}">${this.cover(s)}<div class="t"><div class="name">${esc(s.name)}</div><div class="sub">${esc([s.country, ...(s.tags || []).slice(0, 2)].filter(Boolean).join(" · "))}</div></div></li>`).join("")
        : `<li class="faint" style="padding:8px;font-size:13px">Pick a station from a list on the Radio page to skip between stations.</li>`}</ol>
    </div>`;
};
WorldRadio.syncStage = function () {
  Viz.setPlaying(this.playing && state.viz);
  applyTint();
  renderStage();
  renderFull();
};
{
  // Space and the play button pause / resume the radio while it is on
  const normalToggle = togglePlay;
  togglePlay = function () {
    if (WorldRadio.station) { WorldRadio.playing ? WorldRadio.pause() : WorldRadio.resume(); return; }
    return normalToggle();
  };
  // the background takes its colours from the station logo, like a song cover
  const normalTint = applyTint;
  applyTint = function () {
    const st = WorldRadio.station;
    if (!st || !state.tint) return normalTint();
    const root = document.documentElement.style;
    const set = ([a, b, c]) => { root.setProperty("--c1", a); root.setProperty("--c2", b); root.setProperty("--c3", c); };
    const h = hue(st.id);
    set([`hsl(${h} 55% 30%)`, `hsl(${(h + 50) % 360} 50% 26%)`, `hsl(${(h + 320) % 360} 45% 24%)`]);
    if (st.favicon) readCoverColors(st.favicon).then((cols) => { if (cols && WorldRadio.station === st && state.tint) set(cols); });
  };
}
{
  const normalFull = renderFull;
  renderFull = function (force) {
    if (!WorldRadio.station) return normalFull(force);
    const el = $(".np");
    if (!el || (!np.open && !force)) return;
    if (np.busy && !force) { np.deferred = true; return; } // don't cut the opening animation short
    np.deferred = false;
    el.dataset.mode = np.mode;
    el.innerHTML = WorldRadio.fullHtml();
    if (np.mode === "ring") Viz.attach(el.querySelector(".np-ring"), "radial");
    else Viz.attach(el.querySelector(".seek-viz"), "seek");
  };
}
{
  const normalStage = renderStage;
  renderStage = function () {
    if (!WorldRadio.station) return normalStage();
    const st = $("#stage");
    st.classList.remove("is-empty");
    st.classList.toggle("q-big", state.queueView === "big");
    st.classList.toggle("q-closed", state.queueView === "closed");
    st.classList.toggle("q-pop", state.queuePop);
    st.innerHTML = WorldRadio.stageHtml();
    Viz.attach($("#viz-stage"), "seek");
    renderFull();
  };
  // the radio's own draw() also refreshes the player
  const draw = WorldRadio.draw;
  WorldRadio.draw = function () { draw.call(this); this.syncStage(); };
}

WorldRadio.audio.addEventListener("playing", () => { WorldRadio.buffering = false; WorldRadio.drawLive(); WorldRadio.syncStage(); });
WorldRadio.audio.addEventListener("waiting", () => { WorldRadio.buffering = true; WorldRadio.drawLive(); WorldRadio.syncStage(); });
WorldRadio.audio.addEventListener("error", () => {
  const st = WorldRadio.station;
  if (st && WorldRadio.audio.getAttribute("src")) { WorldRadio.stop(); toast(`“${st.name}” stopped sending sound. Try another station`); }
});

// Spotify starting = the radio stops
for (const k of ["play", "resume"]) {
  const spotify = engine[k];
  engine[k] = function (...args) { WorldRadio.stop(); return spotify.apply(this, args); };
}

document.addEventListener("click", (e) => {
  const el = e.target.closest("[data-action]");
  if (!el) return;
  const { action, id } = el.dataset;
  switch (action) {
    case "wr-play": {
      const list = el.closest("#wr-favs") ? WorldRadio.favs : el.closest("#wr-results") ? WorldRadio.results : null;
      WorldRadio.play(WorldRadio.find(id), list ? list.slice() : null);
      break;
    }
    case "wr-play-next": WorldRadio.play((WorldRadio.list || []).find((s) => s && s.id === id)); break;
    case "wr-prev": WorldRadio.skip(-1); break;
    case "wr-next": WorldRadio.skip(1); break;
    case "wr-fav": { e.stopPropagation(); const st = WorldRadio.find(id); if (st) WorldRadio.toggleFav(st); break; }
    case "wr-tag": WorldRadio.q.tag = WorldRadio.q.tag === id ? "" : id; WorldRadio.results = null; document.querySelectorAll(".wr-tags .style-chip").forEach((b) => b.classList.toggle("on", b.dataset.id === WorldRadio.q.tag)); WorldRadio.search(); break;
    case "wr-toggle": WorldRadio.playing ? WorldRadio.pause() : WorldRadio.resume(); break;
    case "wr-stop": WorldRadio.stop(); break;
    case "wr-more": closeFull(); location.hash = "#/radio"; break;
  }
});

document.addEventListener("input", (e) => {
  if (e.target.id === "wr-name") {
    WorldRadio.q.name = e.target.value.trim();
    clearTimeout(WorldRadio.timer);
    WorldRadio.timer = setTimeout(() => WorldRadio.search(), 500);
  }
  if ((e.target.id === "volume" || e.target.id === "np-volume")) WorldRadio.audio.volume = Math.min(1, Math.max(0, +e.target.value / 100));
});
document.addEventListener("change", (e) => {
  if (e.target.id === "wr-country") { WorldRadio.q.country = e.target.value; WorldRadio.search(); }
});

if (route().name === "radio") render();
