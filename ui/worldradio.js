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

  play(st) {
    if (!st) return;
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

WorldRadio.audio.addEventListener("playing", () => { WorldRadio.buffering = false; WorldRadio.drawLive(); });
WorldRadio.audio.addEventListener("waiting", () => { WorldRadio.buffering = true; WorldRadio.drawLive(); });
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
    case "wr-play": WorldRadio.play(WorldRadio.find(id)); break;
    case "wr-fav": { e.stopPropagation(); const st = WorldRadio.find(id); if (st) WorldRadio.toggleFav(st); break; }
    case "wr-tag": WorldRadio.q.tag = WorldRadio.q.tag === id ? "" : id; WorldRadio.results = null; document.querySelectorAll(".wr-tags .style-chip").forEach((b) => b.classList.toggle("on", b.dataset.id === WorldRadio.q.tag)); WorldRadio.search(); break;
    case "wr-toggle": WorldRadio.playing ? WorldRadio.pause() : WorldRadio.resume(); break;
    case "wr-stop": WorldRadio.stop(); break;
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
