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

## Next

### AI blocker
- Fill the community list. Every entry needs a public source (a creator's admission, a label
  statement, a credible article). Artists who only use AI as a tool are not listed.
- "Report as AI" button that hides the artist right away and opens a ready-filled GitHub issue.
- Automatic check of new artists (release rate, catalogue size, MusicBrainz presence). Unconfirmed
  artists are only hidden in strict mode.

### Recommendations
- Radio and mixes that stay in your style instead of jumping between genres.
- More ways to start music without picking a song first.

### Native Rust interface (in progress)
The interface is being rewritten in Rust with [Slint](https://slint.dev), step by step, while the
web window keeps working. A hidden web view stays for one job: playing Spotify. The Web Playback SDK
is the only route Spotify allows that works for every account, and it runs only in a browser engine.
Plan, steps and how to try it: [NATIVE-UI.md](NATIVE-UI.md).

## Postponed

| What | Why it waits |
|---|---|
| Pure Rust playback (librespot) | Since November 2026 Spotify withholds audio keys from librespot for newer accounts (librespot issue #1649), so songs can't be decoded. No fix exists. librespot stays in the code as a fallback. |
| Lossless | Spotify doesn't offer lossless to third-party apps or the Web Playback SDK. |
| DJ Mix with overlap | Spotify's Developer Policy forbids apps from mixing, overlapping or segueing Spotify songs, even with other Spotify songs, and from combining them with other services' audio. Real mixing (crossfade, tempo matching) comes with your own local music files in **0.3.0**. For Spotify songs, Kickgate only chooses the order (tempo, key, energy). |
| AI audio enhancer | Spotify audio is DRM-protected; an app has no access to the sound. Shelved. |
| Android | Far future. Plan: control the installed Spotify app through Spotify's App Remote SDK (the Web Playback SDK doesn't work on phones) and reuse the Rust code with Tauri for Android. |
| TV | After Android. |
| Code signing | Costs money or a foundation sponsorship (SignPath Foundation is the likely route). See [CODE-SIGNING.md](CODE-SIGNING.md). |

## Won't do

- Free accounts: Spotify's player for apps requires Premium.
- Downloading or saving audio.
- Getting around DRM, ads or region locks.
- Training machine-learning models on Spotify content (Spotify's Developer Terms forbid it). Learning
  uses only your own local listening data and open third-party data.
