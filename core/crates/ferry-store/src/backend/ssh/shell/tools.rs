//! What a computer's own programs can do, found out by asking them, and how
//! to read what they print about a file.

use russh_sftp::protocol::FileAttributes;

/// Which program says what a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    /// `stat -c`: GNU, BusyBox, toybox.
    StatC,
    /// `stat -f`: the BSDs and macOS.
    StatF,
    /// `ls --full-time`: a BusyBox without `stat`, as OpenWrt has it.
    LsFullTime,
    /// `ls -e`: an older one.
    LsE,
    /// `ls -l` alone, which does not say the time to the second.
    LsPlain,
}

impl Style {
    /// Whether `ls` says it, which prints names in the same line.
    pub(super) fn is_ls(self) -> bool {
        matches!(self, Self::LsFullTime | Self::LsE | Self::LsPlain)
    }

    /// The command, before the paths.
    pub(super) fn command(self) -> &'static str {
        match self {
            Self::StatC => "stat -c '%f %s %Y %X'",
            Self::StatF => "stat -f '%p %z %m %a'",
            Self::LsFullTime => "ls -lnd --full-time",
            Self::LsE => "ls -lnde",
            Self::LsPlain => "ls -lnd",
        }
    }

    /// Reads the first line that says something about a file. Lines before
    /// it are something else's: a library that complains at every start.
    pub(super) fn first(self, printed: &[u8]) -> Option<FileAttributes> {
        printed
            .split(|&byte| byte == b'\n')
            .find_map(|line| self.line(line).map(|(attrs, _)| attrs))
    }

    /// Reads one line: what the file is, and the rest of the line, which is
    /// its name where the command prints one.
    pub(super) fn line(self, line: &[u8]) -> Option<(FileAttributes, &[u8])> {
        match self {
            Self::StatC => numbers(line, 16),
            Self::StatF => numbers(line, 8),
            Self::LsFullTime | Self::LsE | Self::LsPlain => self.ls(line),
        }
    }

    fn ls(self, line: &[u8]) -> Option<(FileAttributes, &[u8])> {
        let mut words = Words(line);
        let mode = mode_of(words.next()?)?;
        // Links, owner, group.
        for _ in 0..3 {
            number::<u64>(words.next()?)?;
        }
        let size = words.next()?;
        // A device has two numbers where a file has its size: "8, 1".
        let size = if let Some(major) = size.strip_suffix(b",") {
            number::<u64>(major)?;
            number::<u64>(words.next()?)?;
            0
        } else if let Some((major, minor)) = split_at(size, b',') {
            number::<u64>(major)?;
            number::<u64>(minor)?;
            0
        } else {
            number::<u64>(size)?
        };
        let modified = match self {
            // 2027-01-02 04:05:19[.000000000] +0000
            Self::LsFullTime => {
                let (day, time) = (words.next()?, words.next()?);
                let zone = words.next()?;
                Some(date(day)? + clock(time)? - zone_of(zone)?)
            }
            // Sat Jan  2 04:05:19 2027
            Self::LsE => {
                words.next()?;
                let (month, day) = (month(words.next()?)?, number::<i64>(words.next()?)?);
                let time = clock(words.next()?)?;
                let year = number::<i64>(words.next()?)?;
                Some(days(year, month, day)? * 86_400 + time)
            }
            // Jan  2 04:05, or Jan  2  2027.
            _ => {
                for _ in 0..3 {
                    words.next()?;
                }
                None
            }
        };
        let attrs = FileAttributes {
            size: Some(size),
            permissions: Some(mode),
            mtime: modified.map(whole),
            ..FileAttributes::empty()
        };
        // One space, and then the name, which may begin with more.
        Some((attrs, words.0.strip_prefix(b" ").unwrap_or(words.0)))
    }
}

/// A time as the rest of this backend holds it.
fn whole(seconds: i64) -> u32 {
    u32::try_from(seconds.max(0)).unwrap_or(u32::MAX)
}

