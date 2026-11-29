//! First-run setup wizard ("Set up Kickgate"), the Rust side.
//!
//! The wizard in the UI (ui/setup.js) walks a new user through making their own
//! Spotify developer app. Here we:
//! - say whether this computer is already set up ([`setup_status`]),
//! - check a pasted Client ID with Spotify before logging in ([`check_client_id`]),
//! - open the few web pages the wizard needs ([`open_link`]),
//! - read the account after login and check Premium ([`web_account`]).
//!
//! The rules (what a Client ID looks like, what Spotify's answers mean) are in
//! kickgate-core/src/setup.rs, with tests.

use std::time::Duration;

use kickgate_core::setup::{self, ClientCheck};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Serialize)]
pub struct SetupStatus {
    /// The web player login is saved, made with the user's own Spotify app.
    connected: bool,
    /// The Client ID saved with that login (empty if none).
    client_id: String,
    redirect_uri: &'static str,
}

/// Is this computer set up already? Called when Kickgate starts.
#[tauri::command]
pub fn setup_status(app: AppHandle) -> SetupStatus {
    let client_id = crate::player::saved_web_client_id(&app).unwrap_or_default();
    SetupStatus {
        connected: !client_id.is_empty() && client_id != crate::player::LOGIN_CLIENT_ID,
        client_id,
        redirect_uri: setup::REDIRECT_URI,
    }
}

#[derive(Serialize)]
pub struct ClientIdCheck {
    /// The cleaned-up Client ID (spaces and labels removed).
    client_id: String,
    /// "ok", "unknown_client", "redirect_missing", "unreachable" or "bad_format".
    result: &'static str,
    message: String,
}

/// Checks a pasted Client ID: first that it looks right, then asks Spotify whether
/// the app exists and accepts Kickgate's redirect URI. Nothing is logged in and
/// nothing is saved; this only opens Spotify's login page address and reads the answer.
#[tauri::command]
pub async fn check_client_id(client_id: String) -> ClientIdCheck {
    let id = match setup::normalize_client_id(&client_id) {
        Ok(id) => id,
        Err(e) => return ClientIdCheck { client_id: String::new(), result: "bad_format", message: e.message() },
    };
    let check = probe(&id).await;
    ClientIdCheck { client_id: id, result: check.code(), message: check.message() }
}

async fn probe(client_id: &str) -> ClientCheck {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        // a good app answers with "go to the login page": we only need to see that answer
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return ClientCheck::Unreachable;
    };
    let res = client
        .get("https://accounts.spotify.com/authorize")
        .query(&[
            ("client_id", client_id),
            ("response_type", "code"),
            ("redirect_uri", setup::REDIRECT_URI),
            ("scope", "streaming"),
        ])
        .send()
        .await;
    match res {
        Ok(r) => {
            let status = r.status().as_u16();
            let body = r.text().await.unwrap_or_default();
            setup::classify_authorize(status, &body)
        }
        Err(e) => {
            eprintln!("[setup] could not check the Client ID: {e}");
            ClientCheck::Unreachable
        }
    }
}

/// Opens one of the wizard's web pages in the normal browser.
/// Only the pages listed in kickgate-core (setup::link) can be opened.
#[tauri::command]
pub fn open_link(name: String) -> Result<(), String> {
    let url = setup::link(&name).ok_or("unknown link")?;
    open::that_detached(url).map_err(|e| format!("Could not open the browser: {e}"))
}

#[derive(Deserialize)]
struct Me {
    id: String,
    display_name: Option<String>,
    country: Option<String>,
    product: Option<String>,
}

/// The same shape the UI already uses for the librespot account.
#[derive(Serialize)]
pub struct WebAccount {
    username: String,
    display_name: String,
    country: String,
    /// true when Spotify confirmed Premium, false when it said Free.
    premium: bool,
    /// false when Spotify didn't say (then the web player will tell us).
    premium_known: bool,
}

/// Reads who is logged in through the user's own Spotify app (after the wizard's
/// login, or at start when the login was saved). Fails for Free accounts.
#[tauri::command]
pub async fn web_account(app: AppHandle) -> Result<WebAccount, String> {
    let me: Me = crate::spotify::Api::new(&app).await?.get("/me").await?;
    let premium = setup::premium_from_product(me.product.as_deref());
    if premium == Some(false) {
        return Err("not_premium".into());
    }
    Ok(WebAccount {
        display_name: me.display_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| me.id.clone()),
        username: me.id,
        country: me.country.unwrap_or_default(),
        premium: premium.unwrap_or(true),
        premium_known: premium.is_some(),
    })
}
