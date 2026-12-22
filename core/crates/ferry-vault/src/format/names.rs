//! Names, folder IDs and where things are stored (SPEC §10.4).
//!
//! ```text
//! ciphertextName := base64url(aesSiv(cleartextName, parentDirId)) + ".c9r"
//! dirIdHash      := base32(sha1(aesSiv(dirId)))
//! dirPath        := "d/" + dirIdHash[0..2] + "/" + dirIdHash[2..32]
//! shortName      := base64url(sha1(ciphertextName)) + ".c9s"      when longer than the threshold
//! ```
//!
//! AES-SIV (RFC 5297) is keyed with the MAC master key followed by the
//! encryption master key. A name is bound to its parent folder's ID as
//! associated data, so an encrypted file cannot be moved to another folder
//! without the name failing to decrypt. A folder ID is encrypted with no
//! associated data at all.

use std::fmt;

use aes_siv::KeyInit as _;
use aes_siv::siv::Aes256Siv;
use data_encoding::{BASE32, BASE64URL};
use sha1::{Digest as _, Sha1};
use unicode_normalization::UnicodeNormalization as _;

use super::error::{FormatError, FormatResult};
use super::keys::MasterKeys;

/// The folder under a vault's root that holds every folder's contents.
pub const DATA_DIR: &str = "d";
/// The extension of an encrypted name.
pub const EXT_REGULAR: &str = ".c9r";
/// The extension of a shortened name.
pub const EXT_SHORTENED: &str = ".c9s";
/// Inside a folder's pointer: the file holding the folder's ID.
pub const DIR_FILE: &str = "dir.c9r";
/// Inside a link's node: the file holding the encrypted target.
pub const SYMLINK_FILE: &str = "symlink.c9r";
/// Inside a shortened node: the file holding the full encrypted name.
pub const NAME_FILE: &str = "name.c9s";
/// Inside a shortened file node: the file's encrypted contents.
pub const CONTENTS_FILE: &str = "contents.c9r";
/// Inside a folder's storage: the backup of the folder's own ID,
/// encrypted like a file (SPEC §10.4, "Create a folder").
pub const DIR_ID_BACKUP_FILE: &str = "dirid.c9r";

/// The longest folder ID the format allows, in bytes.
pub const MAX_DIR_ID_LEN: usize = 36;

/// AES-SIV adds a 16-byte synthetic IV to what it encrypts.
const SIV_TAG_LEN: usize = 16;

/// A folder's ID: the empty string for the root, otherwise up to 36 ASCII
/// characters, in practice a random UUID.
///
/// A folder ID is not secret from someone who can read the vault's files:
/// `dir.c9r` stores it in the clear. It is what binds names to their
/// folder.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DirId(String);

impl DirId {
    /// The root folder's ID: the empty string.
    #[must_use]
    pub const fn root() -> Self {
        Self(String::new())
    }

    /// A new random ID for a new folder.
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn generate() -> FormatResult<Self> {
        super::config::random_uuid().map(Self)
    }

    /// The ID stored in a `dir.c9r` file.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the bytes are empty, longer than 36, or not
    /// printable ASCII. An empty `dir.c9r` would alias the root folder,
    /// so it is refused.
    pub fn from_dir_file(bytes: &[u8]) -> FormatResult<Self> {
        if bytes.is_empty() {
            return Err(FormatError::corrupt("a folder's ID file is empty"));
        }
        Self::parse(bytes)
    }

    /// The ID recovered from a decrypted `dirid.c9r` backup, where the
    /// root's empty ID is legitimate.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the bytes are longer than 36 or not printable ASCII.
    pub fn from_backup(bytes: &[u8]) -> FormatResult<Self> {
        Self::parse(bytes)
    }

    fn parse(bytes: &[u8]) -> FormatResult<Self> {
        if bytes.len() > MAX_DIR_ID_LEN {
            return Err(FormatError::corrupt(
                "a folder ID is longer than 36 characters",
            ));
        }
        if !bytes.iter().all(|b| b.is_ascii_graphic()) {
            return Err(FormatError::corrupt("a folder ID is not printable ASCII"));
        }
        // ASCII was just checked, so this cannot fail; no unwrap all the same.
        String::from_utf8(bytes.to_vec())
            .map(Self)
            .map_err(|_| FormatError::corrupt("a folder ID is not printable ASCII"))
    }

    /// Whether this is the root folder's ID.
    #[must_use]
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The ID as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The ID as the bytes that go into `dir.c9r` and into AES-SIV.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Debug for DirId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DirId({:?})", self.0)
    }
}

