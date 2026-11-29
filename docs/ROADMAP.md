# Roadmap

## Phase 0: Foundation ✅ (in progress)
- Rust workspace, Tauri 2 desktop shell, basic UI
- Core logic with tests: Premium check, AI filter, DJ ordering, recommendation v0, playback interface

## Phase 1: Log in and play (Windows)
- Spotify login (OAuth PKCE, user's own Client ID, token stored in Windows Credential Manager)
- Premium check with `GET /v1/me`
- Library, playlists, search, now-playing bar
- librespot playback backend: login, Premium check, play, pause, seek, volume ✅ (first test version)
- Library, playlists and search from Spotify (next)

## Phase 2: AI blocker
- Load community blocklist, hide tracks everywhere (search, playlists, queue, radio)
- Heuristics: release rate, catalogue size, presence on MusicBrainz / external sites
- "Report AI song" button that prepares a blocklist pull request
- Per-user allowlist and strict mode

## Phase 3: Own recommendations
Spotify removed its recommendations endpoint for new apps, so Kickgate builds its own:
- Taste profile from the user's saved tracks, playlists and recently played
- Candidate songs from similar-artist data on ListenBrainz / Last.fm (open APIs), then looked up on Spotify
- Ranking v0 (in `recommend.rs`), later improved with listening feedback (skips, likes) stored locally
- Note: Spotify's Developer Terms forbid training ML models on Spotify content, so learning uses only the user's own local interaction data and open third-party data

## Phase 4: DJ Mix
- Tempo/key/energy for each song. Spotify no longer provides these to new apps, so: open databases first (e.g. AcousticBrainz archive, GetSongBPM), with librespot we can also analyse tempo and key locally from the audio while it plays (in memory only)
- Ordering by Camelot key, BPM and energy curve (done in `dj.rs`)
- Two-deck mixer on top of librespot: crossfades, tempo matching (time-stretch), beat alignment

## Phase 5: Release
- Windows installer (NSIS) built by GitHub Actions, GitHub Releases ✅ (0.1.0 BETA)
- Auto-update, code signing

## Later
- Android (Tauri 2 mobile), TV, lossless when Spotify offers it to third parties
