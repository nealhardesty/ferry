//! `masterkey.cryptomator`: the two master keys, wrapped with a key derived
//! from the password (SPEC §10.3 steps 2 and 3).
//!
//! ```text
//! kek            := scrypt(password, scryptSalt . pepper, scryptCostParam, scryptBlockSize, p = 1, 32 bytes)
//! primaryMasterKey := aesKeyWrap(encryptionMasterKey, kek)     RFC 3394
//! hmacMasterKey    := aesKeyWrap(macMasterKey, kek)
//! versionMac       := hmacSha256(macMasterKey, bigEndian32(version))
//! ```
//!
//! The password is UTF-8 in Normalization Form C. `version` is 999 in
//! format 8, where the real format number lives in `vault.cryptomator`.

use aes_kw::KwAes256;
use aes_kw::cipher::KeyInit as _;
use data_encoding::BASE64;
use hmac::{Hmac, Mac as _};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use unicode_normalization::UnicodeNormalization as _;
use zeroize::Zeroizing;

use super::error::{FormatError, FormatResult};
use super::keys::{KEY_LEN, MasterKeys, random_bytes};

/// The file's conventional name in a vault's root.
pub const MASTERKEY_FILE_NAME: &str = "masterkey.cryptomator";

/// The `version` every format 8 master key file carries. The field is
/// deprecated; the vault format is stated in `vault.cryptomator`.
pub const MASTERKEY_VERSION_FORMAT_8: u32 = 999;

/// The scrypt cost the official apps use: N = 2^15.
pub const DEFAULT_SCRYPT_COST: u32 = 32_768;

/// The scrypt block size the official apps use.
pub const DEFAULT_SCRYPT_BLOCK_SIZE: u32 = 8;

/// The most memory a master key file may make scrypt use: 256 MiB, eight
/// times what the official apps ask for. A file asking for more is
/// refused rather than obeyed, because the file is read before anything
/// in it is authenticated and a phone that tried would be killed.
pub const MAX_SCRYPT_MEMORY: u64 = 256 * 1024 * 1024;

const SALT_LEN: usize = 8;
const WRAPPED_KEY_LEN: usize = KEY_LEN + 8;

/// How the password is stretched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScryptParams {
    /// The CPU and memory cost N: a power of two greater than one.
    pub cost: u32,
    /// The block size r.
    pub block_size: u32,
}

impl Default for ScryptParams {
    fn default() -> Self {
        Self {
            cost: DEFAULT_SCRYPT_COST,
            block_size: DEFAULT_SCRYPT_BLOCK_SIZE,
        }
    }
}

impl ScryptParams {
    fn to_library(self) -> FormatResult<scrypt::Params> {
        if self.cost < 2 || !self.cost.is_power_of_two() {
            return Err(FormatError::corrupt(
                "the master key file's scrypt cost is not a power of two above one",
            ));
        }
        if self.block_size == 0 {
            return Err(FormatError::corrupt(
                "the master key file's scrypt block size is zero",
            ));
        }
        let memory = 128u64 * u64::from(self.cost) * u64::from(self.block_size);
        if memory > MAX_SCRYPT_MEMORY {
            return Err(FormatError::unsupported(
                "the master key file asks scrypt for more than 256 MiB of memory",
            ));
        }
        let log_n = u8::try_from(self.cost.trailing_zeros())
            .map_err(|_| FormatError::corrupt("the master key file's scrypt cost is too large"))?;
        scrypt::Params::new(log_n, self.block_size, 1).map_err(|_| {
            FormatError::corrupt("the master key file's scrypt parameters are invalid")
        })
    }
}

/// The JSON document, field for field.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MasterkeyJson {
    version: u32,
    scrypt_salt: String,
    scrypt_cost_param: u64,
    scrypt_block_size: u64,
    primary_master_key: String,
    hmac_master_key: String,
    version_mac: String,
}

/// Normalization Form C, as the official apps normalise a password before
/// stretching it.
fn normalised_password(password: &str) -> Zeroizing<String> {
    Zeroizing::new(password.nfc().collect())
}

/// Stretches `password` into `out` with scrypt, p = 1.
fn derive(
    password: &str,
    salt: &[u8],
    pepper: &[u8],
    params: ScryptParams,
    out: &mut [u8],
) -> FormatResult<()> {
    let library = params.to_library()?;
    let password = normalised_password(password);
    let mut salt_and_pepper = Vec::with_capacity(salt.len() + pepper.len());
    salt_and_pepper.extend_from_slice(salt);
    salt_and_pepper.extend_from_slice(pepper);
    scrypt::scrypt(password.as_bytes(), &salt_and_pepper, &library, out)
        .map_err(|_| FormatError::corrupt("scrypt refused the output length"))
}

