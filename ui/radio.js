// Kickgate radio: "keep playing songs like this one". The "Frankenstein" mix:
// every source below votes, and Kickgate's own scoring (kickgate-core/src/radio.rs)
// decides the final order. A song several sources agree on wins.
//   1. ListenBrainz (open data): what listeners play together
//   2. Spotify's own song radio (what the official app would play next)
//   3. Your playlists: songs that sit next to the seed artist in them
//   4. Artists the seed artist made songs with, and a few songs by the seed artist
//   5. Your most played artists on Spotify get a small boost
//   6. Not enough? Fill up from your Liked Songs
// Songs you played recently are left out.
const Radio = (() => {
  const tagCache = new Map();
  // MusicBrainz style tags, cached, with one retry (it answers 503 when busy).
  async function styleTags(artist) {
    if (tagCache.has(artist)) return tagCache.get(artist);
    for (let attempt = 0; attempt < 2; attempt++) {
      try {
        const tags = await window.__TAURI__.core.invoke("mb_artist_tags", { artist });
        tagCache.set(artist, tags);
        return tags;
      } catch (e) {
        const msg = String(e);
        console.warn("[Kickgate] radio: MusicBrainz:", msg);
        if (!msg.includes("503") || attempt) { if (msg.includes("does not know")) tagCache.set(artist, []); return []; }
        await new Promise((r) => setTimeout(r, 2000));
      }
    }
    return [];
  }

  const norm = (s) => s.toLowerCase().normalize("NFKD").replace(/[̀-ͯ]/g, "").replace(/[^a-z0-9]+/g, " ").trim();

  // Spotify limits how many searches a personal app may do ("429 Too many requests").
  // So: remember answers (this session), and after a 429 stop searching for a while.
  const searchCache = new Map();
  let pausedUntil = 0;
  let searchesThisRadio = 0;
  const MAX_SEARCHES_PER_RADIO = 24;
  async function search(q, limit = 10) {
    if (q.length > 240) q = q.slice(0, 240); // Spotify refuses queries over 250 characters
    const key = limit + "|" + q;
    if (searchCache.has(key)) return searchCache.get(key);
    if (Date.now() < pausedUntil || searchesThisRadio >= MAX_SEARCHES_PER_RADIO) return [];
    searchesThisRadio++;
    try {
      const d = await WebPlayer.get(`/search?type=track&limit=${limit}&market=from_token&q=${encodeURIComponent(q)}`);
      const res = (d.tracks ? d.tracks.items : []).filter((t) => t && t.uri && !t.is_local);
      searchCache.set(key, res);
      return res;
    } catch (e) {
      if (e.status === 429) {
        pausedUntil = Date.now() + 60_000;
        console.warn("[Kickgate] radio: Spotify says too many searches, pausing searches for 1 minute");
      } else console.warn("[Kickgate] radio: Spotify lookup failed:", q, e.message);
      return [];
    }
  }

  // Finds one ListenBrainz song in Spotify's catalog (same title and artist).
  // Tries an exact field search first, then a plain one (handles odd characters).
  const strip = (s) => norm(s.replace(/\s*[([].*$/, "").replace(/\s+-\s+.*$/, ""));
  // ListenBrainz song -> Spotify song, remembered on this computer so the same
  // song never costs a search twice (null = not on Spotify).
  const MATCH_KEY = "kickgate-lb-matches";
  let matches = {};
  try { matches = JSON.parse(Store.get(MATCH_KEY) || "{}"); } catch { matches = {}; }
  const slim = (t) => t && { id: t.id, uri: t.uri, name: t.name, duration_ms: t.duration_ms,
    artists: t.artists.map((a) => ({ id: a.id, name: a.name })),
    album: t.album ? { name: t.album.name, images: (t.album.images || []).slice(0, 2) } : null };
  function saveMatches() {
    const keys = Object.keys(matches);
    if (keys.length > 3000) keys.slice(0, keys.length - 3000).forEach((k) => delete matches[k]);
    try { Store.set(MATCH_KEY, JSON.stringify(matches)); } catch { /* full or off */ }
  }
  async function findOnSpotify(song) {
    const key = norm(song.artist) + "|" + norm(song.title);
    if (key in matches) return matches[key];
    const before = searchesThisRadio, paused = Date.now() < pausedUntil;
    const hit = slim(await findOnSpotifyLive(song));
    // only remember "not on Spotify" if we really searched (not skipped because of limits)
    if (hit || (!paused && Date.now() >= pausedUntil && searchesThisRadio > before)) { matches[key] = hit || null; saveMatches(); }
    return hit;
  }
  async function findOnSpotifyLive(song) {
    const artist = norm(song.artist), title = strip(song.title);
    const fits = (t) =>
      t.artists.some((a) => { const n = norm(a.name); return n && (artist.includes(n) || n.includes(artist)); }) &&
      (() => { const n = strip(t.name); return n && (n === title || n.startsWith(title) || title.startsWith(n)); })();
    // Medleys like "Song A / Song B / …" by 9 artists: search for the first song and artist only.
    const t1 = song.title.split(" / ")[0].slice(0, 100);
    const a1 = song.artist.split(/ feat\.? | ft\.? | & |, | \/ /i)[0].slice(0, 80);
    for (const q of [`track:"${t1}" artist:"${a1}"`, `${t1} ${a1}`]) {
      const hit = (await search(q, 10)).find(fits);
      if (hit) return hit;
    }
    return null;
  }

  // Runs fn over items, at most n at a time.
  async function pool(items, n, fn) {
    const out = new Array(items.length);
    let i = 0;
    await Promise.all(Array.from({ length: Math.min(n, items.length) }, async () => {
      while (i < items.length) { const k = i++; out[k] = await fn(items[k], k); }
    }));
    return out;
  }

  // ctx: { toTrack(raw), playlists, loadPlaylist(p), exclude: [ids], allowlist: [ids], limit }
  async function build(seed, ctx) {
    searchesThisRadio = 0;
    const seedIds = new Set(seed.artists.map((a) => a.id));
    const main = seed.artists[0];
    const cands = new Map();
    const add = (track, sig) => {
      if (!track || !track.uri) return;
      let c = cands.get(track.id);
      if (!c) cands.set(track.id, (c = { track, signals: { lb_rank: null, spotify_rank: null, top_artist: false, shared_playlists: 0, shared_genres: 0, collaborator: false, same_artist: false } }));
      for (const [k, v] of Object.entries(sig)) {
        if (k === "lb_rank" || k === "spotify_rank") c.signals[k] = c.signals[k] === null ? v : Math.min(c.signals[k], v);
        else c.signals[k] = typeof v === "boolean" ? c.signals[k] || v : c.signals[k] + v;
      }
    };
    const isSeedArtist = (t) => t.artists.some((a) => seedIds.has(a.id));

    const lists = (ctx.playlists || []).slice(0, 12);
    const loading = Promise.race([
      Promise.all(lists.filter((p) => !p.loaded).map((p) => ctx.loadPlaylist(p).catch(() => {}))),
      new Promise((r) => setTimeout(r, 5000)),
    ]);

    // 2. Spotify's own radio runs at the same time as ListenBrainz
    const spotifyRun = window.__TAURI__.core.invoke("spotify_radio", { input: seed.uri, count: 40 })
      .catch((e) => { console.warn("[Kickgate] radio: Spotify radio:", String(e)); return []; });

    // 1. ListenBrainz. Smaller artists may have no data there, so try, in order:
    //    the main artist, the other artists on the song, a wider search, then the
    //    artist's style tags from MusicBrainz (also open data).
    let lbSongs = [], lbError = "", lbVia = "";
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
    let calls = 0;
    const tryLb = async (name, kind, mode) => {
      if (calls++) await sleep(1100); // ListenBrainz allows 1 request per second
      try { return await window.__TAURI__.core.invoke("lb_radio", { artist: name, mode, kind }); }
      catch (e) {
        lbError = String(e);
        if (lbError.includes("NO_TOKEN")) { if (ctx.onNeedToken) ctx.onNeedToken(); throw e; }
        return [];
      }
    };
    try {
      const attempts = [
        ...seed.artists.slice(0, 3).map((a) => [a.name, "artist", "easy"]),
        [main.name, "artist", "medium"],
      ];
      for (const [name, kind, mode] of attempts) {
        lbSongs = await tryLb(name, kind, mode);
        if (lbSongs.length) { lbVia = `${name} (${mode})`; break; }
      }
      // MusicBrainz style tags only when nothing else knows this artist
      const spotifyHas = (await Promise.race([spotifyRun, sleep(50).then(() => null)])) || [];
      if (!lbSongs.length && !spotifyHas.length) {
        const tags = await styleTags(main.name);
        for (const tag of tags) {
          lbSongs = await tryLb(tag, "tag", "easy");
          if (lbSongs.length) { lbVia = `style "${tag}"`; break; }
        }
      }
    } catch (_) { /* no token: playlists only */ }
    if (!lbSongs.length && lbError) console.warn("[Kickgate] radio: ListenBrainz:", lbError);
    const wanted = lbSongs.slice(0, 30); // remembered matches are free; live searches stop at MAX_SEARCHES_PER_RADIO
    const matched = await pool(wanted, 3, findOnSpotify);
    matched.forEach((raw, rank) => { if (raw) add(ctx.toTrack(raw), { lb_rank: rank, same_artist: raw.artists.some((a) => seedIds.has(a.id)) }); });

    const spotifySongs = await spotifyRun;
    spotifySongs.forEach((song, rank) => add(ctx.fromRadioSong(song), { spotify_rank: rank, same_artist: song.artists.some((a) => seedIds.has(a.id)) }));

    // 3. your playlists
    await loading;
    const shared = new Map();
    const withSeed = lists.filter((p) => p.loaded && p.tracks.some(isSeedArtist));
    for (const p of withSeed) new Set(p.tracks.flatMap((t) => t.artists.map((a) => a.id))).forEach((id) => shared.set(id, (shared.get(id) || 0) + 1));
    for (const p of withSeed) for (const t of p.tracks) if (!isSeedArtist(t)) add(t, { shared_playlists: Math.max(...t.artists.map((a) => shared.get(a.id) || 0)) });

    // 4. a few more by the seed artist (the radio caps these) and their collaborators
    const own = (await search(`artist:"${main.name}"`)).filter((raw) => raw.artists.some((a) => seedIds.has(a.id)));
    const collaborators = new Map();
    own.forEach((raw) => {
      add(ctx.toTrack(raw), { same_artist: true });
      raw.artists.forEach((a) => { if (!seedIds.has(a.id)) collaborators.set(a.id, a.name); });
    });
    const collabRes = await Promise.all([...collaborators.values()].slice(0, 2).map((n) => search(`artist:"${n}"`)));
    collabRes.flat().forEach((raw) => add(ctx.toTrack(raw), { collaborator: raw.artists.some((a) => collaborators.has(a.id)) }));

    // 6. Still little to go on: fill up from your own Liked Songs (your taste, not Spotify's).
    if (cands.size < 15 && ctx.liked) {
      if (!ctx.liked.loaded) await Promise.race([ctx.loadPlaylist(ctx.liked).catch(() => {}), new Promise((r) => setTimeout(r, 4000))]);
      const pool = [...ctx.liked.tracks].sort(() => Math.random() - 0.5).slice(0, 20);
      pool.forEach((t) => add(t, isSeedArtist(t) ? { same_artist: true } : {}));
    }

    // 5. your most played artists get a boost
    const top = ctx.topArtists || new Set();
    for (const c of cands.values()) if (c.track.artists.some((a) => top.has(a.id))) c.signals.top_artist = true;

    const candidates = [...cands.values()];
    const fromSpotify = candidates.filter((c) => c.signals.spotify_rank !== null).length;
    const fromLb = candidates.filter((c) => c.signals.lb_rank !== null).length;
    console.info(`[Kickgate] radio for "${seed.name}": ListenBrainz ${lbSongs.length} songs via ${lbVia || "nothing"} (${fromLb} found on Spotify), Spotify radio ${spotifySongs.length}, ${collaborators.size} collaborators, ${withSeed.length} of your playlists, ${top.size} top artists, ${candidates.length} candidates`);
    const ids = await window.__TAURI__.core.invoke("radio_plan", {
      candidates: candidates.map((c) => ({
        track: { id: c.track.id, name: c.track.name, artists: c.track.artists, duration_ms: c.track.duration_ms, features: null },
        signals: c.signals,
      })),
      exclude: [...ctx.exclude, ...(ctx.recentIds || [])],
      allowlist: ctx.allowlist,
      seedArtist: ctx.seedArtist || (seed.artists[0] && seed.artists[0].id) || null,
      limit: ctx.limit || 20,
    });
    const sources = [fromLb && "ListenBrainz", fromSpotify && "Spotify", withSeed.length && "your playlists"].filter(Boolean);
    // why each song was picked, so Kickgate can learn which reasons work for you
    const why = Object.fromEntries(ids.map((id) => [id, cands.get(id).signals]));
    return { songs: ids.map((id) => cands.get(id).track), fromListenBrainz: fromLb > 0, sources, why };
  }

  return { build };
})();
