//! The session against a server of our own making, over every kind of bad
//! line, in simulated time. The server here behaves as the real one was seen
//! to: it starts a change from any screen it did not give up, takes typed
//! text by count, and repeats what is not confirmed.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use proptest::prelude::*;

use crate::paint::paint;
use crate::predict::Predict;
use crate::screen::{Screen, Size};
use crate::screen_tests::text;
use crate::seal::{Key, Sealer, Side};
use crate::session::{Ended, Link, Session};
use crate::wire::{
    Assembler, END, Message, Part, Step, cut, put_number, put_size, put_step, put_typed, steps,
};

const KEY: &str = "AAECAwQFBgcICQoLDA0ODw";
const SIZE: Size = Size {
    columns: 30,
    rows: 6,
};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Numbers from a seed, for what the line does.
struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) % sides
    }
}

struct Server {
    sealer: Sealer,
    assembler: Assembler,
    messages: u64,
    /// Every screen not given up, by number.
    screens: BTreeMap<u64, (Screen, u64)>,
    now: Screen,
    /// The newest screen the client confirmed.
    known: u64,
    /// Everything typed, sizes as a mark, and the newest state of the client's.
    typed: Vec<u8>,
    states: BTreeMap<u64, usize>,
    echo: bool,
    pending_echo: VecDeque<(Duration, u64)>,
    echoed: u64,
    last: Option<Duration>,
    their_time: Option<(u16, Duration)>,
    confirm: bool,
    ended: bool,
}

const SIZE_MARK: u8 = 0xFF;

impl Server {
    fn new() -> Self {
        let blank = Screen::new(Size {
            columns: 80,
            rows: 24,
        });
        Self {
            sealer: Sealer::new(&Key::parse(KEY).unwrap(), Side::Server),
            assembler: Assembler::default(),
            messages: 0,
            screens: BTreeMap::from([(0, (blank.clone(), 0))]),
            now: blank,
            known: 0,
            typed: Vec::new(),
            states: BTreeMap::from([(0, 0)]),
            echo: true,
            pending_echo: VecDeque::new(),
            echoed: 0,
            last: None,
            their_time: None,
            confirm: false,
            ended: false,
        }
    }

    fn program_writes(&mut self, bytes: &[u8]) {
        self.now.write(bytes);
    }

    fn receive(&mut self, datagram: &[u8], now: Duration) {
        let (_, plain) = self.sealer.open(datagram).expect("sealed by the client");
        let part = Part::read(&plain).unwrap();
        self.their_time = Some((part.time, now));
        let Some(whole) = self.assembler.take(&part) else {
            return;
        };
        let message = Message::read(&whole).unwrap();
        if self.screens.contains_key(&message.have) {
            self.known = self.known.max(message.have);
            let known = self.known;
            self.screens.retain(|n, _| *n >= known);
        }
        self.confirm |= message.from != message.to;
        let newest = *self.states.last_key_value().unwrap().0;
        if message.to <= newest {
            return;
        }
        let Some(&start) = self.states.get(&message.from) else {
            return;
        };
        let mut all = self.typed[..start].to_vec();
        let mut sizes = Vec::new();
        for step in steps(message.change).unwrap() {
            match step {
                Step::Bytes(bytes) => all.extend_from_slice(bytes),
                Step::Size(size) => {
                    sizes.push((all.len(), size));
                    all.push(SIZE_MARK);
                }
                Step::Echo(_) => panic!("only a server sends this"),
            }
        }
        // By count, as the real one does; what it had before must be the same.
        assert_eq!(
            all[..self.typed.len()],
            self.typed[..],
            "the client changed its history"
        );
        for (i, byte) in all.iter().enumerate().skip(self.typed.len()) {
            match *byte {
                SIZE_MARK => {
                    let size = sizes.iter().find(|s| s.0 == i).unwrap().1;
                    self.now.resize(size);
                }
                b'\r' => self.now.write(b"\r\n"),
                0x7F => self.now.write(b"\x08 \x08"),
                byte if self.echo => self.now.write(&[byte]),
                _ => {}
            }
        }
        self.typed = all;
        self.states.insert(message.to, self.typed.len());
        self.states.retain(|n, _| *n >= message.oldest);
        self.pending_echo.push_back((now + ms(50), message.to));
        self.ended |= message.to == END;
    }

