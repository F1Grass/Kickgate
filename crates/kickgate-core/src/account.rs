//! Kickgate works only for Spotify Premium subscribers.

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AccountError {
    #[error("Kickgate requires Spotify Premium (this account is '{0}')")]
    NotPremium(String),
}

/// `product` is the field returned by Spotify's `GET /v1/me` endpoint.
pub fn ensure_premium(product: &str) -> Result<(), AccountError> {
    if product.eq_ignore_ascii_case("premium") {
        Ok(())
    } else {
        Err(AccountError::NotPremium(product.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premium_is_allowed_free_is_not() {
        assert!(ensure_premium("premium").is_ok());
        assert!(ensure_premium("free").is_err());
        assert!(ensure_premium("open").is_err());
    }
}
