// Kickgate radio: "keep playing songs like this one".
// Spotify does NOT decide what plays next. Kickgate decides from:
//   1. ListenBrainz (open data from the MetaBrainz Foundation): which artists and
//      songs people listen to together. This is the main source.
//   2. Your own playlists: songs that sit next to the seed artist in them.
//   3. A couple of other songs by the seed artist.
// Rust (kickgate-core/src/radio.rs) scores and orders them. Spotify is only used
// to find each chosen song in its catalog so it can be played.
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

  async function search(q, limit = 10) {
    try {
      const d = await WebPlayer.get(`/search?type=track&limit=${limit}&market=from_token&q=${encodeURIComponent(q)}`);
      return (d.tracks ? d.tracks.items : []).filter((t) => t && t.uri && !t.is_local);
    } catch (e) {
      console.warn("[Kickgate] radio: Spotify lookup failed:", q, e.message);
      return [];
    }
  }

  // Finds one ListenBrainz song in Spotify's catalog (same title and artist).
  // Tries an exact field search first, then a plain one (handles odd characters).
  const strip = (s) => norm(s.replace(/\s*[([].*$/, "").replace(/\s+-\s+.*$/, ""));
  async function findOnSpotify(song) {
    const artist = norm(song.artist), title = strip(song.title);
    const fits = (t) =>
      t.artists.some((a) => { const n = norm(a.name); return n && (artist.includes(n) || n.includes(artist)); }) &&
      (() => { const n = strip(t.name); return n && (n === title || n.startsWith(title) || title.startsWith(n)); })();
    for (const q of [`track:"${song.title}" artist:"${song.artist.split(/ feat\.? | ft\.? | & |, /i)[0]}"`, `${song.title} ${song.artist}`]) {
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
    const seedIds = new Set(seed.artists.map((a) => a.id));
    const main = seed.artists[0];
    const cands = new Map();
    const add = (track, sig) => {
      if (!track || !track.uri) return;
      let c = cands.get(track.id);
      if (!c) cands.set(track.id, (c = { track, signals: { lb_rank: null, shared_playlists: 0, shared_genres: 0, collaborator: false, same_artist: false } }));
      for (const [k, v] of Object.entries(sig)) {
        if (k === "lb_rank") c.signals.lb_rank = c.signals.lb_rank === null ? v : Math.min(c.signals.lb_rank, v);
        else c.signals[k] = typeof v === "boolean" ? c.signals[k] || v : c.signals[k] + v;
      }
    };
    const isSeedArtist = (t) => t.artists.some((a) => seedIds.has(a.id));

    const lists = (ctx.playlists || []).slice(0, 12);
    const loading = Promise.race([
      Promise.all(lists.filter((p) => !p.loaded).map((p) => ctx.loadPlaylist(p).catch(() => {}))),
      new Promise((r) => setTimeout(r, 5000)),
    ]);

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
      if (!lbSongs.length) {
        const tags = await styleTags(main.name);
        for (const tag of tags) {
          lbSongs = await tryLb(tag, "tag", "easy");
          if (lbSongs.length) { lbVia = `style "${tag}"`; break; }
        }
      }
    } catch (_) { /* no token: playlists only */ }
    if (!lbSongs.length && lbError) console.warn("[Kickgate] radio: ListenBrainz:", lbError);
    const wanted = lbSongs.slice(0, 30);
    const matched = await pool(wanted, 5, findOnSpotify);
    matched.forEach((raw, rank) => { if (raw) add(ctx.toTrack(raw), { lb_rank: rank, same_artist: raw.artists.some((a) => seedIds.has(a.id)) }); });

    // 2. your playlists
    await loading;
    const shared = new Map();
    const withSeed = lists.filter((p) => p.loaded && p.tracks.some(isSeedArtist));
    for (const p of withSeed) new Set(p.tracks.flatMap((t) => t.artists.map((a) => a.id))).forEach((id) => shared.set(id, (shared.get(id) || 0) + 1));
    for (const p of withSeed) for (const t of p.tracks) if (!isSeedArtist(t)) add(t, { shared_playlists: Math.max(...t.artists.map((a) => shared.get(a.id) || 0)) });

    // 3. a few more by the seed artist (the radio caps these)
    (await search(`artist:"${main.name}"`)).filter(isSeedArtist).forEach((raw) => add(ctx.toTrack(raw), { same_artist: true }));

    // 4. Still little to go on: fill up from your own Liked Songs (your taste, not Spotify's).
    if (cands.size < 15 && ctx.liked) {
      if (!ctx.liked.loaded) await Promise.race([ctx.loadPlaylist(ctx.liked).catch(() => {}), new Promise((r) => setTimeout(r, 4000))]);
      const pool = [...ctx.liked.tracks].sort(() => Math.random() - 0.5).slice(0, 20);
      pool.forEach((t) => add(t, isSeedArtist(t) ? { same_artist: true } : {}));
    }

    const candidates = [...cands.values()];
    const fromLb = candidates.filter((c) => c.signals.lb_rank !== null).length;
    console.info(`[Kickgate] radio for "${seed.name}": ListenBrainz ${lbSongs.length} songs via ${lbVia || "nothing"} (${fromLb} found on Spotify), ${withSeed.length} of your playlists, ${candidates.length} candidates`);
    const ids = await window.__TAURI__.core.invoke("radio_plan", {
      candidates: candidates.map((c) => ({
        track: { id: c.track.id, name: c.track.name, artists: c.track.artists, duration_ms: c.track.duration_ms, features: null },
        signals: c.signals,
      })),
      exclude: ctx.exclude,
      allowlist: ctx.allowlist,
      limit: ctx.limit || 20,
    });
    return { songs: ids.map((id) => cands.get(id).track), fromListenBrainz: fromLb > 0 };
  }

  return { build };
})();
