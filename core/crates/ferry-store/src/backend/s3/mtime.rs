//! The modified time Ferry records in an object's user metadata
//! (SPEC §8.4), in the form rclone reads and writes.
//!
//! S3 cannot set an object's `LastModified`. Tools that care about the
//! source file's time therefore keep it in user metadata, and the de facto
//! standard is rclone's: the key `mtime` (on the wire
//! `x-amz-meta-mtime`), holding seconds since 1970 as a decimal number
//! with up to nine fractional digits and trailing zeros dropped, never in
//! exponent form. Sources, read on 2026-12-22:
//!
//! * `backend/s3/s3.go` in rclone: `metaMtime = "mtime"`, written with
//!   `swift.TimeToFloatString` and read with `swift.FloatStringToTime`;
//! * `meta.go` in `ncw/swift`: the two functions, mirrored below;
//! * rclone's S3 documentation: "stored as metadata on the object as
//!   `X-Amz-Meta-Mtime` as floating point since the epoch, accurate to
//!   1 ns".
//!
//! Ferry writes this for other tools to read and **does not rely on it**:
//! change detection on S3 is size plus ETag, each side compared with its
//! own snapshot (SPEC §6.1). A listing does not return user metadata, so
//! an [`Entry`](crate::Entry)'s `modified` is always the service's own
//! `LastModified`.

use crate::entry::Timestamp;

/// The user-metadata key, as rclone names it.
pub const MTIME_KEY: &str = "mtime";

/// The header that carries it on the wire.
pub const MTIME_HEADER: &str = "x-amz-meta-mtime";

/// Formats a time the way rclone's `swift.TimeToFloatString` does.
///
/// Ferry keeps milliseconds, so there are at most three fractional digits.
#[must_use]
pub fn format(time: Timestamp) -> String {
    let millis = time.as_millis();
    let sign = if millis < 0 { "-" } else { "" };
    let magnitude = millis.unsigned_abs();
    let (secs, frac) = (magnitude / 1_000, magnitude % 1_000);
    if frac == 0 {
        return format!("{sign}{secs}");
    }
    let digits = format!("{frac:03}");
    format!("{sign}{secs}.{}", digits.trim_end_matches('0'))
}

/// Reads a time written by rclone or by Ferry, as rclone's
/// `swift.FloatStringToTime` does: fixed-point seconds, any number of
/// fractional digits, cut to milliseconds. Anything else, including
/// exponent form, is not a time.
#[must_use]
pub fn parse(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, frac) = match digits.split_once('.') {
        Some((whole, frac)) => (whole, frac),
        None => (digits, ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secs: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let mut millis_part: i64 = 0;
    let mut scale = 100;
    for digit in frac.bytes().take(3) {
        millis_part += i64::from(digit - b'0') * scale;
        scale /= 10;
    }
    let magnitude = secs.checked_mul(1_000)?.checked_add(millis_part)?;
    Some(Timestamp::from_millis(if negative {
        -magnitude
    } else {
        magnitude
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn formats_as_rclone_does() {
        // The values in the comments of ncw/swift's meta.go and its tests:
        // trailing zeros dropped, no point for whole seconds.
        let cases = [
            (1_354_040_105_123, "1354040105.123"),
            (1_354_040_105_120, "1354040105.12"),
            (1_354_040_105_100, "1354040105.1"),
            (1_354_040_105_000, "1354040105"),
            (1_580_608_922_468, "1580608922.468"),
            (1, "0.001"),
            (0, "0"),
            (-1_500, "-1.5"),
            (-1, "-0.001"),
        ];
        for (millis, text) in cases {
            assert_eq!(format(Timestamp::from_millis(millis)), text);
        }
    }

    #[test]
    fn parses_what_rclone_writes() {
        // rclone writes nanoseconds; Ferry keeps the first three digits.
        let cases = [
            ("1354040105.123456789", 1_354_040_105_123),
            ("1354040105.1", 1_354_040_105_100),
            ("1354040105", 1_354_040_105_000),
            ("1354040105.", 1_354_040_105_000),
            ("0.001", 1),
            (".5", 500),
            ("-1.5", -1_500),
            (" 1580608922.468 ", 1_580_608_922_468),
        ];
        for (text, millis) in cases {
            assert_eq!(parse(text), Some(Timestamp::from_millis(millis)), "{text}");
        }
    }

    #[test]
    fn refuses_what_is_not_a_fixed_point_number() {
        for text in [
            "", ".", "-", "abc", "1e9", "1.5e3", "12:30", "1,5", "+5", "--1",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
        // Too large to be a time in milliseconds.
        assert_eq!(parse("99999999999999999999"), None);
    }

    #[test]
    fn round_trips_every_millisecond_form() {
        for millis in [
            0,
            1,
            10,
            100,
            999,
            1_000,
            1_001,
            1_580_608_922_468,
            -1,
            -999,
            -1_000,
        ] {
            let time = Timestamp::from_millis(millis);
            assert_eq!(parse(&format(time)), Some(time), "{millis}");
        }
    }
}
