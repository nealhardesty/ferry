//! Unguessable tokens for addresses (SPEC §9.5, §12.2).
//!
//! A token is the whole of the access check for a loopback address: any
//! program on the device can connect to the loopback interface, so knowing
//! the address must be the same thing as having been handed it.

use std::fmt;

use data_encoding::BASE64URL_NOPAD;
use subtle::ConstantTimeEq;

use crate::error::ServeError;

/// Random bytes in a token: 256 bits, twice what SPEC §12.2 asks of a
/// secret link, because this one guards files that may come from a vault.
pub(crate) const TOKEN_BYTES: usize = 32;

/// The length of a token as it appears in an address.
pub(crate) const TOKEN_TEXT_LEN: usize = 43;

/// A token. Comparing two takes the same time whatever they hold, and
/// neither `Debug` nor anything else in this crate prints one.
#[derive(Clone)]
pub(crate) struct Token([u8; TOKEN_BYTES]);

impl Token {
    /// A new token from the operating system's random source.
    pub(crate) fn generate() -> Result<Self, ServeError> {
        let mut bytes = [0_u8; TOKEN_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| ServeError::Random)?;
        Ok(Self(bytes))
    }

    /// Reads a token from one address segment. Anything that is not
    /// exactly a token's text is `None`.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        if text.len() != TOKEN_TEXT_LEN {
            return None;
        }
        let decoded = BASE64URL_NOPAD.decode(text.as_bytes()).ok()?;
        let bytes: [u8; TOKEN_BYTES] = decoded.try_into().ok()?;
        // Base64 has spare bits in the last character; only the canonical
        // spelling is a token, so one token has exactly one address.
        let token = Self(bytes);
        (token.to_text() == text).then_some(token)
    }

    /// The token as it appears in an address: URL-safe, no padding.
    pub(crate) fn to_text(&self) -> String {
        BASE64URL_NOPAD.encode(&self.0)
    }

    /// Whether two tokens are the same, in constant time.
    pub(crate) fn matches(&self, other: &Self) -> subtle::Choice {
        self.0.ct_eq(&other.0)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(…)")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_token_round_trips_through_its_text() {
        let token = Token::generate().unwrap();
        let text = token.to_text();
        assert_eq!(text.len(), TOKEN_TEXT_LEN);
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        let back = Token::parse(&text).unwrap();
        assert!(bool::from(token.matches(&back)));
    }

    #[test]
    fn tokens_differ() {
        let a = Token::generate().unwrap();
        let b = Token::generate().unwrap();
        assert!(!bool::from(a.matches(&b)));
    }

    #[test]
    fn only_the_canonical_spelling_parses() {
        let token = Token::generate().unwrap();
        let text = token.to_text();
        // 32 bytes leave 2 spare bits in the 43rd character: flipping one
        // decodes to the same bytes in a lenient decoder.
        let last = text.as_bytes()[TOKEN_TEXT_LEN - 1];
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let index = alphabet.iter().position(|c| *c == last).unwrap();
        let twin = alphabet[index ^ 1] as char;
        let mut other = text[..TOKEN_TEXT_LEN - 1].to_owned();
        other.push(twin);
        assert!(Token::parse(&other).is_none());
        assert!(Token::parse(&text[..42]).is_none());
        assert!(Token::parse(&format!("{text}A")).is_none());
        assert!(Token::parse("").is_none());
        assert!(Token::parse(&"é".repeat(21)).is_none());
        assert!(Token::parse(&"=".repeat(43)).is_none());
    }

    #[test]
    fn debug_does_not_print_the_token() {
        let token = Token::generate().unwrap();
        assert!(!format!("{token:?}").contains(&token.to_text()));
    }
}
