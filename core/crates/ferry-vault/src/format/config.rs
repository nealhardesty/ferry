//! `vault.cryptomator`: the signed settings file (SPEC §10.3 steps 1, 4
//! and 5).
//!
//! It is a JSON Web Token in compact form: `header.payload.signature`,
//! each part Base64 URL without padding. The header names where the key
//! comes from (`kid`) and the signature algorithm (`alg`: HS256, HS384 or
//! HS512). The signature is an HMAC over `header.payload`, keyed with the
//! 64-byte raw master key: the encryption key followed by the MAC key.
//!
//! Nothing in the payload is believed until the signature has been
//! checked. The header has to be read first, because it says where the
//! key is; [`VaultConfig::peek`] returns only that.

use data_encoding::BASE64URL_NOPAD;
use hmac::{Hmac, Mac as _};
use serde_json::{Map, Value};
use sha2::{Sha256, Sha384, Sha512};

use super::error::{FormatError, FormatResult};
use super::keys::{MasterKeys, random_bytes};
use super::masterkey::MASTERKEY_FILE_NAME;

/// The file's name in a vault's root.
pub const VAULT_CONFIG_FILE_NAME: &str = "vault.cryptomator";

/// The file a vault in the newer Unified Vault Format has instead. Ferry
/// does not read that format in version 1.0 (SPEC §10.8); the name is here
/// so the store layer can say so clearly.
pub const UVF_CONFIG_FILE_NAME: &str = "vault.uvf";

/// The one vault format this crate reads and writes.
pub const VAULT_FORMAT: u64 = 8;

/// The ciphertext name length above which the official apps shorten a
/// name (SPEC §10.4).
pub const DEFAULT_SHORTENING_THRESHOLD: u32 = 220;

/// A token larger than this is not a vault configuration. The real file is
/// about 300 bytes.
const MAX_TOKEN_LEN: usize = 16 * 1024;

const KEY_ID_MASTERKEY_FILE_SCHEME: &str = "masterkeyfile:";
const KEY_ID_HUB_PREFIX: &str = "hub+";

/// Which ciphers a vault uses for names and for contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CipherCombo {
    /// AES-SIV for names, AES-GCM for contents. The default for new
    /// vaults since 2021.
    SivGcm,
    /// AES-SIV for names, AES-CTR with HMAC-SHA256 for contents. Used by
    /// older vaults, and still what some are created with.
    SivCtrMac,
}

impl CipherCombo {
    /// The value of the `cipherCombo` claim.
    #[must_use]
    pub const fn claim(self) -> &'static str {
        match self {
            Self::SivGcm => "SIV_GCM",
            Self::SivCtrMac => "SIV_CTRMAC",
        }
    }

    fn from_claim(claim: &str) -> Option<Self> {
        match claim {
            "SIV_GCM" => Some(Self::SivGcm),
            "SIV_CTRMAC" => Some(Self::SivCtrMac),
            _ => None,
        }
    }
}

/// The signature algorithm of a vault configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignatureAlgorithm {
    /// HMAC with SHA-256. What the official apps write.
    Hs256,
    /// HMAC with SHA-384.
    Hs384,
    /// HMAC with SHA-512.
    Hs512,
}

