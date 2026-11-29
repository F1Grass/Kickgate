//! First-run setup: the rules behind the "Set up Kickgate" wizard.
//!
//! Spotify lets one developer app serve only 5 people, so every Kickgate user makes
//! their own free Spotify developer app and pastes its Client ID into Kickgate.
//! This module checks what they pasted and explains, in plain words, what to fix.
//! (The network calls live in the app, src-tauri/src/setup.rs; the decisions live here
//! so they can be tested.)

/// Where Spotify sends the browser back after login. It must be added to the
/// Spotify developer app exactly like this (127.0.0.1, not localhost).
pub const REDIRECT_URI: &str = "http://127.0.0.1:8898/login";

/// The page where people create their Spotify developer app.
pub const DASHBOARD_URL: &str = "https://developer.spotify.com/dashboard";
pub const CREATE_APP_URL: &str = "https://developer.spotify.com/dashboard/create";
pub const PREMIUM_URL: &str = "https://www.spotify.com/premium/";
pub const GUIDE_URL: &str = "https://github.com/F1Grass/Kickgate/blob/main/docs/SETUP.md";

/// Links the app is allowed to open in the browser (nothing else can be opened).
pub fn link(name: &str) -> Option<&'static str> {
    match name {
        "dashboard" => Some(DASHBOARD_URL),
        "create-app" => Some(CREATE_APP_URL),
        "premium" => Some(PREMIUM_URL),
        "guide" => Some(GUIDE_URL),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ClientIdError {
    Empty,
    WrongLength(usize),
    NotHex,
}

impl ClientIdError {
    pub fn message(&self) -> String {
        match self {
            ClientIdError::Empty => "Paste your Client ID first.".into(),
            ClientIdError::WrongLength(n) => format!(
                "A Client ID has exactly 32 letters and digits, this one has {n}. Copy it again from your app's Settings page."
            ),
            ClientIdError::NotHex => {
                "A Client ID uses only the digits 0-9 and the letters a-f. Copy it again from your app's Settings page.".into()
            }
        }
    }
}

/// Cleans up a pasted Client ID: removes spaces, line breaks, quotes and a leading
/// "Client ID" label, and makes it lowercase. Then checks it looks right.
pub fn normalize_client_id(input: &str) -> Result<String, ClientIdError> {
    let mut s = input.trim();
    // people sometimes copy the label too: "Client ID: abc..." or "Client ID abc..."
    if let Some(rest) = s.get(..9).filter(|p| p.eq_ignore_ascii_case("client id")).map(|_| &s[9..]) {
        s = rest.trim_start_matches([':', ' ', '\t']);
    }
    let id: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`'))
        .collect::<String>()
        .to_ascii_lowercase();
    if id.is_empty() {
        return Err(ClientIdError::Empty);
    }
    if !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ClientIdError::NotHex);
    }
    if id.len() != 32 {
        return Err(ClientIdError::WrongLength(id.len()));
    }
    Ok(id)
}

/// What Spotify said when Kickgate asked "does this Client ID exist, and does it
/// accept our redirect URI?" (without logging in).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ClientCheck {
    /// Spotify knows the app and the redirect URI is right.
    Ok,
    /// Spotify has no app with this Client ID (typo, or the app was deleted).
    UnknownClient,
    /// The app exists, but the redirect URI was not added (or has a typo).
    RedirectMissing,
    /// No answer (no internet, Spotify down). The user can still try logging in.
    Unreachable,
}

impl ClientCheck {
    pub fn code(self) -> &'static str {
        match self {
            ClientCheck::Ok => "ok",
            ClientCheck::UnknownClient => "unknown_client",
            ClientCheck::RedirectMissing => "redirect_missing",
            ClientCheck::Unreachable => "unreachable",
        }
    }

    pub fn message(self) -> String {
        match self {
            ClientCheck::Ok => "Spotify knows your app. Next: log in.".into(),
            ClientCheck::UnknownClient => {
                "Spotify doesn't know this Client ID. Copy it again from your app's Settings page (not the Client secret).".into()
            }
            ClientCheck::RedirectMissing => format!(
                "Your app exists, but the Redirect URI is missing. In your app's Settings, click Edit, add {REDIRECT_URI} exactly, then Save."
            ),
            ClientCheck::Unreachable => {
                "Couldn't reach Spotify to check. You can still try to log in.".into()
            }
        }
    }
}

/// Reads Spotify's answer to the login page request
/// (`accounts.spotify.com/authorize?client_id=...&redirect_uri=...`).
/// A good app sends the browser on to the login page; a bad one shows an error page
/// that says "INVALID_CLIENT: Invalid client" or "INVALID_CLIENT: Invalid redirect URI".
pub fn classify_authorize(status: u16, body: &str) -> ClientCheck {
    let b = body.to_ascii_lowercase();
    if b.contains("invalid redirect uri") || b.contains("redirect_uri: not supplied") {
        return ClientCheck::RedirectMissing;
    }
    if b.contains("invalid client") || b.contains("invalid_client") {
        return ClientCheck::UnknownClient;
    }
    if (200..400).contains(&status) {
        ClientCheck::Ok
    } else {
        ClientCheck::Unreachable
    }
}

/// Premium according to the `product` field of Spotify's `GET /v1/me`.
/// `None` when Spotify didn't send the field (newer developer apps may not get it);
/// then the web player tells us later ("account error" means no Premium).
pub fn premium_from_product(product: Option<&str>) -> Option<bool> {
    product.map(|p| p.eq_ignore_ascii_case("premium"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn client_id_is_cleaned_up() {
        assert_eq!(normalize_client_id(ID).unwrap(), ID);
        assert_eq!(normalize_client_id(&format!("  {}\n", ID.to_uppercase())).unwrap(), ID);
        assert_eq!(normalize_client_id(&format!("Client ID: {ID}")).unwrap(), ID);
        assert_eq!(normalize_client_id(&format!("client id {ID}")).unwrap(), ID);
        assert_eq!(normalize_client_id(&format!("\"{ID}\"")).unwrap(), ID);
        assert_eq!(normalize_client_id("0123 4567 89ab cdef 0123 4567 89ab cdef").unwrap(), ID);
    }

    #[test]
    fn bad_client_ids_say_why() {
        assert_eq!(normalize_client_id("   "), Err(ClientIdError::Empty));
        assert_eq!(normalize_client_id("abc123"), Err(ClientIdError::WrongLength(6)));
        assert_eq!(normalize_client_id(&format!("{ID}0")), Err(ClientIdError::WrongLength(33)));
        assert_eq!(normalize_client_id("https://developer.spotify.com/dashboard"), Err(ClientIdError::NotHex));
        assert!(ClientIdError::WrongLength(6).message().contains("6"));
    }

    #[test]
    fn spotify_answers_are_understood() {
        assert_eq!(classify_authorize(302, ""), ClientCheck::Ok);
        assert_eq!(classify_authorize(200, "<html>Log in to Spotify</html>"), ClientCheck::Ok);
        assert_eq!(classify_authorize(400, "<p>INVALID_CLIENT: Invalid client</p>"), ClientCheck::UnknownClient);
        assert_eq!(classify_authorize(400, "<p>INVALID_CLIENT: Invalid redirect URI</p>"), ClientCheck::RedirectMissing);
        assert_eq!(classify_authorize(503, "busy"), ClientCheck::Unreachable);
        assert!(ClientCheck::RedirectMissing.message().contains(REDIRECT_URI));
    }

    #[test]
    fn premium_check() {
        assert_eq!(premium_from_product(Some("premium")), Some(true));
        assert_eq!(premium_from_product(Some("free")), Some(false));
        assert_eq!(premium_from_product(None), None);
    }

    #[test]
    fn only_known_links_open() {
        assert_eq!(link("dashboard"), Some(DASHBOARD_URL));
        assert_eq!(link("https://evil.example"), None);
    }
}
