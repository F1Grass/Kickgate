# Playback: how Kickgate plays music

This is the hardest part of the project, and we want to be honest about it.

| Option | Plays inside Kickgate? | DJ crossfade | Beatmatching | Allowed by Spotify? |
|---|---|---|---|---|
| **Spotify Connect** (Kickgate is the remote, the official Spotify app plays the sound in the background) | Looks like it; sound comes from the Spotify app | Spotify's built-in crossfade only | No | Yes |
| **Web Playback SDK** (official browser player) | Yes on Windows: WebView2 has Widevine (confirmed 2026-11-28). Needs the user's own Spotify developer app Client ID | Basic volume fades | No | Yes |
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

## Update (2026-11-28): Web Playback SDK is the main player

Spotify refuses librespot's audio keys (`error audio key 0 1`) for accounts that have not used an
old eSDK device in the last year, which covers most newer accounts (librespot issue #1649, no fix).
The owner's account is one of them.

So Kickgate now starts Spotify's official **Web Playback SDK inside the Kickgate window** after login
(WebView2 on Windows ships Widevine). The SDK only becomes ready with a token from the user's own
Spotify developer app (Settings → Spotify account → Connect web player); tokens for Spotify's desktop
client ID make it hang silently. librespot stays as a fallback for accounts it still works for.

Trade-off: the SDK's audio is DRM-protected and cannot be processed, so true crossfade/beatmatching
is limited to volume fades in this mode. Other platforms (Android, TV) need a separate check.

## Update (2026-12-10): Tidal as a second music source

Kickgate can now play from Tidal instead of Spotify (Settings → Account → Music source).
Here Kickgate gets the audio file itself (only when Tidal sends it unprotected), streams it into
memory and plays it with rodio (`crates/kickgate-backend/src/tidal_player.rs`). That makes lossless
possible and, next, real DJ Mix with crossfades and beatmatching, which Spotify's player can't do.
It uses Tidal's private API with a key each user pastes; see [TIDAL.md](TIDAL.md) for the risks.
