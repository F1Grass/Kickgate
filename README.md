# Kickgate

**Real music. No AI filler.** Kickgate is an open-source Spotify Premium client written in Rust.
It hides AI-generated songs, has its own recommendation algorithm, and can blend any playlist
into a seamless DJ-style mix.

> 🇧🇬 Проектът е започнат от български разработчик. Инструкции на български: [docs/START-BG.md](docs/START-BG.md).

![Kickgate home screen](docs/screenshots/home.png)

## Status

**0.1.0 BETA** for Windows: [download the installer from Releases](https://github.com/F1Grass/Kickgate/releases).
Plays music with Spotify's official Web Playback SDK, has its own Home recommendations, radio, playlists,
search and an early AI blocklist. DJ Mix is coming soon. You need Spotify Premium and your own free
Spotify developer app; the setup wizard walks you through it in about 5 minutes (see below). Android and TV later. See [docs/ROADMAP.md](docs/ROADMAP.md).

## Features (planned)

- **AI-song blocker**: a community blocklist with evidence for every entry, plus automatic
  heuristics that flag suspicious artists. You can always override it.
- **Own recommendations**: transparent, explainable ranking, with AI songs removed first.
- **DJ Mix**: reorders a playlist by tempo, key (Camelot wheel) and energy, and blends songs together.
- **Premium only**: Kickgate checks your account and refuses to run on free accounts.
- **Streaming only**: Kickgate never saves audio to disk. Code that adds downloading will not be merged.
- **Lossless**: later, when available.

## Project layout

```
crates/kickgate-core/   Rust logic with no UI: AI filter, recommendations, DJ planner, playback interface
src-tauri/              Windows desktop app (Tauri 2)
ui/                     the app's interface (HTML/CSS/JS)
blocklist/              community list of AI-generated artists
docs/                   roadmap, playback design, guides
```

## Building it yourself (Windows)

1. Install [Rust](https://rustup.rs) and the
   [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) (Microsoft C++ Build Tools, WebView2 is already in Windows 10/11).
2. Install the Tauri CLI: `cargo install tauri-cli --version "^2"`
3. In the project folder: `cargo tauri dev`

Run the tests with `cargo test -p kickgate-core`.

Working only on the interface? Open `ui/index.html` straight in Chrome or Edge. It runs with example data and a JavaScript copy of the DJ planner, no build needed.

## Spotify account setup

Spotify limits each developer app to 5 users, so every Kickgate user registers their own free
Spotify developer app and pastes its Client ID into Kickgate. Kickgate's **setup wizard** opens on first start and
shows every click, with copy buttons, and checks your Client ID with Spotify before you log in.
Guide with screenshots: [docs/SETUP.md](docs/SETUP.md) (English) · [docs/START-BG.md](docs/START-BG.md) (български).

Windows may warn "Windows protected your PC" because the installer isn't code-signed yet: click **More info → Run anyway**.
See [docs/CODE-SIGNING.md](docs/CODE-SIGNING.md).

## Contributing

Contributions are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Disclaimer

Kickgate is not affiliated with or endorsed by Spotify. Spotify is a trademark of Spotify AB.
You need your own Spotify Premium account.
Kickgate plays music through [librespot](https://github.com/librespot-org/librespot), an unofficial
Spotify client library. Spotify does not allow unofficial clients, so use Kickgate at your own risk:
your account could be restricted. See [docs/PLAYBACK.md](docs/PLAYBACK.md).
