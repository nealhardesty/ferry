//! What is inside a datagram: a part of a message, and the message.
//!
//! Every number and field here was found by experiment; see
//! `docs/handoff/ssh-mosh.md`. Reading never fails loudly: what makes no
//! sense is `None` and is dropped.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use zeroize::Zeroizing;

use crate::screen::Size;
use crate::seal::{CLEAR, TAG};

/// The longest datagram, as the server's are: it passes wherever IPv6 does.
pub(crate) const MAX_DATAGRAM: usize = 1252;
/// Time, reply, number of the message, number of the part.
const HEAD: usize = 14;
const MAX_PART: usize = MAX_DATAGRAM - CLEAR - TAG - HEAD;
const LAST: u16 = 1 << 15;
/// The state that means the end of the session.
pub(crate) const END: u64 = u64::MAX;
/// The only version there is.
const VERSION: u64 = 2;
/// The most that is kept of messages whose parts have not all come.
const MAX_HELD: usize = 4 << 20;
/// The most messages of which parts are kept.
const MAX_OPEN: usize = 4;
/// The longest message, unpacked. A screen of 500 by 500 in which every cell
/// has colors of its own needs about this much.
const MAX_MESSAGE: u64 = 12 << 20;

/// One datagram's content.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Part<'a> {
    /// The sender's clock in milliseconds, cut to 16 bits.
    pub(crate) time: u16,
    /// Our clock as the sender last had it, plus how long it kept it.
    pub(crate) reply: Option<u16>,
    message: u64,
    number: u16,
    last: bool,
    body: &'a [u8],
}

impl<'a> Part<'a> {
    pub(crate) fn read(plain: &'a [u8]) -> Option<Self> {
        let (head, body) = plain.split_first_chunk::<HEAD>()?;
        let [t0, t1, r0, r1, m0, m1, m2, m3, m4, m5, m6, m7, n0, n1] = *head;
        let number = u16::from_be_bytes([n0, n1]);
        Some(Self {
            time: u16::from_be_bytes([t0, t1]),
            reply: Some(u16::from_be_bytes([r0, r1])).filter(|r| *r != u16::MAX),
            message: u64::from_be_bytes([m0, m1, m2, m3, m4, m5, m6, m7]),
            number: number & !LAST,
            last: number & LAST != 0,
            body,
        })
    }
}

/// Packs a message and cuts it into the contents of datagrams. `stamp` gives
/// the time and the reply for each.
pub(crate) fn cut(
    message: &[u8],
    number: u64,
    mut stamp: impl FnMut() -> (u16, Option<u16>),
) -> Vec<Zeroizing<Vec<u8>>> {
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    // Writing into memory does not fail.
    let _ = packer.write_all(message);
    let packed = Zeroizing::new(packer.finish().unwrap_or_default());
    let count = packed.chunks(MAX_PART).len();
    (0u16..LAST)
        .zip(packed.chunks(MAX_PART))
        .map(|(i, body)| {
            let (time, reply) = stamp();
            let last = if usize::from(i) + 1 == count { LAST } else { 0 };
            let mut plain = Zeroizing::new(Vec::with_capacity(HEAD + body.len()));
            plain.extend_from_slice(&time.to_be_bytes());
            plain.extend_from_slice(&reply.unwrap_or(u16::MAX).to_be_bytes());
            plain.extend_from_slice(&number.to_be_bytes());
            plain.extend_from_slice(&(i | last).to_be_bytes());
            plain.extend_from_slice(body);
            plain
        })
        .collect()
}

#[derive(Default)]
struct Open {
    parts: BTreeMap<u16, Zeroizing<Vec<u8>>>,
    count: Option<usize>,
}

/// Puts messages together from their parts, in whatever order they come.
#[derive(Default)]
pub(crate) struct Assembler {
    open: BTreeMap<u64, Open>,
    held: usize,
}

