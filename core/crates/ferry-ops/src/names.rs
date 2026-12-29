//! Names: comparing them for people, and making new ones.
//!
//! Ferry never rewrites a name to make it fit (SPEC §6.5). The only names
//! this module invents are the ones a person asked for: the numbered name of
//! a kept-both copy (SPEC §9.2), the conflict copy of a remote edit
//! (SPEC §9.3) and the hidden temporary name of a file being written
//! (SPEC §6.6).

use ferry_store::own::{BACKUP_INFIX, TEMP_INFIX};
use std::cmp::Ordering;

use ferry_store::Timestamp;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// A name reduced to what a person means by it: no letter case, no accents,
/// one Unicode form. `Résumé.PDF`, `resume.pdf` and the decomposed spelling
/// of either all give `resume.pdf`.
///
/// Used for search and for sort order, never to decide whether two files
/// are the same file: that is the store's rule, [`ferry_store::fold_name`].
#[must_use]
pub fn fold_for_people(name: &str) -> String {
    name.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Compares two folded names the way a file list should: runs of digits
/// compare as numbers, so `file2` sorts before `file10`.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (run_a, rest_a) = split_digits(a);
                let (run_b, rest_b) = split_digits(b);
                let (num_a, num_b) = (trim_zeros(run_a), trim_zeros(run_b));
                let by_value = num_a.len().cmp(&num_b.len()).then_with(|| num_a.cmp(num_b));
                // Equal numbers: fewer leading zeros first, so the order is total.
                let ordering = by_value.then_with(|| run_a.len().cmp(&run_b.len()));
                if ordering != Ordering::Equal {
                    return ordering;
                }
                a = rest_a;
                b = rest_b;
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(y);
                }
                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}

fn split_digits(bytes: &[u8]) -> (&[u8], &[u8]) {
    let end = bytes
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(bytes.len());
    bytes.split_at(end)
}

fn trim_zeros(digits: &[u8]) -> &[u8] {
    let start = digits
        .iter()
        .position(|b| *b != b'0')
        .unwrap_or(digits.len());
    &digits[start..]
}

/// Splits a file name into the part before its extension and the extension
/// with its dot. A leading dot is part of the name, not an extension:
/// `.profile` has none.
#[must_use]
pub fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && dot + 1 < name.len() => name.split_at(dot),
        _ => (name, ""),
    }
}

/// The extension of a name in lower case, without the dot; empty when it
/// has none. What "sort by kind" groups on.
#[must_use]
pub fn extension(name: &str) -> String {
    split_extension(name)
        .1
        .trim_start_matches('.')
        .to_lowercase()
}

/// The `n`th name for a copy kept beside an existing file (SPEC §9.2):
/// `notes 2.md`, `notes 3.md`. Folders have no extension to keep.
#[must_use]
pub fn numbered_name(name: &str, is_folder: bool, n: u32) -> String {
    if is_folder {
        return format!("{name} {n}");
    }
    let (stem, ext) = split_extension(name);
    format!("{stem} {n}{ext}")
}

/// The hidden name a file is written under until it is complete
/// (SPEC §6.6): `.<name>.~tmp-<id>`.
#[must_use]
pub fn temp_name(name: &str, id: &str) -> String {
    format!(".{name}{TEMP_INFIX}{id}")
}

/// The hidden name the old file waits under while its replacement is moved
/// into place.
#[must_use]
pub fn backup_name(name: &str, id: &str) -> String {
    format!(".{name}{BACKUP_INFIX}{id}")
}

/// The name a backup name was made from: `notes.md` for
/// `.notes.md.~old-<id>`. `None` for any other name.
#[must_use]
pub fn backed_up_name(name: &str) -> Option<&str> {
    let (original, _) = name.strip_prefix('.')?.rsplit_once(BACKUP_INFIX)?;
    (!original.is_empty()).then_some(original)
}

/// Whether a name is the temporary file of a queued job
/// (`.<name>.~tmp-job<n>`), and not of a save, an archive or a sync,
/// whose names end otherwise.
#[must_use]
pub fn is_job_temp(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|rest| rest.rsplit_once(TEMP_INFIX))
        .is_some_and(|(original, id)| {
            let n = id.strip_prefix("job").unwrap_or("");
            !original.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
        })
}

/// Whether a name is one of this crate's temporary names: a file being
/// written, or the backup of one being replaced. Browse hides them, and
/// search never reports them. The definition is `ferry-store`'s
/// ([`ferry_store::own`]), which the engine goes by too, so that what is
/// hidden here is never synced there.
#[must_use]
pub fn is_temporary(name: &str) -> bool {
    ferry_store::own::is_transient_name(name)
}

/// The name of a conflict copy (SPEC §6.7):
/// `notes (conflict, iPhone, 2026-12-22 14.32).md`. The time is UTC: the
/// core has no time zone.
#[must_use]
pub fn conflict_name(name: &str, side: &str, at: Timestamp) -> String {
    let (stem, ext) = split_extension(name);
    let (year, month, day, hour, minute, _) = civil(at.as_millis());
    // A side name is free text; keep the path separator out of the name.
    let side = side.replace('/', "-");
    format!("{stem} (conflict, {side}, {year:04}-{month:02}-{day:02} {hour:02}.{minute:02}){ext}")
}

