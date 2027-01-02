//! Showing typed text before the server has answered.
//!
//! As the paper describes it: every key is guessed at in the background, and
//! guesses are shown only once one of them has come true. A key that may
//! change what the program does with the next ones (Return, Escape, Control
//! keys, arrows) ends that trust, and so does a wrong guess. So nothing typed
//! at a question for a password is ever shown: the key before it ended the
//! trust, and no guess made there comes true.
//!
//! Stricter than the paper, because a phone is looked at by others too: trust
//! holds for one row, guesses are made only at the end of the text in a row,
//! only for characters of one column, and not before the server has shown
//! what came of the key that ended the trust.

use std::collections::VecDeque;
use std::time::Duration;

use crate::paint::unconfirmed;
use crate::screen::{Cell, Screen, Style};
use crate::widths::in_doubt;

/// When typed text is shown before the server has answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Predict {
    /// Never.
    Never,
    /// On a slow line, and when an answer is late.
    #[default]
    Slow,
    /// Always.
    Always,
}

/// From this round trip on a line is slow.
const SLOW: Duration = Duration::from_millis(60);
/// From this round trip on what is unconfirmed is underlined.
const VERY_SLOW: Duration = Duration::from_millis(150);
/// An answer is late after this, on any line.
const LATE: Duration = Duration::from_millis(200);

struct Guess {
    /// How much had been typed, this key included.
    typed: u64,
    at: Duration,
    column: u16,
    /// What the key puts there; a blank for a step back.
    cell: char,
    /// Where the cursor is after it.
    after: u16,
    /// The cell showed the same before, so its coming true proves nothing.
    idle: bool,
}

struct Key {
    c: char,
    typed: u64,
    at: Duration,
}

/// The most keys that wait for the server before the guessing starts again.
const MAX_WAITING: usize = 64;

#[derive(Default)]
pub(crate) struct Predictor {
    when: Predict,
    guesses: VecDeque<Guess>,
    /// A guess came true since trust last ended.
    trusted: bool,
    row: u16,
    /// Where the next key goes.
    column: u16,
    /// Characters typed in this row since trust last ended, that a step back
    /// may take away.
    own: u16,
    /// No guess before the server has shown what came of this much.
    blocked: u64,
    /// Keys typed while blocked.
    waiting: Vec<Key>,
}

impl Predictor {
    pub(crate) fn new(when: Predict) -> Self {
        Self {
            when,
            ..Self::default()
        }
    }

    fn end_trust(&mut self, typed: u64) {
        self.guesses.clear();
        self.waiting.clear();
        self.trusted = false;
        self.own = 0;
        self.blocked = typed;
    }

    /// Takes typed bytes. `typed` is how much had been typed before them,
    /// `echoed` how much of it the screen shows the effect of.
    pub(crate) fn typed(
        &mut self,
        bytes: &[u8],
        screen: &Screen,
        typed: u64,
        echoed: u64,
        now: Duration,
    ) {
        // A paste, or keys in an unusual encoding, is not guessed at.
        let text = str::from_utf8(bytes).ok().filter(|t| t.len() <= 64);
        let Some(text) = text.filter(|_| self.when != Predict::Never) else {
            return self.end_trust(typed + bytes.len() as u64);
        };
        let mut typed = typed;
        for c in text.chars() {
            typed += c.len_utf8() as u64;
            let plain = !c.is_control() && screen.widths.of(c) == 1 && !in_doubt(c, false);
            if !plain && !is_back(c) || self.waiting.len() == MAX_WAITING {
                self.end_trust(typed);
            } else if echoed < self.blocked {
                self.waiting.push(Key { c, typed, at: now });
            } else if !self.guess(&Key { c, typed, at: now }, screen) {
                self.end_trust(typed);
            }
        }
    }

