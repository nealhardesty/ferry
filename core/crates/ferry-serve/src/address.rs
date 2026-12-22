//! Address text: the one place a request's path is turned into names.
//!
//! Everything a client sends is hostile until shown otherwise. A segment
//! is decoded once, here, and the result is either a plain name or
//! nothing.

use std::fmt::Write as _;

/// The prefix of everything the server itself owns (SPEC §12.2). A share
/// cannot be given a name that begins with an underscore, so nothing under
/// it can collide with one.
pub(crate) const RESERVED: &str = "/_ferry/";

/// Where the loopback player's files are (SPEC §9.5):
/// `/_ferry/play/<token>/<name>`.
pub(crate) const PLAY_PREFIX: &str = "/_ferry/play/";

/// Decodes one path segment's percent-encoding.
///
/// `None` for anything that is not one well-formed name: a malformed
/// escape, bytes that are not UTF-8, an escaped `/` or `\`, a control
/// character, or a segment that is empty, `.` or `..` once decoded.
pub(crate) fn decode_segment(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' => {
                let high = hex(*bytes.get(at + 1)?)?;
                let low = hex(*bytes.get(at + 2)?)?;
                out.push(high << 4 | low);
                at += 3;
            }
            b'/' => return None,
            byte => {
                out.push(byte);
                at += 1;
            }
        }
    }
    let name = String::from_utf8(out).ok()?;
    let plain = !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c == '/' || c == '\\' || c.is_control());
    plain.then_some(name)
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Encodes a name as one path segment. Only RFC 3986's unreserved
/// characters are left as they are, so the result means the same to every
/// parser that will read it.
pub(crate) fn encode_segment(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn names_survive_the_round_trip() {
        for name in [
            "film.mp4",
            "a b.mp4",
            "日本語 の映画.mkv",
            "100% #1 ?&=+.mp3",
            "~tilde_under-dash.x",
            "émission.m4a",
        ] {
            let encoded = encode_segment(name);
            assert!(
                encoded
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)),
                "{encoded}"
            );
            assert_eq!(decode_segment(&encoded).as_deref(), Some(name));
        }
    }

    #[test]
    fn what_is_not_a_plain_name_is_refused() {
        for raw in [
            "", ".", "..", "%2e%2e", "%2E.", "a/b", "a%2Fb", "a%2fb", "a%5Cb", "a\\b", "a%00b",
            "a%0Ab", "%", "%4", "%zz", "%ff", "%c0%af", "a%",
        ] {
            assert_eq!(decode_segment(raw), None, "{raw:?}");
        }
    }

    proptest! {
        #[test]
        fn decoding_never_yields_a_separator_or_a_step(raw in ".{0,40}") {
            if let Some(name) = decode_segment(&raw) {
                prop_assert!(!name.contains('/') && !name.contains('\\'));
                prop_assert!(name != "." && name != ".." && !name.is_empty());
            }
        }

        #[test]
        fn any_name_round_trips(name in "[^/\\\\\\p{Cc}]{1,30}") {
            prop_assume!(name != "." && name != "..");
            prop_assert_eq!(decode_segment(&encode_segment(&name)), Some(name));
        }
    }
}
