//! The model against a second terminal, the `vt100` crate, and against itself.

use proptest::prelude::*;

use crate::paint::paint;
use crate::screen::{Cell, Color, Screen, Size, Style, decoded};

pub(crate) fn text(screen: &Screen) -> Vec<String> {
    let line = |r: &crate::screen::Row| {
        let cells = r.iter().filter(|c| c.width > 0);
        let text: String = cells
            .map(|c| format!("{}{}", c.first, c.marks.as_deref().unwrap_or("")))
            .collect();
        text.trim_end().to_owned()
    };
    screen.rows.iter().map(line).collect()
}

fn screen(columns: u16, rows: u16, bytes: &str) -> Screen {
    let mut s = Screen::new(Size { columns, rows });
    s.write(bytes.as_bytes());
    s
}

#[test]
fn what_the_server_sends_is_understood() {
    // Each row: bytes recorded from mosh-server 1.4.0 and what the program had drawn.
    let s = screen(
        20,
        4,
        "00000000000000000000\r\n\x1b[2;20H\x1b[?25l\x1b[1;20H0x\x1b[?25h",
    );
    assert_eq!(text(&s), ["00000000000000000000", "x", "", ""]);
    assert_eq!((s.row, s.column), (1, 1));
    let s = screen(20, 4, "\x1b[?25l\x1b[4;15Habcdef\x08\x1b[?25h");
    assert_eq!(
        (s.row, s.column),
        (3, 19),
        "a step back from a full row stays in the last column"
    );
    let mut s = screen(20, 4, "\x1b[1;1Ha\r\nb\r\nc\r\nd\x1b[3;1H");
    s.write(b"\x1b[0m\x1b[1;3r\x1b[?25l\x1b[3;1H\n\n\x1b[r\x1b[3;1Hl\x1b[?25h");
    assert_eq!(text(&s), ["c", "", "l", "d"]);
    // The color in force is part of the screen.
    let mut s = screen(20, 4, "\x1b[0;31mr");
    s.write(b"x");
    assert_eq!(s.rows[0][1].style.fg, Color::Index(1));
    let s = screen(9, 2, "\x1b[0;1;5;8;38;2;1;2;3;48;5;17mT");
    let style = Style {
        fg: Color::Rgb(1, 2, 3),
        bg: Color::Index(17),
        flags: 1 << 1 | 1 << 5 | 1 << 8,
    };
    assert_eq!(s.rows[0][0].style, style);
}

/// DEC's manual (CUU, CUD): the margin stops the cursor, unless the cursor
/// is beyond it already; then the edge of the screen does.
#[test]
fn moving_up_and_down_stops_at_the_margins() {
    for (from, step, to) in [
        (5, "4A", 1),
        (1, "4A", 0),
        (3, "4A", 1),
        (1, "7B", 3),
        (5, "7B", 7),
    ] {
        let s = screen(9, 8, &format!("\x1b[2;4r\x1b[{from};1H\x1b[{step}"));
        assert_eq!(s.row, to, "{step} from {from}");
    }
}

#[test]
fn a_mark_stays_on_its_character() {
    let s = screen(4, 2, "abe\u{301}日\u{200d}x");
    assert_eq!(text(&s), ["abe\u{301}", "日\u{200d}x"]);
    let s = screen(4, 2, "abcd\u{301}e");
    assert_eq!(text(&s), ["abcd\u{301}", "e"]);
}

#[test]
fn half_a_wide_character_does_not_stay() {
    assert_eq!(text(&screen(6, 1, "日本\x1b[1;2HX")), [" X本"]);
    assert_eq!(text(&screen(6, 1, "日本\x1b[1;3HX")), ["日X"]);
    assert_eq!(text(&screen(6, 1, "日本\x1b[1;4H\x1b[K")), ["日"]);
}

#[test]
fn clipboard_and_titles_are_kept_apart_from_the_text() {
    let s = screen(9, 1, "\x1b]52;c;aGVsbG8=\x07\x1b]0;a;b\x07q");
    assert_eq!(
        s.clip.as_deref().and_then(decoded).as_deref(),
        Some("hello")
    );
    assert_eq!((&*s.title, &*s.icon), ("a;b", "a;b"));
    let out = String::from_utf8(paint(None, &s)).unwrap();
    assert!(
        !out.contains("]52"),
        "the clipboard never travels with the text"
    );
    assert!(out.starts_with("\x1b[?1h"), "application cursor keys");
    let s = screen(9, 1, "\x1b]52;c;ZmVycnktd2lkdGhzOjMzMzIyMjIy\x07\u{1FAE0}x");
    assert_eq!(
        (s.clip.as_deref(), s.column),
        (None, 2),
        "Ferry's own probe is no clipboard text"
    );
}

