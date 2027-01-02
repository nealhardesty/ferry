//! A model of the screen the server keeps, good for what the server sends.
//!
//! The server sends changes, each from one numbered screen to another, as
//! bytes for a terminal. To apply one, the client must have the screen it
//! starts from, so it keeps several; rows are shared between them. What the
//! server was seen to send is in `docs/handoff/ssh-mosh.md`; the other common
//! sequences for moving, erasing and scrolling are understood as well.

use std::fmt;
use std::sync::Arc;

use data_encoding::BASE64;
use vte::{Params, Parser, Perform};

use crate::widths::Widths;

/// The most columns or rows a screen may have.
pub(crate) const MAX_SIDE: u16 = 500;
/// The most marks that are kept on one character.
const MAX_MARKS: usize = 24;
/// The longest window title that is kept, in characters.
const MAX_TITLE: usize = 512;
/// The longest text for the clipboard that is kept, in bytes of base64.
const MAX_CLIP: usize = 1 << 18;

/// Columns and rows of a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    /// Characters in a row.
    pub columns: u16,
    /// Rows.
    pub rows: u16,
}

impl Size {
    /// Within what the client can hold: 1 to 500 each way.
    pub(crate) fn held(self) -> Self {
        Self {
            columns: self.columns.clamp(1, MAX_SIDE),
            rows: self.rows.clamp(1, MAX_SIDE),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Color {
    #[default]
    Default,
    Index(u8),
    Rgb(u8, u8, u8),
}

/// How a character is drawn. `flags` holds the numbers of `CSI … m`, 1 to 9,
/// as bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Style {
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) flags: u16,
}

pub(crate) const UNDERLINE: u16 = 1 << 4;

impl Style {
    /// What erasing leaves: the background and nothing else.
    fn erased(self) -> Self {
        Self {
            bg: self.bg,
            ..Self::default()
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) first: char,
    /// Marks that stand on the character.
    pub(crate) marks: Option<Box<str>>,
    pub(crate) style: Style,
    /// 0 for the right half of a wide character.
    pub(crate) width: u8,
}

impl Cell {
    pub(crate) fn blank(style: Style) -> Self {
        Self {
            first: ' ',
            marks: None,
            style,
            width: 1,
        }
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.first == ' ' && self.marks.is_none() && self.width == 1
    }
}

pub(crate) type Row = Arc<Vec<Cell>>;

/// Modes the server passes on, in the order they are written.
pub(crate) const MODES: [u16; 12] = [
    5, 9, 1000, 1001, 1002, 1003, 1004, 1005, 1006, 1015, 2004, 25,
];
pub(crate) const CURSOR_SHOWN: u16 = 1 << 11;
/// Those of [`MODES`] about the mouse. Terminals treat them as one setting,
/// so switching one off may switch all off.
pub(crate) const MOUSE: u16 = 0b0011_1011_1110;

#[derive(Clone)]
pub(crate) struct Screen {
    pub(crate) size: Size,
    pub(crate) rows: Vec<Row>,
    pub(crate) row: u16,
    pub(crate) column: u16,
    /// The last column is filled and the next character wraps.
    wrap: bool,
    style: Style,
    /// First and last row of the scrolling region.
    region: (u16, u16),
    pub(crate) modes: u16,
    pub(crate) title: Arc<str>,
    pub(crate) icon: Arc<str>,
    pub(crate) bells: u64,
    /// The last text for the clipboard, in base64.
    pub(crate) clip: Option<Arc<str>>,
    pub(crate) widths: Widths,
}

/// What stands on a screen belongs to the person, so it is never printed.
impl fmt::Debug for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Screen({}x{})", self.size.columns, self.size.rows)
    }
}

impl Screen {
    pub(crate) fn new(size: Size) -> Self {
        let size = size.held();
        let blank = blank_row(size.columns, Style::default());
        Self {
            size,
            rows: vec![blank; size.rows.into()],
            row: 0,
            column: 0,
            wrap: false,
            style: Style::default(),
            region: (0, size.rows - 1),
            modes: CURSOR_SHOWN,
            title: "".into(),
            icon: "".into(),
            bells: 0,
            clip: None,
            widths: Widths::default(),
        }
    }

