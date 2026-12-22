//! File headers and chunked content, for both cipher choices (SPEC §10.4).
//!
//! A file is a header followed by chunks of up to 32 KiB of cleartext.
//!
//! ```text
//! SIV_GCM      header  := nonce(12) . aesGcm(0xFF×8 . contentKey, encKey, nonce) . tag(16)          68 bytes
//!              chunk i := nonce(12) . aesGcm(clear, contentKey, nonce, aad = be64(i) . headerNonce) . tag(16)
//!
//! SIV_CTRMAC   header  := nonce(16) . aesCtr(0xFF×8 . contentKey, encKey, nonce) . hmac(nonce . payload)   88 bytes
//!              chunk i := nonce(16) . aesCtr(clear, contentKey, nonce) . hmac(headerNonce . be64(i) . nonce . payload)
//! ```
//!
//! HMAC is HMAC-SHA256 keyed with the MAC master key; AES-CTR uses the
//! 16-byte nonce as a big-endian 128-bit counter block. Every chunk is
//! bound to its index and to the header's nonce, so chunks cannot be
//! reordered, repeated, or moved between files without failing
//! authentication.
//!
//! **What the format does not detect:** removing whole chunks from the
//! *end* of a file. Each chunk authenticates itself and its position, and
//! nothing authenticates how many there are. The store layer catches the
//! ordinary cause, a download that stops early, by comparing the bytes
//! received with the size the inner store reported.
//!
//! **Files with no content.** The official apps write an empty file as a
//! bare header, and write the root folder's `dirid.c9r` (whose content,
//! the root's ID, is the empty string) as a header followed by one chunk
//! holding zero bytes. Both are read as empty. Ferry writes each the way
//! the official apps do (SPEC §27).

use std::fmt;

use aes_gcm::aead::{Aead as _, Payload};
use aes_gcm::{Aes256Gcm, KeyInit as _};
use ctr::cipher::{KeyIvInit as _, StreamCipher as _};
use hmac::{Hmac, Mac as _};
use sha2::Sha256;
use zeroize::{Zeroize as _, Zeroizing};

use super::config::CipherCombo;
use super::error::{FormatError, FormatResult};
use super::keys::{KEY_LEN, KeyBytes, MasterKeys, random_bytes};

type Aes256Ctr = ctr::Ctr128BE<aes::Aes256>;

/// The most cleartext one chunk holds: 32 KiB.
pub const CLEARTEXT_CHUNK_LEN: usize = 32 * 1024;

/// What a header's encrypted part holds: eight reserved bytes, then the
/// file's content key.
const HEADER_PAYLOAD_LEN: usize = 8 + KEY_LEN;

/// The reserved bytes, "filled with 1 for future use".
const HEADER_RESERVED: [u8; 8] = [0xFF; 8];

const MAX_NONCE_LEN: usize = 16;

impl CipherCombo {
    /// Length of a header's or a chunk's nonce.
    #[must_use]
    pub const fn nonce_len(self) -> usize {
        match self {
            Self::SivGcm => 12,
            Self::SivCtrMac => 16,
        }
    }

    /// Length of a header's or a chunk's authentication tag.
    #[must_use]
    pub const fn tag_len(self) -> usize {
        match self {
            Self::SivGcm => 16,
            Self::SivCtrMac => 32,
        }
    }

    /// Length of a file's header: 68 bytes for AES-GCM, 88 for AES-CTR
    /// with HMAC.
    #[must_use]
    pub const fn header_len(self) -> usize {
        self.nonce_len() + HEADER_PAYLOAD_LEN + self.tag_len()
    }

    /// What each chunk adds to its cleartext: 28 bytes or 48.
    #[must_use]
    pub const fn chunk_overhead(self) -> usize {
        self.nonce_len() + self.tag_len()
    }

    /// Length of a full encrypted chunk.
    #[must_use]
    pub const fn ciphertext_chunk_len(self) -> usize {
        CLEARTEXT_CHUNK_LEN + self.chunk_overhead()
    }

