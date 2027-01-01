//! A session: everything but the network and the clock.
//!
//! Both sides number the states of what they hold: the client what was typed
//! so far, the server its screen. Each sends changes, from a state the other
//! is known to have to the newest, until the newest is confirmed. Whatever is
//! lost, doubled or late is made good by that, and so is a change of address:
//! the server answers to wherever the newest datagram came from.
//!
//! Time is given by the caller, as the time since the session began, so that
//! tests can simulate hours and every kind of bad line in a moment.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use zeroize::{Zeroize, Zeroizing};

use crate::paint::{finish, paint};
use crate::predict::{Predict, Predictor};
use crate::screen::{Screen, Size, decoded};
use crate::seal::{Key, Sealer, Seen, Side};
use crate::widths::Widths;
use crate::wire::{Assembler, END, Message, Part, Step, cut, put_size, put_typed, steps};

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A confirmation waits this long for something to travel with. The paper's
/// number, as the next four are.
const CONFIRM_AFTER: Duration = ms(100);
/// Something is sent at least this often.
const HEARTBEAT: Duration = ms(3000);
/// Never more than 50 messages a second.
const MIN_INTERVAL: Duration = ms(20);
const MIN_REPEAT: Duration = ms(50);
/// The longest wait for news to travel together. Ours.
const MAX_INTERVAL: Duration = ms(250);
/// The longest time before something unconfirmed is sent again, while the
/// server is heard from.
const MAX_REPEAT: Duration = ms(1000);
/// The same before the round trip is known.
const FIRST_REPEAT: Duration = ms(250);
/// Repeats at the same pace, before they become rarer.
const QUICK_REPEATS: u32 = 4;
/// No word for this long: two heartbeats of the server were missed.
pub(crate) const SILENT_AFTER: Duration = ms(6500);
/// The longest time a screen in an old size is held back.
const HOLD: Duration = ms(1500);
/// How long a repeated end is answered.
const LINGER: Duration = ms(600);
/// How long the server is given to confirm an end asked for here.
const CLOSE_WITHIN: Duration = ms(4000);
/// The most that travels in one message, in typed bytes.
const WINDOW: u64 = 16 * 1024;
/// The most typed bytes that wait.
const MAX_TYPED: usize = 256 * 1024;
/// The most screens that are kept.
const MAX_SCREENS: usize = 64;
/// The most of the client's states whose numbers are remembered for the echo.
const MAX_ECHOES: usize = 1024;

/// Why a session is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The program on the computer ended, or `mosh-server` was told to.
    ByServer,
    /// [`close`](crate::Client::close), and the computer confirmed it.
    Closed,
    /// [`close`](crate::Client::close), and no word came back: the shell may
    /// still be running there.
    Unconfirmed,
}

/// How it stands with the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Link {
    /// Nothing was heard yet.
    Connecting,
    Open,
    /// Nothing was heard since this time.
    Silent(Duration),
    Ended(Ended),
}

/// More is waiting to be sent than the client holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("too much typed text is waiting for the computer")]
pub struct TooMuch;

/// One thing the person did.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typed {
    Byte(u8),
    Size(Size),
}

/// A state of ours that the server may know.
#[derive(Clone, Copy)]
struct Ours {
    number: u64,
    /// How much had been typed then.
    typed: u64,
}

struct Kept {
    number: u64,
    screen: Screen,
    echo: u64,
    /// The server was told we have it, so it may always start from here.
    confirmed: bool,
}

pub(crate) struct Session {
    sealer: Sealer,
    seen: Seen,
    newest_heard: Option<u64>,
    assembler: Assembler,
    messages: u64,

    /// What was typed after `known`, oldest first.
    typed: VecDeque<Typed>,
    /// The newest of our states the server confirmed.
    known: Ours,
    /// Those sent since, oldest first.
    sent: VecDeque<Ours>,
    /// Number and amount of our states, until the server shows their echo.
    echoes: VecDeque<Ours>,
    echoed: u64,
    repeats: u32,
    last_news: Option<Duration>,
    last_sent: Option<Duration>,
    confirm_at: Option<Duration>,

    /// By number, oldest first; never empty.
    kept: VecDeque<Kept>,
    shown: Option<Screen>,
    /// The last text for the clipboard the app was given.
    clip: Option<Arc<str>>,
    dirty: bool,
    finished: bool,
    predictor: Predictor,
    /// What the server's probe said, once it did.
    widths: Widths,
    /// The size asked for, and when.
    wanted: (Size, Duration),

