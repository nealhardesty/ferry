//! Keys: the computer's, and the person's own (SPEC §8.12).

use std::fmt;
use std::sync::Arc;

use russh::keys::key::safe_rng;
use russh::keys::ssh_key::{self, LineEnding};
use russh::keys::{Algorithm, HashAlg, PrivateKey, PublicKey};
use zeroize::Zeroizing;

use crate::error::{Error, Reason, Result};

/// The key a computer shows to prove which one it is.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HostKey {
    /// The key as one line, for [`SshConfig::with_host_key`](super::SshConfig::with_host_key).
    pub key: String,
    /// `ED25519`, `ECDSA`, `RSA`.
    pub kind: String,
    /// `SHA256:…`, as `ssh` shows it.
    pub fingerprint: String,
}

impl HostKey {
    /// A public key from its one line, whoever's it is: to show its
    /// fingerprint. `None` when it is not one.
    #[must_use]
    pub fn read(line: &str) -> Option<Self> {
        Self::of(&PublicKey::from_openssh(line.trim()).ok()?).ok()
    }

    pub(super) fn of(key: &PublicKey) -> Result<Self> {
        let mut plain = key.clone();
        plain.set_comment("");
        Ok(Self {
            key: line(&plain)?,
            kind: kind(&key.algorithm()),
            fingerprint: fingerprint(key),
        })
    }
}

/// A key to sign in with.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SignInKey {
    /// The private half, without a passphrase, in OpenSSH's form.
    pub private_key: Zeroizing<String>,
    /// The public half, as one line.
    pub public_key: String,
    /// `SHA256:…`.
    pub fingerprint: String,
    /// `ED25519`, `ECDSA`, `RSA`.
    pub kind: String,
}

impl fmt::Debug for SignInKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignInKey")
            .field("private_key", &"***")
            .field("public_key", &self.public_key)
            .finish_non_exhaustive()
    }
}

/// Why the text of a private key could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum KeyProblem {
    /// It has a passphrase, and none was given.
    NeedsPassphrase,
    /// It has another passphrase.
    WrongPassphrase,
    /// It is not a private key, or not of a kind Ferry can sign with.
    Unreadable,
}

impl fmt::Display for KeyProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NeedsPassphrase => "the key has a passphrase",
            Self::WrongPassphrase => "that is not the key's passphrase",
            Self::Unreadable => "that is not a private key Ferry can read",
        })
    }
}

impl std::error::Error for KeyProblem {}

fn line(key: &PublicKey) -> Result<String> {
    Ok(key
        .to_openssh()
        .map_err(|error| Error::internal("a public key could not be written").with_source(error))?
        .trim_end()
        .to_owned())
}

fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

fn kind(algorithm: &Algorithm) -> String {
    match algorithm {
        Algorithm::Ed25519 => "ED25519".to_owned(),
        Algorithm::Ecdsa { .. } => "ECDSA".to_owned(),
        Algorithm::Rsa { .. } => "RSA".to_owned(),
        other => other.as_str().to_owned(),
    }
}

fn pair(key: &PrivateKey) -> Result<SignInKey, KeyProblem> {
    Ok(SignInKey {
        private_key: key
            .to_openssh(LineEnding::LF)
            .map_err(|_| KeyProblem::Unreadable)?,
        public_key: line(key.public_key()).map_err(|_| KeyProblem::Unreadable)?,
        fingerprint: fingerprint(key.public_key()),
        kind: kind(&key.algorithm()),
    })
}

/// Makes a new Ed25519 key. `comment` ends its public line; line breaks in
/// it become spaces, because the line is one line of a file.
///
/// # Errors
///
/// `Internal` when the system gives no random numbers or the key cannot be
/// written.
pub fn make_key(comment: &str) -> Result<SignInKey> {
    let mut key = PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519)
        .map_err(|error| Error::internal("no key could be made").with_source(error))?;
    let comment: String = comment
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    key.set_comment(comment.trim());
    pair(&key).map_err(|error| Error::internal(error.to_string()))
}

