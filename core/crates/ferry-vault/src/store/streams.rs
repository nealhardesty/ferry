//! Encrypting and decrypting as bytes flow, a chunk at a time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferry_store::{ByteStream, Bytes, Error, Result};
use futures_util::{StreamExt as _, stream};

use super::errors::{from_format, locked, size_mismatch};
use crate::format::{Decryptor, Encryptor, VaultCryptor};

/// Set when the vault locks. Streams look at it before every piece, so a
/// read or a write in flight stops within one chunk of the vault locking
/// and lets go of its keys (SPEC §10.5).
pub(crate) type LockFlag = Arc<AtomicBool>;

fn check(lock: &LockFlag) -> Result<()> {
    if lock.load(Ordering::Acquire) {
        Err(locked())
    } else {
        Ok(())
    }
}

struct Reading {
    inner: ByteStream,
    cryptor: Option<Arc<VaultCryptor>>,
    lock: LockFlag,
    /// Bytes of the header collected so far, when the stream starts with
    /// one.
    header: Vec<u8>,
    header_len: usize,
    decryptor: Option<Decryptor>,
    first_chunk: u64,
    /// Cleartext bytes to drop from the front.
    skip: usize,
    /// Cleartext bytes still to hand out, when the read is ranged.
    remaining: Option<u64>,
    /// Encrypted bytes received, and how many the inner store promised.
    received: u64,
    expected: u64,
    finished: bool,
}

/// What to decrypt and how to cut the result.
pub(crate) struct ReadPlan {
    /// The cryptor for the file when its header was read separately; when
    /// `None` the stream starts with the header.
    pub(crate) decryptor: Option<Decryptor>,
    pub(crate) first_chunk: u64,
    pub(crate) skip: usize,
    pub(crate) take: Option<u64>,
    /// How many encrypted bytes the inner stream must deliver.
    pub(crate) expected: u64,
}

/// Decrypts `inner` as it arrives.
///
/// A chunk's bytes are handed on only after the whole chunk has
/// authenticated. The stream ends with `Corrupt` when a chunk fails, when
/// the input stops inside a chunk, or when fewer or more encrypted bytes
/// arrive than `plan.expected`: that last check is what catches a
/// download that stops exactly between two chunks, which the format alone
/// cannot see.
pub(crate) fn decrypting(
    inner: ByteStream,
    cryptor: Arc<VaultCryptor>,
    lock: LockFlag,
    plan: ReadPlan,
) -> ByteStream {
    let header_len = if plan.decryptor.is_some() {
        0
    } else {
        cryptor.combo().header_len()
    };
    let state = Reading {
        inner,
        cryptor: Some(cryptor),
        lock,
        header: Vec::new(),
        header_len,
        decryptor: plan.decryptor,
        first_chunk: plan.first_chunk,
        skip: plan.skip,
        remaining: plan.take,
        received: 0,
        expected: plan.expected,
        finished: false,
    };
    Box::pin(stream::unfold(state, |mut state| async move {
        loop {
            if state.finished {
                return None;
            }
            match state.step().await {
                Ok(Some(bytes)) if bytes.is_empty() => {}
                Ok(Some(bytes)) => return Some((Ok(bytes), state)),
                Ok(None) => return None,
                Err(error) => {
                    state.stop();
                    return Some((Err(error), state));
                }
            }
        }
    }))
}

impl Reading {
    /// Ends the stream and lets go of every key it holds.
    fn stop(&mut self) {
        self.finished = true;
        self.decryptor = None;
        self.cryptor = None;
    }

    /// One piece of input. `Ok(None)` is the clean end.
    async fn step(&mut self) -> Result<Option<Bytes>> {
        check(&self.lock)?;
        if self.remaining == Some(0) {
            self.stop();
            return Ok(None);
        }
        let Some(piece) = self.inner.next().await else {
            return self.end().map(Some);
        };
        let piece = piece?;
        check(&self.lock)?;
        self.received += piece.len() as u64;
        if self.received > self.expected {
            return Err(size_mismatch(self.expected, self.received));
        }
        let mut body: &[u8] = &piece;
        if self.decryptor.is_none() {
            let want = self.header_len - self.header.len();
            let (head, rest) = body.split_at(want.min(body.len()));
            self.header.extend_from_slice(head);
            body = rest;
            if self.header.len() < self.header_len {
                return Ok(Some(Bytes::new()));
            }
            let cryptor = self.cryptor.as_ref().ok_or_else(locked)?;
            let file = cryptor
                .open_file(&self.header)
                .map_err(|e| from_format(&e))?;
            self.decryptor = Some(Decryptor::new(file, self.first_chunk));
        }
        let mut out = Vec::new();
        if let Some(decryptor) = self.decryptor.as_mut() {
            decryptor
                .update(body, &mut out)
                .map_err(|e| from_format(&e))?;
        }
        Ok(Some(self.cut(out)))
    }

