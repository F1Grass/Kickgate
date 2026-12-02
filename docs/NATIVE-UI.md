# Native interface (Slint)

Kickgate moved from an HTML interface inside a web view to a real Rust
interface drawn with [Slint](https://slint.dev) (GPL-3.0, like Kickgate). The
goal: a Rust app, less memory, and the same look as the 0.2 design (warm dark
colours, serif headings, teal accent, sidebar, player bar, side panel).

## How it is built

```
crates/kickgate-core      rules: AI filter, Flow, radio, taste, shuffle... (no network)
crates/kickgate-backend   the app's work: Spotify, storage, filters, stats, the queue
crates/kickgate-app       the window (Slint) and the hidden Spotify player
installer/                the Windows installer (NSIS), built by the Release workflow
```

It keeps the old web window's data folder (`%APPDATA%\app.kickgate.desktop`), so
people who update keep their login, settings and what Kickgate learned.

### Playing music

Spotify only lets new accounts play through its official web player, which
needs Widevine, which only runs in a browser engine. So the native window has
one tiny web view (1×1 pixel, Windows WebView2) that runs that player and
nothing else (`crates/kickgate-app/src/webplayer.html`). Everything else, what
to play next, the queue, the screens, Spotify API calls, is Rust.

```
click "Play" (Slint) -> Queue (Rust) -> Spotify Web API "play on device X" (Rust)
                                     -> hidden player plays it, reports position/end -> Queue
```

To keep memory low, the hidden player runs with one page process, no
extensions, and WebView2's "low memory" mode.

## Steps

1. **Done:** logic out of Tauri into `kickgate-backend`; the old window's
   commands only pass calls on.
2. **Done:** native window with sidebar + your playlists, Home
   (Flow with mood/style, Made for you, On repeat, Jump back in), playlist
   table, player bar, side panel with Up next, Liked Songs heart, real
   playback through the hidden player, listening history for the algorithm.
3. **Done:** Search (songs + playlists); the full Flow page (mood,
   style mode, every genre with search, click a chosen style again to remove
   it); song radio (a song from Home or search plays with similar songs after
   it, and any list that runs out keeps going like a radio); world radio
   (country, style, saved stations, prev/next station, streams through the
   same hidden player); song menu (start radio, hide song or artist forever,
   report as AI, "is a real artist").
4. **Done:** Stats (Kickgate's counts + Spotify's top lists),
   Settings (account, ListenBrainz token, start over, normalize, AI filter
   switches and every list, appearance), first-start setup page (check the
   Client ID with Spotify, log in), full screen view (F / Esc), visualizer
   (real levels on Windows, a steady pulse elsewhere; cover colours only with
   the tint on), "Light tint from the cover" (off by default).
5. **Done:** the old web window (`src-tauri`, `ui/`) is removed. Releases build
   `kickgate.exe` and an NSIS installer (per user, no admin rights).

## Try it

```
cargo run -p kickgate-app --release
```

The first start shows the setup page (your own Spotify app's Client ID, then
log in). `KICKGATE_DEMO=1` shows made-up songs
without Spotify. The window is drawn by the CPU by default (less memory);
`KICKGATE_GPU=1` uses the GPU instead.

## Memory

| | RAM |
|---|---|
| Old web window, 0.2 dev build (Windows Task Manager, 10 processes) | 253.6 MB |
| Native window + hidden player, Windows Task Manager, playing, 704-song playlist open | **184.7 MB** |
| of which the native window itself | 43 MB |
| of which Widevine (Spotify's protection, can't be removed) | 62 MB |
