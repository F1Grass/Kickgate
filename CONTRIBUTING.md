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

1. Open the artist in Spotify, Share → Copy link. The ID is the part after `/artist/`.
2. Add an entry to `blocklist/ai-artists.toml`:
   ```toml
   [[artist]]
   id = "the-spotify-artist-id"
   name = "Artist Name"
   evidence = "https://link-to-proof"
   ```
3. Open a pull request titled `blocklist: add <Artist Name>`.

## Where help is needed

See the roadmap in [docs/ROADMAP.md](docs/ROADMAP.md) and issues labelled `good first issue`.
Logic that does not need the UI goes in `crates/kickgate-core` and must have tests.
