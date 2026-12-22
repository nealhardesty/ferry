//! The `Range` request header (RFC 9110 §14), for one file of known size.

/// The most text a `Range` header may hold before it is ignored. A player
/// asks for one range; nothing honest needs more.
const MAX_HEADER_LEN: usize = 256;

/// What a request's `Range` header asks for, once applied to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Requested {
    /// The whole file: no header, a header in another unit, a malformed
    /// header, or several ranges. RFC 9110 lets a server ignore any of
    /// these and answer 200, and that is always a correct answer.
    Whole,
    /// The half-open span `start..end`, never empty, inside the file.
    Part {
        /// The first byte.
        start: u64,
        /// One past the last byte.
        end: u64,
    },
    /// A well-formed range with no byte of the file in it: 416.
    Unsatisfiable,
}

/// Applies a `Range` header to a file of `size` bytes.
///
/// * `bytes=a-b` is bytes `a` to `b` inclusive, cut short at the end of
///   the file;
/// * `bytes=a-` is from `a` to the end;
/// * `bytes=-n` is the last `n` bytes, or the whole file if it is shorter.
///
/// A range that starts at or past the end, or a suffix of no bytes, is
/// unsatisfiable. So is every range of an empty file.
pub(crate) fn resolve(header: Option<&str>, size: u64) -> Requested {
    let Some(header) = header else {
        return Requested::Whole;
    };
    if header.len() > MAX_HEADER_LEN {
        return Requested::Whole;
    }
    let Some((unit, set)) = header.split_once('=') else {
        return Requested::Whole;
    };
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return Requested::Whole;
    }
    let mut specs = set.split(',').map(str::trim);
    let (Some(spec), None) = (specs.next(), specs.next()) else {
        // Several ranges would need a multipart answer. No player asks.
        return Requested::Whole;
    };
    let Some((first, last)) = spec.split_once('-') else {
        return Requested::Whole;
    };
    let (first, last) = (first.trim(), last.trim());
    match (number(first), number(last)) {
        // bytes=-n
        (Number::Absent, Number::Is(suffix)) => {
            if suffix == 0 || size == 0 {
                Requested::Unsatisfiable
            } else {
                Requested::Part {
                    start: size.saturating_sub(suffix),
                    end: size,
                }
            }
        }
        // bytes=a-
        (Number::Is(start), Number::Absent) => {
            if start >= size {
                Requested::Unsatisfiable
            } else {
                Requested::Part { start, end: size }
            }
        }
        // bytes=a-b
        (Number::Is(start), Number::Is(last)) => {
            if last < start {
                Requested::Whole
            } else if start >= size {
                Requested::Unsatisfiable
            } else {
                Requested::Part {
                    start,
                    end: last.saturating_add(1).min(size),
                }
            }
        }
        _ => Requested::Whole,
    }
}

enum Number {
    Absent,
    Is(u64),
    Malformed,
}

/// Digits only: no sign, no space, no hexadecimal. A number too large for
/// 64 bits is still a number, larger than any file.
fn number(text: &str) -> Number {
    if text.is_empty() {
        return Number::Absent;
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Number::Malformed;
    }
    Number::Is(text.parse().unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::Requested::{Part, Unsatisfiable, Whole};
    use super::*;

    fn part(start: u64, end: u64) -> Requested {
        Part { start, end }
    }

    #[test]
    fn the_three_forms() {
        assert_eq!(resolve(Some("bytes=0-0"), 10), part(0, 1));
        assert_eq!(resolve(Some("bytes=0-9"), 10), part(0, 10));
        assert_eq!(resolve(Some("bytes=2-5"), 10), part(2, 6));
        assert_eq!(resolve(Some("bytes=2-"), 10), part(2, 10));
        assert_eq!(resolve(Some("bytes=-3"), 10), part(7, 10));
        assert_eq!(resolve(Some("bytes=9-"), 10), part(9, 10));
    }

    #[test]
    fn a_range_past_the_end_is_cut_short() {
        assert_eq!(resolve(Some("bytes=5-99"), 10), part(5, 10));
        assert_eq!(resolve(Some("bytes=-99"), 10), part(0, 10));
        assert_eq!(
            resolve(Some("bytes=0-99999999999999999999999999"), 10),
            part(0, 10)
        );
        assert_eq!(
            resolve(Some("bytes=0-18446744073709551615"), 10),
            part(0, 10)
        );
    }

    #[test]
    fn nothing_of_the_file_is_unsatisfiable() {
        assert_eq!(resolve(Some("bytes=10-"), 10), Unsatisfiable);
        assert_eq!(resolve(Some("bytes=10-20"), 10), Unsatisfiable);
        assert_eq!(resolve(Some("bytes=-0"), 10), Unsatisfiable);
        assert_eq!(
            resolve(Some("bytes=99999999999999999999999999-"), 10),
            Unsatisfiable
        );
        for header in ["bytes=0-", "bytes=0-0", "bytes=-1"] {
            assert_eq!(resolve(Some(header), 0), Unsatisfiable, "{header}");
        }
    }

    #[test]
    fn what_is_not_one_byte_range_is_ignored() {
        for header in [
            "",
            "bytes",
            "bytes=",
            "bytes=-",
            "bytes=5-2",
            "bytes=a-b",
            "bytes=0x1-0x2",
            "bytes=+1-2",
            "bytes=1 2-3",
            "bytes=--1",
            "bytes=1--2",
            "bytes=0-1,3-4",
            "bytes=0-1,",
            "bytes=,0-1",
            "items=0-1",
            "=0-1",
            "bytes=0-1;q=1",
            "bytes=１-２",
        ] {
            assert_eq!(resolve(Some(header), 10), Whole, "{header:?}");
        }
        assert_eq!(resolve(None, 10), Whole);
        let long = format!("bytes=0-{}", "1".repeat(300));
        assert_eq!(resolve(Some(&long), 10), Whole);
    }

    #[test]
    fn the_unit_and_spaces_are_read_leniently() {
        assert_eq!(resolve(Some("Bytes=0-1"), 10), part(0, 2));
        assert_eq!(resolve(Some("bytes = 0 - 1"), 10), part(0, 2));
        assert_eq!(resolve(Some("bytes= 4-"), 10), part(4, 10));
    }
}