/// `mode size modified accessed`, and what follows after one space.
fn numbers(line: &[u8], mode_base: u32) -> Option<(FileAttributes, &[u8])> {
    let mut rest = line;
    let mut field = || {
        let (one, after) = split_at(rest, b' ').unwrap_or((rest, b""));
        rest = after;
        std::str::from_utf8(one).ok().filter(|one| !one.is_empty())
    };
    let mode = u32::from_str_radix(field()?, mode_base).ok()?;
    let size = field()?.parse::<u64>().ok()?;
    // Some print a fraction.
    let mut time = || field()?.split('.').next()?.parse::<i64>().ok();
    let (modified, accessed) = (time()?, time()?);
    let attrs = FileAttributes {
        size: Some(size),
        permissions: Some(mode),
        mtime: Some(whole(modified)),
        atime: Some(whole(accessed)),
        ..FileAttributes::empty()
    };
    Some((attrs, rest))
}

fn split_at(text: &[u8], by: u8) -> Option<(&[u8], &[u8])> {
    let at = text.iter().position(|&byte| byte == by)?;
    Some((&text[..at], &text[at + 1..]))
}

fn number<N: std::str::FromStr>(text: &[u8]) -> Option<N> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

/// The words of a line, and what is left of it.
struct Words<'a>(&'a [u8]);

impl<'a> Words<'a> {
    fn next(&mut self) -> Option<&'a [u8]> {
        let begins = self.0.iter().position(|&byte| byte != b' ')?;
        let text = &self.0[begins..];
        let ends = text
            .iter()
            .position(|&byte| byte == b' ')
            .unwrap_or(text.len());
        self.0 = &text[ends..];
        Some(&text[..ends])
    }
}

/// `drwxr-xr-x`, perhaps with a sign of more behind it.
fn mode_of(text: &[u8]) -> Option<u32> {
    if !(10..=11).contains(&text.len()) {
        return None;
    }
    let kind = match text[0] {
        b'-' => 0o100_000,
        b'd' => 0o040_000,
        b'l' => 0o120_000,
        b'c' => 0o020_000,
        b'b' => 0o060_000,
        b'p' => 0o010_000,
        b's' => 0o140_000,
        _ => return None,
    };
    let mut mode = kind;
    for (index, &letter) in text[1..10].iter().enumerate() {
        let bit = 1 << (8 - index);
        let special = match index {
            2 => 0o4000,
            5 => 0o2000,
            8 => 0o1000,
            _ => 0,
        };
        mode |= match letter {
            b'-' => 0,
            b'r' if index % 3 == 0 => bit,
            b'w' if index % 3 == 1 => bit,
            b'x' if index % 3 == 2 => bit,
            b's' | b't' if special != 0 => bit | special,
            b'S' | b'T' if special != 0 => special,
            _ => return None,
        };
    }
    Some(mode)
}

/// Seconds since midnight of `04:05:19`, perhaps with a fraction.
fn clock(text: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(text).ok()?;
    let mut parts = text.split('.').next()?.split(':');
    let mut part = || parts.next()?.parse::<i64>().ok();
    let (hours, minutes, seconds) = (part()?, part()?, part()?);
    Some(hours * 3_600 + minutes * 60 + seconds)
}

/// Seconds since 1970 of `2027-01-02`.
fn date(text: &[u8]) -> Option<i64> {
    let mut parts = std::str::from_utf8(text).ok()?.split('-');
    let mut part = || parts.next()?.parse::<i64>().ok();
    let (year, month, day) = (part()?, part()?, part()?);
    Some(days(year, month, day)? * 86_400)
}

/// Seconds that `+0100` is ahead.
fn zone_of(text: &[u8]) -> Option<i64> {
    let ahead = match text.first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let number = number::<i64>(&text[1..])?;
    Some(ahead * (number / 100 * 3_600 + number % 100 * 60))
}

fn month(text: &[u8]) -> Option<i64> {
    const MONTHS: [&[u8]; 12] = [
        b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov",
        b"Dec",
    ];
    let index = MONTHS.iter().position(|&month| month == text)?;
    i64::try_from(index + 1).ok()
}