    fn poll(&mut self, now: Duration, dice: &mut Dice) -> Vec<Vec<u8>> {
        while self.pending_echo.front().is_some_and(|e| e.0 <= now) {
            self.echoed = self.pending_echo.pop_front().unwrap().1;
        }
        if self.their_time.is_none() {
            return Vec::new();
        }
        let (newest, (screen, echo)) = self.screens.last_key_value().unwrap();
        let differs = !paint(Some(screen), &self.now).is_empty()
            || screen.clip != self.now.clip
            || *echo != self.echoed;
        let (mut newest, since) = (*newest, self.last.map_or(Duration::MAX, |t| now - t));
        if (differs || since > ms(3000)) && since >= ms(20) && newest != END {
            newest += 1;
            self.screens.insert(newest, (self.now.clone(), self.echoed));
        } else if !(self.confirm || newest != self.known && since >= ms(60)) {
            return Vec::new();
        }
        self.confirm = false;
        self.last = Some(now);
        // From any screen that was not given up, and often from the one that is sure.
        let starts: Vec<u64> = self
            .screens
            .keys()
            .copied()
            .filter(|n| *n < newest)
            .collect();
        let from = if starts.is_empty() {
            newest
        } else if dice.below(2) == 0 {
            starts[0]
        } else {
            starts[dice.below(starts.len() as u64) as usize]
        };
        let change = if from == newest {
            Vec::new()
        } else {
            self.change(from, newest)
        };
        let have = *self.states.last_key_value().unwrap().0;
        let message = Message {
            from,
            to: newest,
            have,
            oldest: self.known,
            change: &change,
        }
        .write(b"x");
        self.messages += 1;
        let held = |(time, at): (u16, Duration)| time.wrapping_add((now - at).as_millis() as u16);
        let mut reply = self.their_time.map(held);
        let parts = cut(&message, self.messages, || {
            (now.as_millis() as u16, reply.take())
        });
        parts.iter().map(|p| self.sealer.seal(p).unwrap()).collect()
    }

    fn change(&self, from: u64, to: u64) -> Vec<u8> {
        let ((old, old_echo), (new, new_echo)) = (&self.screens[&from], &self.screens[&to]);
        let mut change = Vec::new();
        if old.size != new.size {
            put_size(&mut change, new.size);
        }
        if old_echo != new_echo {
            let mut inner = Vec::new();
            put_number(&mut inner, 8, *new_echo);
            put_step(&mut change, 7, &inner);
        }
        // Our painter speaks a language the client's model reads, but leaves
        // the color in force at plain, which the next change may count on.
        let mut bytes = paint(Some(old), new);
        if old.clip != new.clip {
            bytes.extend_from_slice(
                format!("\x1b]52;c;{}\x07", new.clip.as_deref().unwrap()).as_bytes(),
            );
        }
        put_typed(&mut change, &bytes);
        change
    }
}

#[derive(Debug, Clone, Copy)]
struct Line {
    seed: u64,
    /// Of a hundred.
    lost: u64,
    doubled: u64,
    delay: u64,
    jitter: u64,
}

struct World {
    client: Session,
    server: Server,
    dice: Dice,
    line: Line,
    now: Duration,
    /// Datagrams under way, by time of arrival.
    under_way: Vec<(Duration, bool, Vec<u8>)>,
    terminal: vt100::Parser,
    terminal_size: Size,
    cut: bool,
    sent: usize,
    clips: Vec<String>,
}

impl World {
    fn new(line: Line, predict: Predict) -> Self {
        Self {
            client: Session::new(&Key::parse(KEY).unwrap(), SIZE, predict),
            server: Server::new(),
            dice: Dice(line.seed | 1),
            line,
            now: Duration::ZERO,
            under_way: Vec::new(),
            terminal: terminal(SIZE),
            terminal_size: SIZE,
            cut: false,
            sent: 0,
            clips: Vec::new(),
        }
    }

