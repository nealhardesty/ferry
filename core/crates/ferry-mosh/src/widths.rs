//! How many columns a character takes, as the server sees it.
//!
//! The server counts with the table of its own C library, and a table grows
//! with every version of Unicode. A character the server holds for narrow
//! and the client for wide would put the rest of the line one column off.
//! So the characters that became wide since Unicode 10 are listed here by
//! version, and [`WIDTH_PROBE`] makes the server say which it knows.

use unicode_width::UnicodeWidthChar;

/// A shell command to put in front of the one that starts the shell:
/// `mosh-server new -- sh -c "<WIDTH_PROBE>exec \"$SHELL\" -l"`.
///
/// It prints one character from each version of Unicode, asks the terminal
/// inside `mosh-server` where its cursor went, and leaves the answer in the
/// session's clipboard text under a name of Ferry's own. The client takes it
/// from there and never shows or passes it on. It costs the start about a
/// tenth of a second, half a second where the terminal does not answer, and
/// needs nothing but `sh`, `stty`, `dd`, `tr` and `base64`; without the last
/// (OpenWrt) it says only that it is done. Without the probe the client
/// counts with today's table.
///
/// While it runs it reads the terminal, and would take typed text for the
/// terminal's answers: wait for [`Client::probed`](crate::Client::probed)
/// before the first [`send`](crate::Client::send).
pub const WIDTH_PROBE: &str = concat!(
    r#"s=$(stty -g 2>/dev/null) && { stty raw -echo min 0 time 5; "#,
    r#"for c in 247\\220 245\\260 245\\261 253\\220 253\\240 253\\250 253\\251 253\\252; "#,
    r#"do printf "\r\\360\\237\\$c\033[6n"; done; "#,
    r#"w=$(dd bs=1 count=48 2>/dev/null | tr -dc '0-9;R' | tr 'R' ' '); stty "$s"; "#,
    r#"w=$(for x in $w; do printf %s "${x#*;}"; done); "#,
    r#"printf '\r\033[K\033]52;c;%s\007' "$(printf 'ferry-widths:%s' "$w" | base64 2>/dev/null || echo ZmVycnktd2lkdGhzOg==)"; }; "#
);

/// What the clipboard text of [`WIDTH_PROBE`] begins with.
const MARK: &str = "ferry-widths:";