impl Assembler {
    /// Takes a part; gives the unpacked message when it was the last missing.
    pub(crate) fn take(&mut self, part: &Part<'_>) -> Option<Zeroizing<Vec<u8>>> {
        let open = self.open.entry(part.message).or_default();
        if part.last {
            open.count = Some(usize::from(part.number) + 1);
        }
        if let Entry::Vacant(free) = open.parts.entry(part.number) {
            self.held += part.body.len();
            free.insert(Zeroizing::new(part.body.to_vec()));
        }
        if open.count == Some(open.parts.len()) {
            let whole = self.drop_message(part.message)?;
            let mut packed = Zeroizing::new(Vec::new());
            whole
                .parts
                .values()
                .for_each(|p| packed.extend_from_slice(p));
            return unpack(&packed);
        }
        // The oldest gives way: the server repeats what is not confirmed.
        while self.open.len() > MAX_OPEN || self.held > MAX_HELD {
            let oldest = *self.open.first_key_value()?.0;
            self.drop_message(oldest);
        }
        None
    }

    fn drop_message(&mut self, number: u64) -> Option<Open> {
        let open = self.open.remove(&number)?;
        self.held -= open.parts.values().map(|p| p.len()).sum::<usize>();
        Some(open)
    }
}

fn unpack(packed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let mut out = Zeroizing::new(Vec::new());
    ZlibDecoder::new(packed)
        .take(MAX_MESSAGE + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() as u64 <= MAX_MESSAGE).then_some(out)
}

/// A message: a change from one state of the sender to another, and word of
/// what the sender has of the other side.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Message<'a> {
    /// The state the change starts from.
    pub(crate) from: u64,
    /// The state it leads to.
    pub(crate) to: u64,
    /// The newest state the sender has of the other side.
    pub(crate) have: u64,
    /// The sender will start from no state older than this one.
    pub(crate) oldest: u64,
    pub(crate) change: &'a [u8],
}

impl<'a> Message<'a> {
    /// `filler` is random bytes of random length, so that the length of a
    /// datagram says less about what was typed.
    pub(crate) fn write(&self, filler: &[u8]) -> Zeroizing<Vec<u8>> {
        let mut out = Zeroizing::new(Vec::with_capacity(self.change.len() + filler.len() + 64));
        let numbers = [VERSION, self.from, self.to, self.have, self.oldest];
        for (field, number) in (1u8..).zip(numbers) {
            put_number(&mut out, field, number);
        }
        put_bytes(&mut out, 6, self.change);
        put_bytes(&mut out, 7, filler);
        out
    }

    pub(crate) fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut numbers = [0; 5];
        let mut change: &[u8] = &[];
        for field in Fields(bytes) {
            match field? {
                (n @ 1..=5, Value::Number(v)) => numbers[n as usize - 1] = v,
                (6, Value::Bytes(b)) => change = b,
                _ => {}
            }
        }
        let [version, from, to, have, oldest] = numbers;
        (version == VERSION).then_some(Self {
            from,
            to,
            have,
            oldest,
            change,
        })
    }
}

/// One step of a change the server sends.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step<'a> {
    Size(Size),
    /// The client's state with this number was given to the program at least
    /// 50 ms before, and the screen shows what came of it.
    Echo(u64),
    Bytes(&'a [u8]),
}

/// Reads a change from the server. `None` if any of it is broken.
pub(crate) fn steps(change: &[u8]) -> Option<Vec<Step<'_>>> {
    let mut steps = Vec::new();
    for field in Fields(change) {
        let (1, Value::Bytes(step)) = field? else {
            continue;
        };
        for field in Fields(step) {
            let (kind, Value::Bytes(inner)) = field? else {
                continue;
            };
            let inner: Option<Vec<_>> = Fields(inner).collect();
            let inner = inner?;
            let number = |n| {
                inner.iter().rev().find_map(|f| match f {
                    (field, Value::Number(v)) if *field == n => Some(*v),
                    _ => None,
                })
            };
            match kind {
                2 => steps.extend(inner.iter().filter_map(|f| match f {
                    (4, Value::Bytes(b)) => Some(Step::Bytes(b)),
                    _ => None,
                })),
                3 => {
                    let side = |n| number(n).and_then(|v| u16::try_from(v).ok());
                    steps.push(Step::Size(Size {
                        columns: side(5)?,
                        rows: side(6)?,
                    }));
                }
                7 => steps.push(Step::Echo(number(8)?)),
                _ => {}
            }
        }
    }
    Some(steps)
}

