//! The key of a session, and datagrams sealed and opened with it.
//!
//! AES-128 in OCB mode (RFC 7253). The nonce is four zero bytes and the
//! eight clear bytes a datagram begins with: a number that grows by one
//! with every datagram, its top bit telling who sent it.

use std::fmt;

use aes::Aes128;
use data_encoding::BASE64_NOPAD;
use ocb3::aead::consts::U12;
use ocb3::aead::{Aead, KeyInit};
use ocb3::{Nonce, Ocb3};
use zeroize::Zeroizing;

/// The bit of the number that is set in what the server sends.
const FROM_SERVER: u64 = 1 << 63;
/// The bytes in the clear at the start of a datagram.
pub(crate) const CLEAR: usize = 8;
/// The bytes the cipher adds at the end.
pub(crate) const TAG: usize = 16;

/// The key `mosh-server` printed. It belongs to one session, so it cannot be
/// copied: two clients with one key would use the same nonces.
pub struct Key(Zeroizing<[u8; 16]>);

/// The text is not a key as `mosh-server` prints them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a mosh session key")]
pub struct BadKey;

impl Key {
    /// Reads the 22 characters that follow the port in the line
    /// `MOSH CONNECT <port> <key>`.
    pub fn parse(text: &str) -> Result<Self, BadKey> {
        let bytes = Zeroizing::new(BASE64_NOPAD.decode(text.as_bytes()).map_err(|_| BadKey)?);
        let mut key = Zeroizing::new([0; 16]);
        if bytes.len() != key.len() {
            return Err(BadKey);
        }
        key.copy_from_slice(&bytes);
        Ok(Self(key))
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(hidden)")
    }
}

/// Which side seals. A client only ever opens what the server sealed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Client,
    #[cfg_attr(not(test), allow(dead_code))]
    Server,
}

impl Side {
    fn bit(self) -> u64 {
        match self {
            Self::Client => 0,
            Self::Server => FROM_SERVER,
        }
    }
}

pub(crate) struct Sealer {
    cipher: Ocb3<Aes128, U12>,
    side: Side,
    next: u64,
}

impl Sealer {
    pub(crate) fn new(key: &Key, side: Side) -> Self {
        Self {
            cipher: Ocb3::new(&(*key.0).into()),
            side,
            next: 0,
        }
    }

    /// Seals one datagram under the next number. `None` when the numbers are
    /// used up, which a session does not live to see.
    pub(crate) fn seal(&mut self, plain: &[u8]) -> Option<Vec<u8>> {
        if self.next >= FROM_SERVER {
            return None;
        }
        let clear = (self.next | self.side.bit()).to_be_bytes();
        self.next += 1;
        let sealed = self.cipher.encrypt(&nonce(clear), plain).ok()?;
        let mut datagram = Vec::with_capacity(CLEAR + sealed.len());
        datagram.extend_from_slice(&clear);
        datagram.extend_from_slice(&sealed);
        Some(datagram)
    }

    /// Opens a datagram of the other side: its number and its content.
    pub(crate) fn open(&self, datagram: &[u8]) -> Option<(u64, Zeroizing<Vec<u8>>)> {
        let (clear, sealed) = datagram.split_first_chunk::<CLEAR>()?;
        let number = u64::from_be_bytes(*clear);
        if sealed.len() < TAG || number & FROM_SERVER == self.side.bit() {
            return None;
        }
        let plain = self.cipher.decrypt(&nonce(*clear), sealed).ok()?;
        Some((number & !FROM_SERVER, Zeroizing::new(plain)))
    }
}

fn nonce(clear: [u8; CLEAR]) -> Nonce<U12> {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&clear);
    nonce.into()
}

/// Which numbers were seen. A number is taken once; one too old to tell is
/// refused.
#[derive(Default)]
pub(crate) struct Seen {
    newest: Option<u64>,
    /// Bit `n` of the whole: `newest - n` was seen.
    bits: [u64; 16],
}

impl Seen {
    const SPAN: u64 = 16 * 64;

    /// Takes a number. `false`: seen before, or too old.
    pub(crate) fn take(&mut self, number: u64) -> bool {
        let Some(newest) = self.newest else {
            self.newest = Some(number);
            self.bits[0] = 1;
            return true;
        };
        if number > newest {
            self.shift(number - newest);
            self.newest = Some(number);
            self.bits[0] |= 1;
            return true;
        }
        let back = newest - number;
        if back >= Self::SPAN {
            return false;
        }
        let (word, bit) = ((back / 64) as usize, 1 << (back % 64));
        let fresh = self.bits[word] & bit == 0;
        self.bits[word] |= bit;
        fresh
    }