/// What an entry inside a folder's storage is, judged by its stored name
/// alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoredName<'a> {
    /// `<base64url>.c9r`: an encrypted name. The stem is returned.
    Regular(&'a str),
    /// `<base64url of a SHA-1>.c9s`: a shortened name, whose full name is
    /// in the `name.c9s` inside it.
    Shortened,
    /// `dirid.c9r`: the folder's own ID backup. Not an entry.
    DirIdBackup,
    /// Anything else: not part of the vault. Sync services leave conflict
    /// copies and metadata files beside the real ones; they are skipped.
    Foreign,
}

impl<'a> StoredName<'a> {
    /// Classifies one stored name.
    #[must_use]
    pub fn classify(stored: &'a str) -> Self {
        if stored == DIR_ID_BACKUP_FILE {
            Self::DirIdBackup
        } else if let Some(stem) = stored.strip_suffix(EXT_REGULAR) {
            if stem.is_empty() {
                Self::Foreign
            } else {
                Self::Regular(stem)
            }
        } else if stored.len() > EXT_SHORTENED.len() && stored.ends_with(EXT_SHORTENED) {
            Self::Shortened
        } else {
            Self::Foreign
        }
    }
}

/// The name an entry is stored under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedName {
    /// The full encrypted name, `.c9r` included. When the name is
    /// shortened this is what `name.c9s` holds.
    pub full: String,
    /// The shortened name, `.c9s` included, when `full` is longer than
    /// the vault's threshold.
    pub shortened: Option<String>,
}

impl EncryptedName {
    /// The name of the entry in its parent folder's storage.
    #[must_use]
    pub fn stored(&self) -> &str {
        self.shortened.as_deref().unwrap_or(&self.full)
    }

    /// Whether the name is stored shortened.
    #[must_use]
    pub fn is_shortened(&self) -> bool {
        self.shortened.is_some()
    }
}

/// Encrypts and decrypts names and folder IDs with a vault's keys.
pub(crate) struct NameCipher<'a> {
    keys: &'a MasterKeys,
}

impl<'a> NameCipher<'a> {
    pub(crate) fn new(keys: &'a MasterKeys) -> Self {
        Self { keys }
    }

    fn siv(&self) -> FormatResult<Aes256Siv> {
        Aes256Siv::new_from_slice(self.keys.siv_key().as_slice())
            .map_err(|_| FormatError::corrupt("AES-SIV refused the key length"))
    }

    /// `"d/XX/YYYYYYYYYYYYYYYYYYYYYYYYYYYYYY"`: where a folder's entries
    /// are stored, relative to the vault's root.
    pub(crate) fn dir_path(&self, dir_id: &DirId) -> FormatResult<String> {
        let hash = self.dir_hash(dir_id)?;
        Ok(format!("{DATA_DIR}/{}/{}", &hash[..2], &hash[2..]))
    }

    /// The 32 Base32 characters a folder's storage path is made from.
    pub(crate) fn dir_hash(&self, dir_id: &DirId) -> FormatResult<String> {
        let no_headers: [&[u8]; 0] = [];
        let encrypted = self
            .siv()?
            .encrypt(no_headers, dir_id.as_bytes())
            .map_err(|_| FormatError::corrupt("AES-SIV refused a folder ID"))?;
        // SHA-1 is 20 bytes, which Base32 encodes as exactly 32 characters
        // with no padding.
        Ok(BASE32.encode(&Sha1::digest(&encrypted)))
    }

    /// Encrypts a cleartext name for a parent folder.
    pub(crate) fn encrypt(
        &self,
        parent: &DirId,
        name: &str,
        shortening_threshold: u32,
    ) -> FormatResult<EncryptedName> {
        check_cleartext_name(name).map_err(FormatError::invalid_name)?;
        let normalised: String = name.nfc().collect();
        let encrypted = self
            .siv()?
            .encrypt([parent.as_bytes()], normalised.as_bytes())
            .map_err(|_| FormatError::corrupt("AES-SIV refused a name"))?;
        let mut full = BASE64URL.encode(&encrypted);
        full.push_str(EXT_REGULAR);
        let threshold = usize::try_from(shortening_threshold).unwrap_or(usize::MAX);
        let shortened = (full.len() > threshold).then(|| shorten_name(&full));
        Ok(EncryptedName { full, shortened })
    }