/// Adds typed bytes to a change for the server.
pub(crate) fn put_typed(change: &mut Vec<u8>, typed: &[u8]) {
    let mut inner = Zeroizing::new(Vec::new());
    put_bytes(&mut inner, 4, typed);
    put_step(change, 2, &inner);
}

/// Adds a new size to a change, for either side.
pub(crate) fn put_size(change: &mut Vec<u8>, size: Size) {
    let mut inner = Vec::new();
    put_number(&mut inner, 5, size.columns.into());
    put_number(&mut inner, 6, size.rows.into());
    put_step(change, 3, &inner);
}

pub(crate) fn put_step(change: &mut Vec<u8>, kind: u8, inner: &[u8]) {
    let mut step = Zeroizing::new(Vec::new());
    put_bytes(&mut step, kind, inner);
    put_bytes(change, 1, &step);
}

// The public encoding of protocol buffers: a field is a key, its number times
// eight plus its kind, and a value; kind 0 is a number in groups of seven
// bits, lowest first, kind 2 a length and bytes.

fn put_varint(out: &mut Vec<u8>, mut number: u64) {
    while number >= 0x80 {
        out.push(number as u8 | 0x80);
        number >>= 7;
    }
    out.push(number as u8);
}

pub(crate) fn put_number(out: &mut Vec<u8>, field: u8, number: u64) {
    out.push(field << 3);
    put_varint(out, number);
}

pub(crate) fn put_bytes(out: &mut Vec<u8>, field: u8, bytes: &[u8]) {
    out.push(field << 3 | 2);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    /// Four or eight bytes, which nothing here uses.
    Other,
}