#[test]
fn the_cursor_is_placed_after_a_character_in_doubt() {
    let out = String::from_utf8(paint(None, &screen(20, 1, "a⚠\u{fe0f}b👍c日d"))).unwrap();
    assert!(
        out.contains("a⚠\u{fe0f}\x1b[1;3Hb👍\x1b[1;6Hc日d"),
        "{out:?}"
    );
}

/// Sequences a server may send, as the recorded ones and more.
fn piece() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => "[a-zA-Z ]{1,30}",
        2 => prop::sample::select(vec!["日本語", "é", "e\u{301}", "👍", "한", "│─┐"]).prop_map(str::to_owned),
        3 => prop::sample::select(vec!["\r", "\n", "\r\n", "\x08"]).prop_map(str::to_owned),
        3 => (1u16..9, 1u16..26).prop_map(|(r, c)| format!("\x1b[{r};{c}H")),
        3 => prop::collection::vec(prop::sample::select(vec![0u8, 1, 3, 4, 7, 22, 23, 24, 27, 31, 39, 42, 49, 93, 104]), 1..4)
            .prop_map(|n| format!("\x1b[{}m", n.iter().map(u8::to_string).collect::<Vec<_>>().join(";"))),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(a, b)| format!("\x1b[38;5;{a};48;2;{b};{a};9m")),
        2 => (1u16..9, 1u16..26, 0u8..3).prop_map(|(r, c, n)| format!("\x1b[{r};{c}H\x1b[{n}K")),
        1 => (1u16..9, 1u16..26, 0u8..3).prop_map(|(r, c, n)| format!("\x1b[{r};{c}H\x1b[{n}J")),
        1 => (1u16..9, 1u16..26, 1u8..9).prop_map(|(r, c, n)| format!("\x1b[{r};{c}H\x1b[{n}X")),
        1 => (1u16..4, 4u16..9).prop_map(|(a, b)| format!("\x1b[{a};{b}r\x1b[H")),
        1 => Just("\x1b[r".to_owned()),
        1 => (1u16..9, 1u16..20, 1u8..5, prop::sample::select(vec!['A', 'B', 'C', 'D', 'G', 'd', 'L', 'M', 'S', 'T']))
            .prop_map(|(r, at, n, c)| format!("\x1b[{r};{at}H\x1b[{n}{c}")),
        1 => prop::sample::select(vec!["\x1b[?25l", "\x1b[?25h", "\x1b[?2004h", "\x1b[?1002h", "\x1b[?1002l", "\x1b[?1006h", "\x1bM", "\x07", "\x1b]2;t\x07"]).prop_map(str::to_owned),
    ]
}

fn pieces(max: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(piece(), 0..max).prop_map(|p| p.concat())
}

const COLUMNS: u16 = 24;
const ROWS: u16 = 8;

fn other_terminal() -> vt100::Parser {
    vt100::Parser::new(ROWS.try_into().unwrap(), COLUMNS.try_into().unwrap(), 0)
}

fn same_as_vt100(ours: &Screen, theirs: &vt100::Screen, blanks: bool) -> Result<(), TestCaseError> {
    let color = |c| match c {
        vt100::Color::Default => Color::Default,
        vt100::Color::Idx(n) => Color::Index(n),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    };
    for r in 0..ROWS {
        for c in 0..COLUMNS {
            let (a, b) = (
                &ours.rows[usize::from(r)][usize::from(c)],
                theirs.cell(r, c).unwrap(),
            );
            prop_assert_eq!(
                a.width == 0,
                b.is_wide_continuation(),
                "half at {} {}",
                r,
                c
            );
            if a.width == 0 {
                continue;
            }
            let mut first = b.contents().to_owned();
            if first.is_empty() {
                first.push(' ');
            }
            prop_assert_eq!(
                format!("{}{}", a.first, a.marks.as_deref().unwrap_or("")),
                first,
                "at {} {}",
                r,
                c
            );
            if blanks || !a.is_blank() {
                prop_assert_eq!(a.style.bg, color(b.bgcolor()), "background at {} {}", r, c);
            }
            if !a.is_blank() {
                prop_assert_eq!(a.style.fg, color(b.fgcolor()));
                prop_assert_eq!(a.style.flags & 1 << 1 != 0, b.bold());
                prop_assert_eq!(a.style.flags & 1 << 3 != 0, b.italic());
                prop_assert_eq!(a.style.flags & 1 << 4 != 0, b.underline());
                prop_assert_eq!(a.style.flags & 1 << 7 != 0, b.inverse());
            }
        }
    }
    Ok(())
}