    /// A file's cleartext size, from its encrypted size alone
    /// (SPEC §10.4, "Size of a file").
    ///
    /// # Errors
    ///
    /// `Corrupt` when no file has this encrypted size: shorter than a
    /// header, or ending in a piece too short to be a chunk.
    pub fn cleartext_size(self, ciphertext_size: u64) -> FormatResult<u64> {
        let header = self.header_len() as u64;
        let overhead = self.chunk_overhead() as u64;
        let chunk = self.ciphertext_chunk_len() as u64;
        let body = ciphertext_size
            .checked_sub(header)
            .ok_or_else(|| FormatError::corrupt("an encrypted file is shorter than its header"))?;
        let (full, rest) = (body / chunk, body % chunk);
        let tail = match rest {
            0 => 0,
            n if n < overhead => {
                return Err(FormatError::corrupt(
                    "an encrypted file ends in the middle of a chunk",
                ));
            }
            n => n - overhead,
        };
        Ok(full * CLEARTEXT_CHUNK_LEN as u64 + tail)
    }

    /// The encrypted size of a file with `cleartext_size` bytes, as this
    /// crate writes it. `None` when it would not fit in 64 bits.
    #[must_use]
    pub fn ciphertext_size(self, cleartext_size: u64) -> Option<u64> {
        let chunks = cleartext_size.div_ceil(CLEARTEXT_CHUNK_LEN as u64);
        chunks
            .checked_mul(self.chunk_overhead() as u64)?
            .checked_add(cleartext_size)?
            .checked_add(self.header_len() as u64)
    }

    /// Which encrypted bytes hold the cleartext range starting at
    /// `offset` and running for `len` bytes, or to the end when `len` is
    /// `None` (SPEC §10.4, "Read a range").
    ///
    /// The range is clipped to the file. A range that starts at or after
    /// the end is empty.
    ///
    /// # Errors
    ///
    /// As [`cleartext_size`](Self::cleartext_size).
    pub fn span(
        self,
        ciphertext_size: u64,
        offset: u64,
        len: Option<u64>,
    ) -> FormatResult<ChunkSpan> {
        let size = self.cleartext_size(ciphertext_size)?;
        let start = offset.min(size);
        let end = match len {
            Some(len) => start.saturating_add(len).min(size),
            None => size,
        };
        if start == end {
            return Ok(ChunkSpan {
                first_chunk: 0,
                ciphertext_offset: self.header_len() as u64,
                ciphertext_len: 0,
                skip: 0,
                len: 0,
            });
        }
        let clear_chunk = CLEARTEXT_CHUNK_LEN as u64;
        let cipher_chunk = self.ciphertext_chunk_len() as u64;
        let first_chunk = start / clear_chunk;
        let last_chunk = (end - 1) / clear_chunk;
        let ciphertext_offset = self.header_len() as u64 + first_chunk * cipher_chunk;
        let ciphertext_end =
            (self.header_len() as u64 + (last_chunk + 1) * cipher_chunk).min(ciphertext_size);
        Ok(ChunkSpan {
            first_chunk,
            ciphertext_offset,
            ciphertext_len: ciphertext_end - ciphertext_offset,
            // Less than one chunk, so it fits in any usize.
            skip: (start - first_chunk * clear_chunk) as usize,
            len: end - start,
        })
    }
}

/// The encrypted bytes that cover a cleartext range, and how to cut the
/// range out of what they decrypt to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkSpan {
    /// Index of the first chunk to decrypt.
    pub first_chunk: u64,
    /// Where that chunk starts in the encrypted file.
    pub ciphertext_offset: u64,
    /// How many encrypted bytes to read from there: whole chunks.
    pub ciphertext_len: u64,
    /// Cleartext bytes to drop from the front of the first chunk.
    pub skip: usize,
    /// Cleartext bytes in the range.
    pub len: u64,
}

fn hmac_sha256(key: &[u8; KEY_LEN]) -> FormatResult<Hmac<Sha256>> {
    <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key)
        .map_err(|_| FormatError::corrupt("HMAC refused the key length"))
}

fn ctr_apply(key: &[u8; KEY_LEN], nonce: &[u8], data: &mut [u8]) -> FormatResult<()> {
    let mut cipher = Aes256Ctr::new_from_slices(key, nonce)
        .map_err(|_| FormatError::corrupt("AES-CTR refused the key or nonce length"))?;
    cipher.apply_keystream(data);
    Ok(())
}