    /// Decrypts the stem of a `.c9r` name (the part before the extension)
    /// for a parent folder.
    pub(crate) fn decrypt(&self, parent: &DirId, stem: &str) -> FormatResult<String> {
        let encrypted = BASE64URL
            .decode(stem.as_bytes())
            .map_err(|_| FormatError::corrupt("an encrypted name is not Base64 URL"))?;
        if encrypted.len() < SIV_TAG_LEN {
            return Err(FormatError::corrupt("an encrypted name is too short"));
        }
        let cleartext = self
            .siv()?
            .decrypt([parent.as_bytes()], &encrypted)
            .map_err(|_| {
                FormatError::corrupt(
                    "an encrypted name does not belong to this folder or was altered",
                )
            })?;
        let name = String::from_utf8(cleartext)
            .map_err(|_| FormatError::corrupt("a decrypted name is not UTF-8"))?;
        // An authentic name can still be hostile if whoever wrote the
        // vault was: nothing that could escape its folder gets past here.
        check_cleartext_name(&name).map_err(FormatError::corrupt)?;
        Ok(name)
    }
}

/// The shortened form of a full encrypted name (`.c9r` included):
/// `base64url(sha1(full)) + ".c9s"`.
#[must_use]
pub fn shorten_name(full: &str) -> String {
    let mut short = BASE64URL.encode(&Sha1::digest(full.as_bytes()));
    short.push_str(EXT_SHORTENED);
    short
}

