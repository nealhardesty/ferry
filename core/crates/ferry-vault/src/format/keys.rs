//! The two master keys of a vault, and the random source.

use std::fmt;

use std::ops::{Deref, DerefMut};

use subtle::ConstantTimeEq;
use zeroize::{Zeroize as _, Zeroizing};

use super::error::{FormatError, FormatResult};

/// Length of each master key in bytes.
pub const KEY_LEN: usize = 32;

/// Fills `buf` from the operating system's random number generator.
pub(crate) fn random_bytes(buf: &mut [u8]) -> FormatResult<()> {
    getrandom::fill(buf).map_err(|_| FormatError::random())
}

/// Thirty-two secret bytes in one place on the heap, wiped when dropped.
///
/// Boxed so that moving the owner moves a pointer and leaves no copy of
/// the key behind on the stack.
pub(crate) struct KeyBytes(Box<[u8; KEY_LEN]>);

impl KeyBytes {
    pub(crate) fn zeroed() -> Self {
        Self(Box::new([0; KEY_LEN]))
    }

    pub(crate) fn copy_of(bytes: &[u8; KEY_LEN]) -> Self {
        let mut key = Self::zeroed();
        key.0.copy_from_slice(bytes);
        key
    }
}

impl Deref for KeyBytes {
    type Target = [u8; KEY_LEN];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for KeyBytes {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for KeyBytes {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// A vault's 256-bit encryption key and 256-bit MAC key (SPEC §10.1).
///
/// The bytes live on the heap in buffers that are wiped when this value is
/// dropped (SPEC §10.5). `Debug` prints nothing of them, there is no
/// `Display`, and no method returns them to code outside this crate.
pub struct MasterKeys {
    enc: KeyBytes,
    mac: KeyBytes,
}

impl MasterKeys {
    /// Two new random keys, for a new vault.
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn generate() -> FormatResult<Self> {
        let mut keys = Self::zeroed();
        random_bytes(keys.enc.as_mut_slice())?;
        random_bytes(keys.mac.as_mut_slice())?;
        Ok(keys)
    }

    fn zeroed() -> Self {
        Self {
            enc: KeyBytes::zeroed(),
            mac: KeyBytes::zeroed(),
        }
    }

    /// Keys from their two halves. The caller's copies are the caller's to
    /// wipe.
    pub(crate) fn from_parts(enc: &[u8; KEY_LEN], mac: &[u8; KEY_LEN]) -> Self {
        let mut keys = Self::zeroed();
        keys.enc.copy_from_slice(enc);
        keys.mac.copy_from_slice(mac);
        keys
    }

    /// Keys from the 64-byte raw form: the encryption key, then the MAC key.
    ///
    /// This is the form Cryptomator calls the *raw masterkey*. Ferry never
    /// stores it. The function exists for tests with known keys.
    ///
    /// # Errors
    ///
    /// `Corrupt` when `raw` is not exactly 64 bytes.
    pub fn from_raw(raw: &[u8]) -> FormatResult<Self> {
        if raw.len() != 2 * KEY_LEN {
            return Err(FormatError::corrupt("a raw master key is 64 bytes"));
        }
        let mut keys = Self::zeroed();
        keys.enc.copy_from_slice(&raw[..KEY_LEN]);
        keys.mac.copy_from_slice(&raw[KEY_LEN..]);
        Ok(keys)
    }

    /// The 64-byte raw form: the encryption key, then the MAC key. This is
    /// the key that signs `vault.cryptomator`. Wiped when dropped.
    pub(crate) fn to_raw(&self) -> Zeroizing<Vec<u8>> {
        let mut raw = Zeroizing::new(Vec::with_capacity(2 * KEY_LEN));
        raw.extend_from_slice(self.enc.as_slice());
        raw.extend_from_slice(self.mac.as_slice());
        raw
    }

    /// The key for AES-SIV as RFC 5297 lays it out: the MAC half first,
    /// then the encryption half.
    pub(crate) fn siv_key(&self) -> Zeroizing<[u8; 2 * KEY_LEN]> {
        let mut key = Zeroizing::new([0; 2 * KEY_LEN]);
        key[..KEY_LEN].copy_from_slice(self.mac.as_slice());
        key[KEY_LEN..].copy_from_slice(self.enc.as_slice());
        key
    }

    pub(crate) fn enc(&self) -> &[u8; KEY_LEN] {
        &self.enc
    }

    pub(crate) fn mac(&self) -> &[u8; KEY_LEN] {
        &self.mac
    }

    /// Whether two sets of keys are the same, in constant time.
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        let enc = self.enc.as_slice().ct_eq(other.enc.as_slice());
        let mac = self.mac.as_slice().ct_eq(other.mac.as_slice());
        bool::from(enc & mac)
    }

    /// A second handle on the same keys, each copy wiped on its own drop.
    #[must_use]
    pub fn duplicate(&self) -> Self {
        Self::from_parts(&self.enc, &self.mac)
    }
}

impl fmt::Debug for MasterKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKeys(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn raw_form_is_encryption_key_then_mac_key() {
        let raw: Vec<u8> = (0..64).collect();
        let keys = MasterKeys::from_raw(&raw).unwrap();
        assert_eq!(keys.enc()[..], raw[..32]);
        assert_eq!(keys.mac()[..], raw[32..]);
        assert_eq!(keys.to_raw()[..], raw[..]);
        // RFC 5297 wants the MAC key first.
        assert_eq!(keys.siv_key()[..32], raw[32..]);
        assert_eq!(keys.siv_key()[32..], raw[..32]);
    }

    #[test]
    fn a_raw_key_of_the_wrong_length_is_refused() {
        assert!(MasterKeys::from_raw(&[0; 63]).is_err());
        assert!(MasterKeys::from_raw(&[0; 65]).is_err());
        assert!(MasterKeys::from_raw(&[]).is_err());
    }

    #[test]
    fn debug_output_shows_no_key_material() {
        let keys = MasterKeys::from_raw(&[0xAB; 64]).unwrap();
        let shown = format!("{keys:?}");
        assert_eq!(shown, "MasterKeys(<redacted>)");
        assert!(!shown.to_lowercase().contains("ab"));
    }

    #[test]
    fn generated_keys_differ_and_compare() {
        let a = MasterKeys::generate().unwrap();
        let b = MasterKeys::generate().unwrap();
        assert!(!a.same_as(&b));
        assert!(a.same_as(&a.duplicate()));
        assert_ne!(a.enc(), a.mac());
    }
}