impl SignatureAlgorithm {
    /// The value of the `alg` header.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hs256 => "HS256",
            Self::Hs384 => "HS384",
            Self::Hs512 => "HS512",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "HS256" => Some(Self::Hs256),
            "HS384" => Some(Self::Hs384),
            "HS512" => Some(Self::Hs512),
            _ => None,
        }
    }

    fn sign(self, key: &[u8], message: &[u8]) -> FormatResult<Vec<u8>> {
        fn bad_key<E>(_: E) -> FormatError {
            FormatError::corrupt("HMAC refused the key length")
        }
        Ok(match self {
            Self::Hs256 => <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key)
                .map_err(bad_key)?
                .chain_update(message)
                .finalize()
                .into_bytes()
                .to_vec(),
            Self::Hs384 => <Hmac<Sha384> as hmac::KeyInit>::new_from_slice(key)
                .map_err(bad_key)?
                .chain_update(message)
                .finalize()
                .into_bytes()
                .to_vec(),
            Self::Hs512 => <Hmac<Sha512> as hmac::KeyInit>::new_from_slice(key)
                .map_err(bad_key)?
                .chain_update(message)
                .finalize()
                .into_bytes()
                .to_vec(),
        })
    }

    /// Checks `signature` in constant time.
    fn verify(self, key: &[u8], message: &[u8], signature: &[u8]) -> FormatResult<()> {
        fn bad_key<E>(_: E) -> FormatError {
            FormatError::corrupt("HMAC refused the key length")
        }
        let ok = match self {
            Self::Hs256 => <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key)
                .map_err(bad_key)?
                .chain_update(message)
                .verify_slice(signature)
                .is_ok(),
            Self::Hs384 => <Hmac<Sha384> as hmac::KeyInit>::new_from_slice(key)
                .map_err(bad_key)?
                .chain_update(message)
                .verify_slice(signature)
                .is_ok(),
            Self::Hs512 => <Hmac<Sha512> as hmac::KeyInit>::new_from_slice(key)
                .map_err(bad_key)?
                .chain_update(message)
                .verify_slice(signature)
                .is_ok(),
        };
        if ok {
            Ok(())
        } else {
            Err(FormatError::corrupt(
                "the vault configuration's signature does not match this vault's keys",
            ))
        }
    }
}

/// Where a vault's keys come from, as its configuration's `kid` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySource {
    /// A master key file in the vault's root, unlocked with a password.
    /// The only source Ferry reads (SPEC §10.3).
    MasterkeyFile,
    /// The vault is managed by Cryptomator Hub. Not in version 1.0
    /// (SPEC §10.8).
    Hub,
    /// Anything else.
    Unknown,
}

/// What can be read from a vault configuration before its signature is
/// checked: only what is needed to find the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnverifiedConfig {
    /// Where the keys come from.
    pub key_source: KeySource,
    /// The signature algorithm the token claims.
    pub algorithm: SignatureAlgorithm,
}

impl UnverifiedConfig {
    /// Refuses every key source but the master key file, saying which it
    /// was (SPEC §10.3 step 5).
    ///
    /// # Errors
    ///
    /// `Unsupported` for a Hub-managed vault or an unknown key source.
    pub fn require_masterkey_file(&self) -> FormatResult<()> {
        match self.key_source {
            KeySource::MasterkeyFile => Ok(()),
            KeySource::Hub => Err(FormatError::unsupported(
                "this vault is managed by Cryptomator Hub, which Ferry does not support",
            )),
            KeySource::Unknown => Err(FormatError::unsupported(
                "this vault's keys come from a source Ferry does not know",
            )),
        }
    }
}

/// A vault's verified settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultConfig {
    /// The ciphers in use.
    pub cipher_combo: CipherCombo,
    /// Ciphertext names longer than this many characters, extension
    /// included, are stored shortened (SPEC §10.4).
    pub shortening_threshold: u32,
    /// The vault's random identifier (`jti`), a UUID.
    pub id: String,
}

struct Parts<'a> {
    signed: &'a str,
    header: Map<String, Value>,
    payload: &'a str,
    signature: Vec<u8>,
}

fn decode_part(part: &str, what: &'static str) -> FormatResult<Vec<u8>> {
    BASE64URL_NOPAD
        .decode(part.as_bytes())
        .map_err(|_| FormatError::corrupt(what))
}

fn split(token: &[u8]) -> FormatResult<Parts<'_>> {
    if token.len() > MAX_TOKEN_LEN {
        return Err(FormatError::corrupt(
            "the vault configuration is too large to be one",
        ));
    }
    let text = std::str::from_utf8(token)
        .map_err(|_| FormatError::corrupt("the vault configuration is not text"))?
        .trim_matches(|c: char| c.is_ascii_whitespace());
    let mut pieces = text.split('.');
    let (Some(header), Some(payload), Some(signature), None) =
        (pieces.next(), pieces.next(), pieces.next(), pieces.next())
    else {
        return Err(FormatError::corrupt(
            "the vault configuration is not a signed token",
        ));
    };
    let signed = &text[..header.len() + 1 + payload.len()];
    let header = decode_part(header, "the vault configuration's header is not Base64 URL")?;
    let header: Map<String, Value> = serde_json::from_slice(&header)
        .map_err(|_| FormatError::corrupt("the vault configuration's header is not JSON"))?;
    let signature = decode_part(
        signature,
        "the vault configuration's signature is not Base64 URL",
    )?;
    Ok(Parts {
        signed,
        header,
        payload,
        signature,
    })
}

