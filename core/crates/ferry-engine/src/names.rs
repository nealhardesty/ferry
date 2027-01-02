//! Names the engine makes up: conflict copies, temporary files and trash
//! paths (SPEC §6.6 to §6.8). All pure: the time is an argument.

use crate::filter::{TEMP_INFIX, TRASH_DIR};

/// A civil date and time, UTC or shifted by a fixed offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    /// The year.
    pub year: i64,
    /// 1 to 12.
    pub month: u32,
    /// 1 to 31.
    pub day: u32,
    /// 0 to 23.
    pub hour: u32,
    /// 0 to 59.
    pub minute: u32,
    /// 0 to 59.
    pub second: u32,
    /// 0 = Monday … 6 = Sunday.
    pub weekday: u32,
}

/// Breaks Unix milliseconds into a civil date and time, `offset_minutes`
/// east of UTC.
#[must_use]
pub fn civil(unix_ms: i64, offset_minutes: i32) -> Civil {
    let secs = unix_ms.div_euclid(1000) + i64::from(offset_minutes) * 60;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Days to a civil date: the era-based algorithm, valid for the whole
    // proleptic Gregorian calendar.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Civil {
        year,
        month: u32::try_from(month).unwrap_or(1),
        day: u32::try_from(day).unwrap_or(1),
        hour: u32::try_from(rem / 3600).unwrap_or(0),
        minute: u32::try_from(rem % 3600 / 60).unwrap_or(0),
        second: u32::try_from(rem % 60).unwrap_or(0),
        // 1970-01-01 was a Thursday.
        weekday: u32::try_from((days + 3).rem_euclid(7)).unwrap_or(0),
    }
}

/// `2026-12-22`: the folder a run's trash goes in (SPEC §6.8).
#[must_use]
pub fn date_stamp(unix_ms: i64, offset_minutes: i32) -> String {
    let c = civil(unix_ms, offset_minutes);
    format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)
}

/// Makes a side's label safe to put inside a file name: the characters no
/// portable name can hold become `-`, and the ends are trimmed. This is
/// Ferry's own text, not a user's file name, which is never rewritten
/// (SPEC §6.5).
#[must_use]
pub fn safe_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | ',' | '(' | ')' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c: char| c == ' ' || c == '.');
    if trimmed.is_empty() {
        "Ferry".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Splits a name into stem and extension, the extension with its dot. A
/// leading dot is part of the stem: `.bashrc` has no extension.
#[must_use]
pub fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => name.split_at(at),
        _ => (name, ""),
    }
}

/// The name of a conflict copy (SPEC §6.7):
/// `name (conflict, <side>, <date> <time>).ext`, such as
/// `notes (conflict, iPhone, 2026-12-22 14.32).md`.
///
/// `ordinal` above 1 adds a number, for a second conflict on the same
/// name in the same minute.
#[must_use]
pub fn conflict_name(
    name: &str,
    side_label: &str,
    unix_ms: i64,
    offset_minutes: i32,
    ordinal: u32,
) -> String {
    let (stem, ext) = split_extension(name);
    let c = civil(unix_ms, offset_minutes);
    let label = safe_label(side_label);
    let nth = if ordinal > 1 {
        format!(" {ordinal}")
    } else {
        String::new()
    };
    format!(
        "{stem} (conflict, {label}, {:04}-{:02}-{:02} {:02}.{:02}{nth}){ext}",
        c.year, c.month, c.day, c.hour, c.minute
    )
}

/// Whether a name looks like a conflict copy Ferry made.
#[must_use]
pub fn is_conflict_name(name: &str) -> bool {
    name.contains(" (conflict, ")
}

/// A path's parent and name. The root's parent is itself.
#[must_use]
pub fn split_parent(path: &str) -> (&str, &str) {
    match path.rfind('/') {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => ("", path),
    }
}

/// Joins a folder and a name.
#[must_use]
pub fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

/// The temporary name a file is written under before it is renamed into
/// place: `.<name>.~tmp-<id>`, in the same folder (SPEC §6.6).
///
/// The name part is cut, on a character boundary, so that the whole fits
/// in `max_bytes` (zero for no limit).
#[must_use]
pub fn temp_name(name: &str, id: &str, max_bytes: usize) -> String {
    let fixed = 1 + TEMP_INFIX.len() + id.len();
    let mut stem = name;
    if max_bytes != 0 && fixed + stem.len() > max_bytes {
        let mut cut = max_bytes.saturating_sub(fixed).min(stem.len());
        while cut > 0 && !stem.is_char_boundary(cut) {
            cut -= 1;
        }
        stem = &stem[..cut];
    }
    format!(".{stem}{TEMP_INFIX}{id}")
}

/// The end of a temporary name that says when it was made: `<id>-t<time>`.
/// Two devices that write to one folder may count their runs alike, and the
/// time tells their files apart. It also tells how old the file is, which
/// its own date does not: that is the original's.
#[must_use]
pub fn temp_id(id: &str, now: i64) -> String {
    format!("{id}-t{:x}", now.max(0))
}