fn gcm(key: &[u8; KEY_LEN]) -> FormatResult<Aes256Gcm> {
    Aes256Gcm::new_from_slice(key)
        .map_err(|_| FormatError::corrupt("AES-GCM refused the key length"))
}

fn gcm_nonce(nonce: &[u8]) -> FormatResult<aes_gcm::Nonce<aes_gcm::aead::consts::U12>> {
    aes_gcm::Nonce::try_from(nonce)
        .map_err(|_| FormatError::corrupt("an AES-GCM nonce is 12 bytes"))
}

enum Keys {
    Gcm(Box<Aes256Gcm>),
    CtrMac { content: KeyBytes, mac: KeyBytes },
}

/// One file's content key and header nonce: what encrypts and decrypts
/// that file's chunks.
///
/// Made by [`ContentCipher::new_file`] for a file about to be written and
/// by [`ContentCipher::open_file`] from an existing file's header. The
/// content key is wiped when this is dropped.
pub struct FileCryptor {
    combo: CipherCombo,
    header_nonce: [u8; MAX_NONCE_LEN],
    keys: Keys,
}

impl fmt::Debug for FileCryptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileCryptor")
            .field("combo", &self.combo)
            .finish_non_exhaustive()
    }
}

impl FileCryptor {
    fn new(
        combo: CipherCombo,
        header_nonce: &[u8],
        content_key: &[u8; KEY_LEN],
        master: &MasterKeys,
    ) -> FormatResult<Self> {
        let mut nonce = [0u8; MAX_NONCE_LEN];
        nonce[..combo.nonce_len()].copy_from_slice(header_nonce);
        let keys = match combo {
            CipherCombo::SivGcm => Keys::Gcm(Box::new(gcm(content_key)?)),
            CipherCombo::SivCtrMac => Keys::CtrMac {
                content: KeyBytes::copy_of(content_key),
                mac: KeyBytes::copy_of(master.mac()),
            },
        };
        Ok(Self {
            combo,
            header_nonce: nonce,
            keys,
        })
    }

    /// The cipher choice this file is written with.
    #[must_use]
    pub fn combo(&self) -> CipherCombo {
        self.combo
    }

    fn header_nonce(&self) -> &[u8] {
        &self.header_nonce[..self.combo.nonce_len()]
    }

    fn gcm_aad(&self, index: u64) -> Vec<u8> {
        let mut aad = Vec::with_capacity(8 + self.combo.nonce_len());
        aad.extend_from_slice(&index.to_be_bytes());
        aad.extend_from_slice(self.header_nonce());
        aad
    }

    fn chunk_mac(
        &self,
        mac_key: &[u8; KEY_LEN],
        index: u64,
        nonce: &[u8],
        payload: &[u8],
    ) -> FormatResult<Hmac<Sha256>> {
        let mut mac = hmac_sha256(mac_key)?;
        mac.update(self.header_nonce());
        mac.update(&index.to_be_bytes());
        mac.update(nonce);
        mac.update(payload);
        Ok(mac)
    }