    /// Takes a new size. The server sends the whole screen after it.
    pub(crate) fn resize(&mut self, size: Size) {
        let size = size.held();
        for row in &mut self.rows {
            if row.len() != usize::from(size.columns) {
                let row = Arc::make_mut(row);
                row.resize(size.columns.into(), Cell::blank(Style::default()));
                if row.last().is_some_and(|c| c.width == 2) {
                    row[usize::from(size.columns) - 1] = Cell::blank(Style::default());
                }
            }
        }
        self.rows
            .resize(size.rows.into(), blank_row(size.columns, Style::default()));
        self.size = size;
        self.region = (0, size.rows - 1);
        self.go(self.row, self.column);
    }

    /// Applies bytes for a terminal.
    pub(crate) fn write(&mut self, bytes: &[u8]) {
        Parser::<1024>::new().advance(self, bytes);
    }

    /// Replaces one cell, if that is a place on the screen.
    pub(crate) fn set(&mut self, row: u16, column: u16, cell: Cell) {
        if row < self.size.rows && column < self.size.columns {
            self.fill(row, column, column + 1, Style::default());
            Arc::make_mut(&mut self.rows[usize::from(row)])[usize::from(column)] = cell;
        }
    }

    /// Puts the cursor somewhere.
    pub(crate) fn place(&mut self, row: u16, column: u16) {
        self.go(row, column);
    }

    fn go(&mut self, row: u16, column: u16) {
        self.row = row.min(self.size.rows - 1);
        self.column = column.min(self.size.columns - 1);
        self.wrap = false;
    }

    /// Replaces cells of the cursor's row. Half of a wide character that is
    /// left over becomes a blank.
    fn fill(&mut self, row: u16, from: u16, to: u16, style: Style) {
        let to = usize::from(to.min(self.size.columns));
        let from = usize::from(from);
        if from >= to {
            return;
        }
        let row = Arc::make_mut(&mut self.rows[usize::from(row)]);
        mend(row, from);
        mend(row, to);
        row[from..to].fill(Cell::blank(style));
    }

    fn fill_rows(&mut self, from: u16, to: u16) {
        let blank = blank_row(self.size.columns, self.style.erased());
        self.rows[from.into()..to.into()].fill(blank);
    }

    /// Moves rows `top..=bottom` up by `by`, or down.
    fn scroll(&mut self, top: u16, bottom: u16, by: u16, up: bool) {
        let by = usize::from(by.min(bottom - top + 1));
        let blank = blank_row(self.size.columns, self.style.erased());
        let part = &mut self.rows[top.into()..=bottom.into()];
        if up {
            part.rotate_left(by);
            let kept = part.len() - by;
            part[kept..].fill(blank);
        } else {
            part.rotate_right(by);
            part[..by].fill(blank);
        }
    }

    fn line_feed(&mut self) {
        if self.row == self.region.1 {
            self.scroll(self.region.0, self.region.1, 1, true);
        } else if self.row + 1 < self.size.rows {
            self.row += 1;
        }
        self.wrap = false;
    }

    fn mark(&mut self, c: char) {
        // A mark with nothing before it takes a column of its own.
        if self.column == 0 && !self.wrap {
            self.put(' ', 1);
        }
        let mut at = usize::from(if self.wrap {
            self.column
        } else {
            self.column.max(1) - 1
        });
        let row = Arc::make_mut(&mut self.rows[usize::from(self.row)]);
        if row[at].width == 0 {
            at = at.saturating_sub(1);
        }
        let mut marks = row[at].marks.take().map_or_else(String::new, String::from);
        if marks.len() < MAX_MARKS {
            marks.push(c);
        }
        row[at].marks = Some(marks.into());
    }

    fn put(&mut self, c: char, width: u8) {
        let columns = self.size.columns;
        let width = if columns < 2 { 1 } else { width };
        if self.wrap || self.column + u16::from(width) > columns {
            self.column = 0;
            self.line_feed();
        }
        let (at, end) = (
            usize::from(self.column),
            usize::from(self.column) + usize::from(width),
        );
        let row = Arc::make_mut(&mut self.rows[usize::from(self.row)]);
        mend(row, at);
        mend(row, end);
        row[at] = Cell {
            first: c,
            marks: None,
            style: self.style,
            width,
        };
        if width == 2 {
            row[at + 1] = Cell {
                first: ' ',
                marks: None,
                style: self.style,
                width: 0,
            };
        }
        self.wrap = end >= columns.into();
        self.column = (end as u16).min(columns - 1);
    }

