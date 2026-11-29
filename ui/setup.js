// "Set up Kickgate": the first-run wizard.
// Walks a new user through making their own free Spotify developer app, pasting its
// Client ID and logging in. The checks run in Rust (src-tauri/src/setup.rs and
// kickgate-core/src/setup.rs); this file only shows the steps.
// Uses helpers from main.js (call, toast, icon, esc, real, startWebPlayer, render).

const Setup = (() => {
  const REDIRECT = "http://127.0.0.1:8898/login";
  const STEPS = ["welcome", "create", "client", "login"];
  const w = { step: "welcome", clientId: "", check: null, checking: false, loggingIn: false, error: "" };
  let wrap = null;

  const inApp = () => !!window.__TAURI__;

  function open(step = "welcome") {
    w.step = step; w.error = "";
    if (!wrap || !wrap.isConnected) {
      wrap = document.createElement("div");
      wrap.className = "modal-wrap setup-wrap";
      document.body.appendChild(wrap);
    }
    draw();
  }
  function close() { if (wrap) { wrap.remove(); wrap = null; } }
  const isOpen = () => !!(wrap && wrap.isConnected);

  function dots() {
    const i = STEPS.indexOf(w.step);
    if (i < 0) return "";
    return `<div class="setup-dots" aria-label="Step ${i + 1} of ${STEPS.length}">${STEPS.map((_, k) => `<i class="${k < i ? "done" : k === i ? "on" : ""}"></i>`).join("")}<span>Step ${i + 1} of ${STEPS.length}</span></div>`;
  }

  const copyRow = (label, value, note = "") => `
    <div class="copy-row">
      <div class="grow"><div class="copy-label">${label}</div><code>${esc(value)}</code>${note ? `<div class="copy-note">${note}</div>` : ""}</div>
      <button class="btn" data-setup="copy" data-value="${esc(value)}">${icon("copy")}Copy</button>
    </div>`;

  const views = {
    welcome: () => `
      <h2>Welcome to Kickgate</h2>
      <p class="setup-lead">Let's connect your Spotify. It takes about 5 minutes and you only do it once.</p>
      <ul class="setup-needs">
        <li>${icon("check")}<span><b>Spotify Premium.</b> Spotify's player works only with Premium accounts.</span></li>
        <li>${icon("check")}<span><b>Your own free Spotify app.</b> Spotify lets one app serve only 5 people, so everyone makes their own. We'll show you every click.</span></li>
      </ul>
      <div class="modal-actions"><button class="btn" data-setup="later">Later</button><span class="spacer"></span><button class="btn primary" data-setup="go" data-to="create">Start</button></div>`,

    create: () => `
      <h2>Create your Spotify app</h2>
      <ol class="setup-steps">
        <li><span>Open the Spotify developer site and log in with your <b>Premium</b> account. If it asks, accept the developer terms.</span>
          <button class="btn primary" data-setup="link" data-link="create-app">${icon("external")}Open Spotify for Developers</button></li>
        <li><span>On the <b>Create app</b> page, copy these into the form:</span>
          ${copyRow("App name", "Kickgate")}
          ${copyRow("App description", "My personal Kickgate player")}
          ${copyRow("Redirect URI", REDIRECT, "Paste it, then click <b>Add</b>. It must be exactly this, with 127.0.0.1 (not localhost).")}</li>
        <li><span>Under <b>Which API/SDKs are you planning to use?</b> tick <b>Web API</b> and <b>Web Playback SDK</b>.</span></li>
        <li><span>Tick that you agree to the terms and click <b>Save</b>.</span></li>
      </ol>
      <div class="modal-actions"><button class="btn" data-setup="go" data-to="welcome">Back</button><span class="spacer"></span><button class="btn primary" data-setup="go" data-to="client">I made the app</button></div>`,

    client: () => {
      const c = w.check;
      const tone = !c ? "" : c.result === "ok" ? "good" : c.result === "unreachable" ? "warn" : "bad";
      const canGo = c && (c.result === "ok" || c.result === "unreachable");
      return `
      <h2>Paste your Client ID</h2>
      <p class="setup-lead">On your new app's page, open <b>Settings</b> and copy the <b>Client ID</b>. Don't copy the Client secret, Kickgate never needs it.</p>
      <div class="setup-input">
        <input class="input" id="setup-client-id" placeholder="32 letters and digits" value="${esc(w.clientId)}" autocomplete="off" spellcheck="false">
        <button class="btn" data-setup="paste">Paste</button>
      </div>
      <div class="setup-status ${tone}" role="status">${w.checking ? "Checking with Spotify…" : c ? esc(c.message) : "&nbsp;"}</div>
      ${c && c.result === "redirect_missing" ? copyRow("Redirect URI", REDIRECT) : ""}
      <div class="modal-actions"><button class="btn" data-setup="go" data-to="create">Back</button><span class="spacer"></span>
        ${canGo ? `<button class="btn primary" data-setup="go" data-to="login">Next</button>` : `<button class="btn primary" data-setup="check" ${w.checking ? "disabled" : ""}>Check</button>`}</div>`;
    },

    login: () => `
      <h2>Log in with Spotify</h2>
      <p class="setup-lead">Your browser will open Spotify's login page. Log in, click <b>Agree</b>, then come back here.</p>
      ${w.error ? `<div class="setup-status bad" role="alert">${esc(w.error)}</div>` : ""}
      <div class="modal-actions"><button class="btn" data-setup="go" data-to="client" ${w.loggingIn ? "disabled" : ""}>Back</button><span class="spacer"></span>
        <button class="btn primary" data-setup="login" ${w.loggingIn ? "disabled" : ""}>${w.loggingIn ? "Waiting for the browser…" : "Log in with Spotify"}</button></div>`,

    premium: () => `
      <h2>Kickgate needs Spotify Premium</h2>
      <p class="setup-lead">This Spotify account doesn't have Premium. Spotify only lets Premium accounts play music in other apps like Kickgate.</p>
      <p class="setup-lead">If you have another account with Premium, log out of Spotify in your browser and log in again with that one.</p>
      <div class="modal-actions"><button class="btn" data-setup="later">Close</button><span class="spacer"></span>
        <button class="btn" data-setup="link" data-link="premium">${icon("external")}About Premium</button>
        <button class="btn primary" data-setup="relogin">Use another account</button></div>`,

    done: () => `
      <h2>You're all set</h2>
      <p class="setup-lead">Kickgate is connected to ${esc(real.displayName || (real.account && real.account.username) || "your Spotify")}. The player is starting, and your music will appear on Home in a moment.</p>
      <div class="modal-actions"><span class="spacer"></span><button class="btn primary" data-setup="later">Start listening</button></div>`,
  };

  function draw() {
    if (!isOpen()) return;
    wrap.innerHTML = `<div class="modal setup" role="dialog" aria-modal="true" aria-label="Set up Kickgate">${dots()}${views[w.step]()}</div>`;
    const input = wrap.querySelector("#setup-client-id");
    if (input) { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }
  }

  async function copy(text) {
    try { await navigator.clipboard.writeText(text); }
    catch (_) {
      const t = document.createElement("textarea");
      t.value = text; document.body.appendChild(t); t.select();
      try { document.execCommand("copy"); } catch (_) { /* nothing more to try */ }
      t.remove();
    }
    toast("Copied");
  }

  async function check() {
    if (!inApp()) { toast("Open Kickgate as the app to check the Client ID"); return; }
    w.checking = true; draw();
    try {
      w.check = await window.__TAURI__.core.invoke("check_client_id", { clientId: w.clientId });
      if (w.check.client_id) w.clientId = w.check.client_id;
    } catch (e) { w.check = { result: "unreachable", message: String(e) }; }
    w.checking = false; draw();
  }

  // Spotify's error text after a failed login, in plain words.
  function loginError(e) {
    const m = String(e);
    if (/redirect/i.test(m)) return `Spotify says the Redirect URI doesn't match. Add ${REDIRECT} in your app's Settings (Edit, then Save) and try again.`;
    if (/invalid.?client/i.test(m)) return "Spotify doesn't know this Client ID. Go back and copy it again.";
    if (/address|in use|bind/i.test(m)) return "Another program is using Kickgate's login port (8898). Close other Kickgate windows and try again.";
    return m;
  }

  async function login() {
    if (!inApp()) { toast("Logging in works only inside the app"); return; }
    w.loggingIn = true; w.error = ""; draw();
    try {
      await window.__TAURI__.core.invoke("web_login", { clientId: w.clientId });
      const ok = await afterLogin();
      w.step = ok ? "done" : "premium";
    } catch (e) { w.error = loginError(e); }
    w.loggingIn = false; draw();
  }

  // Reads the account through the user's own app and starts the player.
  // Returns false when Spotify says the account is Free.
  async function afterLogin() {
    try {
      const acc = await window.__TAURI__.core.invoke("web_account");
      real.account = { username: acc.username, country: acc.country, premium: acc.premium };
      real.displayName = acc.display_name;
    } catch (e) {
      if (String(e) === "not_premium") return false;
      console.warn("[Kickgate] could not read the account:", e);
      real.account = real.account || { username: "you", country: "", premium: true };
    }
    real.tasteLoaded = false; real.playlists = null; real.needsReconnect = false; real.needsScopes = false;
    if (typeof WebPlayer !== "undefined" && WebPlayer.ready) { WebPlayer.resetToken(); loadLibrary(); }
    else { real.web = "off"; startWebPlayer(); }
    render();
    return true;
  }

  document.addEventListener("click", (e) => {
    const el = e.target.closest("[data-setup]");
    if (!el || !wrap || !wrap.contains(el)) return;
    const a = el.dataset.setup;
    if (a === "go") { w.step = el.dataset.to; w.error = ""; draw(); }
    else if (a === "later") close();
    else if (a === "copy") copy(el.dataset.value);
    else if (a === "link") { if (inApp()) window.__TAURI__.core.invoke("open_link", { name: el.dataset.link }).catch((err) => toast(String(err))); else window.open("https://developer.spotify.com/dashboard", "_blank"); }
    else if (a === "check") check();
    else if (a === "login" || a === "relogin") { if (a === "relogin") { w.step = "login"; } login(); }
    else if (a === "paste") {
      navigator.clipboard.readText()
        .then((t) => { w.clientId = t.trim(); w.check = null; draw(); check(); })
        .catch(() => toast("Press Ctrl+V in the box to paste"));
    }
  });

  document.addEventListener("input", (e) => {
    if (e.target.id !== "setup-client-id") return;
    w.clientId = e.target.value;
    if (w.check) { w.check = null; const s = wrap.querySelector(".setup-status"); if (s) { s.className = "setup-status"; s.innerHTML = "&nbsp;"; } }
    // pasted a whole Client ID: check it right away
    if (w.clientId.replace(/\s/g, "").length === 32) check();
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && e.target.id === "setup-client-id") check();
  });

  return { open, close, isOpen, afterLogin, setClientId: (id) => { w.clientId = id || ""; } };
})();
