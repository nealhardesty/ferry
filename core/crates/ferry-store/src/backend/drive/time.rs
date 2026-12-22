//! RFC 3339 times, as Drive writes them (`2026-12-22T10:11:12.345Z`).
//!
//! Drive keeps `modifiedTime` to the millisecond. Two small functions do
//! not justify a date library in the core.

use crate::entry::Timestamp;

/// Days from 1970-01-01 to the given civil date (proleptic Gregorian).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count from 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn number(text: &str, from: usize, to: usize) -> Option<i64> {
    let digits = text.get(from..to)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Parses an RFC 3339 time. Fractions finer than a millisecond are cut
/// off; an offset other than `Z` is applied. `None` for anything else.
pub(crate) fn parse_rfc3339(text: &str) -> Option<Timestamp> {
    let bytes = text.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year = number(text, 0, 4)?;
    let month = number(text, 5, 7)?;
    let day = number(text, 8, 10)?;
    let hour = number(text, 11, 13)?;
    let minute = number(text, 14, 16)?;
    let second = number(text, 17, 19)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut at = 19;
    let mut millis = 0;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        let start = at;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if at == start {
            return None;
        }
        // Milliseconds are the first three digits, padded on the right.
        let mut scale = 100;
        for digit in &bytes[start..at.min(start + 3)] {
            millis += i64::from(digit - b'0') * scale;
            scale /= 10;
        }
    }
    let offset_minutes = match bytes.get(at) {
        Some(b'Z' | b'z') if at + 1 == bytes.len() => 0,
        Some(sign @ (b'+' | b'-')) if at + 6 == bytes.len() && bytes[at + 3] == b':' => {
            let hours = number(text, at + 1, at + 3)?;
            let minutes = number(text, at + 4, at + 6)?;
            let total = hours * 60 + minutes;
            if *sign == b'+' { total } else { -total }
        }
        _ => return None,
    };
    let days = days_from_civil(year, month, day);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_minutes * 60;
    Some(Timestamp::from_millis(seconds * 1_000 + millis))
}

/// Writes a time as Drive expects it: UTC, to the millisecond.
pub(crate) fn format_rfc3339(time: Timestamp) -> String {
    let millis = time.as_millis();
    let seconds = millis.div_euclid(1_000);
    let fraction = millis.rem_euclid(1_000);
    let days = seconds.div_euclid(86_400);
    let of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{fraction:03}Z",
        of_day / 3_600,
        (of_day % 3_600) / 60,
        of_day % 60
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn parses_what_drive_writes() {
        assert_eq!(
            parse_rfc3339("1970-01-01T00:00:00.000Z")
                .unwrap()
                .as_millis(),
            0
        );
        assert_eq!(
            parse_rfc3339("2026-12-22T10:11:12.345Z")
                .unwrap()
                .as_millis(),
            1_797_934_272_345
        );
        // No fraction, a long fraction, an offset.
        assert_eq!(
            parse_rfc3339("2026-12-22T10:11:12Z").unwrap().as_millis(),
            1_797_934_272_000
        );
        assert_eq!(
            parse_rfc3339("2026-12-22T10:11:12.3456789Z")
                .unwrap()
                .as_millis(),
            1_797_934_272_345
        );
        assert_eq!(
            parse_rfc3339("2026-12-22T10:11:12.5Z").unwrap().as_millis(),
            1_797_934_272_500
        );
        assert_eq!(
            parse_rfc3339("2026-12-22T12:11:12.345+02:00")
                .unwrap()
                .as_millis(),
            1_797_934_272_345
        );
        assert_eq!(
            parse_rfc3339("2026-12-22T05:41:12.345-04:30")
                .unwrap()
                .as_millis(),
            1_797_934_272_345
        );
        assert_eq!(
            parse_rfc3339("1969-12-31T23:59:59.999Z")
                .unwrap()
                .as_millis(),
            -1
        );
    }

    #[test]
    fn refuses_what_is_not_a_time() {
        for bad in [
            "",
            "2026-12-22",
            "2026-12-22T10:11:12",
            "2026-13-22T10:11:12Z",
            "2026-12-22T24:11:12Z",
            "2026-12-22T10:11:12.Z",
            "2026-12-22T10:11:12.345",
            "2026-12-22T10:11:12.345+0200",
            "2026/12/22T10:11:12Z",
            "yesterday at half past ten",
        ] {
            assert!(parse_rfc3339(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn formats_and_round_trips() {
        assert_eq!(
            format_rfc3339(Timestamp::from_millis(0)),
            "1970-01-01T00:00:00.000Z"
        );
        assert_eq!(
            format_rfc3339(Timestamp::from_millis(1_797_934_272_345)),
            "2026-12-22T10:11:12.345Z"
        );
        assert_eq!(
            format_rfc3339(Timestamp::from_millis(-1)),
            "1969-12-31T23:59:59.999Z"
        );
        for millis in [
            0,
            1,
            999,
            951_782_400_000,   // 2000-02-29
            1_709_164_800_123, // 2024-02-29
            4_102_444_799_999, // 2099-12-31
            -86_400_001,
            -2_208_988_800_000, // 1900-01-01
        ] {
            let time = Timestamp::from_millis(millis);
            assert_eq!(parse_rfc3339(&format_rfc3339(time)), Some(time), "{millis}");
        }
    }
}
