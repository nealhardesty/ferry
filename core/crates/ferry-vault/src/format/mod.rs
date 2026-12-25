//! The vault format itself: pure functions over bytes, with no I/O.
//!
//! Everything here is written from the published description of vault
//! format 8 (SPEC §10.1 links it) and from the RFCs it names. The store
//! layer ([`crate::VaultStore`]) reads and writes the files; this layer
//! says what is in them.
//!
//! | Part | Module |
//! |---|---|
//! | `masterkey.cryptomator`: scrypt, AES key wrap, version MAC | [`unlock_masterkey`], [`seal_masterkey`] |
//! | `vault.cryptomator`: the signed token | [`VaultConfig`] |
//! | Names, folder IDs, storage paths, shortening | [`DirId`], [`EncryptedName`], [`StoredName`] |
//! | Headers, chunks, sizes, ranges, both ciphers | [`FileCryptor`], [`Decryptor`], [`Encryptor`], [`CipherCombo`] |
//! | All of it for one unlocked vault | [`VaultCryptor`] |

mod config;
mod content;
mod error;
mod keys;
mod masterkey;
mod names;

#[cfg(test)]
mod content_tests;
#[cfg(test)]
pub(crate) mod testutil;

use std::fmt;

pub use config::{
    CipherCombo, DEFAULT_SHORTENING_THRESHOLD, KeySource, SignatureAlgorithm, UVF_CONFIG_FILE_NAME,
    UnverifiedConfig, VAULT_CONFIG_FILE_NAME, VAULT_FORMAT, VaultConfig,
};
pub use content::{CLEARTEXT_CHUNK_LEN, ChunkSpan, Decryptor, Encryptor, FileCryptor};
pub use error::{FormatError, FormatErrorKind, FormatResult};
pub use keys::{KEY_LEN, MasterKeys};
pub use masterkey::{
    DEFAULT_SCRYPT_BLOCK_SIZE, DEFAULT_SCRYPT_COST, MASTERKEY_FILE_NAME,
    MASTERKEY_VERSION_FORMAT_8, MAX_SCRYPT_MEMORY, ScryptParams, seal_masterkey, unlock_masterkey,
};
pub use names::{
    CONTENTS_FILE, DATA_DIR, DIR_FILE, DIR_ID_BACKUP_FILE, DirId, EXT_REGULAR, EXT_SHORTENED,
    EncryptedName, MAX_DIR_ID_LEN, NAME_FILE, SYMLINK_FILE, StoredName, shorten_name,
};

use content::ContentCipher;
use names::NameCipher;

/// Choices for a new vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateOptions {
    /// The ciphers. AES-GCM unless there is a reason.
    pub cipher_combo: CipherCombo,
    /// How the password is stretched. The official parameters unless a
    /// test needs to be quick.
    pub scrypt: ScryptParams,
}

impl Default for CreateOptions {
    fn default() -> Self {
        Self {
            cipher_combo: CipherCombo::SivGcm,
            scrypt: ScryptParams::default(),
        }
    }
}

/// A new vault's two root files and the cryptor that goes with them.
#[derive(Debug)]
pub struct NewVault {
    /// The unlocked vault.
    pub cryptor: VaultCryptor,
    /// The text of `vault.cryptomator`.
    pub vault_config: String,
    /// The text of `masterkey.cryptomator`.
    pub masterkey: String,
}

/// One unlocked vault: its keys and verified settings, and every
/// operation of the format that needs them.
///
/// Dropping it wipes the keys, which is what locking a vault means
/// (SPEC §10.5).
pub struct VaultCryptor {
    keys: MasterKeys,
    config: VaultConfig,
}