/// What a cleartext name must be to live in a vault: one path component.
fn check_cleartext_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("a name in a vault is empty");
    }
    if name == "." || name == ".." {
        return Err("a name in a vault is \".\" or \"..\"");
    }
    if name.contains(['/', '\0']) {
        return Err("a name in a vault contains a slash or a NUL");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::format::FormatErrorKind;
    use crate::format::testutil::hex;

    fn keys() -> MasterKeys {
        MasterKeys::from_raw(&(0..64).collect::<Vec<u8>>()).unwrap()
    }

    #[test]
    fn rfc_5297_appendix_a_1_through_the_same_library() {
        // The RFC's example is AES-128-SIV; a vault uses the 256-bit
        // form of the same construction, tested below with Wycheproof.
        let key = hex("fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");
        let ad = hex("101112131415161718191a1b1c1d1e1f2021222324252627");
        let plaintext = hex("112233445566778899aabbccddee");
        let mut siv = aes_siv::siv::Aes128Siv::new_from_slice(&key).unwrap();
        let out = siv.encrypt([&ad], &plaintext).unwrap();
        assert_eq!(
            out,
            hex("85632d07c6e8f37f950acd320a2ecc9340c02b9690c4dc04daef7f6afe5c")
        );
        assert_eq!(siv.decrypt([&ad], &out).unwrap(), plaintext);
    }

    #[test]
    fn wycheproof_aes_siv_cmac_with_512_bit_keys() {
        // testvectors_v1/aes_siv_cmac_test.json from github.com/C2SP/wycheproof
        // (Apache-2.0), the keySize 512 group, reduced to the fields used.
        let vectors: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/data/wycheproof_aes_siv_cmac_512.json"
        ))
        .unwrap();
        let tests = vectors["tests"].as_array().unwrap();
        assert_eq!(tests.len(), 147);
        let (mut valid, mut invalid) = (0, 0);
        for t in tests {
            let id = t["tcId"].as_u64().unwrap();
            let field = |name: &str| hex(t[name].as_str().unwrap());
            let (key, aad, msg, ct) = (field("key"), field("aad"), field("msg"), field("ct"));
            let mut siv = Aes256Siv::new_from_slice(&key).unwrap();
            let decrypted = siv.decrypt([&aad], &ct);
            match t["result"].as_str().unwrap() {
                "valid" => {
                    assert_eq!(siv.encrypt([&aad], &msg).unwrap(), ct, "tcId {id}");
                    assert_eq!(decrypted.unwrap(), msg, "tcId {id}");
                    valid += 1;
                }
                "invalid" => {
                    assert!(decrypted.is_err(), "tcId {id} must not decrypt");
                    invalid += 1;
                }
                other => panic!("tcId {id}: unknown result {other}"),
            }
        }
        assert_eq!((valid, invalid), (39, 108));
    }

    #[test]
    fn the_siv_key_is_the_mac_key_then_the_encryption_key() {
        let keys = keys();
        let raw = keys.to_raw();
        let mut rfc_order = raw[32..].to_vec();
        rfc_order.extend_from_slice(&raw[..32]);
        let mut siv = Aes256Siv::new_from_slice(&rfc_order).unwrap();
        let direct = siv.encrypt([b"parent".as_slice()], b"name").unwrap();
        let parent = DirId::from_dir_file(b"parent").unwrap();
        let ours = NameCipher::new(&keys)
            .encrypt(&parent, "name", 220)
            .unwrap();
        assert_eq!(ours.full, format!("{}.c9r", BASE64URL.encode(&direct)));
    }

    #[test]
    fn names_round_trip_and_are_deterministic() {
        let keys = keys();
        let cipher = NameCipher::new(&keys);
        let parent = DirId::generate().unwrap();
        for name in [
            "a",
            "File.txt",
            "with space",
            "日本語のファイル名.txt",
            "🚢 ferry",
            ".hidden",
        ] {
            let enc = cipher.encrypt(&parent, name, 220).unwrap();
            assert!(enc.full.ends_with(".c9r"));
            assert!(!enc.is_shortened());
            assert_eq!(enc, cipher.encrypt(&parent, name, 220).unwrap());
            let StoredName::Regular(stem) = StoredName::classify(enc.stored()) else {
                panic!("not a regular name")
            };
            assert_eq!(cipher.decrypt(&parent, stem).unwrap(), name);
        }
    }

    #[test]
    fn names_are_normalised_to_form_c() {
        let keys = keys();
        let cipher = NameCipher::new(&keys);
        let root = DirId::root();
        let composed = cipher.encrypt(&root, "caf\u{e9}.txt", 220).unwrap();
        let decomposed = cipher.encrypt(&root, "cafe\u{301}.txt", 220).unwrap();
        assert_eq!(composed, decomposed);
        let stem = composed.full.strip_suffix(".c9r").unwrap();
        assert_eq!(cipher.decrypt(&root, stem).unwrap(), "caf\u{e9}.txt");
    }

    #[test]
    fn a_name_is_bound_to_its_parent_folder() {
        let keys = keys();
        let cipher = NameCipher::new(&keys);
        let (a, b) = (DirId::generate().unwrap(), DirId::generate().unwrap());
        let enc = cipher.encrypt(&a, "secret.txt", 220).unwrap();
        let stem = enc.full.strip_suffix(".c9r").unwrap();
        assert_ne!(enc, cipher.encrypt(&b, "secret.txt", 220).unwrap());
        assert_eq!(
            cipher.decrypt(&b, stem).unwrap_err().kind(),
            FormatErrorKind::Corrupt
        );
        assert_eq!(
            cipher.decrypt(&DirId::root(), stem).unwrap_err().kind(),
            FormatErrorKind::Corrupt
        );
    }

    #[test]
    fn a_tampered_name_is_corrupt() {
        let keys = keys();
        let cipher = NameCipher::new(&keys);
        let root = DirId::root();
        let enc = cipher.encrypt(&root, "document.pdf", 220).unwrap();
        let stem = enc.full.strip_suffix(".c9r").unwrap();
        let raw = BASE64URL.decode(stem.as_bytes()).unwrap();
        for i in 0..raw.len() {
            let mut changed = raw.clone();
            changed[i] ^= 0x01;
            let err = cipher
                .decrypt(&root, &BASE64URL.encode(&changed))
                .unwrap_err();
            assert_eq!(err.kind(), FormatErrorKind::Corrupt, "byte {i}");
        }
        for bad in [
            "",
            "AAAA",
            "not base64!",
            "AAAAAAAAAAAAAAAAAAAAAA==",
            &stem[..stem.len() - 4],
        ] {
            assert_eq!(
                cipher.decrypt(&root, bad).unwrap_err().kind(),
                FormatErrorKind::Corrupt
            );
        }
        // Another vault's keys.
        let other = MasterKeys::generate().unwrap();
        assert!(NameCipher::new(&other).decrypt(&root, stem).is_err());
    }

    #[test]
    fn names_that_could_escape_a_folder_are_refused_both_ways() {
        let keys = keys();
        let cipher = NameCipher::new(&keys);
        let root = DirId::root();
        for bad in ["", ".", "..", "a/b", "/etc/passwd", "../up", "nul\0byte"] {
            let err = cipher.encrypt(&root, bad, 220).unwrap_err();
            assert_eq!(err.kind(), FormatErrorKind::InvalidName, "{bad:?}");
            // A hostile writer skips our check; build what they would store.
            let mut siv = Aes256Siv::new_from_slice(keys.siv_key().as_slice()).unwrap();
            let forged = siv.encrypt([root.as_bytes()], bad.as_bytes()).unwrap();
            let err = cipher
                .decrypt(&root, &BASE64URL.encode(&forged))
                .unwrap_err();
            assert_eq!(err.kind(), FormatErrorKind::Corrupt, "{bad:?}");
        }
        // And bytes that are not UTF-8 at all.
        let mut siv = Aes256Siv::new_from_slice(keys.siv_key().as_slice()).unwrap();
        let forged = siv.encrypt([root.as_bytes()], &[0xFF, 0xFE, 0x80]).unwrap();
        assert!(cipher.decrypt(&root, &BASE64URL.encode(&forged)).is_err());
    }

    #[test]
    fn folder_paths_have_the_documented_shape() {
        let keys = keys();
        let cipher = NameCipher::new(&keys);
        for id in [
            DirId::root(),
            DirId::generate().unwrap(),
            DirId::generate().unwrap(),
        ] {
            let hash = cipher.dir_hash(&id).unwrap();
            assert_eq!(hash.len(), 32);
            assert!(
                hash.bytes()
                    .all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b))
            );
            let path = cipher.dir_path(&id).unwrap();
            assert_eq!(path, format!("d/{}/{}", &hash[..2], &hash[2..]));
            assert_eq!(path.len(), "d/".len() + 2 + "/".len() + 30);
            assert_eq!(path, cipher.dir_path(&id).unwrap());
        }
        assert_ne!(
            cipher.dir_hash(&DirId::root()).unwrap(),
            NameCipher::new(&MasterKeys::generate().unwrap())
                .dir_hash(&DirId::root())
                .unwrap()
        );
    }

    #[test]
    fn long_names_are_shortened_at_exactly_the_threshold() {
        let keys = keys();
        let cipher = NameCipher::new(&keys);
        let root = DirId::root();
        // Encrypted length is 4*ceil((n+16)/3) + 4, so n = 146 gives 220
        // and n = 147 gives 224.
        let at = cipher.encrypt(&root, &"a".repeat(146), 220).unwrap();
        assert_eq!(at.full.len(), 220);
        assert!(!at.is_shortened());
        let over = cipher.encrypt(&root, &"a".repeat(147), 220).unwrap();
        assert_eq!(over.full.len(), 224);
        let short = over.shortened.clone().unwrap();
        assert_eq!(over.stored(), short);
        // base64url of 20 bytes is 28 characters, plus ".c9s".
        assert_eq!(short.len(), 32);
        assert!(short.ends_with(".c9s"));
        assert_eq!(short, shorten_name(&over.full));
        assert_eq!(StoredName::classify(&short), StoredName::Shortened);
        // A lower threshold shortens sooner.
        assert!(
            cipher
                .encrypt(&root, "short.txt", 20)
                .unwrap()
                .is_shortened()
        );
        assert!(
            !cipher
                .encrypt(&root, "short.txt", u32::MAX)
                .unwrap()
                .is_shortened()
        );
    }

    #[test]
    fn stored_names_are_classified() {
        assert_eq!(StoredName::classify("abc.c9r"), StoredName::Regular("abc"));
        assert_eq!(StoredName::classify("abc.c9s"), StoredName::Shortened);
        assert_eq!(StoredName::classify("dirid.c9r"), StoredName::DirIdBackup);
        for foreign in [
            "",
            ".c9r",
            ".c9s",
            "abc",
            "abc.c9r.tmp",
            ".DS_Store",
            "abc (1).c9r.icloud",
            "abc.C9R",
        ] {
            assert_eq!(
                StoredName::classify(foreign),
                StoredName::Foreign,
                "{foreign:?}"
            );
        }
    }

    #[test]
    fn folder_ids_are_validated() {
        assert!(DirId::root().is_root());
        assert_eq!(DirId::root().as_str(), "");
        let id = DirId::generate().unwrap();
        assert_eq!(id.as_str().len(), 36);
        assert_eq!(DirId::from_dir_file(id.as_bytes()).unwrap(), id);
        assert_eq!(DirId::from_backup(b"").unwrap(), DirId::root());
        for bad in [
            &b""[..],
            &[b'a'; 37],
            b"has space",
            b"new\nline",
            &[0xC3, 0xA9],
            b"nul\0",
        ] {
            assert_eq!(
                DirId::from_dir_file(bad).unwrap_err().kind(),
                FormatErrorKind::Corrupt,
                "{bad:?}"
            );
        }
        assert!(DirId::from_backup(&[b'a'; 37]).is_err());
    }
}
