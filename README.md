# Kickgate

Kickgate is an open-source Spotify Premium client for Windows, written in Rust. I started it
because I wanted a Spotify app that hides AI-generated songs, recommends music its own way, and
looks the way I like.

It's my first app. I'm not a programmer: I build it together with Claude (Anthropic's AI),
which writes most of the code while I decide what it should do, test it and say what's wrong.
I'd rather say that up front than pretend otherwise.

> Инструкции на български: [docs/START-BG.md](docs/START-BG.md)

![Kickgate home screen](docs/screenshots/home.jpg)

<sub>Screenshots use made-up artists and generated covers. With your account you see your own music and real album art.</sub>

## Status: 0.2.0 BETA

[Download the Windows installer from Releases](https://github.com/F1Grass/Kickgate/releases).
It's still a test version, so expect bugs. Bug reports are very welcome.

The big change in 0.2.0: the whole interface is now Rust. In 0.1.0 it was a web page inside the
app. Now it's a native window drawn with [Slint](https://slint.dev), and on my laptop Kickgate
uses about 80–120 MB of RAM instead of about 250 MB. One tiny hidden web view is left, only to play
music, because Spotify lets apps play songs only through its Web Playback SDK, which needs a
browser engine.

## Before and after

| 0.1.0 (web interface) | 0.2.0 (native Rust) |
|---|---|
| ![0.1.0 home](docs/screenshots/0.1/home.jpg) | ![0.2.0 home](docs/screenshots/home.jpg) |
| ![0.1.0 playlist](docs/screenshots/0.1/playlist.jpg) | ![0.2.0 playlist](docs/screenshots/playlist.jpg) |
| ![0.1.0 fullscreen](docs/screenshots/0.1/fullscreen.jpg) | ![0.2.0 fullscreen](docs/screenshots/fullscreen.jpg) |

I changed the look on purpose. The old one had glowing gradients and glass panels, and from a
distance it looked like every other AI-made app. The new one is closer to a desktop music player:
playlists on the left, a proper song table, Up next on the right, warm dark colours and one teal
accent. If you liked the colours from the cover, there's a setting "Light tint from the cover"
(off by default).

## What's in 0.2.0

- **Built-in player.** Music plays inside Kickgate through Spotify's official Web Playback SDK.
- **Flow.** Press play and Kickgate keeps picking songs, in your taste or in a mood and style you choose. It doesn't run out.
- **Recommendations that stay in your style** instead of jumping from indie to hardstyle.
- **Why this song?** Every recommended song says why it was picked ("You liked The Paper Tides").
- **Made for you** on Home: Kickgate's own mixes, "New for you" from artists you play, mixes for your styles.
- **Radio** from any song, and **world radio**: real radio stations from every country (from [Radio Browser](https://www.radio-browser.info)).
- **AI blocker.** A community list of AI-generated artists (every entry needs public evidence), a **Report as AI** button, and an automatic check of new artists. A strict mode also hides artists that only look AI-made.
- **Hide a song or an artist forever.**
- **True shuffle**: no song repeats until every song has played.
- **Stats** any day of the year, counted from what you play and kept on your computer.
- **Search, your playlists, Liked Songs, an editable queue, fullscreen view** and a **visualizer** that follows the real sound.
- **It learns from you**: finished songs, skips and likes are stored only on your computer.
- **DJ Mix** is visible but marked "Coming soon" (see below for why).

| Flow | World radio |
|---|---|
| ![Flow](docs/screenshots/flow.jpg) | ![World radio](docs/screenshots/radio.jpg) |
| **Stats** | **Song menu: radio, hide, report as AI** |
| ![Stats](docs/screenshots/stats.jpg) | ![Song menu](docs/screenshots/song-menu.jpg) |

![AI filter settings](docs/screenshots/ai-filter.jpg)

## What you need

- **Windows 10 or 11.**
- **Spotify Premium.** Spotify's player for apps doesn't work with free accounts.
- **Your own free Spotify developer app.** Spotify lets one developer app have only 5 users, so
  every Kickgate user makes their own. Kickgate walks you through it on first start, and it takes
  about 5 minutes:
  1. Go to <https://developer.spotify.com/dashboard> and create an app.
  2. Add the redirect URI `http://127.0.0.1:8898/login`.
  3. Tick **Web API** and **Web Playback SDK**.
  4. Copy the **Client ID** and paste it into Kickgate.

  Step-by-step guide: [docs/SETUP.md](docs/SETUP.md) · [docs/START-BG.md](docs/START-BG.md) (български).

The installer isn't code-signed yet, so Windows may say "Windows protected your PC". Click
**More info → Run anyway**. Why: [docs/CODE-SIGNING.md](docs/CODE-SIGNING.md).

**Updating from 0.1.0:** uninstall 0.1.0 first (Windows Settings → Apps → Kickgate). If it asks
about deleting app data, leave that unticked. 0.2.0 keeps your login, settings and what Kickgate learned.

## Roadmap

Details and reasons: [docs/ROADMAP.md](docs/ROADMAP.md).

**Planned features for 0.3.0**
- **Your own music files + a real DJ Mix**: crossfades, matched tempo (BPM) and key. Real mixing is
  only allowed with your own files, not with Spotify songs (see below).
- **Auto DJ switch for any playlist**: orders songs by tempo, key and energy. With your own files it
  also crossfades; with Spotify songs it only chooses the order.
- **Lossless playback for your own files** (FLAC and similar).
- **Synced lyrics** in fullscreen.
- **Playlist from a mood**: type something like "rainy evening" and get a playlist.
- **Your own "Wrapped" any time**: a summary from Stats you can share, without waiting for December.
- **Last.fm scrobbling.**
- **Mini player**, plus the Windows media keys and global hotkeys.
- **A shared online AI blocklist**: songs you report go into one list that updates for everyone.
- **A signed Windows installer**, so Windows stops warning about it (probably through SignPath Foundation).

**Later**
- **Android app.** The idea is to control the installed Spotify app with Spotify's App Remote SDK,
  because the Web Playback SDK doesn't run on phones.
- **TV app**, after Android.

**Postponed, and why**
- **Pure Rust playback (librespot).** It was the first plan. Since November 2026 Spotify refuses to
  give librespot the audio keys for newer accounts, mine included, so songs can't be decoded.
  There's no fix right now. The code stays in as a fallback in case that changes.
- **Lossless for Spotify songs.** Spotify doesn't give lossless to third-party apps or to the Web
  Playback SDK. If that changes, Kickgate will use it.
- **DJ Mix with Spotify songs that overlap.** Spotify's Developer Policy doesn't allow apps to mix or
  overlap Spotify songs, even with other Spotify songs. For Spotify songs Kickgate can only choose the order.
- **AI audio enhancer** ("make it sound better"). Spotify audio is DRM-protected, so an app can't
  touch the sound. Shelved.

**Rules that won't change**
- Premium only. Streaming only: Kickgate never saves audio, and code that adds downloading won't be merged.
- No getting around DRM, ads or region locks.

## Building it yourself (Windows)

1. Install [Rust](https://rustup.rs) and the Microsoft C++ Build Tools
   (WebView2, used only for the hidden Spotify player, is already in Windows 10/11).
2. In the project folder: `cargo run -p kickgate-app --release`

`KICKGATE_DEMO=1` opens the window with made-up songs, without Spotify (that's how the screenshots
are made). Tests: `cargo test -p kickgate-core -p kickgate-backend`. Note that `main` may already
contain unreleased changes.

```
crates/kickgate-core/    Rust logic with no UI: AI filter, recommendations, Flow, radio, shuffle
crates/kickgate-backend/ Spotify login, data, everything that talks to the network
crates/kickgate-app/     the window (Slint, all Rust) and the hidden Spotify player
installer/               the Windows installer script (NSIS)
blocklist/               community list of AI-generated artists
docs/                    setup guides, roadmap, playback notes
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