/// Characters that are wide from a version of Unicode on. From the files
/// `EastAsianWidth.txt` of Unicode 9 to 17.
const WIDE_SINCE: &[(u8, &[(u32, u32)])] = &[
    (
        10,
        &[
            (0x312E, 0x312E),
            (0x16FE1, 0x16FE1),
            (0x1B002, 0x1B11E),
            (0x1B170, 0x1B2FB),
            (0x1F260, 0x1F265),
            (0x1F6F7, 0x1F6F8),
            (0x1F91F, 0x1F91F),
            (0x1F928, 0x1F92F),
            (0x1F931, 0x1F932),
            (0x1F94C, 0x1F94C),
            (0x1F95F, 0x1F96B),
            (0x1F992, 0x1F997),
            (0x1F9D0, 0x1F9E6),
        ],
    ),
    (
        11,
        &[
            (0x312F, 0x312F),
            (0x187ED, 0x187F1),
            (0x1F6F9, 0x1F6F9),
            (0x1F94D, 0x1F94F),
            (0x1F96C, 0x1F970),
            (0x1F973, 0x1F976),
            (0x1F97A, 0x1F97A),
            (0x1F97C, 0x1F97F),
            (0x1F998, 0x1F9A2),
            (0x1F9B0, 0x1F9B9),
            (0x1F9C1, 0x1F9C2),
            (0x1F9E7, 0x1F9FF),
        ],
    ),
    (
        12,
        &[
            (0x32FF, 0x32FF),
            (0x16FE2, 0x16FE3),
            (0x187F2, 0x187F7),
            (0x1B150, 0x1B152),
            (0x1B164, 0x1B167),
            (0x1F6D5, 0x1F6D5),
            (0x1F6FA, 0x1F6FA),
            (0x1F7E0, 0x1F7EB),
            (0x1F90D, 0x1F90F),
            (0x1F93F, 0x1F93F),
            (0x1F971, 0x1F971),
            (0x1F97B, 0x1F97B),
            (0x1F9A5, 0x1F9AA),
            (0x1F9AE, 0x1F9AF),
            (0x1F9BA, 0x1F9BF),
            (0x1F9C3, 0x1F9CA),
            (0x1F9CD, 0x1F9CF),
            (0x1FA70, 0x1FA73),
            (0x1FA78, 0x1FA7A),
            (0x1FA80, 0x1FA82),
            (0x1FA90, 0x1FA95),
        ],
    ),
    (
        13,
        &[
            (0x31BB, 0x31BF),
            (0x16FE4, 0x16FE4),
            (0x16FF0, 0x16FF1),
            (0x18AF3, 0x18CD5),
            (0x18D00, 0x18D08),
            (0x1F6D6, 0x1F6D7),
            (0x1F6FB, 0x1F6FC),
            (0x1F90C, 0x1F90C),
            (0x1F972, 0x1F972),
            (0x1F977, 0x1F978),
            (0x1F9A3, 0x1F9A4),
            (0x1F9AB, 0x1F9AD),
            (0x1F9CB, 0x1F9CB),
            (0x1FA74, 0x1FA74),
            (0x1FA83, 0x1FA86),
            (0x1FA96, 0x1FAA8),
            (0x1FAB0, 0x1FAB6),
            (0x1FAC0, 0x1FAC2),
            (0x1FAD0, 0x1FAD6),
        ],
    ),
    (
        14,
        &[
            (0x1AFF0, 0x1AFF3),
            (0x1AFF5, 0x1AFFB),
            (0x1AFFD, 0x1AFFE),
            (0x1B11F, 0x1B122),
            (0x1F6DD, 0x1F6DF),
            (0x1F7F0, 0x1F7F0),
            (0x1F979, 0x1F979),
            (0x1F9CC, 0x1F9CC),
            (0x1FA7B, 0x1FA7C),
            (0x1FAA9, 0x1FAAC),
            (0x1FAB7, 0x1FABA),
            (0x1FAC3, 0x1FAC5),
            (0x1FAD7, 0x1FAD9),
            (0x1FAE0, 0x1FAE7),
            (0x1FAF0, 0x1FAF6),
        ],
    ),
    (
        15,
        &[
            (0x2FFC, 0x2FFF),
            (0x31EF, 0x31EF),
            (0x1B132, 0x1B132),
            (0x1B155, 0x1B155),
            (0x1F6DC, 0x1F6DC),
            (0x1FA75, 0x1FA77),
            (0x1FA87, 0x1FA88),
            (0x1FAAD, 0x1FAAF),
            (0x1FABB, 0x1FABD),
            (0x1FABF, 0x1FABF),
            (0x1FACE, 0x1FACF),
            (0x1FADA, 0x1FADB),
            (0x1FAE8, 0x1FAE8),
            (0x1FAF7, 0x1FAF8),
        ],
    ),
    (
        16,
        &[
            (0x2630, 0x2637),
            (0x268A, 0x268F),
            (0x31E4, 0x31E5),
            (0x4DC0, 0x4DFF),
            (0x18CFF, 0x18CFF),
            (0x1D300, 0x1D356),
            (0x1D360, 0x1D376),
            (0x1FA89, 0x1FA89),
            (0x1FA8F, 0x1FA8F),
            (0x1FABE, 0x1FABE),
            (0x1FAC6, 0x1FAC6),
            (0x1FADC, 0x1FADC),
            (0x1FADF, 0x1FADF),
            (0x1FAE9, 0x1FAE9),
        ],
    ),
    (
        17,
        &[
            (0x16FF2, 0x16FF6),
            (0x187F8, 0x187FF),
            (0x18D09, 0x18D1E),
            (0x18D80, 0x18DF2),
            (0x1F6D8, 0x1F6D8),
            (0x1FA8A, 0x1FA8A),
            (0x1FA8E, 0x1FA8E),
            (0x1FAC8, 0x1FAC8),
            (0x1FACD, 0x1FACD),
            (0x1FAEA, 0x1FAEA),
            (0x1FAEF, 0x1FAEF),
        ],
    ),
];

/// The newest version the table knows.
const NEWEST: u8 = 17;
/// The versions the probe asks about, in its order.
const PROBED: [u8; 8] = [10, 11, 12, 13, 14, 15, 16, 17];

/// The server's table of widths, as far as it is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Widths {
    /// The version of Unicode the server counts by.
    version: u8,
    /// Whether the probe has ended, with an answer or without.
    pub(crate) probed: bool,
}