fn same_to_the_eye(a: &Screen, b: &Screen) -> Result<(), TestCaseError> {
    for (x, y) in a.rows.iter().zip(&b.rows) {
        prop_assert!(x == y, "{:?} and {:?}", text(a), text(b));
    }
    prop_assert_eq!((a.row, a.column, a.modes), (b.row, b.column, b.modes));
    prop_assert_eq!((&a.title, &a.icon), (&b.title, &b.icon));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    /// What is painted turns the old screen into the new one: in our model,
    /// and in a terminal written by somebody else.
    #[test]
    fn painting_leads_from_any_screen_to_any_other(a in pieces(30), b in pieces(30)) {
        let old = screen(COLUMNS, ROWS, &a);
        let mut new = old.clone();
        new.write(b.as_bytes());
        let (first, second) = (paint(None, &old), paint(Some(&old), &new));
        let mut ours = Screen::new(new.size);
        ours.write(&first);
        same_to_the_eye(&ours, &old)?;
        ours.write(&second);
        same_to_the_eye(&ours, &new)?;
        let mut theirs = other_terminal();
        theirs.process(&first);
        theirs.process(&second);
        same_as_vt100(&new, theirs.screen(), true)?;
        prop_assert_eq!(theirs.screen().cursor_position(), (new.row, new.column));
        prop_assert!(theirs.screen().application_cursor());
        prop_assert!(paint(Some(&new), &new).is_empty());
    }

    /// The model reads bytes as the other terminal does.
    #[test]
    fn the_model_agrees_with_another_terminal(a in pieces(25)) {
        // A step back from a full row is the server's own habit, tested above.
        // And a new row is plain in vt100 and in color in xterm, so the background of
        // blanks is not compared; the server switches color off before it scrolls.
        // vt100 also keeps a full row's cursor waiting over a line feed; the
        // server, asked, does not.
        let a = a.replace('\x08', "").replace('\n', "\r\n");
        // And it scrolls a region for a cursor standing above it.
        let mut a = a.replace("\x1bM", "");
        // Nor does it stop at a region's margin when it comes from outside.
        if a.contains('r') {
            for n in 1..5 {
                a = a.replace(&format!("\x1b[{n}A"), "");
                a = a.replace(&format!("\x1b[{n}B"), "");
            }
        }
        let mut theirs = other_terminal();
        theirs.process(a.as_bytes());
        same_as_vt100(&screen(COLUMNS, ROWS, &a), theirs.screen(), false)?;
    }

    #[test]
    fn no_bytes_make_it_panic(
        size in (0u16..40, 0u16..12), to in (0u16..40, 0u16..12),
        raw in prop::collection::vec(any::<u8>(), 0..300),
        known in prop::collection::vec((piece(), "\x1b\\[[0-9;:?]{0,12}[@-~]"), 0..40),
    ) {
        let mut s = Screen::new(Size { columns: size.0, rows: size.1 });
        for (a, b) in &known {
            s.write(a.as_bytes());
            s.write(b.as_bytes());
        }
        s.resize(Size { columns: to.0, rows: to.1 });
        s.write(&raw);
        for (a, b) in &known {
            s.write(b.as_bytes());
            s.write(a.as_bytes());
        }
        prop_assert!(s.rows.iter().all(|r| r.len() == usize::from(s.size.columns)));
        prop_assert!(s.rows.iter().all(|r| r[0].width != 0));
        let _ = paint(None, &s);
    }
}

#[test]
fn a_cell_is_small() {
    assert!(size_of::<Cell>() <= 40, "{}", size_of::<Cell>());
}

/// Recorded: a row whose last column is a blank in color, over older text.
#[test]
fn a_colored_blank_in_the_last_column() {
    let old = screen(
        20,
        8,
        "bash-5.2$ \x1b[?2004hclear; fo\x1b[?25l\x1b[1;20Hr i in $(seq 0 12); \x1b[2;20Hdo\x1b[?25h",
    );
    let mut new = old.clone();
    new.write(b"\x1b[?25l\x1b[1;1H\x1b[0;30m  0\x1b[0;30;44m \x1b[0;31m  1\x1b[0;31;44m \x1b[0;32m  2\x1b[0;32;44m \x1b[0;33m  3\x1b[0;33;44m \x1b[0;34m  4\x1b[1;20H\x1b[0;34;40m \x1b[0;35m  5\x1b[0;35;47m \x1b[0m\x1b[K");
    assert_eq!(text(&new)[..2], ["  0   1   2   3   4", "  5"]);
    assert_eq!(new.rows[0][19].style.bg, Color::Index(0));
    let mut theirs = other_sized(8, 20);
    theirs.process(&paint(None, &old));
    theirs.process(&paint(Some(&old), &new));
    let rows: Vec<String> = theirs.screen().rows(0, 20).collect();
    assert_eq!(rows[..2], ["  0   1   2   3   4 ", "  5 "]);
}

fn other_sized(rows: u16, columns: u16) -> vt100::Parser {
    vt100::Parser::new(rows.try_into().unwrap(), columns.try_into().unwrap(), 0)
}