    /// The server's clock at the last datagram, and ours.
    their_time: Option<(u16, Duration)>,
    round_trip: Option<(Duration, Duration)>,
    heard: Option<Duration>,
    /// Silence is counted from here: the last word, or the start.
    since: Duration,

    closing: Option<Duration>,
    over: Option<(Ended, Duration)>,
}

/// What was typed or shown is the person's, so nothing of it is printed.
impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        forget(&mut self.typed, usize::MAX);
    }
}

/// Drops the first `count`, and wipes them.
fn forget(typed: &mut VecDeque<Typed>, count: usize) {
    for item in typed.iter_mut().take(count) {
        if let Typed::Byte(byte) = item {
            byte.zeroize();
        }
    }
    typed.drain(..count.min(typed.len()));
}

impl Session {
    pub(crate) fn new(key: &Key, size: Size, predict: Predict) -> Self {
        let begin = Ours {
            number: 0,
            typed: 0,
        };
        // State 0 of the server's side: an empty screen of 80 by 24.
        let screen = Screen::new(Size {
            columns: 80,
            rows: 24,
        });
        Self {
            sealer: Sealer::new(key, Side::Client),
            seen: Seen::default(),
            newest_heard: None,
            assembler: Assembler::default(),
            messages: 0,
            typed: VecDeque::from([Typed::Size(size.held())]),
            known: begin,
            sent: VecDeque::new(),
            echoes: VecDeque::new(),
            echoed: 0,
            repeats: 0,
            last_news: None,
            last_sent: None,
            confirm_at: None,
            kept: VecDeque::from([Kept {
                number: 0,
                screen,
                echo: 0,
                confirmed: true,
            }]),
            shown: None,
            clip: None,
            dirty: false,
            finished: false,
            predictor: Predictor::new(predict),
            widths: Widths::default(),
            wanted: (size.held(), Duration::ZERO),
            their_time: None,
            round_trip: None,
            heard: None,
            since: Duration::ZERO,
            closing: None,
            over: None,
        }
    }

    // ── What the person does ────────────────────────────────────────────

    /// How much was typed since the start.
    fn amount(&self) -> u64 {
        self.known.typed + self.typed.len() as u64
    }

    pub(crate) fn send(&mut self, bytes: &[u8], now: Duration) -> Result<(), TooMuch> {
        if self.over.is_some() || self.closing.is_some() {
            return Ok(());
        }
        if self.typed.len() + bytes.len() > MAX_TYPED {
            return Err(TooMuch);
        }
        let before = self.amount();
        if let Some(newest) = self.kept.back() {
            self.predictor
                .typed(bytes, &newest.screen, before, self.echoed, now);
            self.dirty = true;
        }
        self.typed.extend(bytes.iter().map(|b| Typed::Byte(*b)));
        Ok(())
    }

    pub(crate) fn resize(&mut self, size: Size, now: Duration) {
        if self.over.is_none() && self.closing.is_none() {
            // A window being dragged: only the last size that was not sent counts.
            let unsent = self.amount() > self.newest_sent().typed;
            if unsent && matches!(self.typed.back(), Some(Typed::Size(_))) {
                self.typed.pop_back();
            }
            self.wanted = (size.held(), now);
            self.typed.push_back(Typed::Size(size.held()));
            self.dirty = true;
        }
    }

    pub(crate) fn close(&mut self, now: Duration) {
        if self.over.is_none() && self.closing.is_none() {
            self.closing = Some(now);
            self.repeats = 0;
            self.last_news = None;
            if self.heard.is_none() && self.last_sent.is_none() {
                self.end(Ended::Unconfirmed, now);
            }
        }
    }

    /// There is a new socket: the server hears from it at once.
    pub(crate) fn speak(&mut self, now: Duration) {
        self.confirm_at = Some(now);
    }

    /// The network changed: say so to the server at once, and repeat quickly.
    pub(crate) fn hurry(&mut self, now: Duration) {
        self.repeats = 0;
        self.confirm_at = Some(now);
    }

    // ── Sending ─────────────────────────────────────────────────────────

    fn newest_sent(&self) -> Ours {
        self.sent.back().copied().unwrap_or(self.known)
    }

    fn interval(&self) -> Duration {
        self.round_trip.map_or(MAX_INTERVAL, |(r, _)| {
            (r / 2).clamp(MIN_INTERVAL, MAX_INTERVAL)
        })
    }

    fn repeat_after(&self, now: Duration) -> Duration {
        let base = self.round_trip.map_or(FIRST_REPEAT, |(r, v)| {
            (r + v * 4).clamp(MIN_REPEAT, MAX_REPEAT)
        });
        let slower = self.repeats.saturating_sub(QUICK_REPEATS).min(6);
        let most = if now.saturating_sub(self.since) > SILENT_AFTER {
            HEARTBEAT
        } else {
            MAX_REPEAT
        };
        (base * (1 << slower)).min(most.max(base))
    }