    /// Encrypts chunk number `index` with a fresh random nonce.
    ///
    /// # Errors
    ///
    /// `Corrupt` when `cleartext` is longer than one chunk; `Random` when
    /// the system's generator fails.
    pub fn encrypt_chunk(&self, index: u64, cleartext: &[u8]) -> FormatResult<Vec<u8>> {
        if cleartext.len() > CLEARTEXT_CHUNK_LEN {
            return Err(FormatError::corrupt("a chunk holds at most 32 KiB"));
        }
        let nonce_len = self.combo.nonce_len();
        let mut out = Vec::with_capacity(cleartext.len() + self.combo.chunk_overhead());
        out.resize(nonce_len, 0);
        random_bytes(&mut out)?;
        match &self.keys {
            Keys::Gcm(cipher) => {
                let nonce = gcm_nonce(&out)?;
                let aad = self.gcm_aad(index);
                let sealed = cipher
                    .encrypt(
                        &nonce,
                        Payload {
                            msg: cleartext,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| FormatError::corrupt("AES-GCM refused a chunk"))?;
                out.extend_from_slice(&sealed);
            }
            Keys::CtrMac { content, mac } => {
                out.extend_from_slice(cleartext);
                let (nonce, payload) = out.split_at_mut(nonce_len);
                ctr_apply(content, nonce, payload)?;
                let tag = self
                    .chunk_mac(mac, index, nonce, payload)?
                    .finalize()
                    .into_bytes();
                out.extend_from_slice(&tag);
            }
        }
        Ok(out)
    }

    /// Checks and decrypts chunk number `index`.
    ///
    /// Nothing is returned unless the whole chunk authenticates.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the chunk is too short or too long to be one, or
    /// when it fails authentication: altered, moved to another position,
    /// or taken from another file.
    pub fn decrypt_chunk(&self, index: u64, chunk: &[u8]) -> FormatResult<Vec<u8>> {
        let nonce_len = self.combo.nonce_len();
        if chunk.len() < self.combo.chunk_overhead() {
            return Err(FormatError::corrupt("an encrypted chunk is too short"));
        }
        if chunk.len() > self.combo.ciphertext_chunk_len() {
            return Err(FormatError::corrupt("an encrypted chunk is too long"));
        }
        let failed = || {
            FormatError::corrupt(
                "an encrypted chunk failed authentication: altered, reordered or from another file",
            )
        };
        let (nonce, rest) = chunk.split_at(nonce_len);
        match &self.keys {
            Keys::Gcm(cipher) => {
                let aad = self.gcm_aad(index);
                cipher
                    .decrypt(
                        &gcm_nonce(nonce)?,
                        Payload {
                            msg: rest,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| failed())
            }
            Keys::CtrMac { content, mac } => {
                let (payload, tag) = rest.split_at(rest.len() - self.combo.tag_len());
                self.chunk_mac(mac, index, nonce, payload)?
                    .verify_slice(tag)
                    .map_err(|_| failed())?;
                let mut out = payload.to_vec();
                ctr_apply(content, nonce, &mut out)?;
                Ok(out)
            }
        }
    }
}

/// Makes and opens files with a vault's keys and cipher choice.
pub(crate) struct ContentCipher<'a> {
    keys: &'a MasterKeys,
    combo: CipherCombo,
}

impl<'a> ContentCipher<'a> {
    pub(crate) fn new(keys: &'a MasterKeys, combo: CipherCombo) -> Self {
        Self { keys, combo }
    }

    /// A new content key and header nonce for a file about to be written,
    /// and the header's bytes. Every write gets new ones (SPEC §10.4).
    pub(crate) fn new_file(&self) -> FormatResult<(FileCryptor, Vec<u8>)> {
        let combo = self.combo;
        let nonce_len = combo.nonce_len();
        let mut content_key = Zeroizing::new([0u8; KEY_LEN]);
        random_bytes(content_key.as_mut_slice())?;
        let mut header = Vec::with_capacity(combo.header_len());
        header.resize(nonce_len, 0);
        random_bytes(&mut header)?;

        let mut payload = Zeroizing::new([0u8; HEADER_PAYLOAD_LEN]);
        payload[..8].copy_from_slice(&HEADER_RESERVED);
        payload[8..].copy_from_slice(content_key.as_slice());
        match combo {
            CipherCombo::SivGcm => {
                let sealed = gcm(self.keys.enc())?
                    .encrypt(&gcm_nonce(&header)?, payload.as_slice())
                    .map_err(|_| FormatError::corrupt("AES-GCM refused a header"))?;
                header.extend_from_slice(&sealed);
            }
            CipherCombo::SivCtrMac => {
                ctr_apply(self.keys.enc(), &header, payload.as_mut_slice())?;
                header.extend_from_slice(payload.as_slice());
                let tag = hmac_sha256(self.keys.mac())?
                    .chain_update(&header)
                    .finalize()
                    .into_bytes();
                header.extend_from_slice(&tag);
            }
        }
        let file = FileCryptor::new(combo, &header[..nonce_len], &content_key, self.keys)?;
        Ok((file, header))
    }