fn derive_kek(
    password: &str,
    salt: &[u8],
    pepper: &[u8],
    params: ScryptParams,
) -> FormatResult<Zeroizing<[u8; KEY_LEN]>> {
    let mut kek = Zeroizing::new([0u8; KEY_LEN]);
    derive(password, salt, pepper, params, kek.as_mut_slice())?;
    Ok(kek)
}

fn version_mac(mac_key: &[u8; KEY_LEN], version: u32) -> FormatResult<Hmac<Sha256>> {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(mac_key)
        .map_err(|_| FormatError::corrupt("HMAC refused the key length"))?;
    mac.update(&version.to_be_bytes());
    Ok(mac)
}

fn decode_field(text: &str, what: &'static str) -> FormatResult<Vec<u8>> {
    BASE64
        .decode(text.as_bytes())
        .map_err(|_| FormatError::corrupt(what))
}

/// Unwraps the master keys from the bytes of `masterkey.cryptomator`.
///
/// `pepper` is appended to the stored salt. The official apps use an empty
/// pepper, and so does Ferry; the parameter exists because the format
/// allows one.
///
/// # Errors
///
/// * `WrongPassword` when the password does not unwrap the encryption key.
/// * `Corrupt` when the file is not the JSON the format describes, when
///   the second key does not unwrap, or when the version MAC is wrong.
/// * `Unsupported` when the file asks scrypt for more than
///   [`MAX_SCRYPT_MEMORY`].
pub fn unlock_masterkey(file: &[u8], password: &str, pepper: &[u8]) -> FormatResult<MasterKeys> {
    let json: MasterkeyJson = serde_json::from_slice(file)
        .map_err(|_| FormatError::corrupt("the master key file is not the expected JSON"))?;
    let params = ScryptParams {
        cost: u32::try_from(json.scrypt_cost_param).map_err(|_| {
            FormatError::unsupported("the master key file's scrypt cost is too large")
        })?,
        block_size: u32::try_from(json.scrypt_block_size).map_err(|_| {
            FormatError::unsupported("the master key file's scrypt block size is too large")
        })?,
    };
    let salt = decode_field(
        &json.scrypt_salt,
        "the master key file's salt is not Base64",
    )?;
    let wrapped_enc = decode_field(
        &json.primary_master_key,
        "the wrapped encryption key is not Base64",
    )?;
    let wrapped_mac = decode_field(&json.hmac_master_key, "the wrapped MAC key is not Base64")?;
    let stored_mac = decode_field(&json.version_mac, "the version MAC is not Base64")?;
    if wrapped_enc.len() != WRAPPED_KEY_LEN || wrapped_mac.len() != WRAPPED_KEY_LEN {
        return Err(FormatError::corrupt("a wrapped master key is not 40 bytes"));
    }

    let kek = derive_kek(password, &salt, pepper, params)?;
    let kw = KwAes256::new_from_slice(kek.as_slice())
        .map_err(|_| FormatError::corrupt("AES key wrap refused the key length"))?;

    // Both keys are wrapped with the same key, so the first failing means
    // the password is wrong, and the second failing alone means damage.
    let mut enc = Zeroizing::new([0u8; KEY_LEN]);
    kw.unwrap_key(&wrapped_enc, enc.as_mut_slice())
        .map_err(|_| FormatError::wrong_password())?;
    let mut mac = Zeroizing::new([0u8; KEY_LEN]);
    kw.unwrap_key(&wrapped_mac, mac.as_mut_slice())
        .map_err(|_| FormatError::corrupt("the MAC key does not unwrap with this password"))?;

    version_mac(&mac, json.version)?
        .verify_slice(&stored_mac)
        .map_err(|_| {
            FormatError::corrupt("the master key file's version does not match its MAC")
        })?;

    Ok(MasterKeys::from_parts(&enc, &mac))
}