fn peek_parts(parts: &Parts<'_>) -> FormatResult<UnverifiedConfig> {
    let algorithm = parts
        .header
        .get("alg")
        .and_then(Value::as_str)
        .ok_or_else(|| FormatError::corrupt("the vault configuration names no algorithm"))?;
    // "none", and every asymmetric algorithm, end here.
    let algorithm = SignatureAlgorithm::from_name(algorithm).ok_or_else(|| {
        FormatError::unsupported(
            "the vault configuration is signed with an algorithm other than HS256, HS384 or HS512",
        )
    })?;
    let key_id = parts
        .header
        .get("kid")
        .and_then(Value::as_str)
        .ok_or_else(|| FormatError::corrupt("the vault configuration names no key"))?;
    let key_source = if key_id.starts_with(KEY_ID_HUB_PREFIX) {
        KeySource::Hub
    } else if key_id.strip_prefix(KEY_ID_MASTERKEY_FILE_SCHEME) == Some(MASTERKEY_FILE_NAME) {
        KeySource::MasterkeyFile
    } else {
        KeySource::Unknown
    };
    Ok(UnverifiedConfig {
        key_source,
        algorithm,
    })
}

impl VaultConfig {
    /// Settings for a new vault: the given ciphers, the default
    /// shortening threshold and a fresh random identifier.
    ///
    /// # Errors
    ///
    /// `Random` when the system's generator fails.
    pub fn new(cipher_combo: CipherCombo) -> FormatResult<Self> {
        Ok(Self {
            cipher_combo,
            shortening_threshold: DEFAULT_SHORTENING_THRESHOLD,
            id: random_uuid()?,
        })
    }

    /// Reads where the key comes from, **without trusting anything**
    /// (SPEC §10.3 step 1).
    ///
    /// # Errors
    ///
    /// `Corrupt` when the bytes are not a signed token; `Unsupported` when
    /// the token is signed with anything but HS256, HS384 or HS512.
    pub fn peek(token: &[u8]) -> FormatResult<UnverifiedConfig> {
        peek_parts(&split(token)?)
    }