/// Days from 1970-01-01 to a day of the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(0..=9_999).contains(&year) {
        return None;
    }
    // A year that begins in March has its leap day at the end.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let before = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    Some(before + (month * 306 + 5) / 10 + day - 1 - 719_468)
}

/// A time as POSIX has `touch -t` take it, in UTC: `202701020405.19`.
pub(super) fn touch_time(seconds: u32) -> String {
    let (day, second) = (i64::from(seconds / 86_400), seconds % 86_400);
    // The year is found by trying: there are few.
    let mut year = 1970 + day / 366;
    while days(year + 1, 1, 1).is_some_and(|next| next <= day) {
        year += 1;
    }
    let mut month = 1;
    while month < 12 && days(year, month + 1, 1).is_some_and(|next| next <= day) {
        month += 1;
    }
    let of_month = day - days(year, month, 1).unwrap_or(day) + 1;
    format!(
        "{year:04}{month:02}{of_month:02}{:02}{:02}.{:02}",
        second / 3_600,
        second / 60 % 60,
        second % 60
    )
}

/// How a modified time is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Touch {
    /// `touch -d @seconds`.
    Seconds,
    /// `touch -t`, which POSIX has.
    Calendar,
}

impl Touch {
    /// The command, before the path.
    pub(super) fn command(self, seconds: u32) -> String {
        match self {
            Self::Seconds => format!("touch -d @{seconds}"),
            Self::Calendar => format!("touch -t {}", touch_time(seconds)),
        }
    }
}

/// Which program adds up a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Summing {
    /// `cksum`, which POSIX has: a CRC and the length.
    Cksum,
    /// `sha256sum`, where there is no `cksum`: OpenWrt.
    Sha256,
}

/// How the files that are found reach the program that looks at them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hands {
    /// `find` hands many to one program.
    Many,
    /// `find` says it does and starts one for each file (OpenWrt), and
    /// `xargs` hands over many.
    Piped,
    /// One for each file.
    One,
}

/// What this computer's programs can do.
#[derive(Clone, Debug)]
pub(super) struct Tools {
    pub(super) style: Style,
    pub(super) hands: Hands,
    pub(super) touch: Option<Touch>,
    /// The switches with which `mv` leaves an existing name alone.
    pub(super) move_new: &'static str,
    /// `dd` puts a file on the disk.
    pub(super) flushes: bool,
    pub(super) summing: Option<Summing>,
    pub(super) scp: bool,
    pub(super) copies: bool,
    pub(super) compares: bool,
    pub(super) room: bool,
    /// The permissions a new file gets.
    pub(super) new_mode: u32,
}

/// The questions, in the order [`Tools::read`] has the answers. None of
/// them changes anything: nothing is at `/nonexistent`, and `touch -c` makes
/// nothing.
pub(super) const QUESTIONS: [&str; 18] = [
    "f_out stat -c '%f %s %Y %X' /",
    "f_out stat -f '%p %z %m %a' /",
    "f_out ls -lnd --full-time /",
    "f_out ls -lnde /",
    "f_out ls -lnd /",
    "f_out find / -prune",
    "f_out find / /. -prune -exec echo several {} +",
    "find / /. -prune -print0 2>/dev/null | xargs -0 echo several 2>/dev/null",
    "f_run touch -c -d @86400 /nonexistent/x",
    "f_run touch -c -t 197001020000.00 /nonexistent/x",
    "f_run mv --no-copy -nT /nonexistent/a /nonexistent/b",
    "f_run mv -nT /nonexistent/a /nonexistent/b",
    "f_run mv -n /nonexistent/a /nonexistent/b",
    "f_run dd if=/dev/null of=/dev/null conv=fsync",
    "f_run dd if=/dev/null of=/dev/null conv=ferry",
    "printf 'x\\101\\000' | cksum; printf 'x\\101\\000' | sha256sum",
    "for c in find mv rm mkdir rmdir cat dd chmod scp cp df; do \
     command -v $c >/dev/null 2>&1 && printf '%s ' $c; done; \
     cmp /dev/null /dev/null >/dev/null 2>&1 && printf cmp",
    "umask",
];

