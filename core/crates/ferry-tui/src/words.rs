//! Numbers, times and names as a person reads them.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// What time it is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// Unix milliseconds.
    pub ms: i64,
    /// Minutes east of UTC.
    pub offset_minutes: i32,
}

/// Year, month, day, hour and minute of a moment, on the clock here.
fn on_the_clock(at: i64, now: Now) -> (i64, usize, i64, i64, i64) {
    let local = at + i64::from(now.offset_minutes) * MINUTE;
    let (days, rest) = (local.div_euclid(DAY), local.rem_euclid(DAY));
    // Days since 1970 to a date, by the usual arithmetic on years that
    // begin in March.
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
        usize::try_from(month).unwrap_or(1),
        day,
        rest / HOUR,
        rest % HOUR / MINUTE,
    )
}

/// Which day of the calendar here a moment is in.
fn day_of(at: i64, now: Now) -> i64 {
    (at + i64::from(now.offset_minutes) * MINUTE).div_euclid(DAY)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A moment in few letters: `09:41` today, `yesterday 18:04`, `Dec 24
/// 18:04`, and with its year when that is another.
#[must_use]
pub fn moment(at: i64, now: Now) -> String {
    let (year, month, day, hour, minute) = on_the_clock(at, now);
    let time = format!("{hour:02}:{minute:02}");
    match day_of(now.ms, now) - day_of(at, now) {
        0 => time,
        1 => format!("yesterday {time}"),
        -1 => format!("tomorrow {time}"),
        _ => {
            let month = MONTHS.get(month.wrapping_sub(1)).unwrap_or(&"");
            if on_the_clock(now.ms, now).0 == year {
                format!("{month} {day} {time}")
            } else {
                format!("{month} {day}, {year}")
            }
        }
    }
}

/// A moment in at most six letters, for a column: `09:41` or `Dec 24`.
#[must_use]
pub fn short_moment(at: i64, now: Now) -> String {
    let (_, month, day, hour, minute) = on_the_clock(at, now);
    if day_of(now.ms, now) == day_of(at, now) {
        return format!("{hour:02}:{minute:02}");
    }
    format!("{} {day}", MONTHS.get(month.wrapping_sub(1)).unwrap_or(&""))
}

/// How long something took or goes on: `38 s`, `4 min`, `3 hours`.
#[must_use]
pub fn lasting(ms: i64) -> String {
    let ms = ms.max(0);
    match ms {
        ..1000 => "less than 1 s".to_owned(),
        1000..MINUTE => format!("{} s", ms / 1000),
        MINUTE..HOUR => format!("{} min", ms / MINUTE),
        HOUR..DAY => count(ms / HOUR, "hour", "hours"),
        _ => count(ms / DAY, "day", "days"),
    }
}

/// `1 file`, `14 files`.
#[must_use]
pub fn count(number: i64, one: &str, several: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {several}")
    }
}

/// A size: `812 B`, `1.4 MB`.
#[must_use]
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let (mut whole, mut rest, mut unit) = (bytes / 1000, bytes % 1000, 0);
    while whole >= 1000 && unit + 1 < UNITS.len() {
        rest = whole % 1000;
        whole /= 1000;
        unit += 1;
    }
    if whole < 10 {
        format!("{whole}.{} {}", rest / 100, UNITS[unit])
    } else {
        format!("{whole} {}", UNITS[unit])
    }
}

/// Text without what would move the cursor or change the terminal: names
/// of files come from anywhere.
#[must_use]
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|letter| {
            let moves = letter.is_control()
                || matches!(letter, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
            if moves { '\u{fffd}' } else { letter }
        })
        .collect()
}

/// How many columns a text takes.
#[must_use]
pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// The beginning of a text, in at most so many columns.
#[must_use]
pub fn cut(text: &str, columns: usize, mark: &str) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    let room = columns.saturating_sub(width(mark));
    let mut out = String::new();
    let mut used = 0;
    for letter in text.chars() {
        used += letter.width().unwrap_or(0);
        if used > room {
            break;
        }
        out.push(letter);
    }
    if columns >= width(mark) {
        out.push_str(mark);
    }
    out
}