    /// Checks the signature with `keys`, then reads the settings
    /// (SPEC §10.3 steps 4 and 5).
    ///
    /// # Errors
    ///
    /// * `Corrupt` when the bytes are not a signed token, when the
    ///   signature does not match `keys`, or when a claim has the wrong
    ///   type.
    /// * `Unsupported` for a key source other than the master key file, a
    ///   format other than 8, or an unknown cipher choice.
    pub fn verify(token: &[u8], keys: &MasterKeys) -> FormatResult<Self> {
        let parts = split(token)?;
        let unverified = peek_parts(&parts)?;
        unverified.require_masterkey_file()?;
        unverified
            .algorithm
            .verify(&keys.to_raw(), parts.signed.as_bytes(), &parts.signature)?;

        // Only now is the payload worth reading.
        let payload = decode_part(
            parts.payload,
            "the vault configuration's payload is not Base64 URL",
        )?;
        let claims: Map<String, Value> = serde_json::from_slice(&payload)
            .map_err(|_| FormatError::corrupt("the vault configuration's payload is not JSON"))?;

        let format = claims
            .get("format")
            .and_then(Value::as_u64)
            .ok_or_else(|| FormatError::corrupt("the vault configuration states no format"))?;
        if format < VAULT_FORMAT {
            return Err(FormatError::unsupported(
                "this vault uses a format older than 8; open it once in Cryptomator to migrate it",
            ));
        }
        if format > VAULT_FORMAT {
            return Err(FormatError::unsupported(
                "this vault uses a format newer than 8, which Ferry does not read yet",
            ));
        }
        let cipher_combo = claims
            .get("cipherCombo")
            .and_then(Value::as_str)
            .ok_or_else(|| FormatError::corrupt("the vault configuration states no cipher"))?;
        let cipher_combo = CipherCombo::from_claim(cipher_combo).ok_or_else(|| {
            FormatError::unsupported("this vault uses a cipher choice Ferry does not know")
        })?;
        let shortening_threshold = match claims.get("shorteningThreshold") {
            None => DEFAULT_SHORTENING_THRESHOLD,
            Some(value) => value
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| {
                    FormatError::corrupt(
                        "the vault configuration's shortening threshold is not a number",
                    )
                })?,
        };
        let id = match claims.get("jti") {
            None => String::new(),
            Some(value) => value
                .as_str()
                .ok_or_else(|| FormatError::corrupt("the vault configuration's ID is not text"))?
                .to_owned(),
        };
        Ok(Self {
            cipher_combo,
            shortening_threshold,
            id,
        })
    }

    /// Signs these settings with `keys` and returns the text of
    /// `vault.cryptomator`, as the official apps write it: HS256, and a
    /// key ID naming `masterkey.cryptomator`.
    ///
    /// # Errors
    ///
    /// `Corrupt` only if HMAC refuses a 64-byte key, which it does not.
    pub fn sign(&self, keys: &MasterKeys) -> FormatResult<String> {
        self.sign_with(keys, SignatureAlgorithm::Hs256)
    }

    /// As [`sign`](Self::sign), with a chosen algorithm.
    ///
    /// # Errors
    ///
    /// As [`sign`](Self::sign).
    pub fn sign_with(
        &self,
        keys: &MasterKeys,
        algorithm: SignatureAlgorithm,
    ) -> FormatResult<String> {
        // Written by hand so the field order is fixed and nothing but
        // these fields can appear. Every value is ours or validated.
        let header = format!(
            "{{\"kid\":\"{KEY_ID_MASTERKEY_FILE_SCHEME}{MASTERKEY_FILE_NAME}\",\"typ\":\"JWT\",\"alg\":\"{}\"}}",
            algorithm.name()
        );
        let payload = serde_json::json!({
            "jti": self.id,
            "format": VAULT_FORMAT,
            "cipherCombo": self.cipher_combo.claim(),
            "shorteningThreshold": self.shortening_threshold,
        })
        .to_string();
        let mut token = BASE64URL_NOPAD.encode(header.as_bytes());
        token.push('.');
        token.push_str(&BASE64URL_NOPAD.encode(payload.as_bytes()));
        let signature = algorithm.sign(&keys.to_raw(), token.as_bytes())?;
        token.push('.');
        token.push_str(&BASE64URL_NOPAD.encode(&signature));
        Ok(token)
    }
}

