// Song radio: "keep playing songs like this one".
// Spotify removed recommendations and related artists for new apps, so Kickgate
// collects candidate songs itself and Rust (kickgate-core/src/radio.rs) orders them.
// Where candidates come from:
//   1. other songs by the seed artist, and the artists they made songs with
//   2. songs in the seed artist's genres (Spotify search by genre)
//   3. your own playlists that contain the seed artist: their other songs
const Radio = (() => {
  const genreCache = new Map();

  async function search(q, offset = 0) {
    try {
      const d = await WebPlayer.get(`/search?type=track&limit=10&offset=${offset}&market=from_token&q=${encodeURIComponent(q)}`);
      return (d.tracks ? d.tracks.items : []).filter((t) => t && t.uri && !t.is_local);
    } catch (e) {
      console.warn("[Kickgate] radio search failed:", q, e.message);
      return [];
    }
  }

  async function genresOf(artistId) {
    if (!genreCache.has(artistId)) {
      try { genreCache.set(artistId, (await WebPlayer.get(`/artists/${artistId}`)).genres || []); }
      catch (_) { genreCache.set(artistId, []); }
    }
    return genreCache.get(artistId);
  }

  // ctx: { toTrack(raw), playlists, loadPlaylist(p), exclude: [ids], allowlist: [ids], limit }
  async function build(seed, ctx) {
    const seedIds = new Set(seed.artists.map((a) => a.id));
    const main = seed.artists[0];
    const cands = new Map();
    const add = (track, sig) => {
      if (!track || !track.uri) return;
      let c = cands.get(track.id);
      if (!c) cands.set(track.id, (c = { track, signals: { shared_playlists: 0, shared_genres: 0, collaborator: false, same_artist: false } }));
      for (const [k, v] of Object.entries(sig)) c.signals[k] = typeof v === "boolean" ? c.signals[k] || v : c.signals[k] + v;
    };
    const isSeedArtist = (t) => t.artists.some((a) => seedIds.has(a.id));

    // Start loading a few of your playlists in the background (used in step 3).
    const lists = (ctx.playlists || []).slice(0, 12);
    const loading = Promise.race([
      Promise.all(lists.filter((p) => !p.loaded).map((p) => ctx.loadPlaylist(p).catch(() => {}))),
      new Promise((r) => setTimeout(r, 5000)),
    ]);

    // 1. seed artist's songs and collaborators
    const [ownA, ownB, genres] = await Promise.all([search(`artist:"${main.name}"`), search(`artist:"${main.name}"`, 10), genresOf(main.id)]);
    const collaborators = new Map();
    for (const raw of [...ownA, ...ownB]) {
      if (!raw.artists.some((a) => seedIds.has(a.id))) continue;
      add(ctx.toTrack(raw), { same_artist: true });
      raw.artists.forEach((a) => { if (!seedIds.has(a.id)) collaborators.set(a.id, a.name); });
    }

    // 2. genres + collaborators' songs
    const genreRuns = genres.slice(0, 3).map((g) => search(`genre:"${g}"`, Math.floor(Math.random() * 3) * 10));
    const collabRuns = [...collaborators.values()].slice(0, 4).map((n) => search(`artist:"${n}"`));
    const [genreRes, collabRes] = await Promise.all([Promise.all(genreRuns), Promise.all(collabRuns)]);
    genreRes.forEach((list) => list.forEach((raw) => add(ctx.toTrack(raw), { shared_genres: 1, same_artist: isSeedArtist(raw) })));
    collabRes.flat().forEach((raw) => add(ctx.toTrack(raw), { collaborator: raw.artists.some((a) => collaborators.has(a.id)), same_artist: isSeedArtist(raw) }));

    // 3. your playlists: artists that share playlists with the seed artist
    await loading;
    const shared = new Map();
    const withSeed = lists.filter((p) => p.loaded && p.tracks.some(isSeedArtist));
    for (const p of withSeed) {
      new Set(p.tracks.flatMap((t) => t.artists.map((a) => a.id))).forEach((id) => shared.set(id, (shared.get(id) || 0) + 1));
    }
    for (const p of withSeed) {
      for (const t of p.tracks) {
        if (isSeedArtist(t)) continue;
        add(t, { shared_playlists: Math.max(...t.artists.map((a) => shared.get(a.id) || 0)) });
      }
    }

    const candidates = [...cands.values()];
    console.info(`[Kickgate] radio for "${seed.name}": ${candidates.length} candidates, genres [${genres.join(", ")}], ${collaborators.size} collaborators, ${withSeed.length} of your playlists`);
    const ids = await window.__TAURI__.core.invoke("radio_plan", {
      candidates: candidates.map((c) => ({
        track: { id: c.track.id, name: c.track.name, artists: c.track.artists, duration_ms: c.track.duration_ms, features: null },
        signals: c.signals,
      })),
      exclude: ctx.exclude,
      allowlist: ctx.allowlist,
      limit: ctx.limit || 20,
    });
    return ids.map((id) => cands.get(id).track);
  }

  return { build };
})();