/// The end of a text, which for a path says more than its beginning.
#[must_use]
pub fn cut_start(text: &str, columns: usize, mark: &str) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    let room = columns.saturating_sub(width(mark));
    let mut kept: Vec<char> = Vec::new();
    let mut used = 0;
    for letter in text.chars().rev() {
        used += letter.width().unwrap_or(0);
        if used > room {
            break;
        }
        kept.push(letter);
    }
    let end: String = kept.into_iter().rev().collect();
    if columns >= width(mark) {
        format!("{mark}{end}")
    } else {
        end
    }
}

/// A word of a command line as a shell wants it.
#[must_use]
pub fn quoted(word: &str) -> String {
    let plain = |letter: char| letter.is_alphanumeric() || "-_./:@%+=,~".contains(letter);
    if !word.is_empty() && word.chars().all(plain) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// A command as it would be typed.
#[must_use]
pub fn command_line(args: &[String]) -> String {
    let words: Vec<String> = args.iter().map(|word| quoted(word)).collect();
    format!("ferry {}", words.join(" "))
}

/// A line typed by a person as words, with the quotes of a shell. `None`
/// while a quote is open.
#[must_use]
pub fn split_line(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\'' => {
                let word = word.get_or_insert_default();
                loop {
                    match letters.next()? {
                        '\'' => break,
                        other => word.push(other),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match letters.next()? {
                        '"' => break,
                        '\\' => word.push(letters.next()?),
                        other => word.push(other),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(letters.next()?),
            space if space.is_whitespace() => words.extend(word.take()),
            other => word.get_or_insert_default().push(other),
        }
    }
    words.extend(word);
    Some(words)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    // 2027-01-01 12:00 UTC.
    const NOON: i64 = 1_798_804_800_000;

    #[test]
    fn moments_are_as_short_as_they_can_be() {
        let now = Now {
            ms: NOON,
            offset_minutes: 60,
        };
        assert_eq!(moment(NOON, now), "13:00");
        assert_eq!(moment(NOON - DAY, now), "yesterday 13:00");
        assert_eq!(moment(NOON + DAY, now), "tomorrow 13:00");
        assert_eq!(moment(NOON + 2 * DAY, now), "Jan 3 13:00");
        assert_eq!(moment(NOON - 8 * DAY, now), "Dec 24, 2026");
        assert_eq!(short_moment(NOON - 8 * DAY, now), "Dec 24");
        // The day is the one here, not the one in Greenwich.
        assert_eq!(moment(NOON + 11 * HOUR, now), "tomorrow 00:00");
        assert_eq!(on_the_clock(951_782_400_000, now), (2000, 2, 29, 1, 0));
    }

    #[test]
    fn sizes_and_lengths_read_well() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1_449_000), "1.4 MB");
        assert_eq!(size(48_000_000), "48 MB");
        assert_eq!(lasting(38_500), "38 s");
        assert_eq!(lasting(2 * HOUR + 1), "2 hours");
        assert_eq!(count(1, "file", "files"), "1 file");
    }

    #[test]
    fn names_are_cut_by_columns_and_cannot_move_the_cursor() {
        assert_eq!(cut("Recipes", 5, "…"), "Reci…");
        assert_eq!(cut_start("~/Documents/Papers", 9, "…"), "…s/Papers");
        // Each of these letters takes two columns.
        assert_eq!(cut("写真写真", 5, "…"), "写真…");
        assert_eq!(clean("a\u{1b}[2Jb\nc"), "a\u{fffd}[2Jb\u{fffd}c");
    }

    #[test]
    fn a_command_goes_to_a_shell_and_back() {
        let args: Vec<String> = ["sync", "run", "Papers, it's mine", "~/a", ""]
            .map(str::to_owned)
            .to_vec();
        let line = command_line(&args);
        assert_eq!(line, r"ferry sync run 'Papers, it'\''s mine' ~/a ''");
        assert_eq!(split_line(&line).unwrap()[1..], args);
        assert_eq!(split_line(r#"a "b c" d\ e"#).unwrap(), ["a", "b c", "d e"]);
        assert_eq!(split_line("a 'b"), None);
    }
}
