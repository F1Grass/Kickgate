# Contributing to Kickgate

Thanks for helping! Kickgate is built by people who want real music without AI filler.

## Ground rules

1. **No downloading.** Never add code that writes audio to disk, records streams, or exports tracks. Such PRs are closed.
2. **Premium only.** Do not remove or weaken the Premium check.
3. **Be fair in the blocklist.** Every artist added to `blocklist/ai-artists.toml` needs a public link proving the music is AI-generated. Real artists get wrongly accused; when in doubt, leave them out.
4. **Respect Spotify's servers.** Cache responses, avoid request spam.
5. **Be kind.** Many contributors are beginners. Review the code, not the person.

## How to contribute

1. Fork the repo and create a branch: `git checkout -b my-feature`.
2. Make your change. Keep it small and focused.
3. Run `cargo fmt`, `cargo clippy` and `cargo test -p kickgate-core`.
4. Open a pull request explaining **what** changed and **why**.

## Adding an AI artist to the blocklist

The easiest way: in Kickgate press **⋯** next to a song → **Report as AI**. It hides the
artist for you and opens a ready-filled GitHub issue (template "Report an AI artist").
Add your evidence there and a maintainer moves it into the list.

To add one yourself:

1. Open the artist in Spotify, Share → Copy link. The ID is the 22 characters after `/artist/`.
2. Add an entry to `blocklist/ai-artists.toml`:
   ```toml
   [[artist]]          # confirmed AI: the creator, label or Spotify says so
   id = "the-spotify-artist-id"
   name = "Artist Name"
   evidence = "https://link-to-proof"
   note = "Bio says the vocals are made with Suno"
   ```
   Use `[[suspect]]` instead of `[[artist]]` when it's likely AI but not confirmed:
   those are only hidden for people who turn on strict mode.
3. Open a pull request titled `blocklist: add <Artist Name>`.

Kickgate downloads the newest list from the `main` branch every time it starts,
so a merged entry reaches every user without a new release.

## Where help is needed

See the roadmap in [docs/ROADMAP.md](docs/ROADMAP.md) and issues labelled `good first issue`.
Logic that does not need the UI goes in `crates/kickgate-core` and must have tests.