    /// When news may be sent: there is some, and a place for it in the window.
    fn news_at(&self) -> Option<Duration> {
        let sent = self.newest_sent().typed;
        let fits = sent < self.amount() && sent - self.known.typed < WINDOW;
        fits.then(|| {
            self.last_news
                .map_or(Duration::ZERO, |t| t + self.interval())
        })
    }

    fn unconfirmed(&self) -> bool {
        self.closing.is_some() || !self.sent.is_empty()
    }

    /// The next time [`poll`](Self::poll) or [`output`](Self::output) has something to do.
    pub(crate) fn wake(&self, now: Duration) -> Option<Duration> {
        if let Some((_, until)) = self.over {
            return self.confirm_at.or((until > now).then_some(until));
        }
        let last = self.last_sent.unwrap_or_default();
        let mut wake = last + HEARTBEAT;
        let silent = self.since + SILENT_AFTER;
        let others = [
            self.confirm_at,
            self.news_at().filter(|_| self.closing.is_none()),
            self.unconfirmed()
                .then(|| self.last_sent.map_or(now, |t| t + self.repeat_after(now))),
            self.closing.map(|t| t + CLOSE_WITHIN),
            self.closing.and(self.last_news.is_none().then_some(now)),
            (silent > now).then_some(silent),
            self.predictor.late_at().filter(|t| *t > now),
            self.holding(now),
        ];
        for other in others.into_iter().flatten() {
            wake = wake.min(other);
        }
        Some(wake)
    }

    /// The datagrams to send now.
    pub(crate) fn poll(&mut self, now: Duration) -> Vec<Vec<u8>> {
        if self.over.is_some() {
            return match self.confirm_at.take_if(|t| *t <= now) {
                Some(_) => self.message(now),
                None => Vec::new(),
            };
        }
        if let Some(asked) = self.closing {
            if now >= asked + CLOSE_WITHIN {
                self.give_up(now);
                return Vec::new();
            }
        } else if self.news_at().is_some_and(|t| t <= now) {
            return self.news(now);
        }
        let due = |t: Option<Duration>| t.is_some_and(|t| t <= now);
        let repeat = self.unconfirmed()
            && self
                .last_sent
                .is_none_or(|t| t + self.repeat_after(now) <= now)
            || self.closing.is_some() && self.last_news.is_none();
        if repeat {
            self.repeats = self.repeats.saturating_add(1);
        }
        let heartbeat = self.last_sent.is_none_or(|t| t + HEARTBEAT <= now);
        if repeat || heartbeat || due(self.confirm_at) {
            // What is new goes along, whatever was the occasion.
            if self.closing.is_none() && self.news_at().is_some() {
                return self.news(now);
            }
            if self.closing.is_some() {
                self.last_news = Some(now);
            }
            return self.message(now);
        }
        Vec::new()
    }

    /// Makes a new state of ours and sends it.
    fn news(&mut self, now: Duration) -> Vec<Vec<u8>> {
        let typed = self.amount().min(self.known.typed + WINDOW);
        let state = Ours {
            number: self.newest_sent().number + 1,
            typed,
        };
        self.sent.push_back(state);
        self.echoes.push_back(state);
        if self.echoes.len() > MAX_ECHOES {
            self.echoes.pop_front();
        }
        self.repeats = 0;
        self.last_news = Some(now);
        self.message(now)
    }