    fn post(&mut self, to_server: bool, datagram: Vec<u8>) {
        self.sent += usize::from(to_server);
        for _ in 0..1 + u64::from(self.dice.below(100) < self.line.doubled) {
            if !self.cut && self.dice.below(100) >= self.line.lost {
                let wait = self.line.delay + self.dice.below(self.line.jitter + 1);
                self.under_way
                    .push((self.now + ms(wait), to_server, datagram.clone()));
            }
        }
    }

    fn run(&mut self, time: u64) {
        let end = self.now + ms(time);
        while self.now < end {
            self.now += ms(5);
            let (due, rest) = self.under_way.drain(..).partition(|d| d.0 <= self.now);
            self.under_way = rest;
            let due: Vec<(Duration, bool, Vec<u8>)> = due;
            for (_, to_server, datagram) in due {
                if to_server {
                    self.server.receive(&datagram, self.now);
                } else {
                    self.client.receive(&datagram, self.now);
                }
            }
            for datagram in self.server.poll(self.now, &mut self.dice) {
                self.post(false, datagram);
            }
            for datagram in self.client.poll(self.now) {
                self.post(true, datagram);
            }
            if let Some(text) = self.client.clipboard() {
                self.clips.push(text);
            }
            // The app does not always read at once.
            if self.dice.below(3) == 0 {
                self.show();
            }
        }
        self.show();
    }

    fn show(&mut self) {
        if let Some(bytes) = self.client.output(self.now) {
            self.terminal.process(&bytes);
        }
    }

    fn type_text(&mut self, text: &[u8]) {
        self.client.send(text, self.now).unwrap();
    }

    fn resize(&mut self, size: Size) {
        self.client.resize(size, self.now);
        self.terminal = terminal(size);
        self.terminal_size = size;
        self.client.redraw();
    }

    fn shown(&self) -> Vec<String> {
        let rows = self.terminal.screen().rows(0, self.terminal_size.columns);
        rows.map(|r| r.trim_end().to_owned()).collect()
    }

    /// Everything arrived: what is shown is what the server has.
    fn agree(&mut self) -> Result<(), TestCaseError> {
        prop_assert_eq!(self.shown(), text(&self.server.now));
        let cursor = (self.server.now.row, self.server.now.column);
        prop_assert_eq!(self.terminal.screen().cursor_position(), cursor);
        Ok(())
    }
}

fn terminal(size: Size) -> vt100::Parser {
    vt100::Parser::new(
        size.rows.try_into().unwrap(),
        size.columns.try_into().unwrap(),
        0,
    )
}

const GOOD: Line = Line {
    seed: 1,
    lost: 0,
    doubled: 0,
    delay: 20,
    jitter: 0,
};

#[derive(Debug, Clone)]
enum Act {
    Type(String),
    Write(String),
    Size(Size),
    Wait(u64),
    Cut(bool),
}

fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        5 => "[a-z ]{1,8}|\r|\u{7f}".prop_map(Act::Type),
        3 => prop::collection::vec("[a-z]{1,40}|\r\n|\x1b\\[[1-6];[1-9]H|\x1b\\[3[0-7]m|\x1b\\[K|日本", 1..8).prop_map(|p| Act::Write(p.concat())),
        1 => (5u16..40, 2u16..12).prop_map(|(columns, rows)| Act::Size(Size { columns, rows })),
        5 => (5u64..400).prop_map(Act::Wait),
        1 => any::<bool>().prop_map(Act::Cut),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Whatever the line does, in the end the app shows the server's screen
    /// and the program got what was typed, each key once and in order.
    #[test]
    fn a_bad_line_changes_nothing_in_the_end(
        acts in prop::collection::vec(act(), 1..30), seed in any::<u64>(),
        lost in 0u64..50, doubled in 0u64..40, delay in 1u64..300, jitter in 0u64..200,
        always in any::<bool>(),
    ) {
        let predict = if always { Predict::Always } else { Predict::Slow };
        let mut world = World::new(Line { seed, lost, doubled, delay, jitter }, predict);
        let mut typed = vec![SIZE_MARK];
        for act in acts {
            match act {
                Act::Type(text) => { world.type_text(text.as_bytes()); typed.extend_from_slice(text.as_bytes()); }
                Act::Write(text) => world.server.program_writes(text.as_bytes()),
                Act::Size(size) => { world.resize(size); typed.push(SIZE_MARK); }
                Act::Wait(time) => world.run(time),
                Act::Cut(cut) => world.cut = cut,
            }
        }
        world.cut = false;
        world.run(60_000);
        // Sizes that were never sent are left out, so only the keys count.
        let keys = |t: &[u8]| t.iter().copied().filter(|b| *b != SIZE_MARK).collect::<Vec<_>>();
        prop_assert_eq!(keys(&world.server.typed), keys(&typed));
        world.agree()?;
        prop_assert_eq!(world.client.link(world.now), Link::Open);
    }

    #[test]
    fn no_datagram_makes_a_session_panic(
        bodies in prop::collection::vec((prop::collection::vec(any::<u8>(), 0..80), any::<[u8; 5]>(), any::<bool>()), 1..40),
    ) {
        let key = Key::parse(KEY).unwrap();
        let mut server = Sealer::new(&key, Side::Server);
        let mut client = Session::new(&key, SIZE, Predict::Always);
        let mut now = Duration::ZERO;
        for (i, (body, n, whole)) in bodies.into_iter().enumerate() {
            now += ms(50);
            let _ = client.send(&body, now);
            client.poll(now);
            let plain = if whole {
                // A message that is sealed and built well and says anything at all.
                let number = |b: u8| if b == 255 { END } else { u64::from(b % 8) };
                let mut change = Vec::new();
                put_size(&mut change, Size { columns: u16::from(n[4]) * 257, rows: n[4].into() });
                put_typed(&mut change, &body);
                let message = Message { from: number(n[0]), to: number(n[1]), have: number(n[2]), oldest: number(n[3]), change: &change };
                cut(&message.write(b""), i as u64, || (1, Some(2))).remove(0).to_vec()
            } else {
                body
            };
            client.receive(&server.seal(&plain).unwrap(), now);
            client.receive(&plain, now);
            let _ = client.output(now);
            let _ = client.wake(now);
        }
    }
}

#[test]
fn a_sleep_of_an_hour_ends_nothing() {
    let mut world = World::new(GOOD, Predict::Slow);
    world.type_text(b"before");
    world.run(2000);
    assert_eq!(world.client.link(world.now), Link::Open);
    // Nothing of the client runs, and the network is gone.
    world.under_way.clear();
    let asleep = world.now;
    world.now += Duration::from_secs(3600);
    world.server.program_writes(b"\r\nmeanwhile");
    assert!(matches!(world.client.link(world.now), Link::Silent(t) if asleep - t < ms(3100)));
    world.type_text(b" after");
    world.client.hurry(world.now);
    world.run(1000);
    assert_eq!(world.client.link(world.now), Link::Open);
    assert_eq!(world.shown()[..2], ["before", "meanwhile after"]);
}

#[test]
fn without_word_it_sends_rarely_and_says_so() {
    let mut world = World::new(GOOD, Predict::Slow);
    assert_eq!(world.client.link(world.now), Link::Connecting);
    world.run(2000);
    world.cut = true;
    world.type_text(b"x");
    let before = world.sent;
    world.run(60_000);
    assert!(matches!(world.client.link(world.now), Link::Silent(_)));
    let sent = world.sent - before;
    assert!((18..45).contains(&sent), "{sent} datagrams in a minute");
    world.cut = false;
    world.run(4000);
    assert_eq!(
        (world.shown()[0].as_str(), world.client.link(world.now)),
        ("x", Link::Open)
    );
}