    /// Guesses at one key. `false`: what it does cannot be known.
    fn guess(&mut self, key: &Key, screen: &Screen) -> bool {
        if self.guesses.is_empty() {
            if (self.row, self.column) != (screen.row, screen.column) {
                self.trusted = false;
                self.own = 0;
            }
            (self.row, self.column) = (screen.row, screen.column);
        }
        let Some(row) = screen.rows.get(usize::from(self.row)) else {
            return false;
        };
        let back = is_back(key.c);
        if back && (self.own == 0 || self.column == 0) {
            return false;
        }
        let shown = |i: usize| {
            let guess = self
                .guesses
                .iter()
                .rev()
                .find(|g| usize::from(g.column) == i);
            guess.map_or(row[i].first, |g| g.cell)
        };
        // The last column may wrap the row, and what stands to the right may move.
        let here = usize::from(self.column);
        if here + 1 >= row.len() || (here..row.len()).any(|i| shown(i) != ' ') {
            return false;
        }
        let (column, cell, after) = if back {
            (self.column - 1, ' ', self.column - 1)
        } else {
            (self.column, key.c, self.column + 1)
        };
        let idle = shown(column.into()) == cell;
        self.guesses.push_back(Guess {
            typed: key.typed,
            at: key.at,
            column,
            cell,
            after,
            idle,
        });
        self.column = after;
        self.own = if back { self.own - 1 } else { self.own + 1 };
        true
    }

    /// Compares the guesses with a new screen that shows what came of
    /// everything up to `echoed`. `typed` is all there is so far.
    pub(crate) fn compare(&mut self, screen: &Screen, echoed: u64, typed: u64) {
        let due = self
            .guesses
            .iter()
            .take_while(|g| g.typed <= echoed)
            .count();
        if !self.guesses.is_empty() && !self.still_right(screen, due) {
            self.end_trust(typed);
        }
        self.guesses.drain(..due.min(self.guesses.len()));
        if echoed >= self.blocked {
            for key in std::mem::take(&mut self.waiting) {
                if key.typed > echoed && !self.guess(&key, screen) {
                    return self.end_trust(typed);
                }
            }
        }
    }

    fn still_right(&mut self, screen: &Screen, due: usize) -> bool {
        if screen.row != self.row || usize::from(self.column) >= screen.size.columns.into() {
            return false;
        }
        let row = &screen.rows[usize::from(self.row)];
        let mut came_true = false;
        for (i, guess) in self.guesses.iter().enumerate().take(due) {
            // A later key may have changed the cell again, and may be on the
            // screen before the server says so.
            if self
                .guesses
                .range(i + 1..)
                .any(|g| g.column == guess.column)
            {
                continue;
            }
            // The screen may have become narrower since.
            let Some(cell) = row.get(usize::from(guess.column)) else {
                return false;
            };
            if cell.first != guess.cell || cell.marks.is_some() {
                return false;
            }
            came_true |= !guess.idle;
        }
        if due == self.guesses.len()
            && self
                .guesses
                .back()
                .is_some_and(|g| g.after != screen.column)
        {
            return false;
        }
        self.trusted |= came_true;
        true
    }

    fn visible(&self, now: Duration, round_trip: Option<Duration>) -> Option<&Guess> {
        let first = self.guesses.front().filter(|_| self.trusted)?;
        let wanted = match self.when {
            Predict::Never => false,
            Predict::Always => true,
            Predict::Slow => round_trip.is_some_and(|r| r >= SLOW) || now >= first.at + LATE,
        };
        wanted.then_some(first)
    }

    /// Puts the guesses on a copy of the newest screen, when they are to be seen.
    pub(crate) fn apply(&self, screen: &mut Screen, now: Duration, round_trip: Option<Duration>) {
        let Some(first) = self.visible(now, round_trip) else {
            return;
        };
        let mark = round_trip.is_some_and(|r| r >= VERY_SLOW) || now >= first.at + LATE;
        for guess in &self.guesses {
            let cell = match guess.cell {
                ' ' => Cell::blank(Style::default()),
                first if mark => Cell {
                    first,
                    ..Cell::blank(unconfirmed(Style::default()))
                },
                first => Cell {
                    first,
                    ..Cell::blank(Style::default())
                },
            };
            screen.set(self.row, guess.column, cell);
        }
        screen.place(self.row, self.column);
    }

    /// When the first guess is late, and becomes visible on any line.
    pub(crate) fn late_at(&self) -> Option<Duration> {
        Some(
            self.guesses
                .front()
                .filter(|_| self.trusted && self.when != Predict::Never)?
                .at
                + LATE,
        )
    }
}

fn is_back(c: char) -> bool {
    matches!(c, '\x7f' | '\x08')
}
