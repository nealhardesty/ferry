//! Where the command-line tool keeps secrets (SPEC §14.2, SPEC §25).
//!
//! The core never stores a secret: it hands each one to the app's secret
//! store under a name. On a phone that is the Keychain or the Keystore.
//! Here it is one of three, **chosen and never fallen back to silently**:
//!
//! * `keychain`: the macOS login keychain, through `/usr/bin/security`.
//!   The default on macOS.
//! * `file`: one file in the data directory, readable by its owner only.
//!   Not encrypted. For a server with no keyring; it must be asked for.
//! * `memory`: nothing is kept past this one command. For tests and for
//!   trying things.
//!
//! On anything but macOS there is no default: a command that needs a
//! secret fails and says how to choose.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use ferry_ffi::{ErrorKind, FerryError, MemorySecretStore, SecretStore};
use zeroize::Zeroizing;

/// Which secret store a command line asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Keychain,
    File,
    Memory,
    /// Nothing was chosen and this system has no default.
    Unchosen,
}

impl Choice {
    /// Reads `--secrets`, then `FERRY_SECRETS`, then the system's default.
    pub(crate) fn from(flag: Option<&str>, env: Option<&str>) -> Result<Self, String> {
        match flag.or(env).filter(|text| !text.is_empty()) {
            Some("keychain") if cfg!(target_os = "macos") => Ok(Self::Keychain),
            Some("keychain") => Err("the keychain store is only on macOS".to_owned()),
            Some("file") => Ok(Self::File),
            Some("memory") => Ok(Self::Memory),
            Some(other) => Err(format!(
                "'{other}' is not a secret store: keychain, file or memory"
            )),
            None if cfg!(target_os = "macos") => Ok(Self::Keychain),
            None => Ok(Self::Unchosen),
        }
    }

    /// The word for it, as given on the command line.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Keychain => "keychain",
            Self::File => "file",
            Self::Memory => "memory",
            Self::Unchosen => "none",
        }
    }

    /// Opens the store.
    pub(crate) fn open(self, data_dir: &Path) -> Arc<dyn SecretStore> {
        match self {
            Self::Keychain => Arc::new(Keychain::for_data_dir(data_dir)),
            Self::File => Arc::new(FileSecrets::new(data_dir.join(FILE_NAME))),
            Self::Memory => Arc::new(MemorySecretStore::default()),
            Self::Unchosen => Arc::new(Unchosen),
        }
    }
}

/// The file `--secrets file` keeps, in the data directory.
pub(crate) const FILE_NAME: &str = "secrets.json";

/// The store when none was chosen: every use says how to choose.
struct Unchosen;

fn unchosen() -> FerryError {
    FerryError::new(ErrorKind::Unsupported, "cli.secrets.unchosen")
        .with_message("no secret store was chosen, and this system has no default")
}

#[async_trait::async_trait]
impl SecretStore for Unchosen {
    async fn get(&self, _: String) -> Result<Option<String>, FerryError> {
        Err(unchosen())
    }
    async fn set(&self, _: String, _: String) -> Result<(), FerryError> {
        Err(unchosen())
    }
    async fn delete(&self, _: String) -> Result<(), FerryError> {
        Err(unchosen())
    }
}

/// Secrets in one file that only its owner can read.
///
/// The file is JSON, a flat object of name to value, written whole to a
/// new file and moved into place, so an interruption leaves the old file.
/// It is created with mode 0600, and a file found with wider permissions
/// is refused, the way `ssh` refuses a private key.
pub(crate) struct FileSecrets {
    path: PathBuf,
}

impl FileSecrets {
    pub(crate) const fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn io(&self, code: &str, error: &std::io::Error) -> FerryError {
        FerryError::from_io(code, &self.path, error)
    }