/// Unix milliseconds as a civil date and time in UTC:
/// (year, month, day, hour, minute, second).
#[must_use]
pub fn civil(millis: i64) -> (i64, u32, u32, u32, u32, u32) {
    let secs = millis.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    // Days since 1970-01-01 to a proleptic Gregorian date (the well-known
    // era arithmetic: 400-year eras of 146,097 days, years starting in March).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        small(month),
        small(day),
        small(of_day / 3_600),
        small(of_day % 3_600 / 60),
        small(of_day % 60),
    )
}

/// The inverse of [`civil`]: a UTC date and time as Unix milliseconds.
#[must_use]
pub fn from_civil(year: i64, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second)) * 1000
}

fn small(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

/// A search query, prepared once and matched against many names
/// (SPEC §9.4).
///
/// Words separated by spaces must all appear in the name, in any order.
/// A query containing `*` or `?` is a pattern for the whole name instead.
/// Both ignore case and accents.
#[derive(Clone, Debug)]
pub struct NameQuery {
    terms: Vec<String>,
    pattern: Option<Vec<char>>,
}

impl NameQuery {
    /// Prepares a query. An empty query matches nothing.
    #[must_use]
    pub fn new(query: &str) -> Self {
        let folded = fold_for_people(query.trim());
        if folded.contains(['*', '?']) {
            return Self {
                terms: Vec::new(),
                pattern: Some(folded.chars().collect()),
            };
        }
        Self {
            terms: folded.split_whitespace().map(str::to_owned).collect(),
            pattern: None,
        }
    }

    /// Whether the query can match anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty() && self.pattern.is_none()
    }

    /// Whether a name matches.
    #[must_use]
    pub fn matches(&self, name: &str) -> bool {
        if self.is_empty() {
            return false;
        }
        let folded = fold_for_people(name);
        match &self.pattern {
            Some(pattern) => {
                let name: Vec<char> = folded.chars().collect();
                wildcard(pattern, &name)
            }
            None => self.terms.iter().all(|term| folded.contains(term.as_str())),
        }
    }
}

/// `*` matches any run, `?` one character. Iterative, so a hostile pattern
/// cannot blow the stack or the clock.
fn wildcard(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_ignores_case_accents_and_unicode_form() {
        assert_eq!(fold_for_people("Résumé.PDF"), "resume.pdf");
        assert_eq!(fold_for_people("Re\u{301}sume\u{301}.pdf"), "resume.pdf");
        assert_eq!(fold_for_people("ÅNGSTRÖM"), "angstrom");
    }

    #[test]
    fn numbers_sort_by_value() {
        let mut names = vec!["file10", "file2", "file1", "file02", "file", "file2a"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            // Equal numbers are settled on the spot: fewer zeros first.
            ["file", "file1", "file2", "file2a", "file02", "file10"]
        );
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        assert_eq!(
            natural_cmp("99999999999999999999999", "100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn extensions_split_where_a_person_would() {
        assert_eq!(split_extension("notes.md"), ("notes", ".md"));
        assert_eq!(split_extension(".profile"), (".profile", ""));
        assert_eq!(split_extension("archive.tar.gz"), ("archive.tar", ".gz"));
        assert_eq!(split_extension("trailing."), ("trailing.", ""));
        assert_eq!(extension("Photo.JPG"), "jpg");
        assert_eq!(extension("Makefile"), "");
    }

    #[test]
    fn invented_names_follow_the_documents() {
        assert_eq!(numbered_name("notes.md", false, 2), "notes 2.md");
        assert_eq!(numbered_name("photos.2024", true, 3), "photos.2024 3");
        assert_eq!(temp_name("a.txt", "7"), ".a.txt.~tmp-7");
        assert!(is_temporary(".a.txt.~tmp-7"));
        assert!(is_temporary(".a.txt.~old-7"));
        assert!(!is_temporary("a.~tmp-7"));
        let at = Timestamp::from_millis(from_civil(2026, 12, 22, 14, 32, 5));
        assert_eq!(
            conflict_name("notes.md", "iPhone", at),
            "notes (conflict, iPhone, 2026-12-22 14.32).md"
        );
    }

    #[test]
    fn civil_dates_round_trip() {
        assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil(951_782_400_000), (2000, 2, 29, 0, 0, 0));
        for millis in [
            -86_400_000,
            0,
            1_000,
            951_782_400_000,
            1_798_000_000_000,
            4_102_444_800_000,
        ] {
            let (y, mo, d, h, mi, s) = civil(millis);
            assert_eq!(from_civil(y, mo, d, h, mi, s), millis);
        }
    }

    #[test]
    fn queries_match_words_in_any_order_and_patterns_whole() {
        let query = NameQuery::new("  tax 2024 ");
        assert!(query.matches("2024 Tax return.pdf"));
        assert!(!query.matches("tax 2023.pdf"));
        assert!(NameQuery::new("resume").matches("Résumé.pdf"));
        let pattern = NameQuery::new("*.JPG");
        assert!(pattern.matches("img_1.jpg"));
        assert!(!pattern.matches("img_1.jpg.txt"));
        assert!(NameQuery::new("img_?.jpg").matches("IMG_1.jpg"));
        assert!(!NameQuery::new("img_?.jpg").matches("IMG_10.jpg"));
        assert!(!NameQuery::new("   ").matches("anything"));
        assert!(NameQuery::new("a*a*a*a*a*b").matches(&"a".repeat(60).replace("aaaaa", "aaaab")));
    }
}