/// The fields of a message; `None` once where they stop making sense.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut number = 0u64;
        for shift in (0..64).step_by(7) {
            let (byte, rest) = self.0.split_first()?;
            self.0 = rest;
            number |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }

    fn bytes(&mut self, count: u64) -> Option<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(usize::try_from(count).ok()?)?;
        self.0 = rest;
        Some(bytes)
    }

    fn field(&mut self) -> Option<(u64, Value<'a>)> {
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Value::Number(self.varint()?),
            1 => self.bytes(8).map(|_| Value::Other)?,
            2 => {
                let count = self.varint()?;
                Value::Bytes(self.bytes(count)?)
            }
            5 => self.bytes(4).map(|_| Value::Other)?,
            _ => return None,
        };
        Some((key >> 3, value))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = Option<(u64, Value<'a>)>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let field = self.field();
        if field.is_none() {
            self.0 = &[];
        }
        Some(field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data_encoding::HEXLOWER;
    use proptest::prelude::*;

    fn part(hex: &str) -> Vec<u8> {
        HEXLOWER.decode(hex.as_bytes()).unwrap()
    }

    /// Opened datagrams of a session of our own, 2027-01-01.
    #[test]
    fn recorded_messages_are_read() {
        // mosh-client: the size of its window.
        let plain = part(
            "801fffff00000000000000018000789ce360126090605460d06030e2e0629362d1083090b012d03d22b2447ce179d6f9225cdf56dd5e670300689c0945",
        );
        let head = Part::read(&plain).unwrap();
        assert_eq!(
            (head.time, head.reply, head.message, head.last),
            (0x801f, None, 1, true)
        );
        let whole = Assembler::default().take(&head).unwrap();
        let message = Message::read(&whole).unwrap();
        assert_eq!(
            (message.from, message.to, message.have, message.oldest),
            (0, 1, 0, 0)
        );
        assert_eq!(
            steps(message.change).unwrap(),
            [Step::Size(Size {
                columns: 80,
                rows: 24
            })]
        );
        let mut ours = Vec::new();
        put_size(
            &mut ours,
            Size {
                columns: 80,
                rows: 24,
            },
        );
        assert_eq!(
            ours, message.change,
            "what we write is what mosh-client writes"
        );
        // mosh-server: an echo and the first prompt.
        let plain = part(
            "811affff00000000000000028000789ce360126090605260d4603092e662b1627260e412161254e2978eb63732cde15251003332acf8b3793898ac5ecc968a5d7b774343a93100cdab0b81",
        );
        let whole = Assembler::default()
            .take(&Part::read(&plain).unwrap())
            .unwrap();
        let message = Message::read(&whole).unwrap();
        let want = [Step::Echo(1), Step::Bytes(b"\x1b[?25l\n$ \x1b[?25h")];
        assert_eq!(steps(message.change).unwrap(), want);
    }

    #[test]
    fn another_version_is_not_read() {
        let mut bytes = Message {
            from: 1,
            to: 2,
            have: 3,
            oldest: 1,
            change: b"",
        }
        .write(b"");
        assert!(Message::read(&bytes).is_some());
        bytes[1] = 3;
        assert!(Message::read(&bytes).is_none());
    }

    #[test]
    fn what_unpacks_without_end_is_dropped() {
        let bomb = vec![0; MAX_MESSAGE as usize + 1];
        let parts = cut(&bomb, 1, || (0, None));
        let mut assembler = Assembler::default();
        for plain in &parts {
            assert!(assembler.take(&Part::read(plain).unwrap()).is_none());
        }
        assert_eq!(assembler.held, 0);
    }

    #[test]
    fn parts_that_never_complete_do_not_pile_up() {
        let mut assembler = Assembler::default();
        for message in 0..5000u64 {
            for number in 0..3 {
                let body = &[7; MAX_PART];
                let part = Part {
                    time: 0,
                    reply: None,
                    message,
                    number,
                    last: false,
                    body,
                };
                assert!(assembler.take(&part).is_none());
            }
            assert!(assembler.open.len() <= MAX_OPEN && assembler.held <= MAX_HELD);
        }
    }

    proptest! {
        #[test]
        fn a_message_survives_being_cut_and_shuffled(
            change in prop::collection::vec(any::<u8>(), 0..6000), filler in prop::collection::vec(any::<u8>(), 0..16),
            numbers in any::<[u64; 4]>(), seed in any::<u64>(),
        ) {
            let [from, to, have, oldest] = numbers;
            let message = Message { from, to, have, oldest, change: &change };
            let mut parts = cut(&message.write(&filler), 9, || (1, Some(2)));
            prop_assert!(parts.iter().all(|p| p.len() + CLEAR + TAG <= MAX_DATAGRAM));
            let n = parts.len();
            for i in 0..n {
                parts.swap(i, (seed >> (i % 60)) as usize % n);
            }
            parts.insert(0, parts[n - 1].clone());
            let mut assembler = Assembler::default();
            let got: Vec<_> = parts.iter().filter_map(|p| assembler.take(&Part::read(p).unwrap())).collect();
            prop_assert!(!got.is_empty());
            prop_assert_eq!(Message::read(&got[0]).unwrap(), message);
        }

        #[test]
        fn no_bytes_make_reading_panic(bytes in prop::collection::vec(any::<u8>(), 0..200), at in any::<prop::sample::Index>()) {
            let _ = steps(&bytes);
            let _ = Message::read(&bytes);
            if let Some(part) = Part::read(&bytes) {
                let _ = Assembler::default().take(&part);
            }
            // A true message with one byte changed.
            let mut change = Vec::new();
            put_size(&mut change, Size { columns: 80, rows: 24 });
            put_typed(&mut change, &bytes);
            let mut message = Message { from: 1, to: 2, have: 3, oldest: 1, change: &change }.write(b"abc");
            let i = at.index(message.len());
            message[i] = message[i].wrapping_add(1 + bytes.first().copied().unwrap_or(0) % 255);
            if let Some(message) = Message::read(&message) {
                let _ = steps(message.change);
            }
        }
    }
}