    /// Checks and decrypts a file's header.
    ///
    /// # Errors
    ///
    /// `Corrupt` when `header` is not exactly a header's length or fails
    /// authentication: altered, or written with other keys.
    pub(crate) fn open_file(&self, header: &[u8]) -> FormatResult<FileCryptor> {
        let combo = self.combo;
        if header.len() != combo.header_len() {
            return Err(FormatError::corrupt(
                "an encrypted file's header is the wrong length",
            ));
        }
        let failed = || {
            FormatError::corrupt(
                "an encrypted file's header failed authentication: altered or from another vault",
            )
        };
        let (nonce, rest) = header.split_at(combo.nonce_len());
        let mut payload = Zeroizing::new([0u8; HEADER_PAYLOAD_LEN]);
        match combo {
            CipherCombo::SivGcm => {
                let mut opened = gcm(self.keys.enc())?
                    .decrypt(&gcm_nonce(nonce)?, rest)
                    .map_err(|_| failed())?;
                if opened.len() != HEADER_PAYLOAD_LEN {
                    opened.zeroize();
                    return Err(failed());
                }
                payload.copy_from_slice(&opened);
                opened.zeroize();
            }
            CipherCombo::SivCtrMac => {
                let (encrypted, tag) = rest.split_at(HEADER_PAYLOAD_LEN);
                hmac_sha256(self.keys.mac())?
                    .chain_update(nonce)
                    .chain_update(encrypted)
                    .verify_slice(tag)
                    .map_err(|_| failed())?;
                payload.copy_from_slice(encrypted);
                ctr_apply(self.keys.enc(), nonce, payload.as_mut_slice())?;
            }
        }
        // The eight reserved bytes are authenticated but not interpreted:
        // they are "for future use", and were once the file's size.
        let mut content_key = Zeroizing::new([0u8; KEY_LEN]);
        content_key.copy_from_slice(&payload[8..]);
        FileCryptor::new(combo, nonce, &content_key, self.keys)
    }

    /// Encrypts a whole file held in memory: header, then chunks.
    pub(crate) fn encrypt(&self, cleartext: &[u8]) -> FormatResult<Vec<u8>> {
        let (file, mut out) = self.new_file()?;
        let mut encryptor = Encryptor::new(file);
        encryptor.update(cleartext, &mut out)?;
        encryptor.finish(&mut out)?;
        Ok(out)
    }

    /// Encrypts a folder ID for its `dirid.c9r` backup: like a file, but
    /// with one chunk even when the ID is the root's empty string, which
    /// is how the official apps write it.
    pub(crate) fn encrypt_dir_id_backup(&self, dir_id: &[u8]) -> FormatResult<Vec<u8>> {
        let (file, mut out) = self.new_file()?;
        out.extend_from_slice(&file.encrypt_chunk(0, dir_id)?);
        Ok(out)
    }

    /// Checks and decrypts a whole file held in memory.
    pub(crate) fn decrypt(&self, ciphertext: &[u8]) -> FormatResult<Vec<u8>> {
        let header_len = self.combo.header_len();
        if ciphertext.len() < header_len {
            return Err(FormatError::corrupt(
                "an encrypted file is shorter than its header",
            ));
        }
        // Refuse impossible sizes before decrypting anything.
        let size = self.combo.cleartext_size(ciphertext.len() as u64)?;
        let (header, body) = ciphertext.split_at(header_len);
        let mut out = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
        let mut decryptor = Decryptor::new(self.open_file(header)?, 0);
        decryptor.update(body, &mut out)?;
        decryptor.finish(&mut out)?;
        Ok(out)
    }
}

/// Decrypts a file's chunks as their bytes arrive, in pieces of any size.
///
/// Feed it the encrypted bytes that follow the header (or, for a ranged
/// read, that start at a chunk boundary) with [`update`](Self::update),
/// then call [`finish`](Self::finish). Cleartext is appended to the
/// caller's buffer only after the chunk it belongs to has authenticated.
#[derive(Debug)]
pub struct Decryptor {
    file: FileCryptor,
    next_chunk: u64,
    pending: Vec<u8>,
}

impl Decryptor {
    /// A decryptor whose first input byte is the start of chunk number
    /// `first_chunk`.
    #[must_use]
    pub fn new(file: FileCryptor, first_chunk: u64) -> Self {
        Self {
            file,
            next_chunk: first_chunk,
            pending: Vec::new(),
        }
    }