    /// Sends the newest state of ours, as a change from the one the server
    /// has, and word of the newest screen we have.
    fn message(&mut self, now: Duration) -> Vec<Vec<u8>> {
        let (to, amount) = match self.closing {
            // With the end goes all that is left to say, if it is not too much.
            Some(_) => (END, self.amount().min(self.known.typed + WINDOW)),
            None => (self.newest_sent().number, self.newest_sent().typed),
        };
        let mut change = Zeroizing::new(Vec::new());
        let mut run = Zeroizing::new(Vec::new());
        for item in self.typed.iter().take((amount - self.known.typed) as usize) {
            match item {
                Typed::Byte(byte) => run.push(*byte),
                Typed::Size(size) => {
                    if !run.is_empty() {
                        put_typed(&mut change, &run);
                        run.clear();
                    }
                    put_size(&mut change, *size);
                }
            }
        }
        if !run.is_empty() {
            put_typed(&mut change, &run);
        }
        let have = match self.over {
            Some((Ended::ByServer, _)) => END,
            _ => self.kept.back_mut().map_or(0, |k| {
                k.confirmed = true;
                k.number
            }),
        };
        // Without random bytes the message is as good, and its length tells more.
        let mut filler = [0; 17];
        let filler = match getrandom::fill(&mut filler) {
            Ok(()) => &filler[1..1 + usize::from(filler[0] % 17)],
            Err(_) => &[],
        };
        let from = self.known.number;
        let message = Message {
            from,
            to,
            have,
            oldest: from,
            change: &change,
        }
        .write(filler);
        self.messages += 1;
        self.last_sent = Some(now);
        self.confirm_at = None;
        // Each time of the server's is answered once.
        let mut reply = self
            .their_time
            .take()
            .map(|(time, at)| time.wrapping_add(now.saturating_sub(at).as_millis() as u16));
        cut(&message, self.messages, || (clock(now), reply.take()))
            .iter()
            .filter_map(|plain| self.sealer.seal(plain))
            .collect()
    }

    // ── Receiving ───────────────────────────────────────────────────────

    /// Takes a datagram. What is not from the server, or was here before, is
    /// dropped.
    pub(crate) fn receive(&mut self, datagram: &[u8], now: Duration) {
        let Some((number, plain)) = self.sealer.open(datagram) else {
            return;
        };
        if !self.seen.take(number) {
            return;
        }
        let Some(part) = Part::read(&plain) else {
            return;
        };
        self.heard = Some(now);
        self.since = now;
        if self.newest_heard.is_none_or(|n| number > n) {
            self.newest_heard = Some(number);
            self.their_time = Some((part.time, now));
            if let Some(reply) = part.reply {
                self.measure(ms(clock(now).wrapping_sub(reply).into()));
            }
        }
        if let Some(whole) = self.assembler.take(&part)
            && let Some(message) = Message::read(&whole)
        {
            self.take(&message, now);
        }
    }

    /// RFC 6298, sections 2.2 and 2.3.
    fn measure(&mut self, sample: Duration) {
        // Longer than this it is the remains of a sleep.
        if sample > ms(5000) {
            return;
        }
        self.round_trip = Some(match self.round_trip {
            None => (sample, sample / 2),
            Some((r, v)) => ((r * 7 + sample) / 8, (v * 3 + r.abs_diff(sample)) / 4),
        });
    }

    fn take(&mut self, message: &Message<'_>, now: Duration) {
        self.confirmed(message.have, now);
        if self.over.is_some() {
            // The end again: our word of it was lost.
            if message.to == END {
                self.confirm_at = Some(now);
            }
            return;
        }
        // Older screens are not needed again. One is always kept.
        while self.kept.len() > 1 && self.kept[0].number < message.oldest {
            self.kept.pop_front();
        }
        // Word without a change is not answered, or two sides would never stop.
        if message.from == message.to {
            return;
        }
        let soon = now + CONFIRM_AFTER;
        self.confirm_at = Some(self.confirm_at.map_or(soon, |t| t.min(soon)));
        if self.kept.iter().any(|k| k.number == message.to) {
            return;
        }
        // The start of a change must be here. If it is not, nothing is said of
        // this one, and the server starts again from what we did confirm.
        let Some(start) = self.kept.iter().find(|k| k.number == message.from) else {
            return;
        };
        if message.to < message.from {
            return;
        }
        let Some(steps) = steps(message.change) else {
            return;
        };
        let (mut screen, mut echo) = (start.screen.clone(), start.echo);
        screen.widths = self.widths;
        for step in steps {
            match step {
                Step::Size(size) => screen.resize(size),
                Step::Echo(number) => echo = number,
                Step::Bytes(bytes) => screen.write(bytes),
            }
        }
        self.widths = screen.widths;
        if self.kept.len() >= MAX_SCREENS && message.to != END {
            // One between that the server cannot count on, or else not this one.
            let Some(spare) = (1..self.kept.len()).find(|i| !self.kept[*i].confirmed) else {
                return;
            };
            self.kept.remove(spare);
        }
        let at = self.kept.partition_point(|k| k.number < message.to);
        self.kept.insert(
            at,
            Kept {
                number: message.to,
                screen,
                echo,
                confirmed: false,
            },
        );
        if at + 1 == self.kept.len() {
            self.newest_changed();
        }
        if message.to == END {
            self.end(Ended::ByServer, now);
            self.confirm_at = Some(now);
        }
    }