/// What was printed, and the message and status.
pub(super) struct Heard<'a> {
    pub(super) out: &'a [u8],
    pub(super) text: &'a str,
    pub(super) status: u32,
}

impl Tools {
    /// Reads the answers. `None` when something is missing without which
    /// files cannot be handled safely.
    pub(super) fn read(answers: &[Heard<'_>]) -> Option<Self> {
        let [
            stat_c,
            stat_f,
            ls_full,
            ls_e,
            ls,
            find,
            many,
            piped,
            by_seconds,
            by_calendar,
            keep_here,
            keep_exact,
            keep,
            flush,
            no_such,
            sums,
            there,
            umask,
        ] = answers
        else {
            return None;
        };
        let style = [
            (Style::StatC, stat_c),
            (Style::StatF, stat_f),
            (Style::LsFullTime, ls_full),
            (Style::LsE, ls_e),
            (Style::LsPlain, ls),
        ]
        .into_iter()
        .find(|(style, answer)| {
            answer.status == 0
                && style
                    .first(answer.out)
                    .is_some_and(|root| root.permissions.is_some_and(|mode| mode >> 12 == 0o4))
        })?
        .0;
        let there = String::from_utf8_lossy(there.out);
        let has = |name: &str| there.split_ascii_whitespace().any(|word| word == name);
        if ["find", "mv", "rm", "mkdir", "rmdir", "cat", "dd", "chmod"]
            .into_iter()
            .any(|name| !has(name))
            || find.status != 0
            || find.out != b"/\n"
        {
            return None;
        }
        // A switch it does not know is another complaint than a file that is
        // not there.
        let took = |answer: &Heard<'_>| answer.text.contains("No such file or directory");
        let sums = String::from_utf8_lossy(sums.out);
        Some(Self {
            style,
            hands: if many.out == b"several / /.\n" {
                Hands::Many
            } else if piped.out == b"several / /.\n" {
                Hands::Piped
            } else {
                Hands::One
            },
            touch: if by_seconds.status == 0 {
                Some(Touch::Seconds)
            } else if by_calendar.status == 0 {
                Some(Touch::Calendar)
            } else {
                None
            },
            // GNU's newer one can be told never to copy to another disk.
            move_new: if took(keep_here) {
                "--no-copy -nT"
            } else if took(keep_exact) {
                "-nT"
            } else if took(keep) {
                "-n"
            } else {
                ""
            },
            flushes: flush.status == 0
                || flush.text.trim() != no_such.text.trim().replace("ferry", "fsync"),
            summing: if sums.contains("2957719404 3") {
                Some(Summing::Cksum)
            } else if sums
                .contains("65e0fd4240b531fc26476d7e54cdc78514147802b1f551e6a3386e5345a8293e")
            {
                Some(Summing::Sha256)
            } else {
                None
            },
            scp: has("scp"),
            copies: has("cp"),
            compares: has("cmp"),
            room: has("df"),
            new_mode: u32::from_str_radix(String::from_utf8_lossy(umask.out).trim(), 8)
                .map_or(0o600, |mask| 0o666 & !mask),
        })
    }
}

/// How full a disk is, from `df -Pk`: all, used and free, in bytes.
pub(super) fn room(printed: &[u8]) -> Option<(u64, u64, u64)> {
    let printed = String::from_utf8_lossy(printed);
    // Without -P a long name has a line of its own, so the words of both
    // are read together. The numbers end with the one that has a percent.
    let (_, lines) = printed.split_once('\n')?;
    let words: Vec<&str> = lines.split_ascii_whitespace().collect();
    let percent = words.iter().position(|word| {
        word.strip_suffix('%')
            .is_some_and(|number| number.parse::<u64>().is_ok())
    })?;
    let from = percent.checked_sub(3)?;
    let kilobytes = |index: usize| words[index].parse::<u64>().ok().map(|n| n * 1_024);
    Some((
        kilobytes(from)?,
        kilobytes(from + 1)?,
        // Less than nothing is left for an account when only the reserve is.
        kilobytes(from + 2).unwrap_or(0),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_saying_what_a_file_is_reads_the_same() {
        let wanted = (Some(0o100_640), Some(5), Some(1_798_862_719));
        for (style, line) in [
            (Style::StatC, "81a0 5 1798862719 1 /d/./ a b"),
            (Style::StatF, "100640 5 1798862719 1 /d/./ a b"),
            (
                Style::LsFullTime,
                "-rw-r-----    1 0        0                5 2027-01-02 04:05:19 +0000 /d/./ a b",
            ),
            (
                Style::LsFullTime,
                "-rw-r-----+ 1 1000 1000 5 2027-01-02 05:05:19.123456789 +0100 /d/./ a b",
            ),
            (
                Style::LsE,
                "-rw-r-----    1 0        0                5 Sat Jan  2 04:05:19 2027 /d/./ a b",
            ),
        ] {
            let (attrs, name) = style.line(line.as_bytes()).unwrap();
            assert_eq!(
                (attrs.permissions, attrs.size, attrs.mtime),
                wanted,
                "{line}"
            );
            assert_eq!(name, b"/d/./ a b", "{line}");
        }
        let line = b"-rw-r--r-- 1 0 0 5 Jan  2 04:05 /d/./ a b";
        let (attrs, name) = Style::LsPlain.line(line).unwrap();
        assert_eq!((attrs.mtime, name), (None, &b"/d/./ a b"[..]));
    }

    #[test]
    fn links_devices_and_odd_bits() {
        let ls = |line: &str| Style::LsFullTime.line(line.as_bytes()).unwrap().0;
        let when = "2027-01-02 04:05:19 +0000";
        let link = ls(&format!("lrwxrwxrwx 1 0 0 4 {when} /l -> /etc"));
        assert_eq!(link.permissions, Some(0o120_777));
        for device in ["8, 1", "8,1", "8,   1"] {
            let device = ls(&format!("brw-rw---- 1 0 6 {device} {when} /dev/sda"));
            assert_eq!(device.permissions, Some(0o060_660));
        }
        let odd = ls(&format!("drwsr-Sr-t 1 0 0 4 {when} /x"));
        assert_eq!(odd.permissions, Some(0o040_000 | 0o7745));
        for no_line in [
            "",
            "total 8",
            "ls: /x: No such file or directory",
            "-rw-r--r--",
        ] {
            assert!(Style::LsFullTime.line(no_line.as_bytes()).is_none());
        }
    }

    #[test]
    fn days_and_times_are_right_there_and_back() {
        assert_eq!(days(1970, 1, 1), Some(0));
        assert_eq!(days(2000, 2, 29), Some(11_016));
        assert_eq!(touch_time(0), "197001010000.00");
        assert_eq!(touch_time(951_782_400), "200002290000.00");
        assert_eq!(touch_time(1_798_862_719), "202701020405.19");
        assert_eq!(touch_time(u32::MAX), "210602070628.15");
        for day in (0..49_710_u32).step_by(7) {
            let text = touch_time(day * 86_400);
            let number = |from: usize, to: usize| text[from..to].parse::<i64>().unwrap();
            assert_eq!(
                days(number(0, 4), number(4, 6), number(6, 8)),
                Some(i64::from(day))
            );
        }
    }

    #[test]
    fn room_is_read_with_and_without_long_names() {
        let wanted = Some((1_024_000, 512_000, 102_400));
        for printed in [
            "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/a 1000 500 100 84% /\n",
            "Filesystem 1K-blocks Used Available Use% Mounted on\n/dev/a-long-name\n   1000 500 100 84% /mnt/a b\n",
        ] {
            assert_eq!(room(printed.as_bytes()), wanted);
        }
        assert_eq!(room(b"df: /x: No such file or directory\n"), None);
    }
}