/// A random version 4 UUID in its usual text form (RFC 9562 §5.4).
pub(crate) fn random_uuid() -> FormatResult<String> {
    let mut b = [0u8; 16];
    random_bytes(&mut b)?;
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let hex = data_encoding::HEXLOWER.encode(&b);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::format::FormatErrorKind;

    fn keys() -> MasterKeys {
        MasterKeys::from_raw(&(0..64).collect::<Vec<u8>>()).unwrap()
    }

    /// A token with the given header and payload JSON, signed with `key`.
    fn forge(header: &str, payload: &str, alg: SignatureAlgorithm, key: &[u8]) -> String {
        let mut token = BASE64URL_NOPAD.encode(header.as_bytes());
        token.push('.');
        token.push_str(&BASE64URL_NOPAD.encode(payload.as_bytes()));
        let signature = alg.sign(key, token.as_bytes()).unwrap();
        token.push('.');
        token.push_str(&BASE64URL_NOPAD.encode(&signature));
        token
    }

    const HEADER: &str =
        r#"{"kid":"masterkeyfile:masterkey.cryptomator","typ":"JWT","alg":"HS256"}"#;
    const PAYLOAD: &str =
        r#"{"format":8,"shorteningThreshold":220,"jti":"x","cipherCombo":"SIV_GCM"}"#;

    #[test]
    fn rfc_7515_appendix_a_1_hs256_signature() {
        let key = BASE64URL_NOPAD
            .decode(
                b"AyM1SysPpbyDfgZld3umj1qzKObwVMkoqQ-EstJQLr_T-1qS0gZH75aKtMN3Yj0iPS4hcgUuTwjAzZr1Z9CAow",
            )
            .unwrap();
        let signing_input = "eyJ0eXAiOiJKV1QiLA0KICJhbGciOiJIUzI1NiJ9.\
            eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19yb290Ijp0cnVlfQ";
        let signature = SignatureAlgorithm::Hs256
            .sign(&key, signing_input.as_bytes())
            .unwrap();
        assert_eq!(
            BASE64URL_NOPAD.encode(&signature),
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
        );
        SignatureAlgorithm::Hs256
            .verify(&key, signing_input.as_bytes(), &signature)
            .unwrap();
    }

    #[test]
    fn rfc_4231_test_case_2_for_all_three_hashes() {
        let key = b"Jefe";
        let data = b"what do ya want for nothing?";
        let expected = [
            (
                SignatureAlgorithm::Hs256,
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            ),
            (
                SignatureAlgorithm::Hs384,
                "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e\
                 8e2240ca5e69e2c78b3239ecfab21649",
            ),
            (
                SignatureAlgorithm::Hs512,
                "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea250554\
                 9758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737",
            ),
        ];
        for (alg, hex) in expected {
            let tag = alg.sign(key, data).unwrap();
            assert_eq!(data_encoding::HEXLOWER.encode(&tag), hex, "{alg:?}");
        }
    }

    #[test]
    fn the_example_from_the_cryptomator_documentation_is_read() {
        // docs.cryptomator.org/security/architecture, "Vault Configuration".
        // Its master key is not published, so only the unverified part
        // can be checked here.
        let token = "eyJraWQiOiJtYXN0ZXJrZXlmaWxlOm1hc3RlcmtleS5jcnlwdG9tYXRvciIsInR5cCI6IkpXVCIsImFsZyI6IkhTMjU2In0.eyJmb3JtYXQiOjgsInNob3J0ZW5pbmdUaHJlc2hvbGQiOjIyMCwianRpIjoiY2U5NzZmN2EtN2I5Mi00Y2MwLWI0YzEtYzc0YTZhYTE3Y2Y1IiwiY2lwaGVyQ29tYm8iOiJTSVZfQ1RSTUFDIn0.IJlu4dHb3fqB2fAk9lf8G8zyEXc7OLB-5m9aNxOEXIQ";
        let peeked = VaultConfig::peek(token.as_bytes()).unwrap();
        assert_eq!(peeked.key_source, KeySource::MasterkeyFile);
        assert_eq!(peeked.algorithm, SignatureAlgorithm::Hs256);
        // And with the wrong keys it does not verify.
        let err = VaultConfig::verify(token.as_bytes(), &keys()).unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Corrupt);
    }

    #[test]
    fn sign_then_verify_round_trips_with_every_algorithm_and_cipher() {
        for alg in [
            SignatureAlgorithm::Hs256,
            SignatureAlgorithm::Hs384,
            SignatureAlgorithm::Hs512,
        ] {
            for combo in [CipherCombo::SivGcm, CipherCombo::SivCtrMac] {
                let config = VaultConfig::new(combo).unwrap();
                let token = config.sign_with(&keys(), alg).unwrap();
                assert_eq!(VaultConfig::peek(token.as_bytes()).unwrap().algorithm, alg);
                assert_eq!(
                    VaultConfig::verify(token.as_bytes(), &keys()).unwrap(),
                    config
                );
                // A trailing newline, as an editor might add, is tolerated.
                let with_newline = format!("{token}\n");
                assert_eq!(
                    VaultConfig::verify(with_newline.as_bytes(), &keys()).unwrap(),
                    config
                );
            }
        }
    }

    #[test]
    fn the_signing_key_is_the_encryption_key_then_the_mac_key() {
        let raw: Vec<u8> = (0..64).collect();
        let token = forge(HEADER, PAYLOAD, SignatureAlgorithm::Hs256, &raw);
        VaultConfig::verify(token.as_bytes(), &keys()).unwrap();
        let mut swapped = raw[32..].to_vec();
        swapped.extend_from_slice(&raw[..32]);
        let token = forge(HEADER, PAYLOAD, SignatureAlgorithm::Hs256, &swapped);
        assert!(VaultConfig::verify(token.as_bytes(), &keys()).is_err());
    }

    #[test]
    fn a_token_signed_with_another_vaults_keys_is_corrupt() {
        let token = VaultConfig::new(CipherCombo::SivGcm)
            .unwrap()
            .sign(&keys())
            .unwrap();
        let other = MasterKeys::generate().unwrap();
        let err = VaultConfig::verify(token.as_bytes(), &other).unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Corrupt);
    }

    #[test]
    fn any_changed_character_fails_verification() {
        let token = VaultConfig::new(CipherCombo::SivGcm)
            .unwrap()
            .sign(&keys())
            .unwrap();
        let bytes = token.as_bytes();
        for i in 0..bytes.len() {
            let mut changed = bytes.to_vec();
            changed[i] = if changed[i] == b'A' { b'B' } else { b'A' };
            assert!(
                VaultConfig::verify(&changed, &keys()).is_err(),
                "position {i}"
            );
        }
    }

    #[test]
    fn a_payload_swapped_under_a_valid_signature_is_refused() {
        // The classic downgrade: keep the signature, change the claims.
        let token = VaultConfig::new(CipherCombo::SivGcm)
            .unwrap()
            .sign(&keys())
            .unwrap();
        let mut parts: Vec<&str> = token.split('.').collect();
        let evil = BASE64URL_NOPAD.encode(
            br#"{"format":8,"shorteningThreshold":220,"jti":"x","cipherCombo":"SIV_CTRMAC"}"#,
        );
        parts[1] = &evil;
        let err = VaultConfig::verify(parts.join(".").as_bytes(), &keys()).unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Corrupt);
    }

    #[test]
    fn unsigned_and_asymmetric_tokens_are_unsupported() {
        for alg in ["none", "None", "RS256", "ES256", "HS1", ""] {
            let header =
                format!(r#"{{"kid":"masterkeyfile:masterkey.cryptomator","alg":"{alg}"}}"#);
            let mut token = forge(
                &header,
                PAYLOAD,
                SignatureAlgorithm::Hs256,
                &keys().to_raw(),
            );
            assert_eq!(
                VaultConfig::peek(token.as_bytes()).unwrap_err().kind(),
                FormatErrorKind::Unsupported,
                "{alg}"
            );
            assert_eq!(
                VaultConfig::verify(token.as_bytes(), &keys())
                    .unwrap_err()
                    .kind(),
                FormatErrorKind::Unsupported,
                "{alg}"
            );
            // The "alg: none" attack proper: no signature at all.
            token.truncate(token.rfind('.').unwrap() + 1);
            assert!(
                VaultConfig::verify(token.as_bytes(), &keys()).is_err(),
                "{alg}"
            );
        }
    }

    #[test]
    fn an_empty_signature_is_refused() {
        let token = forge(HEADER, PAYLOAD, SignatureAlgorithm::Hs256, &keys().to_raw());
        let unsigned = &token[..=token.rfind('.').unwrap()];
        let err = VaultConfig::verify(unsigned.as_bytes(), &keys()).unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Corrupt);
    }

    #[test]
    fn a_truncated_signature_is_refused() {
        let token = forge(HEADER, PAYLOAD, SignatureAlgorithm::Hs256, &keys().to_raw());
        // Drop whole bytes so the Base64 stays well formed.
        let cut = &token[..token.len() - 4];
        let err = VaultConfig::verify(cut.as_bytes(), &keys()).unwrap_err();
        assert_eq!(err.kind(), FormatErrorKind::Corrupt);
    }

    #[test]
    fn hub_and_unknown_key_sources_are_unsupported() {
        let cases = [
            (
                "hub+https://hub.example.com/api/vaults/bb36d67c",
                KeySource::Hub,
            ),
            ("masterkeyfile:other.cryptomator", KeySource::Unknown),
            ("masterkeyfile:../masterkey.cryptomator", KeySource::Unknown),
            ("masterkeyfile:/etc/passwd", KeySource::Unknown),
            ("masterkey.cryptomator", KeySource::Unknown),
            ("", KeySource::Unknown),
        ];
        for (kid, expected) in cases {
            let header = format!(r#"{{"kid":"{kid}","typ":"JWT","alg":"HS256"}}"#);
            let token = forge(
                &header,
                PAYLOAD,
                SignatureAlgorithm::Hs256,
                &keys().to_raw(),
            );
            let peeked = VaultConfig::peek(token.as_bytes()).unwrap();
            assert_eq!(peeked.key_source, expected, "{kid}");
            assert_eq!(
                peeked.require_masterkey_file().unwrap_err().kind(),
                FormatErrorKind::Unsupported
            );
            assert_eq!(
                VaultConfig::verify(token.as_bytes(), &keys())
                    .unwrap_err()
                    .kind(),
                FormatErrorKind::Unsupported,
                "{kid}"
            );
        }
    }

    fn verify_payload(payload: &str) -> FormatResult<VaultConfig> {
        let token = forge(HEADER, payload, SignatureAlgorithm::Hs256, &keys().to_raw());
        VaultConfig::verify(token.as_bytes(), &keys())
    }

    #[test]
    fn other_formats_and_ciphers_are_unsupported_even_when_correctly_signed() {
        let unsupported = [
            r#"{"format":7,"cipherCombo":"SIV_CTRMAC"}"#,
            r#"{"format":6,"cipherCombo":"SIV_CTRMAC"}"#,
            r#"{"format":0,"cipherCombo":"SIV_GCM"}"#,
            r#"{"format":9,"cipherCombo":"SIV_GCM"}"#,
            r#"{"format":8,"cipherCombo":"SIV_CHACHA"}"#,
            r#"{"format":8,"cipherCombo":"siv_gcm"}"#,
            r#"{"format":8,"cipherCombo":""}"#,
        ];
        for payload in unsupported {
            assert_eq!(
                verify_payload(payload).unwrap_err().kind(),
                FormatErrorKind::Unsupported,
                "{payload}"
            );
        }
    }

    #[test]
    fn malformed_claims_are_corrupt() {
        let corrupt = [
            r"{}",
            r#"{"cipherCombo":"SIV_GCM"}"#,
            r#"{"format":"8","cipherCombo":"SIV_GCM"}"#,
            r#"{"format":8.5,"cipherCombo":"SIV_GCM"}"#,
            r#"{"format":-8,"cipherCombo":"SIV_GCM"}"#,
            r#"{"format":8}"#,
            r#"{"format":8,"cipherCombo":7}"#,
            r#"{"format":8,"cipherCombo":"SIV_GCM","shorteningThreshold":"220"}"#,
            r#"{"format":8,"cipherCombo":"SIV_GCM","shorteningThreshold":-1}"#,
            r#"{"format":8,"cipherCombo":"SIV_GCM","shorteningThreshold":99999999999}"#,
            r#"{"format":8,"cipherCombo":"SIV_GCM","jti":5}"#,
            r"[8]",
            r"not json",
        ];
        for payload in corrupt {
            assert_eq!(
                verify_payload(payload).unwrap_err().kind(),
                FormatErrorKind::Corrupt,
                "{payload}"
            );
        }
    }

    #[test]
    fn missing_optional_claims_take_their_defaults() {
        let config = verify_payload(r#"{"format":8,"cipherCombo":"SIV_CTRMAC"}"#).unwrap();
        assert_eq!(config.cipher_combo, CipherCombo::SivCtrMac);
        assert_eq!(config.shortening_threshold, 220);
        assert_eq!(config.id, "");
        let config = verify_payload(
            r#"{"format":8,"cipherCombo":"SIV_GCM","shorteningThreshold":100,"extra":true}"#,
        )
        .unwrap();
        assert_eq!(config.shortening_threshold, 100);
    }

    #[test]
    fn things_that_are_not_tokens_are_corrupt() {
        let big = "a".repeat(MAX_TOKEN_LEN + 1);
        let cases: [&[u8]; 9] = [
            b"",
            b"a",
            b"a.b",
            b"a.b.c.d",
            b"..",
            b"!!!.###.$$$",
            &[0xFF, 0xFE, b'.', b'.', b'.'],
            b"e30.e30.",
            big.as_bytes(),
        ];
        for case in cases {
            assert_eq!(
                VaultConfig::verify(case, &keys()).unwrap_err().kind(),
                FormatErrorKind::Corrupt,
                "{:?}",
                String::from_utf8_lossy(&case[..case.len().min(20)])
            );
            assert!(VaultConfig::peek(case).is_err());
        }
    }

    #[test]
    fn a_random_uuid_has_the_version_4_shape() {
        for _ in 0..50 {
            let id = random_uuid().unwrap();
            assert_eq!(id.len(), 36);
            let bytes = id.as_bytes();
            for (i, b) in bytes.iter().enumerate() {
                if [8, 13, 18, 23].contains(&i) {
                    assert_eq!(*b, b'-');
                } else {
                    assert!(b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
                }
            }
            assert_eq!(bytes[14], b'4');
            assert!(matches!(bytes[19], b'8' | b'9' | b'a' | b'b'));
        }
    }
}