    fn shift(&mut self, by: u64) {
        if by >= Self::SPAN {
            self.bits = [0; 16];
            return;
        }
        let (words, bits) = ((by / 64) as usize, by % 64);
        for i in (0..self.bits.len()).rev() {
            let at = |j: usize| self.bits.get(j).copied().unwrap_or(0);
            let low = i.checked_sub(words).map_or(0, at);
            let under = i.checked_sub(words + 1).map_or(0, at);
            self.bits[i] = if bits == 0 {
                low
            } else {
                low << bits | under >> (64 - bits)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data_encoding::HEXUPPER;
    use ocb3::aead::Payload;
    use proptest::prelude::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODw";

    /// RFC 7253, appendix A: key 000102…0F, nonce, associated data, text, result.
    #[test]
    fn the_cipher_gives_the_results_of_rfc_7253() {
        let rows = include_str!("../tests/data/rfc7253.txt");
        let key: [u8; 16] = std::array::from_fn(|i| i as u8);
        let cipher: Ocb3<Aes128, U12> = Ocb3::new(&key.into());
        let mut count = 0;
        for row in rows.lines().filter(|l| !l.starts_with('#')) {
            let parts: Vec<Vec<u8>> = row
                .split(',')
                .map(|s| HEXUPPER.decode(s.as_bytes()).unwrap())
                .collect();
            let [nonce, aad, text, want] = &parts[..] else {
                panic!("{row}")
            };
            let nonce: [u8; 12] = nonce[..].try_into().unwrap();
            let got = cipher
                .encrypt(&nonce.into(), Payload { msg: text, aad })
                .unwrap();
            assert_eq!(&got, want, "{row}");
            let back = cipher
                .decrypt(&nonce.into(), Payload { msg: &got, aad })
                .unwrap();
            assert_eq!(&back, text);
            count += 1;
        }
        assert_eq!(count, 16);
    }

    #[test]
    fn a_key_is_read_strictly_and_never_shown() {
        let key = Key::parse(KEY).unwrap();
        assert_eq!(format!("{key:?}"), "Key(hidden)");
        for bad in [
            "",
            "AAECAwQFBgcICQoLDA0OD",
            "AAECAwQFBgcICQoLDA0ODw==",
            "AAEC wQFBgcICQoLDA0ODw",
        ] {
            assert_eq!(Key::parse(bad).unwrap_err(), BadKey, "{bad}");
        }
    }

    #[test]
    fn a_datagram_opens_only_whole_and_only_from_the_other_side() {
        let key = Key::parse(KEY).unwrap();
        let (mut server, client) = (
            Sealer::new(&key, Side::Server),
            Sealer::new(&key, Side::Client),
        );
        let first = server.seal(b"one").unwrap();
        let second = server.seal(b"two").unwrap();
        assert_eq!(client.open(&second).unwrap().0, 1);
        assert_eq!(&**client.open(&first).unwrap().1, b"one");
        assert!(server.open(&first).is_none(), "its own");
        for i in 0..first.len() {
            let mut bad = first.clone();
            bad[i] ^= 1;
            assert!(client.open(&bad).is_none(), "byte {i} changed");
            assert!(client.open(&first[..i]).is_none(), "cut at {i}");
        }
    }

    #[test]
    fn a_long_session_keeps_opening() {
        let key = Key::parse(KEY).unwrap();
        let (mut server, client) = (
            Sealer::new(&key, Side::Server),
            Sealer::new(&key, Side::Client),
        );
        let mut seen = Seen::default();
        for n in 0..20_000u64 {
            let sealed = server.seal(&n.to_be_bytes()).unwrap();
            let (number, plain) = client.open(&sealed).unwrap_or_else(|| panic!("number {n}"));
            assert_eq!((number, &plain[..]), (n, &n.to_be_bytes()[..]));
            assert!(seen.take(number), "number {n}");
        }
    }

    proptest! {
        #[test]
        fn a_number_is_taken_once(numbers in prop::collection::vec(0u64..3000, 1..400)) {
            let (mut seen, mut all, mut newest) = (Seen::default(), std::collections::HashSet::new(), 0);
            for n in numbers {
                let want = (all.is_empty() || n > newest || newest - n < Seen::SPAN) && !all.contains(&n);
                prop_assert_eq!(seen.take(n), want);
                all.insert(n);
                newest = newest.max(n);
            }
        }
    }
}