/// Wraps `keys` under `password` and returns the text of a new
/// `masterkey.cryptomator`, with a fresh random salt.
///
/// # Errors
///
/// `Corrupt` when `params` are not valid scrypt parameters, `Unsupported`
/// when they ask for more than [`MAX_SCRYPT_MEMORY`], `Random` when the
/// system's generator fails.
pub fn seal_masterkey(
    keys: &MasterKeys,
    password: &str,
    pepper: &[u8],
    params: ScryptParams,
) -> FormatResult<String> {
    let mut salt = [0u8; SALT_LEN];
    random_bytes(&mut salt)?;
    let kek = derive_kek(password, &salt, pepper, params)?;
    let kw = KwAes256::new_from_slice(kek.as_slice())
        .map_err(|_| FormatError::corrupt("AES key wrap refused the key length"))?;
    let mut wrapped_enc = [0u8; WRAPPED_KEY_LEN];
    kw.wrap_key(keys.enc(), &mut wrapped_enc)
        .map_err(|_| FormatError::corrupt("AES key wrap refused the key"))?;
    let mut wrapped_mac = [0u8; WRAPPED_KEY_LEN];
    kw.wrap_key(keys.mac(), &mut wrapped_mac)
        .map_err(|_| FormatError::corrupt("AES key wrap refused the key"))?;
    let version = MASTERKEY_VERSION_FORMAT_8;
    let tag = version_mac(keys.mac(), version)?.finalize().into_bytes();

    let json = MasterkeyJson {
        version,
        scrypt_salt: BASE64.encode(&salt),
        scrypt_cost_param: u64::from(params.cost),
        scrypt_block_size: u64::from(params.block_size),
        primary_master_key: BASE64.encode(&wrapped_enc),
        hmac_master_key: BASE64.encode(&wrapped_mac),
        version_mac: BASE64.encode(&tag),
    };
    serde_json::to_string_pretty(&json)
        .map_err(|_| FormatError::corrupt("the master key file could not be written as JSON"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::format::FormatErrorKind;
    use crate::format::testutil::hex;

    /// Cheap parameters so the tests do not spend their time in scrypt.
    const FAST: ScryptParams = ScryptParams {
        cost: 2,
        block_size: 1,
    };

    #[test]
    fn rfc_3394_section_4_6_wraps_256_bits_with_a_256_bit_key() {
        let kek = hex("000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F");
        let key = hex("00112233445566778899AABBCCDDEEFF000102030405060708090A0B0C0D0E0F");
        let expected =
            hex("28C9F404C4B810F4CBCCB35CFB87F8263F5786E2D80ED326CBC7F0E71A99F43BFB988B9B7A02DD21");
        let kw = KwAes256::new_from_slice(&kek).unwrap();
        let mut wrapped = [0u8; 40];
        kw.wrap_key(&key, &mut wrapped).unwrap();
        assert_eq!(wrapped[..], expected[..]);
        let mut unwrapped = [0u8; 32];
        kw.unwrap_key(&wrapped, &mut unwrapped).unwrap();
        assert_eq!(unwrapped[..], key[..]);
        // One flipped bit fails the integrity check.
        wrapped[7] ^= 1;
        assert!(kw.unwrap_key(&wrapped, &mut unwrapped).is_err());
    }

    #[test]
    fn rfc_7914_section_12_scrypt_vectors() {
        let mut out = [0u8; 64];
        derive(
            "",
            b"",
            b"",
            ScryptParams {
                cost: 16,
                block_size: 1,
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(
            out[..],
            hex(
                "77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442\
                 fcd0069ded0948f8326a753a0fc81f17e8d3e0fb2e0d3628cf35e20c38d18906"
            )[..]
        );
        derive(
            "pleaseletmein",
            b"SodiumChloride",
            b"",
            ScryptParams {
                cost: 16_384,
                block_size: 8,
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(
            out[..],
            hex(
                "7023bdcb3afd7348461c06cd81fd38ebfda8fbba904f8e3ea9b543f6545da1f2\
                 d5432955613f0fcf62d49705242a9af9e61e85dc0d651e40dfcf017b45575887"
            )[..]
        );
        // The pepper is appended to the salt.
        let mut peppered = [0u8; 64];
        derive(
            "pleaseletmein",
            b"Sodium",
            b"Chloride",
            ScryptParams {
                cost: 16_384,
                block_size: 8,
            },
            &mut peppered,
        )
        .unwrap();
        assert_eq!(out, peppered);
    }

    #[test]
    fn seal_then_unlock_returns_the_same_keys() {
        let keys = MasterKeys::generate().unwrap();
        let file = seal_masterkey(&keys, "correct horse", b"", FAST).unwrap();
        let back = unlock_masterkey(file.as_bytes(), "correct horse", b"").unwrap();
        assert!(keys.same_as(&back));
        assert!(file.contains("\"version\": 999"));
        assert!(file.contains("\"scryptCostParam\": 2"));
    }

    #[test]
    fn a_wrong_password_is_a_wrong_password() {
        let keys = MasterKeys::generate().unwrap();
        let file = seal_masterkey(&keys, "correct horse", b"", FAST).unwrap();
        for wrong in ["", "Correct horse", "correct horse ", "battery staple"] {
            let err = unlock_masterkey(file.as_bytes(), wrong, b"").unwrap_err();
            assert_eq!(err.kind(), FormatErrorKind::WrongPassword, "{wrong:?}");
        }
        let err = unlock_masterkey(file.as_bytes(), "correct horse", b"pepper").unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::WrongPassword);
    }

    #[test]
    fn the_password_is_normalised_to_form_c() {
        let keys = MasterKeys::generate().unwrap();
        // "é" precomposed, then as "e" with a combining acute accent.
        let file = seal_masterkey(&keys, "caf\u{e9}", b"", FAST).unwrap();
        let back = unlock_masterkey(file.as_bytes(), "cafe\u{301}", b"").unwrap();
        assert!(keys.same_as(&back));
    }

    fn tampered(file: &str, field: &str, change: impl Fn(&mut serde_json::Value)) -> Vec<u8> {
        let mut json: serde_json::Value = serde_json::from_str(file).unwrap();
        change(json.get_mut(field).unwrap());
        serde_json::to_vec(&json).unwrap()
    }

    #[test]
    fn a_changed_version_fails_its_mac() {
        let keys = MasterKeys::generate().unwrap();
        let file = seal_masterkey(&keys, "pw", b"", FAST).unwrap();
        let downgraded = tampered(&file, "version", |v| *v = 7.into());
        let err = unlock_masterkey(&downgraded, "pw", b"").unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Corrupt);
    }

    #[test]
    fn a_damaged_mac_key_is_corrupt_not_a_wrong_password() {
        let keys = MasterKeys::generate().unwrap();
        let file = seal_masterkey(&keys, "pw", b"", FAST).unwrap();
        let other = seal_masterkey(&MasterKeys::generate().unwrap(), "other", b"", FAST).unwrap();
        let other: serde_json::Value = serde_json::from_str(&other).unwrap();
        let swapped = tampered(&file, "hmacMasterKey", |v| {
            *v = other["hmacMasterKey"].clone()
        });
        let err = unlock_masterkey(&swapped, "pw", b"").unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Corrupt);
    }

    #[test]
    fn malformed_files_are_corrupt() {
        let keys = MasterKeys::generate().unwrap();
        let file = seal_masterkey(&keys, "pw", b"", FAST).unwrap();
        let cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"not json".to_vec(),
            b"{}".to_vec(),
            b"[1,2,3]".to_vec(),
            file.as_bytes()[..file.len() / 2].to_vec(),
            tampered(&file, "scryptSalt", |v| *v = "***".into()),
            tampered(&file, "primaryMasterKey", |v| *v = "AAAA".into()),
            tampered(&file, "versionMac", |v| *v = "AAAA".into()),
            tampered(&file, "scryptCostParam", |v| *v = 3.into()),
            tampered(&file, "scryptCostParam", |v| *v = 0.into()),
            tampered(&file, "scryptCostParam", |v| *v = 1.into()),
            tampered(&file, "scryptBlockSize", |v| *v = 0.into()),
            tampered(&file, "scryptCostParam", |v| *v = (-4).into()),
            tampered(&file, "version", |v| *v = "999".into()),
        ];
        for (i, case) in cases.iter().enumerate() {
            let err = unlock_masterkey(case, "pw", b"").unwrap_err();
            assert_eq!(err.kind(), FormatErrorKind::Corrupt, "case {i}");
        }
    }

    #[test]
    fn a_file_demanding_enormous_memory_is_refused_before_any_work() {
        let keys = MasterKeys::generate().unwrap();
        let file = seal_masterkey(&keys, "pw", b"", FAST).unwrap();
        for (cost, block) in [
            (1u64 << 30, 8u64),
            (1 << 20, 64),
            (1 << 40, 8),
            (2, u64::MAX),
        ] {
            let mut json: serde_json::Value = serde_json::from_str(&file).unwrap();
            json["scryptCostParam"] = cost.into();
            json["scryptBlockSize"] = block.into();
            let err = unlock_masterkey(&serde_json::to_vec(&json).unwrap(), "pw", b"").unwrap_err();
            assert_eq!(err.kind(), FormatErrorKind::Unsupported, "{cost} {block}");
        }
        // The official parameters and four times as much are accepted.
        assert!(ScryptParams::default().to_library().is_ok());
        assert!(
            ScryptParams {
                cost: 1 << 17,
                block_size: 8
            }
            .to_library()
            .is_ok()
        );
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let keys = MasterKeys::generate().unwrap();
        let file = seal_masterkey(&keys, "pw", b"", FAST).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&file).unwrap();
        json["somethingNew"] = "x".into();
        let back = unlock_masterkey(&serde_json::to_vec(&json).unwrap(), "pw", b"").unwrap();
        assert!(keys.same_as(&back));
    }
}