impl fmt::Debug for VaultCryptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultCryptor")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl VaultCryptor {
    /// Unlocks a vault from the bytes of its two root files (SPEC §10.3).
    ///
    /// The order is the specification's: read where the key is without
    /// trusting the token, unwrap the keys with the password, verify the
    /// token with the keys, and only then read the settings.
    ///
    /// # Errors
    ///
    /// * `WrongPassword` when the password does not unwrap the keys.
    /// * `Unsupported` for a Hub-managed vault, another format, an
    ///   unknown cipher choice or signature algorithm.
    /// * `Corrupt` when either file is malformed or the token's signature
    ///   does not match the keys.
    pub fn unlock(vault_config: &[u8], masterkey: &[u8], password: &str) -> FormatResult<Self> {
        VaultConfig::peek(vault_config)?.require_masterkey_file()?;
        let keys = unlock_masterkey(masterkey, password, b"")?;
        let config = VaultConfig::verify(vault_config, &keys)?;
        Ok(Self { keys, config })
    }

    /// Makes a new vault's keys and root files, in format 8 (SPEC §10.7).
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails; `Corrupt` or
    /// `Unsupported` when `options.scrypt` is not usable.
    pub fn create(password: &str, options: CreateOptions) -> FormatResult<NewVault> {
        let keys = MasterKeys::generate()?;
        let config = VaultConfig::new(options.cipher_combo)?;
        let vault_config = config.sign(&keys)?;
        let masterkey = seal_masterkey(&keys, password, b"", options.scrypt)?;
        Ok(NewVault {
            cryptor: Self { keys, config },
            vault_config,
            masterkey,
        })
    }

    /// A cryptor from keys and settings already in hand. For tests with
    /// known keys.
    #[must_use]
    pub fn from_keys(keys: MasterKeys, config: VaultConfig) -> Self {
        Self { keys, config }
    }

    /// The vault's verified settings.
    #[must_use]
    pub fn config(&self) -> &VaultConfig {
        &self.config
    }

    /// The vault's cipher choice.
    #[must_use]
    pub fn combo(&self) -> CipherCombo {
        self.config.cipher_combo
    }

    /// Where a folder's entries are stored, relative to the vault's root:
    /// `d/XX/YYYYYYYYYYYYYYYYYYYYYYYYYYYYYY`.
    ///
    /// # Errors
    ///
    /// Only if a primitive refuses its input, which valid IDs never cause.
    pub fn dir_path(&self, dir_id: &DirId) -> FormatResult<String> {
        NameCipher::new(&self.keys).dir_path(dir_id)
    }

    /// Encrypts a cleartext name for a parent folder, shortening it when
    /// it is longer than the vault's threshold.
    ///
    /// # Errors
    ///
    /// `InvalidName` when `name` is empty, `.`, `..`, or contains a slash
    /// or a NUL.
    pub fn encrypt_name(&self, parent: &DirId, name: &str) -> FormatResult<EncryptedName> {
        NameCipher::new(&self.keys).encrypt(parent, name, self.config.shortening_threshold)
    }

    /// Decrypts the stem of a `.c9r` name for a parent folder.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the name was altered, belongs to another folder or
    /// another vault, or decrypts to something that is not one path
    /// component.
    pub fn decrypt_name(&self, parent: &DirId, stem: &str) -> FormatResult<String> {
        NameCipher::new(&self.keys).decrypt(parent, stem)
    }

    /// Decrypts a full stored name such as the content of a `name.c9s`
    /// file: the stem followed by `.c9r`.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the text is not an encrypted name or does not
    /// decrypt.
    pub fn decrypt_full_name(&self, parent: &DirId, full: &str) -> FormatResult<String> {
        match StoredName::classify(full) {
            StoredName::Regular(stem) => self.decrypt_name(parent, stem),
            _ => Err(FormatError::corrupt(
                "a stored long name is not an encrypted name",
            )),
        }
    }

    /// A new content key and header nonce for a file about to be written,
    /// and the header's bytes.
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn new_file(&self) -> FormatResult<(FileCryptor, Vec<u8>)> {
        ContentCipher::new(&self.keys, self.combo()).new_file()
    }

    /// Checks and decrypts a file's header.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the header is the wrong length or fails
    /// authentication.
    pub fn open_file(&self, header: &[u8]) -> FormatResult<FileCryptor> {
        ContentCipher::new(&self.keys, self.combo()).open_file(header)
    }

    /// Encrypts a whole file held in memory: header, then chunks. Also
    /// how a link's target and a folder's ID backup are stored.
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn encrypt_content(&self, cleartext: &[u8]) -> FormatResult<Vec<u8>> {
        ContentCipher::new(&self.keys, self.combo()).encrypt(cleartext)
    }

    /// Encrypts a folder's ID for the `dirid.c9r` backup kept inside that
    /// folder's storage (SPEC §10.4, "Create a folder").
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn encrypt_dir_id_backup(&self, dir_id: &DirId) -> FormatResult<Vec<u8>> {
        ContentCipher::new(&self.keys, self.combo()).encrypt_dir_id_backup(dir_id.as_bytes())
    }

    /// Checks and decrypts a whole file held in memory.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the file is truncated inside its header or a chunk,
    /// or any part fails authentication.
    pub fn decrypt_content(&self, ciphertext: &[u8]) -> FormatResult<Vec<u8>> {
        ContentCipher::new(&self.keys, self.combo()).decrypt(ciphertext)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    const FAST: ScryptParams = ScryptParams {
        cost: 2,
        block_size: 1,
    };

    fn fast(cipher_combo: CipherCombo) -> CreateOptions {
        CreateOptions {
            cipher_combo,
            scrypt: FAST,
        }
    }

    #[test]
    fn create_then_unlock_gives_a_cryptor_that_reads_what_the_first_wrote() {
        for combo in [CipherCombo::SivGcm, CipherCombo::SivCtrMac] {
            let new = VaultCryptor::create("pw", fast(combo)).unwrap();
            let again =
                VaultCryptor::unlock(new.vault_config.as_bytes(), new.masterkey.as_bytes(), "pw")
                    .unwrap();
            assert_eq!(again.config(), new.cryptor.config());
            assert_eq!(again.combo(), combo);
            let file = new.cryptor.encrypt_content(b"hello").unwrap();
            assert_eq!(again.decrypt_content(&file).unwrap(), b"hello");
            let name = new.cryptor.encrypt_name(&DirId::root(), "a.txt").unwrap();
            assert_eq!(
                again.decrypt_full_name(&DirId::root(), &name.full).unwrap(),
                "a.txt"
            );
            assert_eq!(
                again.dir_path(&DirId::root()).unwrap(),
                new.cryptor.dir_path(&DirId::root()).unwrap()
            );
        }
    }

    #[test]
    fn unlock_fails_with_the_right_kind() {
        let a = VaultCryptor::create("pw", fast(CipherCombo::SivGcm)).unwrap();
        let b = VaultCryptor::create("pw", fast(CipherCombo::SivGcm)).unwrap();
        let unlock = |config: &str, masterkey: &str, password: &str| {
            VaultCryptor::unlock(config.as_bytes(), masterkey.as_bytes(), password)
                .unwrap_err()
                .kind()
        };
        assert_eq!(
            unlock(&a.vault_config, &a.masterkey, "wrong"),
            FormatErrorKind::WrongPassword
        );
        // The right password for the wrong vault's configuration: the keys
        // unwrap, and then the token does not verify.
        assert_eq!(
            unlock(&a.vault_config, &b.masterkey, "pw"),
            FormatErrorKind::Corrupt
        );
        assert_eq!(
            unlock("garbage", &a.masterkey, "pw"),
            FormatErrorKind::Corrupt
        );
        assert_eq!(
            unlock(&a.vault_config, "garbage", "pw"),
            FormatErrorKind::Corrupt
        );
    }

    #[test]
    fn a_hub_vault_is_refused_before_the_password_is_even_tried() {
        // The header says Hub; the master key file is nonsense. The answer
        // must be "unsupported", not "corrupt" and not "wrong password".
        let header = data_encoding::BASE64URL_NOPAD
            .encode(br#"{"kid":"hub+https://hub.example.com/api/vaults/x","alg":"HS256"}"#);
        let token = format!("{header}.e30.AAAA");
        let err = VaultCryptor::unlock(token.as_bytes(), b"garbage", "pw").unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Unsupported);
    }

    #[test]
    fn debug_output_names_no_keys() {
        let new = VaultCryptor::create("pw", fast(CipherCombo::SivGcm)).unwrap();
        let shown = format!("{new:?}");
        assert!(shown.contains("VaultCryptor"));
        assert!(!shown.contains("keys"));
        let (file, _) = new.cryptor.new_file().unwrap();
        assert_eq!(format!("{file:?}"), "FileCryptor { combo: SivGcm, .. }");
    }

    #[test]
    fn decrypt_full_name_wants_a_regular_name() {
        let new = VaultCryptor::create("pw", fast(CipherCombo::SivGcm)).unwrap();
        for bad in ["", "abc", "abc.c9s", "dirid.c9r", ".c9r"] {
            assert_eq!(
                new.cryptor
                    .decrypt_full_name(&DirId::root(), bad)
                    .unwrap_err()
                    .kind(),
                FormatErrorKind::Corrupt
            );
        }
    }
}