    fn read(&self) -> Result<BTreeMap<String, Zeroizing<String>>, FerryError> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => Zeroizing::new(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(BTreeMap::new());
            }
            Err(error) => return Err(self.io("cli.secrets.file.read", &error)),
        };
        self.check_private()?;
        let parsed: BTreeMap<String, String> = serde_json::from_str(&text).map_err(|_| {
            // Not the parser's message: it can quote the file.
            FerryError::new(ErrorKind::Corrupt, "cli.secrets.file.damaged")
                .with_path(self.path.to_string_lossy())
                .with_message("the secrets file is not what ferry wrote")
        })?;
        Ok(parsed
            .into_iter()
            .map(|(name, value)| (name, Zeroizing::new(value)))
            .collect())
    }

    #[cfg(unix)]
    fn check_private(&self) -> Result<(), FerryError> {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&self.path)
            .map_err(|error| self.io("cli.secrets.file.read", &error))?
            .permissions()
            .mode();
        if mode & 0o077 == 0 {
            Ok(())
        } else {
            Err(
                FerryError::new(ErrorKind::Permission, "cli.secrets.file.exposed")
                    .with_path(self.path.to_string_lossy())
                    .with_message(format!(
                        "the secrets file can be read by others (mode {:o}); run chmod 600 on it",
                        mode & 0o777
                    )),
            )
        }
    }

    #[cfg(not(unix))]
    fn check_private(&self) -> Result<(), FerryError> {
        Ok(())
    }

    fn write(&self, secrets: &BTreeMap<String, Zeroizing<String>>) -> Result<(), FerryError> {
        let plain: BTreeMap<&str, &str> = secrets
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let text = Zeroizing::new(
            serde_json::to_string_pretty(&plain)
                .map_err(|error| FerryError::internal("cli.secrets.file.write", error))?,
        );
        let mut partial = self.path.clone().into_os_string();
        partial.push(format!(".new-{}", std::process::id()));
        let partial = PathBuf::from(partial);
        let written = (|| {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&partial)?;
            file.write_all(text.as_bytes())?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            std::fs::rename(&partial, &self.path)
        })();
        written.map_err(|error| {
            let _ = std::fs::remove_file(&partial);
            self.io("cli.secrets.file.write", &error)
        })
    }
}

#[async_trait::async_trait]
impl SecretStore for FileSecrets {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        Ok(self
            .read()?
            .get(&name)
            .map(|value| value.as_str().to_owned()))
    }

    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        let mut secrets = self.read()?;
        secrets.insert(name, Zeroizing::new(value));
        self.write(&secrets)
    }

    async fn delete(&self, name: String) -> Result<(), FerryError> {
        let mut secrets = self.read()?;
        if secrets.remove(&name).is_some() {
            self.write(&secrets)?;
        }
        Ok(())
    }
}

/// Secrets in the macOS login keychain, through `/usr/bin/security`.
///
/// **A secret never appears in an argument list**, where `ps` would show
/// it: to store one, `security -i` is started and the command is written
/// to its standard input. Reading and deleting name the item only.
///
/// Each data directory gets its own service name, so two of them never
/// read each other's secrets: connection 1 of one is not connection 1 of
/// the other.
///
/// What this does not give: the items are created by `security`, so any
/// program running as the same user can read them by running `security`
/// too, without a prompt. They are encrypted at rest with the login
/// keychain and gone from every file ferry writes; they are not protected
/// from the user's own other programs.
pub(crate) struct Keychain {
    service: String,
}

const SECURITY: &str = "/usr/bin/security";

fn hex(bytes: &[u8]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(bytes.len() * 2));
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn unhex(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(text.len() / 2));
    for pair in text.as_bytes().chunks(2) {
        let pair = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(pair, 16).ok()?);
    }
    Some(out)
}

/// A short, stable name for a data directory (FNV-1a, 64 bits). Not a
/// secret and not security: only a way to keep two directories apart.
fn directory_tag(data_dir: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in data_dir.to_string_lossy().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

impl Keychain {
    pub(crate) fn for_data_dir(data_dir: &Path) -> Self {
        let absolute = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_owned());
        Self {
            service: format!("ferry-cli.{}", directory_tag(&absolute)),
        }
    }

    fn failed(code: &str, what: impl std::fmt::Display) -> FerryError {
        FerryError::new(ErrorKind::Locked, code)
            .with_message(format!("the keychain refused: {what}"))
    }

    /// Names are the core's (`vault.3.password`): letters, digits, dots.
    /// Anything else is refused before it reaches a command line.
    fn check_name(name: &str) -> Result<(), FerryError> {
        let fine = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        if fine {
            Ok(())
        } else {
            Err(FerryError::internal(
                "cli.secrets.keychain.name",
                "a secret's name has a character the keychain store does not take",
            ))
        }
    }
}