    /// The input ended: check it was all there, and decrypt the last,
    /// shorter chunk.
    fn end(&mut self) -> Result<Bytes> {
        if self.received != self.expected {
            return Err(size_mismatch(self.expected, self.received));
        }
        let mut out = Vec::new();
        match self.decryptor.take() {
            Some(decryptor) => decryptor.finish(&mut out).map_err(|e| from_format(&e))?,
            None => {
                return Err(Error::corrupt(
                    "an encrypted file is shorter than its header",
                ));
            }
        }
        let bytes = self.cut(out);
        self.stop();
        Ok(bytes)
    }

    /// Applies the range to decrypted bytes.
    fn cut(&mut self, mut clear: Vec<u8>) -> Bytes {
        if self.skip > 0 {
            let drop = self.skip.min(clear.len());
            clear.drain(..drop);
            self.skip -= drop;
        }
        if let Some(remaining) = self.remaining.as_mut() {
            let keep = usize::try_from(*remaining)
                .unwrap_or(usize::MAX)
                .min(clear.len());
            clear.truncate(keep);
            *remaining -= keep as u64;
        }
        Bytes::from(clear)
    }
}

struct Writing {
    inner: ByteStream,
    cryptor: Option<Arc<VaultCryptor>>,
    lock: LockFlag,
    encryptor: Option<Encryptor>,
    started: bool,
    /// Cleartext bytes taken, and how many the caller promised.
    taken: u64,
    expected: Option<u64>,
    finished: bool,
}

/// Encrypts `inner` as it arrives: a new header with a new content key,
/// then chunks (SPEC §10.4, "Write a file").
///
/// When `expected` is given and the cleartext turns out to be another
/// length, the stream ends with `Corrupt`/`SizeMismatch`, which makes the
/// inner store's write fail.
pub(crate) fn encrypting(
    inner: ByteStream,
    cryptor: Arc<VaultCryptor>,
    lock: LockFlag,
    expected: Option<u64>,
) -> ByteStream {
    let state = Writing {
        inner,
        cryptor: Some(cryptor),
        lock,
        encryptor: None,
        started: false,
        taken: 0,
        expected,
        finished: false,
    };
    Box::pin(stream::unfold(state, |mut state| async move {
        loop {
            if state.finished {
                return None;
            }
            match state.step().await {
                Ok(bytes) if bytes.is_empty() && !state.finished => {}
                Ok(bytes) if bytes.is_empty() => return None,
                Ok(bytes) => return Some((Ok(bytes), state)),
                Err(error) => {
                    state.stop();
                    return Some((Err(error), state));
                }
            }
        }
    }))
}

impl Writing {
    fn stop(&mut self) {
        self.finished = true;
        self.encryptor = None;
        self.cryptor = None;
    }

    async fn step(&mut self) -> Result<Bytes> {
        check(&self.lock)?;
        let mut out = Vec::new();
        if !self.started {
            self.started = true;
            let cryptor = self.cryptor.as_ref().ok_or_else(locked)?;
            let (file, header) = cryptor.new_file().map_err(|e| from_format(&e))?;
            self.encryptor = Some(Encryptor::new(file));
            out = header;
        }
        match self.inner.next().await {
            Some(piece) => {
                let piece = piece?;
                check(&self.lock)?;
                self.taken += piece.len() as u64;
                if let Some(encryptor) = self.encryptor.as_mut() {
                    encryptor
                        .update(&piece, &mut out)
                        .map_err(|e| from_format(&e))?;
                }
            }
            None => {
                if let Some(expected) = self.expected
                    && expected != self.taken
                {
                    return Err(size_mismatch(expected, self.taken));
                }
                if let Some(encryptor) = self.encryptor.take() {
                    encryptor.finish(&mut out).map_err(|e| from_format(&e))?;
                }
                self.stop();
            }
        }
        Ok(Bytes::from(out))
    }
}
