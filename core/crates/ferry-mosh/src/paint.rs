//! Turns one screen into another, as bytes for the app's terminal.
//!
//! The app's terminal has a table of widths of its own, so nothing is left
//! to it: every stretch of text is placed outright, after a character whose
//! width is in doubt the cursor is placed again, and no line is left to wrap.

use std::io::Write as _;

use crate::screen::{CURSOR_SHOWN, Cell, Color, MODES, MOUSE, Screen, Style, UNDERLINE};
use crate::widths::in_doubt;

/// What a terminal is given before the first screen: application cursor
/// keys on, because the server turns those into the other form for a program
/// that wants it, and everything else as the model begins.
const BEGIN: &[u8] = b"\x1b[?1h\x1b[r\x1b[?7h\x1b[4l";
/// What it is given when the session has ended.
const END: &[u8] =
    b"\x1b[?1l\x1b[?5l\x1b[?9l\x1b[?1000l\x1b[?1001l\x1b[?1002l\x1b[?1003l\x1b[?1004l\
\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?2004l\x1b[0m\x1b[?25h";

/// The bytes that lead from `old` to `new`; from nothing known without `old`.
pub(crate) fn paint(old: Option<&Screen>, new: &Screen) -> Vec<u8> {
    let mut out = Painter {
        out: Vec::new(),
        at: None,
        style: None,
    };
    let old = old.filter(|old| old.size == new.size);
    let blank;
    let from = match old {
        Some(old) => old,
        None => {
            out.out.extend_from_slice(BEGIN);
            out.out.extend_from_slice(b"\x1b[0m\x1b[H\x1b[2J");
            // Modes are said in full: which are on is not known.
            out.modes(!0, 0);
            out.out.extend_from_slice(b"\x1b[?25h");
            let mut empty = Screen::new(new.size);
            empty.bells = new.bells;
            blank = empty;
            &blank
        }
    };
    if new.bells > from.bells {
        out.out.push(0x07);
    }
    if new.icon != from.icon || new.title != from.title {
        if new.icon == new.title {
            out.title(0, &new.title);
        } else {
            out.title(1, &new.icon);
            out.title(2, &new.title);
        }
    }
    let differ = |(a, b): (&_, &_)| !std::sync::Arc::ptr_eq(a, b) && a != b;
    let mut modes = from.modes;
    if from.rows.iter().zip(&new.rows).any(differ) && modes & CURSOR_SHOWN != 0 {
        out.out.extend_from_slice(b"\x1b[?25l");
        modes &= !CURSOR_SHOWN;
    }
    for (number, rows) in (0u16..).zip(from.rows.iter().zip(&new.rows)) {
        if differ(rows) {
            out.row(number, rows.0, rows.1);
        }
    }
    if out.style.is_some_and(|s| s != Style::default()) {
        out.out.extend_from_slice(b"\x1b[0m");
    }
    if !out.out.is_empty() || (from.row, from.column) != (new.row, new.column) {
        out.go(new.row, new.column);
    }
    out.modes(modes, new.modes);
    out.out
}

/// The bytes that give the terminal back as it was.
pub(crate) fn finish(shown: Option<&Screen>) -> Vec<u8> {
    let Some(shown) = shown else {
        return Vec::new();
    };
    let mut out = END.to_vec();
    // Below what was written last, as a shell would leave it.
    let last = shown
        .rows
        .iter()
        .rposition(|r| !r.iter().all(Cell::is_blank))
        .unwrap_or(0);
    let _ = write!(out, "\x1b[{};1H\r\n", last.max(shown.row.into()) + 1);
    out
}

struct Painter {
    out: Vec<u8>,
    /// Where the terminal's cursor is, when that is sure.
    at: Option<(u16, u16)>,
    style: Option<Style>,
}

impl Painter {
    fn go(&mut self, row: u16, column: u16) {
        if self.at != Some((row, column)) {
            let _ = write!(self.out, "\x1b[{};{}H", row + 1, column + 1);
            self.at = Some((row, column));
        }
    }

    fn title(&mut self, kind: u8, text: &str) {
        let _ = write!(self.out, "\x1b]{kind};{text}\x07");
    }

    /// Off comes before on, and a mouse mode that stays on is said again when
    /// another was switched off.
    fn modes(&mut self, old: u16, new: u16) {
        let (off, mut on) = (old & !new, new & !old);
        if off & MOUSE != 0 {
            on |= new & MOUSE;
        }
        for (bits, letter) in [(off, 'l'), (on, 'h')] {
            for (bit, mode) in MODES.iter().enumerate() {
                if bits & 1 << bit != 0 {
                    let _ = write!(self.out, "\x1b[?{mode}{letter}");
                }
            }
        }
    }

    fn style(&mut self, style: Style) {
        if self.style == Some(style) {
            return;
        }
        self.style = Some(style);
        self.out.extend_from_slice(b"\x1b[0");
        for flag in 1..=9 {
            if style.flags & 1 << flag != 0 {
                let _ = write!(self.out, ";{flag}");
            }
        }
        for (color, base) in [(style.fg, 30u8), (style.bg, 40)] {
            let _ = match color {
                Color::Default => Ok(()),
                Color::Index(n @ 0..=7) => write!(self.out, ";{}", base + n),
                Color::Index(n) => write!(self.out, ";{};5;{n}", base + 8),
                Color::Rgb(r, g, b) => write!(self.out, ";{};2;{r};{g};{b}", base + 8),
            };
        }
        self.out.push(b'm');
    }

    /// Writes the cells of a row from the first that differs to the last.
    fn row(&mut self, number: u16, old: &[Cell], new: &[Cell]) {
        let differs = |i: &usize| old[*i] != new[*i];
        let all = 0..new.len();
        let (Some(mut first), Some(mut last)) =
            (all.clone().find(differs), all.clone().rev().find(differs))
        else {
            return;
        };
        // Whole characters only, of the old row as of the new one.
        while first > 0 && (old[first].width == 0 || new[first].width == 0) {
            first -= 1;
        }
        let half = |i: usize| {
            old.get(i).is_some_and(|c| c.width == 0) || new.get(i).is_some_and(|c| c.width == 0)
        };
        while half(last + 1) {
            last += 1;
        }
        // A blank end of the row is erased, in the plain background only:
        // not every terminal erases in color.
        let plain = Cell::blank(Style::default());
        let blank_from = new.iter().rposition(|c| *c != plain).map_or(0, |i| i + 1);
        let erase = (last >= blank_from).then(|| blank_from.max(first));
        let end = erase.unwrap_or(last + 1);
        for (i, cell) in new.iter().enumerate().take(end).skip(first) {
            if cell.width == 0 {
                continue;
            }
            let column = i as u16;
            self.go(number, column);
            self.style(cell.style);
            let mut utf8 = [0; 4];
            self.out
                .extend_from_slice(cell.first.encode_utf8(&mut utf8).as_bytes());
            if let Some(marks) = &cell.marks {
                self.out.extend_from_slice(marks.as_bytes());
            }
            let next = column + u16::from(cell.width);
            let sure = usize::from(next) < new.len() && !in_doubt(cell.first, cell.marks.is_some());
            self.at = sure.then_some((number, next));
        }
        if let Some(from) = erase {
            self.go(number, from as u16);
            self.style(Style::default());
            self.out.extend_from_slice(b"\x1b[K");
        }
    }
}

/// The style of a character shown before the server has confirmed it.
pub(crate) fn unconfirmed(style: Style) -> Style {
    Style {
        flags: style.flags | UNDERLINE,
        ..style
    }
}