#[async_trait::async_trait]
impl SecretStore for Keychain {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        Self::check_name(&name)?;
        let output = Command::new(SECURITY)
            .args([
                "find-generic-password",
                "-a",
                &name,
                "-s",
                &self.service,
                "-w",
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|error| Self::failed("cli.secrets.keychain.run", error))?;
        if !output.status.success() {
            // 44 is errSecItemNotFound as `security` reports it.
            return if output.status.code() == Some(44) {
                Ok(None)
            } else {
                Err(Self::failed(
                    "cli.secrets.keychain.read",
                    String::from_utf8_lossy(&output.stderr).trim(),
                ))
            };
        }
        let stored = Zeroizing::new(output.stdout);
        let text = std::str::from_utf8(&stored).unwrap_or("").trim();
        // Stored as the hexadecimal of its UTF-8, so that what `security`
        // prints is the same whatever the secret holds.
        let value = unhex(text)
            .and_then(|bytes| String::from_utf8(bytes.to_vec()).ok())
            .ok_or_else(|| {
                FerryError::new(ErrorKind::Corrupt, "cli.secrets.keychain.damaged")
                    .with_message("a keychain item is not what ferry stored")
            })?;
        Ok(Some(value))
    }

    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        Self::check_name(&name)?;
        let value = Zeroizing::new(value);
        let mut child = Command::new(SECURITY)
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| Self::failed("cli.secrets.keychain.run", error))?;
        let line = Zeroizing::new(format!(
            "add-generic-password -U -a {name} -s {} -l ferry -w {}\n",
            self.service,
            hex(value.as_bytes()).as_str()
        ));
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(line.as_bytes())
                .map_err(|error| Self::failed("cli.secrets.keychain.write", error))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|error| Self::failed("cli.secrets.keychain.run", error))?;
        // `security -i` does not report a failed command in its status,
        // so the only proof is reading the secret back.
        if self.get(name).await?.as_deref() == Some(value.as_str()) {
            Ok(())
        } else {
            Err(Self::failed(
                "cli.secrets.keychain.write",
                String::from_utf8_lossy(&output.stderr).trim(),
            ))
        }
    }

    async fn delete(&self, name: String) -> Result<(), FerryError> {
        Self::check_name(&name)?;
        let output = Command::new(SECURITY)
            .args(["delete-generic-password", "-a", &name, "-s", &self.service])
            .stdin(Stdio::null())
            .output()
            .map_err(|error| Self::failed("cli.secrets.keychain.run", error))?;
        if output.status.success() || output.status.code() == Some(44) {
            Ok(())
        } else {
            Err(Self::failed(
                "cli.secrets.keychain.delete",
                String::from_utf8_lossy(&output.stderr).trim(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use ferry_ffi::runtime::block_on;

    use super::*;

    #[test]
    fn the_store_is_chosen_and_never_guessed() {
        assert_eq!(Choice::from(Some("file"), Some("memory")), Ok(Choice::File));
        assert_eq!(Choice::from(None, Some("memory")), Ok(Choice::Memory));
        assert!(Choice::from(Some("vault"), None).is_err());
        let default = Choice::from(None, None).unwrap();
        if cfg!(target_os = "macos") {
            assert_eq!(default, Choice::Keychain);
        } else {
            assert_eq!(default, Choice::Unchosen);
            assert!(Choice::from(Some("keychain"), None).is_err());
        }
    }

    #[test]
    fn an_unchosen_store_says_how_to_choose() {
        let dir = tempfile::tempdir().unwrap();
        let store = Choice::Unchosen.open(dir.path());
        let error = block_on(store.get("a".into())).unwrap_err();
        assert_eq!(error.detail().code, "cli.secrets.unchosen");
        assert_eq!(error.kind(), ErrorKind::Unsupported);
    }

    #[test]
    fn the_file_store_keeps_replaces_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let store = FileSecrets::new(path.clone());
        block_on(async {
            assert_eq!(store.get("vault.1.password".into()).await?, None);
            store.delete("vault.1.password".into()).await?;
            assert!(!path.exists(), "nothing is written until there is a secret");
            store
                .set("vault.1.password".into(), "pässword \"1\"".into())
                .await?;
            store
                .set("connection.2.secret".into(), "two".into())
                .await?;
            store.set("connection.2.secret".into(), "2".into()).await?;
            assert_eq!(
                store.get("vault.1.password".into()).await?.as_deref(),
                Some("pässword \"1\"")
            );
            assert_eq!(
                store.get("connection.2.secret".into()).await?.as_deref(),
                Some("2")
            );
            store.delete("connection.2.secret".into()).await?;
            assert_eq!(store.get("connection.2.secret".into()).await?, None);
            Ok(())
        })
        .unwrap();
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left, [FILE_NAME], "no partial file is left");
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private_and_a_file_that_is_not_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let store = FileSecrets::new(path.clone());
        block_on(store.set("a".into(), "b".into())).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let error = block_on(store.get("a".into())).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Permission);
        assert_eq!(error.detail().code, "cli.secrets.file.exposed");
        let refused = block_on(store.set("a".into(), "c".into())).unwrap_err();
        assert_eq!(refused.detail().code, "cli.secrets.file.exposed");
    }

    #[test]
    fn a_damaged_file_is_reported_without_quoting_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "{\"a\": \"hunter2\"").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let error = block_on(FileSecrets::new(path).get("a".into())).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Corrupt);
        assert!(!format!("{error}").contains("hunter2"));
    }

    #[test]
    fn hexadecimal_goes_there_and_back() {
        let text = "pä ss\"word\n";
        let encoded = hex(text.as_bytes());
        assert!(encoded.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(unhex(&encoded).unwrap().as_slice(), text.as_bytes());
        assert!(unhex("abc").is_none());
        assert!(unhex("zz").is_none());
    }

    #[test]
    fn two_data_directories_get_two_services_and_odd_names_are_refused() {
        let a = Keychain::for_data_dir(Path::new("/tmp/ferry-a"));
        let b = Keychain::for_data_dir(Path::new("/tmp/ferry-b"));
        assert_ne!(a.service, b.service);
        assert!(a.service.starts_with("ferry-cli."));
        assert!(Keychain::check_name("vault.3.password").is_ok());
        for bad in ["", "a b", "a\"b", "a\nb", "a;b"] {
            assert!(Keychain::check_name(bad).is_err(), "{bad:?}");
        }
    }

    /// The real keychain. Skipped unless asked for, because it writes to
    /// the login keychain of whoever runs the tests and may ask them.
    #[test]
    fn the_keychain_keeps_replaces_and_forgets() {
        if !cfg!(target_os = "macos") || std::env::var_os("FERRY_TEST_KEYCHAIN").is_none() {
            // Straight to the terminal: the harness hides what a passing
            // test prints, and a skip must not be hidden.
            let _ = writeln!(
                std::io::stderr().lock(),
                "\n*** SKIPPED the_keychain_keeps_replaces_and_forgets: needs macOS and \
                 FERRY_TEST_KEYCHAIN=1 (it writes to your login keychain) ***\n"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let store = Keychain::for_data_dir(dir.path());
        block_on(async {
            store.delete("test.secret".into()).await?;
            assert_eq!(store.get("test.secret".into()).await?, None);
            store
                .set("test.secret".into(), "pä ss\"word".into())
                .await?;
            store
                .set("test.secret".into(), "second 'one' $HOME".into())
                .await?;
            assert_eq!(
                store.get("test.secret".into()).await?.as_deref(),
                Some("second 'one' $HOME")
            );
            store.delete("test.secret".into()).await?;
            assert_eq!(store.get("test.secret".into()).await?, None);
            Ok(())
        })
        .unwrap();
    }
}
