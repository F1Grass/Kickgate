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

## Phase 2: AI blocker ✅ (0.2.0)
- Community blocklist (31 confirmed + 15 likely AI artists to start), refreshed from GitHub at every start; hides songs everywhere (search, playlists, queue, radio, mixes; Spotify playlists skip them)
- Automatic check of each new artist you hear: release rate, catalogue size and age, presence on MusicBrainz, "AI" in the name ("Maybe AI" label, hidden in strict mode)
- "Report as AI" button: hides the artist at once and opens a ready-filled GitHub issue
- Hide a song or artist forever; per-user allowlist ("real artist") and strict mode
- Also in 0.2.0: true shuffle (random, every song once) and listening stats any time

## Phase 3: Own recommendations
Spotify removed its recommendations endpoint for new apps, so Kickgate builds its own:
- Taste profile from the user's saved tracks, playlists and recently played
- Candidate songs from similar-artist data on ListenBrainz / Last.fm (open APIs), then looked up on Spotify
- Ranking v0 (in `recommend.rs`), later improved with listening feedback (skips, likes) stored locally
- Note: Spotify's Developer Terms forbid training ML models on Spotify content, so learning uses only the user's own local interaction data and open third-party data

### 0.2.0: Flow, "Why this?", genres, worldwide radio
- **Flow** (`kickgate-core/src/flow.rs`, `src-tauri/src/flow_build.rs`): one button, endless music. Moods (Any, Chill, Energy, Focus, Party, Discover) are judged from each song's energy and tempo, so there are no sliders. Style: your taste, a random style for the mood, or any genre (Kickgate's 400+ built-in genres plus MusicBrainz's full list of about 2000, searched in the picker). Songs come from ListenBrainz's style radio, Spotify search by genre and your Liked Songs.
- **Why this?** (`kickgate-core/src/why.rs`): a short reason under every radio and Flow song, and all reasons under the song playing.
- **Song genre** (`src-tauri/src/genres.rs`): MusicBrainz artist tags that are real genres, Deezer album genre as a fallback, cached per artist.
- **Worldwide radio** (`src-tauri/src/world_radio.rs`, `ui/worldradio.js`): about 50,000 stations from Radio Browser, by name, country and style, with saved stations. Radio and Spotify never play at the same time.

## Phase 4: DJ Mix
- Tempo/key/energy for each song. Spotify no longer provides these to new apps, so: open databases first (e.g. AcousticBrainz archive, GetSongBPM), with librespot we can also analyse tempo and key locally from the audio while it plays (in memory only)
- Ordering by Camelot key, BPM and energy curve (done in `dj.rs`)
- Two-deck mixer on top of librespot: crossfades, tempo matching (time-stretch), beat alignment

## Phase 5: Release
- Windows installer (NSIS) built by GitHub Actions, GitHub Releases ✅ (0.1.0 BETA)
- Auto-update, code signing

## Later
- Android (Tauri 2 mobile), TV, lossless when Spotify offers it to third parties
