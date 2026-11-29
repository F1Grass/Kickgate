# Setting up Kickgate (Windows)

> 🇧🇬 На български: [START-BG.md](START-BG.md)

Takes about 5 minutes, once. You need a **Spotify Premium** account.

## 1. Install

1. Download `Kickgate_..._x64-setup.exe` from [Releases](https://github.com/F1Grass/Kickgate/releases).
2. Run it. Windows may show a blue **"Windows protected your PC"** window. This happens because the
   installer is not code-signed yet (see [CODE-SIGNING.md](CODE-SIGNING.md)), not because something is wrong.
   Click **More info**, then **Run anyway**.
   The code is open: you can read every line here on GitHub, or build it yourself.

## 2. Follow the setup wizard

When Kickgate starts the first time, it opens **Set up Kickgate**. It shows every click, with copy buttons.
You can open it again any time from **Home → Set up Spotify** or **Settings → Setup guide**.

**Why your own Spotify app?** Spotify lets one developer app serve only 5 people, so a shared Kickgate app
would stop working after 5 users. Making your own is free and takes 3 minutes.

![Step 1](screenshots/setup-1-welcome.png)

### Create your Spotify app

![Step 2](screenshots/setup-2-create-app.png)

1. Click **Open Spotify for Developers** and log in with your Premium account (accept the developer terms if asked).
2. On **Create app**, fill in:
   - **App name:** `Kickgate`
   - **App description:** `My personal Kickgate player`
   - **Redirect URI:** `http://127.0.0.1:8898/login` and click **Add** (exactly this, with `127.0.0.1`, not `localhost`)
3. Under **Which API/SDKs are you planning to use?** tick **Web API** and **Web Playback SDK**.
4. Agree to the terms and click **Save**.

### Paste your Client ID

![Step 3](screenshots/setup-3-client-id.png)

Open your app's **Settings** and copy the **Client ID** (32 letters and digits). Never copy or share the
**Client secret**: Kickgate doesn't need it.

Kickgate checks the Client ID with Spotify right away and tells you if something is wrong:

| Message | What to do |
|---|---|
| *Spotify doesn't know this Client ID* | Copy it again from Settings. Make sure it's the Client ID, not the secret. |
| *The Redirect URI is missing* | In your app's Settings click **Edit**, add `http://127.0.0.1:8898/login`, **Save**. |
| *Couldn't reach Spotify to check* | Check your internet. You can still try to log in. |

### Log in

![Step 4](screenshots/setup-4-login.png)

Your browser opens Spotify's login page. Log in, click **Agree**, come back to Kickgate. Done: the player starts
and your music appears on Home. Next time Kickgate logs in by itself.

## Problems

- **"Kickgate needs Spotify Premium"**: this account is Free. Spotify only lets Premium accounts play in other apps.
  If you have a Premium account, log out of Spotify in your browser, then click **Use another account**.
- **Login port in use**: close other Kickgate windows and try again.
- Anything else: open an [issue](https://github.com/F1Grass/Kickgate/issues) with the message you see.