    /// Takes the numbers of `CSI … m`.
    fn restyle(&mut self, params: &Params) {
        let mut params = params.iter();
        while let Some(param) = params.next() {
            let first = param.first().copied().unwrap_or(0);
            let style = &mut self.style;
            match first {
                0 => *style = Style::default(),
                4 if param.get(1) == Some(&0) => style.flags &= !UNDERLINE,
                1..=9 => style.flags |= 1 << first,
                21 => style.flags |= UNDERLINE,
                22 => style.flags &= !(1 << 1 | 1 << 2),
                23..=25 | 27..=29 => style.flags &= !(1 << (first - 20)),
                30..=37 => style.fg = Color::Index(first as u8 - 30),
                39 => style.fg = Color::Default,
                40..=47 => style.bg = Color::Index(first as u8 - 40),
                49 => style.bg = Color::Default,
                90..=97 => style.fg = Color::Index(first as u8 - 90 + 8),
                100..=107 => style.bg = Color::Index(first as u8 - 100 + 8),
                38 | 48 => {
                    let color = if param.len() > 1 {
                        // 38:2:<space>:r:g:b and 38:2:r:g:b are both in use.
                        let tail = if param.len() == 6 {
                            &param[3..]
                        } else {
                            &param[2..]
                        };
                        color(param[1], &mut tail.iter().copied())
                    } else {
                        let mut rest = params.by_ref().map(|p| p.first().copied().unwrap_or(0));
                        rest.next().and_then(|kind| color(kind, &mut rest))
                    };
                    let Some(color) = color else { continue };
                    let place = if first == 38 {
                        &mut style.fg
                    } else {
                        &mut style.bg
                    };
                    *place = color;
                }
                _ => {}
            }
        }
    }
}

fn color(kind: u16, rest: &mut dyn Iterator<Item = u16>) -> Option<Color> {
    let mut next = || rest.next().and_then(|n| u8::try_from(n).ok());
    match kind {
        5 => next().map(Color::Index),
        2 => Some(Color::Rgb(next()?, next()?, next()?)),
        _ => None,
    }
}

fn blank_row(columns: u16, style: Style) -> Row {
    Arc::new(vec![Cell::blank(style); columns.into()])
}

/// Before the cells at `at` and after it part ways: a wide character lying
/// across becomes two blanks.
fn mend(row: &mut [Cell], at: usize) {
    if at > 0 && row.get(at).is_some_and(|c| c.width == 0) {
        for cell in &mut row[at - 1..=at] {
            *cell = Cell::blank(cell.style);
        }
    }
}