    /// Takes more encrypted bytes and appends every chunk they complete.
    ///
    /// # Errors
    ///
    /// `Corrupt` when a chunk fails authentication. Nothing of that chunk
    /// is appended, and the decryptor should be dropped.
    pub fn update(&mut self, mut ciphertext: &[u8], out: &mut Vec<u8>) -> FormatResult<()> {
        let chunk_len = self.file.combo.ciphertext_chunk_len();
        while !ciphertext.is_empty() {
            if self.pending.is_empty() && ciphertext.len() >= chunk_len {
                let (chunk, rest) = ciphertext.split_at(chunk_len);
                self.decrypt_one(chunk, out)?;
                ciphertext = rest;
                continue;
            }
            let take = (chunk_len - self.pending.len()).min(ciphertext.len());
            let (head, rest) = ciphertext.split_at(take);
            self.pending.extend_from_slice(head);
            ciphertext = rest;
            if self.pending.len() == chunk_len {
                let chunk = std::mem::take(&mut self.pending);
                self.decrypt_one(&chunk, out)?;
            }
        }
        Ok(())
    }

    fn decrypt_one(&mut self, chunk: &[u8], out: &mut Vec<u8>) -> FormatResult<()> {
        let mut clear = self.file.decrypt_chunk(self.next_chunk, chunk)?;
        out.extend_from_slice(&clear);
        clear.zeroize();
        self.next_chunk = self
            .next_chunk
            .checked_add(1)
            .ok_or_else(|| FormatError::corrupt("an encrypted file has too many chunks"))?;
        Ok(())
    }

    /// Ends the input and appends the last, shorter chunk if there is one.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the input ended in the middle of a chunk, or the
    /// last chunk fails authentication.
    pub fn finish(mut self, out: &mut Vec<u8>) -> FormatResult<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let chunk = std::mem::take(&mut self.pending);
        self.decrypt_one(&chunk, out)
    }
}

/// Encrypts a file's content as its bytes arrive, in pieces of any size.
///
/// The header from [`ContentCipher::new_file`] goes first; this produces
/// what follows it.
#[derive(Debug)]
pub struct Encryptor {
    file: FileCryptor,
    next_chunk: u64,
    pending: Zeroizing<Vec<u8>>,
}

impl Encryptor {
    /// An encryptor that starts at chunk 0.
    #[must_use]
    pub fn new(file: FileCryptor) -> Self {
        Self {
            file,
            next_chunk: 0,
            pending: Zeroizing::new(Vec::new()),
        }
    }

    /// Takes more cleartext and appends every chunk it fills.
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn update(&mut self, mut cleartext: &[u8], out: &mut Vec<u8>) -> FormatResult<()> {
        while !cleartext.is_empty() {
            if self.pending.is_empty() && cleartext.len() >= CLEARTEXT_CHUNK_LEN {
                let (chunk, rest) = cleartext.split_at(CLEARTEXT_CHUNK_LEN);
                self.encrypt_one(chunk, out)?;
                cleartext = rest;
                continue;
            }
            let take = (CLEARTEXT_CHUNK_LEN - self.pending.len()).min(cleartext.len());
            let (head, rest) = cleartext.split_at(take);
            self.pending.extend_from_slice(head);
            cleartext = rest;
            if self.pending.len() == CLEARTEXT_CHUNK_LEN {
                let chunk = std::mem::take(&mut *self.pending);
                let chunk = Zeroizing::new(chunk);
                self.encrypt_one(&chunk, out)?;
            }
        }
        Ok(())
    }

    fn encrypt_one(&mut self, chunk: &[u8], out: &mut Vec<u8>) -> FormatResult<()> {
        out.extend_from_slice(&self.file.encrypt_chunk(self.next_chunk, chunk)?);
        self.next_chunk = self
            .next_chunk
            .checked_add(1)
            .ok_or_else(|| FormatError::corrupt("a file has too many chunks"))?;
        Ok(())
    }

    /// Ends the input and appends the last, shorter chunk if there is
    /// one. A file with no content gets no chunk at all: it is a bare
    /// header, as the official apps write it.
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn finish(mut self, out: &mut Vec<u8>) -> FormatResult<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let chunk = Zeroizing::new(std::mem::take(&mut *self.pending));
        self.encrypt_one(&chunk, out)
    }
}
