//! Helpers shared by the format layer's unit tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

/// Bytes from hexadecimal, ignoring whitespace.
pub(crate) fn hex(text: &str) -> Vec<u8> {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    data_encoding::HEXLOWER_PERMISSIVE
        .decode(compact.as_bytes())
        .unwrap()
}