/// Reads a private key: OpenSSH's form, PKCS#8, and the older PEM forms of
/// RSA and ECDSA keys.
///
/// # Errors
///
/// [`KeyProblem`].
pub fn read_key(text: &str, passphrase: Option<&str>) -> Result<SignInKey, KeyProblem> {
    let passphrase = passphrase.filter(|passphrase| !passphrase.is_empty());
    // Pasted text comes with spaces, a byte-order mark, other line breaks.
    let mut tidy = Zeroizing::new(String::with_capacity(text.len() + 1));
    for line in text.trim_start_matches('\u{feff}').split(['\n', '\r']) {
        let line = line.trim();
        if !line.is_empty() {
            tidy.push_str(line);
            tidy.push('\n');
            // The blank line after the headers of an old PEM file is not
            // needed by the reader, which skips what is not base64.
        }
    }
    let locked_pem = tidy.contains("BEGIN ENCRYPTED PRIVATE KEY")
        || (tidy.contains("Proc-Type:") && tidy.contains("ENCRYPTED"));
    let key = if tidy.contains("BEGIN OPENSSH PRIVATE KEY") {
        let key = PrivateKey::from_openssh(tidy.as_str()).map_err(|_| KeyProblem::Unreadable)?;
        if key.is_encrypted() {
            let passphrase = passphrase.ok_or(KeyProblem::NeedsPassphrase)?;
            key.decrypt(passphrase).map_err(|error| match error {
                ssh_key::Error::Crypto => KeyProblem::WrongPassphrase,
                // A wrong passphrase makes noise, which then does not read
                // as a key.
                _ => KeyProblem::WrongPassphrase,
            })?
        } else {
            key
        }
    } else if tidy.contains("BEGIN EC PRIVATE KEY") && locked_pem {
        // The library opens the old lock of RSA keys only.
        return Err(KeyProblem::Unreadable);
    } else if locked_pem {
        let passphrase = passphrase.ok_or(KeyProblem::NeedsPassphrase)?;
        // An old PEM file says which cipher it uses; the library reads one.
        if tidy.contains("DEK-Info:") && !tidy.contains("DEK-Info: AES-128-CBC,") {
            return Err(KeyProblem::Unreadable);
        }
        russh::keys::decode_secret_key(&tidy, Some(passphrase)).map_err(|error| match error {
            // Locked in a way Ferry cannot open, or opened and then not a key
            // it can use.
            russh::keys::Error::Pkcs8(pkcs8::Error::EncryptedPrivateKey(
                pkcs8::pkcs5::Error::UnsupportedAlgorithm { .. }
                | pkcs8::pkcs5::Error::NoPbes1CryptSupport
                | pkcs8::pkcs5::Error::AlgorithmParametersInvalid { .. },
            ))
            | russh::keys::Error::Spki(_)
            | russh::keys::Error::UnknownAlgorithm(_)
            | russh::keys::Error::UnsupportedKeyType { .. } => KeyProblem::Unreadable,
            _ => KeyProblem::WrongPassphrase,
        })?
    } else {
        russh::keys::decode_secret_key(&tidy, passphrase).map_err(|error| match error {
            russh::keys::Error::KeyIsEncrypted => KeyProblem::NeedsPassphrase,
            _ => KeyProblem::Unreadable,
        })?
    };
    // A key that lives in a piece of hardware has nothing here to sign with.
    match key.algorithm() {
        Algorithm::Ed25519 | Algorithm::Ecdsa { .. } | Algorithm::Rsa { .. } => pair(&key),
        _ => Err(KeyProblem::Unreadable),
    }
}

/// The key to sign in with, from the text a configuration holds.
pub(super) fn signing(text: &str) -> Result<Arc<PrivateKey>> {
    let key = PrivateKey::from_openssh(text)
        .ok()
        .filter(|key| !key.is_encrypted())
        .ok_or_else(|| Error::auth("the private key kept for this computer cannot be read"))?;
    Ok(Arc::new(key))
}

