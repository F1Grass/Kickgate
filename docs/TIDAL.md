# Tidal as the music source

Kickgate can play from **Tidal instead of Spotify** (one at a time). Pick it in
**Settings → Account → Music source**.

## What works with Tidal

- Your Tidal playlists, "My favorite songs" and search.
- Playback inside Kickgate, in **lossless (FLAC, CD quality)** when Tidal sends it
  unprotected. Otherwise the best unprotected quality below it.
- The AI filter. Tidal artists are matched to the community list by name, because
  the list holds Spotify IDs.

Home, Flow and Radio still use Spotify for now.

**Only with Tidal and local files:** lossless sound and (coming) DJ Mix with real
crossfades and beatmatching. Spotify's player does not let any app touch its
audio, so these can't work with Spotify.

## Be aware

Tidal gives other apps only 30-second previews through its public developer
program. So Kickgate talks to the same API Tidal's own apps use. **That is against
Tidal's developer terms.** Tidal could block the key you use or, in the worst case,
your account. Use it at your own risk.

Kickgate stays a fair client:
- A Tidal subscription is required. Kickgate never bypasses it.
- Songs are streamed into memory, played and dropped. **Nothing is ever saved to disk.**
- Only audio that Tidal sends **without protection** is played. Kickgate never decrypts anything.

## Your Tidal Client ID

Kickgate does **not** ship a Tidal key, so the project can't be taken down for it.
You paste one yourself:

1. You need the Client ID (and, if it has one, the Client secret) of a Tidal app that
   may log in with a code, like Tidal's apps for TVs and cars do. Open-source Tidal
   clients publish such keys in their code; search for one you trust.
2. In Kickgate open **Settings → Account → Tidal account**, paste the Client ID and
   secret, and press **Connect Tidal**.
3. Your browser opens Tidal's login page. Log in and type the code that Kickgate
   shows under the button.
4. Kickgate switches to Tidal. You can switch back to Spotify any time under
   **Music source**.

The key and your login are saved only on your computer, in `tidal.json` in
Kickgate's data folder (`%APPDATA%\app.kickgate.desktop`). **Log out** in Settings
removes the login.

## Official developer.tidal.com keys

A key from your own app on developer.tidal.com logs in through the browser: add
`http://localhost:8899/tidal` as **Redirect URI** in that app, then press **Connect Tidal**.
Search, playlists and favorites then use Tidal's official API.

Tidal gives such keys only 30-second previews, so songs play in **Tidal's own web player**,
hidden inside Kickgate (like Spotify's). The first time, log in to Tidal in the small window
that appears; Kickgate remembers it. The browser's licensed Widevine module unlocks the songs,
Kickgate never touches the audio. That also means **no DJ Mix** with songs played this way.

Keys that log in with a code play in Kickgate's own player instead (and can do DJ Mix later).

## If something goes wrong

- *"Tidal refused this Client ID"*: the key can't log in with a code. Try another.
- *"Tidal only allows a 30-second preview"*: your subscription isn't active, or the
  key may not play full songs.
- *"Tidal sent this song encrypted"*: this key gets protected audio, which Kickgate
  won't decrypt. Try another key.
