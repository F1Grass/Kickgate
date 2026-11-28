// Example data so the interface can be built and tested before Spotify login works.
// Every name here is made up. The shape matches the Rust `Track` type in
// crates/kickgate-core/src/model.rs, plus a few UI-only fields (album, ai).
// ai: "blocked" = on the community blocklist, "suspicious" = flagged by heuristics.

const A = (id, name) => ({ id, name });
const artists = {
  nova: A("nova", "Nova Lights"),
  river: A("river", "River & Stone"),
  miro: A("miro", "Miro Kay"),
  sofia: A("sofia", "Sofia Underground"),
  pulse: A("pulse", "Pulse District"),
  echo: A("echo", "Echo Garden"),
  lumen: A("lumen", "Lumen Bay"),
  ai1: A("ai1", "Velvet Prompt"),
  ai2: A("ai2", "Synthwave Daily 24/7"),
};

let n = 0;
function t(name, artist, album, mins, bpm, key, major, energy, ai = null) {
  n += 1;
  return {
    id: "t" + n,
    name,
    artists: [artist],
    album,
    duration_ms: Math.round(mins * 60000),
    features: { bpm, key: { number: key, major }, energy },
    ai,
  };
}

const tracks = [
  t("Midnight Avenue", artists.nova, "City Glow", 3.7, 122, 8, false, 0.62),
  t("Paper Planes Home", artists.river, "Small Rooms", 4.1, 96, 3, true, 0.35),
  t("Fault Lines", artists.miro, "Fault Lines", 3.2, 126, 9, false, 0.78),
  t("Vitosha Sunrise", artists.sofia, "Mountain Tapes", 5.4, 124, 8, true, 0.58),
  t("Neon Rain", artists.pulse, "District", 3.9, 128, 10, false, 0.84),
  t("Soft Static", artists.echo, "Bloom", 3.5, 100, 4, true, 0.4),
  t("Endless Summer Vibes", artists.ai1, "Vibes Vol. 812", 2.4, 120, 7, false, 0.5, "blocked"),
  t("Harbor Lights", artists.lumen, "Low Tide", 4.4, 118, 7, false, 0.55),
  t("Gravity", artists.nova, "City Glow", 3.3, 125, 9, true, 0.7),
  t("Chill Lofi Beat 3391", artists.ai2, "Study Beats", 2.1, 85, 1, false, 0.2, "suspicious"),
  t("Tunnel Vision", artists.pulse, "District", 4.0, 130, 11, false, 0.9),
  t("Last Train", artists.river, "Small Rooms", 3.8, 92, 2, true, 0.3),
  t("Glass Hearts", artists.miro, "Fault Lines", 3.6, 123, 8, false, 0.66),
  t("Focus Flow Ambient", artists.ai1, "Vibes Vol. 813", 2.6, 90, 5, true, 0.25, "blocked"),
  t("Overdrive", artists.sofia, "Mountain Tapes", 4.7, 127, 10, true, 0.82),
  t("Little Lanterns", artists.echo, "Bloom", 3.1, 104, 4, false, 0.45),
];

const byId = Object.fromEntries(tracks.map((x) => [x.id, x]));
const pick = (...ids) => ids.map((i) => byId["t" + i]);

const playlists = [
  { id: "p1", name: "Night Drive", owner: "You", tracks: pick(1, 3, 5, 7, 9, 11, 13, 15) },
  { id: "p2", name: "Sunday Morning", owner: "You", tracks: pick(2, 6, 8, 10, 12, 16) },
  { id: "p3", name: "Gym Energy", owner: "You", tracks: pick(3, 5, 11, 15, 9, 14) },
  { id: "p4", name: "Kickgate Discover", owner: "Kickgate", tracks: pick(4, 8, 13, 16, 1, 6) },
  { id: "p5", name: "Bulgarian Underground", owner: "You", tracks: pick(4, 15) },
];

window.MOCK = {
  user: { name: "Nikolay", product: "premium" },
  artists,
  tracks,
  playlists,
  recent: pick(4, 1, 8, 13, 6, 9),
  blocklist: [
    { id: "ai1", name: "Velvet Prompt", evidence: "https://example.com/proof-1", tracks: 2 },
  ],
  suspicious: [
    { id: "ai2", name: "Synthwave Daily 24/7", score: 0.8, reasons: ["very high release rate", "no presence outside Spotify"] },
  ],
};
