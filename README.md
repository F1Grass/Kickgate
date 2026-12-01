# Kickgate

Kickgate is an open-source Spotify Premium client for Windows. The logic is written in Rust
(Tauri 2), the interface is HTML/CSS for now. I started it because I wanted a Spotify app that
hides AI-generated songs, recommends music its own way, and looks the way I like.

It's my first app. I'm not a programmer: I build it together with Claude (Anthropic's AI),
which writes most of the code while I decide what it should do, test it and say what's wrong.
I'd rather say that up front than pretend otherwise.

> Инструкции на български: [docs/START-BG.md](docs/START-BG.md)

![Kickgate home screen](docs/screenshots/home.jpg)

<sub>Screenshots use made-up artists and generated covers. With your account you see your own music and real album art.</sub>

## Status: 0.1.0 BETA

[Download the Windows installer from Releases](https://github.com/F1Grass/Kickgate/releases).
It's a first test version, so expect bugs. Bug reports are very welcome.

What's in 0.1.0:

- **Built-in player.** Music plays inside the Kickgate window through Spotify's official Web Playback SDK.
- **Player on the side or at the bottom**, and a **fullscreen** view with a large cover.
- **Visualizer** that follows the actual sound from your speakers.
- **Home** with Kickgate's own picks: mixes built around artists you play, On repeat, Jump back in, Forgotten favourites.
- **Radio** from any song or artist. Kickgate picks the songs itself from ListenBrainz data and your own playlists, not from Spotify's recommendations.
- **It learns from you**: finished songs, skips and likes are stored only on your computer. "Not for this mix" removes a song from the current mix.
- **Search** with history, **your playlists** and **Liked Songs** (create, edit, add, remove), and an **editable queue** you can reorder by dragging.
- **AI filter**: the system for hiding AI-generated artists is in place, but the community list is still being filled. Automatic detection isn't in 0.1.0 yet.
- **DJ Mix** is visible but marked "Coming soon" (see the roadmap for why).

| Playlist | Fullscreen |
|---|---|
| ![Playlist](docs/screenshots/playlist.jpg) | ![Fullscreen player](docs/screenshots/fullscreen.jpg) |
| **Player at the bottom** | **Search** |
| ![Bottom player](docs/screenshots/bottom-player.jpg) | ![Search](docs/screenshots/search.jpg) |

## What you need

- **Windows 10 or 11.** Android and TV are not planned soon.
- **Spotify Premium.** Spotify's player for apps doesn't work with free accounts.
- **Your own free Spotify developer app.** Spotify lets one developer app have only 5 users, so
  every Kickgate user makes their own. It takes about 5 minutes:
  1. Go to <https://developer.spotify.com/dashboard> and create an app.
  2. Add the redirect URI `http://127.0.0.1:8898/login`.
  3. Tick **Web API** and **Web Playback SDK**.
  4. Copy the **Client ID** and paste it in Kickgate under **Settings → Spotify account**.

  Step-by-step guide with screenshots: [docs/SETUP.md](docs/SETUP.md) · [docs/START-BG.md](docs/START-BG.md) (български).

The installer isn't code-signed yet, so Windows may say "Windows protected your PC". Click
**More info → Run anyway**. Why: [docs/CODE-SIGNING.md](docs/CODE-SIGNING.md).

## Roadmap

Short version of what's planned and why some things wait. Details: [docs/ROADMAP.md](docs/ROADMAP.md).

**Next**
- **Stronger AI blocker**: fill the community list (every entry needs public evidence), a "Report as AI" button, and an automatic check of new artists.
- **Better recommendations** that stay in your style instead of jumping between genres.
- **A native Rust interface.** Right now the interface is a web page inside the app. The plan is to
  rewrite it in Rust. One piece stays a hidden web view: Spotify only lets apps play music through
  its Web Playback SDK, and that runs only in a browser engine.

**Postponed, and why**
- **Pure Rust playback (librespot).** It was the first plan. Since November 2026 Spotify refuses to
  give librespot the audio keys for newer accounts, mine included, so songs can't be decoded.
  There's no fix right now. The code stays in as a fallback in case that changes.
- **Lossless audio.** Spotify doesn't give lossless to third-party apps or to the Web Playback SDK.
  If that changes, Kickgate will use it.
- **DJ Mix with songs that overlap.** Spotify's Developer Policy doesn't allow apps to mix or overlap
  Spotify songs, even with other Spotify songs. So real mixing (crossfades, matched tempo) will
  come with **your own music files** in 0.3.0. For Spotify songs Kickgate can only choose the order.
- **AI audio enhancer** ("make it sound better"). Spotify audio is DRM-protected, so an app can't
  touch the sound. Shelved.
- **Android.** Far future. The idea is to control the installed Spotify app with Spotify's App Remote
  SDK, because the Web Playback SDK doesn't run on phones.

**Rules that won't change**
- Premium only. Streaming only: Kickgate never saves audio, and code that adds downloading won't be merged.
- No getting around DRM, ads or region locks.

## Building it yourself (Windows)

1. Install [Rust](https://rustup.rs) and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)
   (Microsoft C++ Build Tools; WebView2 is already in Windows 10/11).
2. Install the Tauri CLI: `cargo install tauri-cli --version "^2"`
3. In the project folder: `cargo tauri dev`

Tests: `cargo test -p kickgate-core`. Note that `main` may already contain unreleased changes.

```
crates/kickgate-core/   Rust logic with no UI: AI filter, recommendations, radio, DJ ordering
src-tauri/              the Windows app (Tauri 2): Spotify login, data, everything that talks to the network
ui/                     the interface (HTML/CSS/JS)
blocklist/              community list of AI-generated artists
docs/                   setup guides, roadmap, playback notes
```

## Contributing

Bug reports, ideas and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first.
To add an AI artist to the blocklist, you need a public source that shows the music is AI-generated.

## License and disclaimer

GPL-3.0. Kickgate is not affiliated with or endorsed by Spotify. Spotify is a trademark of Spotify AB.
Music plays through Spotify's official Web Playback SDK with your own Premium account and your own
developer app. As a fallback Kickgate includes [librespot](https://github.com/librespot-org/librespot),
an unofficial Spotify library that Spotify doesn't allow; it's only used if the official player
can't start. See [docs/PLAYBACK.md](docs/PLAYBACK.md).