#[test]
fn a_quiet_session_costs_little() {
    let mut world = World::new(GOOD, Predict::Slow);
    world.run(5000);
    let before = world.sent;
    world.run(60_000);
    assert!(world.sent - before <= 41, "{}", world.sent - before);
}

#[test]
fn a_replay_and_an_old_screen_are_refused() {
    let mut world = World::new(GOOD, Predict::Slow);
    world.run(500);
    world.server.program_writes(b"one");
    let mut kept = Vec::new();
    for _ in 0..40 {
        kept.extend(world.under_way.iter().filter(|d| !d.1).map(|d| d.2.clone()));
        world.run(5);
    }
    world.server.program_writes(b"\rtwo");
    world.run(500);
    let heard = world.client.since();
    world.now += ms(50);
    for datagram in kept {
        world.client.receive(&datagram, world.now);
    }
    assert_eq!(
        world.client.since(),
        heard,
        "a replay is no word from the computer"
    );
    world.show();
    assert_eq!(world.shown()[0], "two");
}

#[test]
fn the_end_from_here_and_from_there() {
    let mut world = World::new(GOOD, Predict::Slow);
    world.run(500);
    world.type_text(b"bye");
    world.client.close(world.now);
    world.run(500);
    assert_eq!(world.client.link(world.now), Link::Ended(Ended::Closed));
    assert!(
        world.server.typed.ends_with(b"bye"),
        "what was typed goes first"
    );
    assert!(world.client.done(world.now) && world.client.finished());
    assert!(
        !world.terminal.screen().application_cursor(),
        "the terminal is given back"
    );

    let mut world = World::new(GOOD, Predict::Slow);
    world.run(500);
    world.cut = true;
    world.client.close(world.now);
    world.run(5000);
    assert_eq!(
        world.client.link(world.now),
        Link::Ended(Ended::Unconfirmed)
    );

    let mut world = World::new(GOOD, Predict::Slow);
    world.run(500);
    world.server.program_writes(b"last words");
    world
        .server
        .screens
        .insert(END, (world.server.now.clone(), 0));
    world.run(300);
    assert_eq!(world.client.link(world.now), Link::Ended(Ended::ByServer));
    assert_eq!(world.server.known, END, "the server was told");
    assert_eq!(world.shown()[0], "last words");
    world.run(1000);
    assert!(world.client.done(world.now));
}

#[test]
fn a_flood_nobody_reads_keeps_little() {
    let mut world = World::new(Line { lost: 0, ..GOOD }, Predict::Slow);
    world.run(500);
    // The server hears nothing, so it gives up no screen, and the app does not read.
    for i in 0..3000u32 {
        world
            .server
            .program_writes(format!("\r\n{i} {}", "x".repeat(20)).as_bytes());
        world.now += ms(20);
        for datagram in world.server.poll(world.now, &mut world.dice) {
            world.client.receive(&datagram, world.now);
        }
        assert!(world.client.kept_count() <= 64);
    }
    world.server.program_writes(b"\r\nlast");
    world.run(4000);
    assert_eq!(world.shown().last().unwrap(), "last");
}

#[test]
fn too_much_typed_is_refused_and_a_big_paste_arrives() {
    let mut world = World::new(Line { lost: 20, ..GOOD }, Predict::Slow);
    world.server.echo = false;
    let paste: Vec<u8> = (0..200_000u32).map(|i| b'a' + (i * 7 % 26) as u8).collect();
    world.type_text(&paste);
    assert!(world.client.send(&paste, world.now).is_err());
    world.run(20_000);
    assert_eq!(world.server.typed.len(), paste.len() + 1);
    assert!(world.server.typed.ends_with(&paste));
}

#[test]
fn a_clipboard_wish_comes_once_and_apart() {
    let mut world = World::new(GOOD, Predict::Slow);
    world.run(500);
    world.server.program_writes(b"\x1b]52;c;aGVsbG8=\x07text");
    world.run(5000);
    assert_eq!(world.clips, ["hello"]);
    assert_eq!(world.shown()[0], "text");
}