/// When a temporary file was made, if its name says so ([`temp_id`]).
#[must_use]
pub fn temp_made_at(name: &str) -> Option<i64> {
    let (_, id) = name.rsplit_once(TEMP_INFIX)?;
    let (_, time) = id.rsplit_once("-t")?;
    i64::from_str_radix(time, 16).ok()
}

/// Where a file goes in its side's trash (SPEC §6.8):
/// `.sync-trash/<date of run>/<original path>`. `attempt` above 1 picks
/// a sibling folder, `<date>.<attempt>`, for when the first is taken.
#[must_use]
pub fn trash_path(date: &str, original: &str, attempt: u32) -> String {
    if attempt > 1 {
        format!("{TRASH_DIR}/{date}.{attempt}/{original}")
    } else {
        format!("{TRASH_DIR}/{date}/{original}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        let c = civil(0, 0);
        assert_eq!(
            (c.year, c.month, c.day, c.hour, c.weekday),
            (1970, 1, 1, 0, 3)
        );
        // 2026-12-22 14:32:10 UTC, a Tuesday.
        let ms = 1_797_949_930_000;
        let c = civil(ms, 0);
        assert_eq!(
            (
                c.year, c.month, c.day, c.hour, c.minute, c.second, c.weekday
            ),
            (2026, 12, 22, 14, 32, 10, 1)
        );
        assert_eq!(date_stamp(ms, 0), "2026-12-22");
        // Ten hours east crosses midnight.
        assert_eq!(date_stamp(ms, 600), "2026-12-23");
        // Leap day, and a date before 1970.
        assert_eq!(date_stamp(951_782_400_000, 0), "2000-02-29");
        assert_eq!(date_stamp(-86_400_000, 0), "1969-12-31");
    }

    #[test]
    fn spec_6_7_conflict_copy_name() {
        let ms = 1_797_949_930_000;
        assert_eq!(
            conflict_name("notes.md", "iPhone", ms, 0, 1),
            "notes (conflict, iPhone, 2026-12-22 14.32).md"
        );
        assert_eq!(
            conflict_name("notes.md", "iPhone", ms, 0, 2),
            "notes (conflict, iPhone, 2026-12-22 14.32 2).md"
        );
        assert_eq!(
            conflict_name(".bashrc", "NAS", ms, 0, 1),
            ".bashrc (conflict, NAS, 2026-12-22 14.32)"
        );
        assert_eq!(
            conflict_name("a.tar.gz", "Home: Server/1", ms, 0, 1),
            "a.tar (conflict, Home- Server-1, 2026-12-22 14.32).gz"
        );
        assert_eq!(
            conflict_name("README", "", ms, 0, 1),
            "README (conflict, Ferry, 2026-12-22 14.32)"
        );
        assert!(is_conflict_name(&conflict_name("x", "y", ms, 0, 1)));
    }

    #[test]
    fn spec_6_6_temporary_names() {
        assert_eq!(temp_name("a.txt", "1f", 0), ".a.txt.~tmp-1f");
        let long = "é".repeat(200);
        let name = temp_name(&long, "abcd", 255);
        assert!(name.len() <= 255);
        assert!(name.ends_with(".~tmp-abcd"));
        assert!(crate::filter::is_temp_name(&name));
    }

    #[test]
    fn spec_6_6_a_temporary_name_says_when_it_was_made() {
        let name = temp_name("a-t5.txt", &temp_id("1f-2a", 1_798_883_739_000), 0);
        assert!(crate::filter::is_temp_name(&name));
        assert_eq!(temp_made_at(&name), Some(1_798_883_739_000));
        for other in [
            ".a-t5.txt.~tmp-1f-2a",
            ".a.~tmp-job7",
            ".a.~tmp-9-tx",
            "a-t5",
        ] {
            assert_eq!(temp_made_at(other), None, "{other}");
        }
    }

    #[test]
    fn spec_6_8_trash_paths() {
        assert_eq!(
            trash_path("2026-12-22", "a/b.txt", 1),
            ".sync-trash/2026-12-22/a/b.txt"
        );
        assert_eq!(
            trash_path("2026-12-22", "a/b.txt", 3),
            ".sync-trash/2026-12-22.3/a/b.txt"
        );
    }

    #[test]
    fn extensions() {
        assert_eq!(split_extension("a.b.c"), ("a.b", ".c"));
        assert_eq!(split_extension(".hidden"), (".hidden", ""));
        assert_eq!(split_extension("trailing."), ("trailing.", ""));
        assert_eq!(split_parent("a/b/c"), ("a/b", "c"));
        assert_eq!(split_parent("c"), ("", "c"));
        assert_eq!(join("", "c"), "c");
        assert_eq!(join("a", "c"), "a/c");
    }
}