impl Default for Widths {
    fn default() -> Self {
        Self {
            version: NEWEST,
            probed: false,
        }
    }
}

impl Widths {
    /// Reads what the probe left. `None`: this is somebody else's text.
    /// An answer that makes no sense leaves today's table in force.
    pub(crate) fn from_probe(text: &str) -> Option<Self> {
        let answer = text.strip_prefix(MARK)?.trim_end();
        let wide: Option<Vec<bool>> = answer
            .bytes()
            .map(|b| match b {
                // Column 1: glibc and macOS know no width for it, and the
                // server leaves such a character out.
                b'1' | b'2' => Some(false),
                b'3' => Some(true),
                _ => None,
            })
            .collect();
        let Some(wide) = wide.filter(|w| w.len() == PROBED.len()) else {
            return Some(Self {
                probed: true,
                ..Self::default()
            });
        };
        let known = wide.iter().take_while(|w| **w).count();
        Some(Self {
            probed: true,
            version: known.checked_sub(1).map_or(PROBED[0] - 1, |i| PROBED[i]),
        })
    }

    /// The columns of a character: 0, 1 or 2.
    pub(crate) fn of(self, c: char) -> u8 {
        if c < '\u{300}' {
            return 1;
        }
        match since(c) {
            Some(version) => 1 + u8::from(version <= self.version),
            None => c.width().unwrap_or(0).min(2) as u8,
        }
    }
}

fn since(c: char) -> Option<u8> {
    let c = u32::from(c);
    WIDE_SINCE.iter().find_map(|(version, ranges)| {
        let after = ranges.partition_point(|(first, _)| *first <= c);
        (after > 0 && c <= ranges[after - 1].1).then_some(*version)
    })
}

/// Whether tables of widths are known to differ about this text, or about
/// what a terminal makes of it. After such a character the cursor is placed
/// outright and never left to the app's terminal.
pub(crate) fn in_doubt(first: char, more: bool) -> bool {
    let settled = matches!(u32::from(first),
        0x20..0x300 | 0x370..0x530 | 0x2500..0x25A0 | 0x3041..0x3100 | 0x4E00..0xA000 | 0xAC00..0xD7A4);
    more || !settled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_the_probe_sets_the_version() {
        // As Alpine 3.22 answers.
        let alpine = Widths::from_probe("ferry-widths:33322222").unwrap();
        assert_eq!(
            (
                alpine.of('\u{1F971}'),
                alpine.of('\u{1FAE0}'),
                alpine.of('\u{1FAE8}')
            ),
            (2, 1, 1)
        );
        // As Debian 12 does, and macOS 27 with one more.
        let debian = Widths::from_probe("ferry-widths:33333111").unwrap();
        assert_eq!((debian.of('\u{1FAE0}'), debian.of('\u{1FAE8}')), (2, 1));
        let newest = Widths::from_probe("ferry-widths:33333333\n").unwrap();
        assert_eq!(newest.version, NEWEST);
        assert!(newest.probed && !Widths::default().probed);
        let old = Widths::from_probe("ferry-widths:22222222").unwrap();
        assert_eq!((old.of('\u{1F9D0}'), old.of('\u{1F600}')), (1, 2));
        for odd in ["ferry-widths:", "ferry-widths:3", "ferry-widths:3333333x"] {
            assert_eq!(
                Widths::from_probe(odd),
                Some(Widths {
                    probed: true,
                    ..Widths::default()
                })
            );
        }
        assert_eq!(Widths::from_probe("something copied"), None);
    }

    #[test]
    fn the_ranges_are_in_order() {
        for (_, ranges) in WIDE_SINCE {
            assert!(
                ranges.windows(2).all(|w| w[0].1 < w[1].0) && ranges.iter().all(|r| r.0 <= r.1)
            );
        }
    }

    #[test]
    fn common_characters_have_their_common_widths() {
        let w = Widths::default();
        for (c, n) in [
            ('a', 1),
            ('é', 1),
            ('\u{ad}', 1),
            ('\u{301}', 0),
            ('\u{200d}', 0),
            ('\u{fe0f}', 0),
            ('⚠', 1),
            ('│', 1),
            ('日', 2),
            ('한', 2),
            ('👍', 2),
            ('\u{1161}', 0),
            ('\u{e0b0}', 1),
            ('🇫', 1),
        ] {
            assert_eq!(w.of(c), n, "{c:?}");
        }
    }
}