/// The computer's key, from the text a configuration holds.
pub(super) fn accepted(text: &str) -> Result<PublicKey> {
    PublicKey::from_openssh(text.trim()).map_err(|_| {
        // As if none were accepted: the way out is the same, to look at the
        // computer's key and accept it.
        Error::auth("the accepted key of this computer cannot be read")
            .with_reason(Reason::HostKeyUnknown)
    })
}

/// Our list of host key types with the accepted key's type first, so that a
/// computer with several keys shows the one that was accepted.
pub(super) fn ordered(all: &[Algorithm], accepted: Option<&PublicKey>) -> Vec<Algorithm> {
    let Some(accepted) = accepted else {
        return all.to_vec();
    };
    let same = |algorithm: &&Algorithm| match (algorithm, &accepted.algorithm()) {
        (Algorithm::Rsa { .. }, Algorithm::Rsa { .. }) => true,
        (one, other) => *one == other,
    };
    all.iter()
        .filter(same)
        .chain(all.iter().filter(|algorithm| !same(algorithm)))
        .cloned()
        .collect()
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::panic, clippy::print_stderr)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    /// Runs a tool people make keys with, so that no key is in the
    /// repository. `false`, loudly, where it is missing or cannot do this.
    fn runs(dir: &Path, command: &[&str]) -> bool {
        let out = Command::new(command[0])
            .current_dir(dir)
            .args(&command[1..])
            .output();
        let done = matches!(&out, Ok(out) if out.status.success());
        if !done {
            eprintln!("skipped: {command:?}: {out:?}");
        }
        done
    }

    /// Reads the key in `file` in every way it can arrive, and compares it
    /// with the public half as `ssh-keygen` has it.
    fn reads(dir: &Path, file: &str, pass: &str, shown: &str, public: &str) {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let key = read_key(&text, Some(pass)).unwrap_or_else(|problem| panic!("{file}: {problem}"));
        assert_eq!(key.kind, shown, "{file}");
        assert!(key.public_key.contains(public), "{file}");
        if !pass.is_empty() {
            for none in [None, Some("")] {
                let problem = read_key(&text, none).unwrap_err();
                assert_eq!(problem, KeyProblem::NeedsPassphrase, "{file}");
            }
            let problem = read_key(&text, Some("wrong")).unwrap_err();
            assert_eq!(problem, KeyProblem::WrongPassphrase, "{file}");
        }
        // What is kept opens without a passphrase, and is the same key.
        let again = read_key(&key.private_key, None).unwrap();
        assert_eq!(again.fingerprint, key.fingerprint);
        assert!(signing(&key.private_key).is_ok());
        // As it arrives from a clipboard.
        let pasted = format!("\u{feff}\n  {}  \n", text.replace('\n', "\r\n"));
        assert!(read_key(&pasted, Some(pass)).is_ok(), "{file} pasted");
    }

    #[test]
    fn keys_as_ssh_keygen_writes_them_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let kinds = [
            ("RFC4716", "ed25519", "256", "ED25519"),
            ("RFC4716", "ecdsa", "256", "ECDSA"),
            ("RFC4716", "ecdsa", "384", "ECDSA"),
            ("RFC4716", "ecdsa", "521", "ECDSA"),
            ("RFC4716", "rsa", "3072", "RSA"),
            ("PKCS8", "rsa", "2048", "RSA"),
            ("PEM", "rsa", "2048", "RSA"),
        ];
        for (form, kind, bits, shown) in kinds {
            for pass in ["", "two words"] {
                let file = format!("{form}-{kind}-{bits}-{}", pass.len());
                let made = runs(
                    dir,
                    &[
                        "ssh-keygen",
                        "-q",
                        "-t",
                        kind,
                        "-b",
                        bits,
                        "-m",
                        form,
                        "-N",
                        pass,
                        "-f",
                        &file,
                    ],
                );
                if made {
                    let public = std::fs::read_to_string(dir.join(format!("{file}.pub"))).unwrap();
                    reads(dir, &file, pass, shown, public.split(' ').nth(1).unwrap());
                }
            }
        }
    }

    #[test]
    fn an_old_ecdsa_key_is_read_and_a_locked_one_is_said_to_be_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let make = |pass: &str, file: &str| {
            runs(
                dir,
                &[
                    "ssh-keygen",
                    "-q",
                    "-t",
                    "ecdsa",
                    "-m",
                    "PEM",
                    "-N",
                    pass,
                    "-f",
                    file,
                ],
            )
        };
        if make("", "open") {
            let public = std::fs::read_to_string(dir.join("open.pub")).unwrap();
            reads(dir, "open", "", "ECDSA", public.split(' ').nth(1).unwrap());
        }
        if make("two words", "locked") {
            let text = std::fs::read_to_string(dir.join("locked")).unwrap();
            for pass in [None, Some("two words")] {
                assert_eq!(read_key(&text, pass), Err(KeyProblem::Unreadable));
            }
        }
    }

    #[test]
    fn keys_in_pkcs_8_as_openssl_writes_them_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let curve = |name: &str| format!("ec_paramgen_curve:{name}");
        for (kind, option, shown) in [
            ("ed25519", None, "ED25519"),
            ("EC", Some(curve("P-256")), "ECDSA"),
            ("EC", Some(curve("P-384")), "ECDSA"),
            ("EC", Some(curve("P-521")), "ECDSA"),
            ("RSA", None, "RSA"),
        ] {
            let file = format!(
                "{kind}-{}",
                option.as_deref().unwrap_or("").replace(':', "-")
            );
            let mut make = vec!["openssl", "genpkey", "-algorithm", kind, "-out", &file];
            if let Some(option) = &option {
                make.extend(["-pkeyopt", option, "-pkeyopt", "ec_param_enc:named_curve"]);
            }
            if !runs(dir, &make) {
                continue;
            }
            let key = read_key(&std::fs::read_to_string(dir.join(&file)).unwrap(), None)
                .unwrap_or_else(|problem| panic!("{file}: {problem}"));
            let public = key.public_key.split(' ').nth(1).unwrap().to_owned();
            reads(dir, &file, "", shown, &public);
            for cipher in ["aes-256-cbc", "des3"] {
                for hash in ["hmacWithSHA1", "hmacWithSHA256"] {
                    let locked = format!("{file}-{cipher}-{hash}");
                    let lock = [
                        "openssl",
                        "pkcs8",
                        "-topk8",
                        "-v2",
                        cipher,
                        "-v2prf",
                        hash,
                        "-in",
                        &file,
                        "-out",
                        &locked,
                        "-passout",
                        "pass:two words",
                    ];
                    if runs(dir, &lock) {
                        reads(dir, &locked, "two words", shown, &public);
                    }
                }
            }
        }
    }

    #[test]
    fn a_damaged_key_is_unreadable_and_not_a_wrong_passphrase() {
        let key = make_key("x").unwrap();
        let half = &key.private_key[..key.private_key.len() / 2];
        assert_eq!(read_key(half, None), Err(KeyProblem::Unreadable));
    }

    #[test]
    fn the_accepted_keys_type_is_asked_for_first() {
        let all = [
            Algorithm::Ed25519,
            Algorithm::Rsa {
                hash: Some(HashAlg::Sha512),
            },
            Algorithm::Rsa {
                hash: Some(HashAlg::Sha256),
            },
        ];
        let key = PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519).unwrap();
        assert_eq!(ordered(&all, None), all);
        assert_eq!(ordered(&all, Some(key.public_key())), all);
        let rsa = ssh_key::public::RsaPublicKey::new(
            ssh_key::Mpint::from_bytes(&[1, 0, 1]).unwrap(),
            ssh_key::Mpint::from_bytes(&[0x7f; 256]).unwrap(),
        )
        .unwrap();
        let rsa = PublicKey::from(ssh_key::public::KeyData::Rsa(rsa));
        let order = ordered(&all, Some(&rsa));
        assert_eq!(order.len(), 3);
        assert_eq!(order[2], Algorithm::Ed25519);
    }
}