    fn newest_changed(&mut self) {
        let amount = self.amount();
        let Some(newest) = self.kept.back() else {
            return;
        };
        while let Some(state) = self.echoes.front().filter(|s| s.number <= newest.echo) {
            self.echoed = state.typed;
            self.echoes.pop_front();
        }
        self.predictor.compare(&newest.screen, self.echoed, amount);
        self.dirty = true;
    }

    /// The server has our state `number`.
    fn confirmed(&mut self, number: u64, now: Duration) {
        if number == END {
            if self.closing.is_some() && self.over.is_none() {
                self.end(Ended::Closed, now);
            }
            return;
        }
        let Some(at) = self.sent.iter().position(|s| s.number == number) else {
            return;
        };
        let state = self.sent[at];
        self.sent.drain(..=at);
        forget(&mut self.typed, (state.typed - self.known.typed) as usize);
        self.known = state;
        self.repeats = 0;
    }

    fn end(&mut self, ended: Ended, now: Duration) {
        let linger = if ended == Ended::ByServer {
            LINGER
        } else {
            Duration::ZERO
        };
        self.over = Some((ended, now + linger));
        self.dirty = true;
        let typed = self.amount();
        forget(&mut self.typed, usize::MAX);
        self.known.typed = typed;
        self.sent.clear();
        self.predictor = Predictor::default();
    }

    // ── What the app gets ───────────────────────────────────────────────

    /// The bytes that bring the app's terminal from what it shows to the
    /// newest screen. However much the server sent meanwhile, it is one step.
    pub(crate) fn output(&mut self, now: Duration) -> Option<Vec<u8>> {
        if self.finished {
            return None;
        }
        let late = self.predictor.late_at().is_some_and(|t| t <= now);
        if !self.dirty && !late || self.holding(now).is_some() {
            return None;
        }
        let newest = self.kept.back()?;
        let mut bytes = Vec::new();
        // Nothing before the server's first screen in the size asked for.
        if newest.number > 0 {
            let mut next = newest.screen.clone();
            self.predictor
                .apply(&mut next, now, self.round_trip.map(|r| r.0));
            bytes = paint(self.shown.as_ref(), &next);
            self.shown = Some(next);
        }
        self.dirty = false;
        if self.over.is_some() {
            self.finished = true;
            bytes.extend_from_slice(&finish(self.shown.as_ref()));
        }
        (!bytes.is_empty()).then_some(bytes)
    }

    /// Text a program wants on the clipboard, once.
    pub(crate) fn clipboard(&mut self) -> Option<String> {
        let clip = self.kept.back()?.screen.clip.clone();
        if clip == self.clip {
            return None;
        }
        self.clip = clip;
        self.clip.as_deref().and_then(decoded)
    }

    /// Whether the probe of widths has ended.
    pub(crate) fn probed(&self) -> bool {
        self.widths.probed
    }

    /// A screen in another size than the app's terminal has by now is held
    /// back for a while: the one in the new size is on its way.
    fn holding(&self, now: Duration) -> Option<Duration> {
        let (size, asked) = self.wanted;
        let until = asked + HOLD;
        let other = self.over.is_none() && self.kept.back().is_some_and(|k| k.screen.size != size);
        (other && now < until).then_some(until)
    }

    /// The app's terminal was made anew: the next output draws everything.
    pub(crate) fn redraw(&mut self) {
        self.shown = None;
        self.dirty = true;
    }

    pub(crate) fn link(&self, now: Duration) -> Link {
        match (self.over, self.heard) {
            (Some((ended, _)), _) => Link::Ended(ended),
            (None, None) => Link::Connecting,
            (None, Some(heard)) if now >= heard + SILENT_AFTER => Link::Silent(heard),
            _ => Link::Open,
        }
    }

    /// Since when the server was not heard from; the start, if it never was.
    pub(crate) fn since(&self) -> Duration {
        self.since
    }

    #[cfg(test)]
    pub(crate) fn kept_count(&self) -> usize {
        self.kept.len()
    }

    /// The last output was given.
    pub(crate) fn finished(&self) -> bool {
        self.finished
    }

    /// Ends a close nobody answers, also when there is no socket to send by.
    pub(crate) fn give_up(&mut self, now: Duration) {
        if self.over.is_none()
            && self
                .closing
                .is_some_and(|asked| now >= asked + CLOSE_WITHIN)
        {
            self.end(Ended::Unconfirmed, now);
        }
    }

    /// The session has ended and nobody needs an answer any more.
    pub(crate) fn done(&self, now: Duration) -> bool {
        self.over
            .is_some_and(|(_, until)| now >= until && self.confirm_at.is_none())
    }
}

fn clock(now: Duration) -> u16 {
    now.as_millis() as u16
}
