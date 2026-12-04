# Roadmap

What's done, what's next, and what's waiting on something outside this project.
Plans change; this file is updated when they do.

## Done: 0.1.0 BETA (Windows)

- Spotify login with your own developer app, Premium check
- Built-in player through Spotify's official Web Playback SDK (inside WebView2, which has Widevine)
- Player on the side or at the bottom, fullscreen view, visualizer from the real speaker sound
- Home with Kickgate's own mixes and picks, radio from any song or artist (ListenBrainz + your playlists)
- Learning from your own plays, skips and likes, stored only on your computer
- Search with history, playlists and Liked Songs with editing, editable queue
- AI filter framework and community blocklist file
- Windows installer built by GitHub Actions

## Done: 0.2.0 BETA (Windows)

- Native Rust interface ([Slint](https://slint.dev)); only a tiny hidden web view is left to play
  Spotify. About 80–120 MB of RAM instead of about 250 MB. Details: [NATIVE-UI.md](NATIVE-UI.md).
- New look: playlist sidebar, song table, Up next, warm dark colours, teal accent; optional cover tint
- Flow (endless music by taste, mood and style), recommendations that stay in your style, "Why this song?"
- Made for you: Kickgate's own mixes, New for you, mixes for your styles
- World radio (Radio Browser)
- AI blocker: community list with evidence, Report as AI, automatic check of new artists, strict mode
- Hide a song or artist forever, true shuffle, Stats

## Planned for 0.3.0

- **Local music files + real DJ Mix**: crossfade, BPM beatmatching, key and energy ordering. Allowed
  only with your own files; Spotify's policy forbids overlapping Spotify songs (see Postponed).
- **Auto DJ switch for any playlist**: tempo, key and energy ordering; crossfade only with your own files.
- **Lossless playback for local files** (FLAC and similar).
- **Synced lyrics** in fullscreen.
- **Playlist from a mood**: describe it ("rainy evening") and get a playlist.
- **Wrapped any time**: a shareable summary from Stats, whenever you want.
- **Last.fm scrobbling.**
- **Mini player**, Windows media keys and global hotkeys.
- **Shared online AI blocklist**: reports from the app go into one online list that updates for
  everyone, not only through GitHub issues and new releases.
- **Signed Windows installer** (SignPath Foundation is the likely route, see [CODE-SIGNING.md](CODE-SIGNING.md)).

## Later

- **Android**: control the installed Spotify app through Spotify's App Remote SDK (the Web Playback
  SDK doesn't work on phones) and reuse the Rust code.
- **TV**, after Android.

## Postponed

| What | Why it waits |
|---|---|
| Pure Rust playback (librespot) | Since November 2026 Spotify withholds audio keys from librespot for newer accounts (librespot issue #1649), so songs can't be decoded. No fix exists. librespot stays in the code as a fallback. |
| Lossless for Spotify songs | Spotify doesn't offer lossless to third-party apps or the Web Playback SDK. |
| DJ Mix with overlap | Spotify's Developer Policy forbids apps from mixing, overlapping or segueing Spotify songs, even with other Spotify songs, and from combining them with other services' audio. Real mixing (crossfade, tempo matching) comes with your own local music files in **0.3.0**. For Spotify songs, Kickgate only chooses the order (tempo, key, energy). |
| AI audio enhancer | Spotify audio is DRM-protected; an app has no access to the sound. Shelved. |

## Won't do

- Free accounts: Spotify's player for apps requires Premium.
- Downloading or saving audio.
- Getting around DRM, ads or region locks.
- Training machine-learning models on Spotify content (Spotify's Developer Terms forbid it). Learning
  uses only your own local listening data and open third-party data.
