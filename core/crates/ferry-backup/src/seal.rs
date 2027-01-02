//! Encrypting with a passphrase, in the `age` format.
//!
//! Everything here is the `age` crate's work; this module chooses the
//! cost, bounds what a file may ask for and sorts the failures.

use std::io::{Read, Write};

use age::secrecy::SecretString;
use age::{DecryptError, Decryptor, Encryptor};
use zeroize::Zeroizing;

use crate::{MAX_BYTES, ReadError};

/// How every file in the `age` format begins.
const MAGIC: &[u8] = b"age-encryption.org/";

/// The most work a file may ask for: scrypt with `N = 2^18`, which is what
/// the standard `age` tool uses, and takes 256 MB. A file that asks for
/// more is refused before anything is tried: on a phone the system would
/// end the app.
pub const MAX_COST: u8 = 18;

/// What trying one passphrase costs, as the exponent of scrypt's `N`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cost(u8);

impl Cost {
    /// What Ferry writes with: `N = 2^17`, 128 MB and about a third of a
    /// second on a phone. Half of what the `age` tool asks for, because
    /// copies are also made in the background, where memory is short; four
    /// times what opening a vault takes.
    pub const USUAL: Self = Self(17);

    /// For tests, which do not wait.
    #[must_use]
    pub const fn for_tests() -> Self {
        Self(2)
    }
}

/// Whether these are the bytes of a file in the `age` format.
#[must_use]
pub fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub(crate) fn seal(text: &[u8], passphrase: &str, cost: Cost) -> std::io::Result<Vec<u8>> {
    let mut recipient = age::scrypt::Recipient::new(SecretString::from(passphrase.to_owned()));
    recipient.set_work_factor(cost.0);
    let encryptor = Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
        .map_err(std::io::Error::other)?;
    let mut out = Vec::with_capacity(text.len() + 1024);
    let mut writer = encryptor.wrap_output(&mut out)?;
    writer.write_all(text)?;
    writer.finish()?;
    Ok(out)
}

pub(crate) fn open(bytes: &[u8], passphrase: &str) -> Result<Zeroizing<Vec<u8>>, ReadError> {
    let damaged = |what: &str| ReadError::Damaged(what.to_owned());
    let decryptor = Decryptor::new(bytes).map_err(|error| match error {
        DecryptError::UnknownFormat => ReadError::NotABackup,
        _ => damaged("its first lines cannot be read"),
    })?;
    if !decryptor.is_scrypt() {
        // Encrypted for a key. Ferry never writes that.
        return Err(ReadError::NotABackup);
    }
    let mut identity = age::scrypt::Identity::new(SecretString::from(passphrase.to_owned()));
    identity.set_max_work_factor(MAX_COST);
    let mut reader = decryptor
        .decrypt(std::iter::once(&identity as &dyn age::Identity))
        .map_err(|error| match error {
            DecryptError::ExcessiveWork { .. } => ReadError::TooCostly,
            DecryptError::DecryptionFailed
            | DecryptError::KeyDecryptionFailed
            | DecryptError::NoMatchingKeys => ReadError::PassphraseWrong,
            _ => damaged("its first lines were changed"),
        })?;
    // Encrypting adds to a text and never shortens it, so this is room for
    // all of it, and the buffer never moves and leaves a copy behind.
    let mut text = Zeroizing::new(Vec::with_capacity(bytes.len()));
    reader
        .by_ref()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut text)
        .map_err(|_| damaged("part of it is missing or was changed"))?;
    if text.len() > MAX_BYTES {
        return Err(ReadError::TooLarge);
    }
    Ok(text)
}