impl Perform for Screen {
    fn print(&mut self, c: char) {
        match self.widths.of(c) {
            0 => self.mark(c),
            width => self.put(c, width),
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => self.bells += 1,
            // The server counts a full row's cursor as one further right, so
            // its first step back from there stays in the last column.
            0x08 if self.wrap => self.wrap = false,
            0x08 => self.column = self.column.saturating_sub(1),
            0x09 if self.wrap => {}
            0x09 => self.go(self.row, (self.column / 8 + 1).saturating_mul(8)),
            0x0A..=0x0C => self.line_feed(),
            0x0D => self.go(self.row, 0),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, between: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        let param = |n: usize| {
            params
                .iter()
                .nth(n)
                .and_then(|p| p.first().copied())
                .unwrap_or(0)
        };
        if between == b"?" {
            for number in params.iter().filter_map(|p| p.first()) {
                let Some(bit) = MODES.iter().position(|m| m == number) else {
                    continue;
                };
                match action {
                    'h' => self.modes |= 1 << bit,
                    'l' => self.modes &= !(1 << bit),
                    _ => {}
                }
            }
            return;
        }
        if !between.is_empty() {
            return;
        }
        let Size { columns, rows } = self.size;
        let n = param(0).max(1);
        let (row, column, erased) = (self.row, self.column, self.style.erased());
        // As the terminal inside the server does, which was asked: erasing at a
        // full row takes its last character, and the next one goes there.
        if matches!(action, 'J' | 'K' | 'X') {
            self.wrap = false;
        }
        let within = (self.region.0..=self.region.1).contains(&row);
        // Moving by rows stops at the edge of the region it began in.
        let (first, last) = self.region;
        let above = row
            .saturating_sub(n)
            .max(if row >= first { first } else { 0 });
        let below = row
            .saturating_add(n)
            .min(if row <= last { last } else { rows - 1 });
        match action {
            'm' => self.restyle(params),
            'H' | 'f' => self.go(n - 1, param(1).max(1) - 1),
            'A' => self.go(above, column),
            'B' | 'e' => self.go(below, column),
            'C' | 'a' => self.go(row, column.saturating_add(n)),
            'D' => self.go(row, column.saturating_sub(n)),
            'E' => self.go(below, 0),
            'F' => self.go(above, 0),
            'G' | '`' => self.go(row, n - 1),
            'd' => self.go(n - 1, column),
            'J' => match param(0) {
                0 => {
                    self.fill(row, column, columns, erased);
                    self.fill_rows(row + 1, rows);
                }
                1 => {
                    self.fill(row, 0, column + 1, erased);
                    self.fill_rows(0, row);
                }
                2 => self.fill_rows(0, rows),
                _ => {}
            },
            'K' => match param(0) {
                0 => self.fill(row, column, columns, erased),
                1 => self.fill(row, 0, column + 1, erased),
                2 => self.fill(row, 0, columns, erased),
                _ => {}
            },
            'X' => self.fill(row, column, column.saturating_add(n), erased),
            '@' | 'P' => {
                let n = usize::from(n.min(columns - column));
                let cells = Arc::make_mut(&mut self.rows[usize::from(row)]);
                mend(cells, column.into());
                let part = &mut cells[column.into()..];
                let len = part.len();
                if action == '@' {
                    mend(part, len - n);
                    part.rotate_right(n);
                    part[..n].fill(Cell::blank(erased));
                } else {
                    mend(part, n);
                    part.rotate_left(n);
                    part[len - n..].fill(Cell::blank(erased));
                }
                self.wrap = false;
            }
            'L' if within => self.scroll(row, self.region.1, n, false),
            'M' if within => self.scroll(row, self.region.1, n, true),
            'S' => self.scroll(self.region.0, self.region.1, n, true),
            'T' => self.scroll(self.region.0, self.region.1, n, false),
            'r' => {
                let last = if param(1) == 0 {
                    rows
                } else {
                    param(1).min(rows)
                };
                if n < last || rows == 1 {
                    self.region = (n.min(rows) - 1, last - 1);
                    self.go(0, 0);
                }
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, between: &[u8], ignore: bool, byte: u8) {
        if ignore || !between.is_empty() {
            return;
        }
        match byte {
            b'D' => self.line_feed(),
            b'E' => {
                self.column = 0;
                self.line_feed();
            }
            b'M' if self.row == self.region.0 => {
                self.scroll(self.region.0, self.region.1, 1, false);
            }
            b'M' => self.go(self.row.saturating_sub(1), self.column),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell: bool) {
        let Some((kind, rest)) = params.split_first() else {
            return;
        };
        match *kind {
            b"0" | b"1" | b"2" => {
                let text = rest.join(&b';');
                let text: String = String::from_utf8_lossy(&text)
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_TITLE)
                    .collect();
                let text: Arc<str> = text.into();
                if *kind != b"1" {
                    self.title = Arc::clone(&text);
                }
                if *kind != b"2" {
                    self.icon = text;
                }
            }
            b"52" => {
                let Some(text) = rest.get(1).filter(|t| t.len() <= MAX_CLIP) else {
                    return;
                };
                let Some(text) = str::from_utf8(text).ok() else {
                    return;
                };
                if let Some(widths) = decoded(text).and_then(|t| Widths::from_probe(&t)) {
                    self.widths = widths;
                    return;
                }
                self.clip = Some(text.into());
            }
            _ => {}
        }
    }
}

/// The text a program asked to put on the clipboard.
pub(crate) fn decoded(base64: &str) -> Option<String> {
    let text = BASE64.decode(base64.as_bytes()).ok()?;
    String::from_utf8(text).ok().filter(|t| !t.is_empty())
}
