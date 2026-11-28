# Playback: how Kickgate plays music

This is the hardest part of the project, and we want to be honest about it.

| Option | Plays inside Kickgate? | DJ crossfade | Beatmatching | Allowed by Spotify? |
|---|---|---|---|---|
| **Spotify Connect** (Kickgate is the remote, the official Spotify app plays the sound in the background) | Looks like it; sound comes from the Spotify app | Spotify's built-in crossfade only | No | Yes |
| **Web Playback SDK** (official browser player) | Only in a real browser (Chrome/Edge), **not** inside Tauri/Electron: the DRM license request fails in embedded browsers | Basic volume fades | No | Yes |
| **librespot** (open-source Rust implementation of the Spotify protocol) | Yes, a real built-in player | Yes | Yes | **No**: breaks Spotify's Developer Terms; accounts can be banned and the repo can get takedown notices |

All backends implement the `PlaybackBackend` trait in `crates/kickgate-core/src/playback.rs`,
so the app can switch between them without rewriting the UI or the algorithms.

## Decision (2026-11-28): librespot

The project owner chose **librespot** as Kickgate's playback backend, knowing the risks above.
It is the only option that gives a real built-in player with full DJ blending and beatmatching.

What this means for users and contributors:
- Use Kickgate at your own risk. Spotify may restrict or ban accounts that use unofficial clients.
- Kickgate must still behave like a fair client: Premium only, streaming only, never save audio to disk,
  no ad or region bypasses, normal request rates.
- Decrypted audio lives only in memory long enough to be played and mixed, then is discarded.