#[test]
fn nothing_secret_is_printed() {
    let mut world = World::new(GOOD, Predict::Slow);
    world.type_text(b"hunter2");
    world.run(500);
    let all = format!("{:?}", world.client);
    assert!(!all.contains("hunter2") && !all.contains("104"), "{all}");
}

// ── Typed text shown early ──────────────────────────────────────────────

const SLOW: Line = Line {
    seed: 1,
    lost: 0,
    doubled: 0,
    delay: 300,
    jitter: 0,
};

/// Types with a pause after each key and gives what was shown at once.
fn type_and_look(world: &mut World, text: &str, row: usize) -> Vec<String> {
    let look = |c: char| {
        world.type_text(c.to_string().as_bytes());
        world.run(20);
        world.show();
        let seen = world.shown()[row].clone();
        world.run(130);
        seen
    };
    text.chars().map(look).collect()
}

#[test]
fn typing_is_shown_at_once_when_it_was_right_before() {
    let mut world = World::new(SLOW, Predict::Slow);
    world.server.program_writes(b"$ ");
    world.run(3000);
    let seen = type_and_look(&mut world, "echo hello there", 0);
    assert_eq!(seen[0], "$", "the first key proves nothing yet");
    assert_eq!(seen.last().unwrap(), "$ echo hello there");
    let underlined = world.terminal.screen().cell(0, 17).unwrap().underline();
    assert!(underlined, "not confirmed yet");
    let seen = type_and_look(&mut world, "\u{7f}\u{7f}", 0);
    assert_eq!(seen[1], "$ echo hello the");
    world.run(3000);
    assert!(!world.terminal.screen().cell(0, 5).unwrap().underline());
    world.agree().unwrap();
}

#[test]
fn a_password_is_never_shown() {
    for predict in [Predict::Slow, Predict::Always] {
        let mut world = World::new(SLOW, predict);
        world.server.program_writes(b"$ ");
        world.run(3000);
        type_and_look(&mut world, "sudo ls", 0);
        world.type_text(b"\r");
        world.run(310);
        // The program asks, and shows nothing of the answer.
        world.server.echo = false;
        world.server.program_writes(b"Password: ");
        for c in "hunter2".chars() {
            world.type_text(c.to_string().as_bytes());
            for _ in 0..15 {
                world.run(10);
                let shown = world.shown();
                assert!(
                    shown[1] == "Password:" || shown[1].is_empty(),
                    "{predict:?} {shown:?}"
                );
            }
        }
        world.run(3000);
        world.agree().unwrap();
    }
}

/// The program stops showing keys without one that would announce it.
#[test]
fn a_question_on_the_same_row_ends_the_trust() {
    let mut world = World::new(SLOW, Predict::Always);
    world.server.program_writes(b"Go on? ");
    world.run(3000);
    type_and_look(&mut world, "yes", 0);
    world.run(2000);
    world.server.echo = false;
    world.server.program_writes(b" Password: ");
    world.run(1000);
    for seen in type_and_look(&mut world, "hunter2", 0) {
        assert_eq!(seen, "Go on? yes Password:");
    }
}

#[test]
fn a_fast_line_shows_no_guesses() {
    let mut world = World::new(GOOD, Predict::Slow);
    world.server.program_writes(b"$ ");
    world.run(1000);
    type_and_look(&mut world, "abc", 0);
    world.type_text(b"d");
    world.show();
    assert_eq!(world.shown()[0], "$ abc");
}

#[test]
fn text_to_the_right_is_left_alone() {
    let mut world = World::new(SLOW, Predict::Always);
    world.server.program_writes(b"$ abcdef\x1b[1;4H");
    world.run(3000);
    for seen in type_and_look(&mut world, "xyz", 0) {
        // The server puts x over b; a guess might have moved the rest instead.
        assert!(seen.ends_with("def"), "{seen}");
    }
    world.run(3000);
    world.agree().unwrap();
}
