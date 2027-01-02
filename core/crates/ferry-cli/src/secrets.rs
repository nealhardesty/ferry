//! Where the command-line tool keeps secrets (SPEC §28.5, §14.2, §25).
//!
//! The core never stores a secret: it hands each one to the app's secret
//! store under a name. On a phone that is the Keychain or the Keystore.
//! Here it is the first of these that works, **said when it is chosen,
//! remembered for the data folder, and never changed silently**:
//!
//! * `keychain`: the macOS login keychain, through `/usr/bin/security`.
//! * `keyring`: the keyring of a Linux desktop (Secret Service), if it can
//!   be read with nobody there.
//! * `systemd`: one file in the data folder, sealed for this user on this
//!   computer by `systemd-creds`.
//! * `file`: one file in the data folder, readable by its owner only. Not
//!   encrypted.
//!
//! `memory` is for tests and for trying things: nothing is kept past the
//! process. It is used when it is asked for and never remembered.

use std::collections::BTreeMap;
use std::io::{Read as _, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, PoisonError, RwLock};

use ferry_ffi::{ErrorKind, FerryError, MemorySecretStore, SecretStore};
use zeroize::Zeroizing;

#[cfg(target_os = "linux")]
#[path = "keyring.rs"]
mod keyring;

/// A place for secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Keychain,
    Keyring,
    Systemd,
    File,
    Memory,
}

/// The places, best first: the order in which they are tried.
const IN_ORDER: [Choice; 4] = [
    Choice::Keychain,
    Choice::Keyring,
    Choice::Systemd,
    Choice::File,
];

/// The file in the data folder that remembers the place.
const REMEMBERED: &str = "secrets.place";

/// The file `--secrets file` keeps, in the data folder.
pub(crate) const FILE_NAME: &str = "secrets.json";

/// The file of `--secrets systemd`.
const SEALED_NAME: &str = "secrets.cred";

impl Choice {
    /// Reads a place's name.
    pub(crate) fn named(name: &str) -> Result<Self, String> {
        match name {
            "keychain" if cfg!(target_os = "macos") => Ok(Self::Keychain),
            "keychain" => Err("the keychain is only on macOS".to_owned()),
            "keyring" if cfg!(target_os = "linux") => Ok(Self::Keyring),
            "keyring" => Err("the keyring is only on Linux".to_owned()),
            "systemd" => Ok(Self::Systemd),
            "file" => Ok(Self::File),
            "memory" => Ok(Self::Memory),
            other => Err(format!(
                "'{other}' is not a place for secrets: keychain (macOS), keyring or systemd \
                 (Linux), file or memory"
            )),
        }
    }

    /// Reads `--secrets`, then `FERRY_SECRETS`. `None` when neither names
    /// a place.
    pub(crate) fn asked(flag: Option<&str>, env: Option<&str>) -> Result<Option<Self>, String> {
        let name = flag.or(env).filter(|text| !text.is_empty());
        name.map(Self::named).transpose()
    }

    /// The name, as it is given and shown.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Keychain => "keychain",
            Self::Keyring => "keyring",
            Self::Systemd => "systemd",
            Self::File => "file",
            Self::Memory => "memory",
        }
    }

    /// Where that is, in words: "Stored …".
    pub(crate) const fn words(self) -> &'static str {
        match self {
            Self::Keychain => "in the login keychain",
            Self::Keyring => "in the keyring of this desktop",
            Self::Systemd => {
                "in a file in the data folder, encrypted by systemd for you on this computer"
            }
            Self::File => {
                "in a file in the data folder that only you can read. It is not encrypted"
            }
            Self::Memory => "nowhere: they are forgotten when ferry ends",
        }
    }

    /// Opens the store.
    fn open(self, data_dir: &Path) -> Arc<dyn SecretStore> {
        match self {
            Self::Keychain => Arc::new(Keychain::for_data_dir(data_dir)),
            #[cfg(target_os = "linux")]
            Self::Keyring => Arc::new(keyring::Keyring::new(directory_tag(&absolute(data_dir)))),
            // `named` lets nobody ask for it here.
            #[cfg(not(target_os = "linux"))]
            Self::Keyring => Arc::new(MemorySecretStore::default()),
            Self::Systemd => Arc::new(FileSecrets::sealed(data_dir.join(SEALED_NAME))),
            Self::File => Arc::new(FileSecrets::new(data_dir.join(FILE_NAME))),
            Self::Memory => Arc::new(MemorySecretStore::default()),
        }
    }

    /// Why this place cannot be used here, if it cannot.
    pub(crate) async fn fails(self) -> Option<String> {
        match self {
            Self::Keychain if cfg!(target_os = "macos") => None,
            Self::Keychain => Some("it is only on macOS".to_owned()),
            #[cfg(target_os = "linux")]
            Self::Keyring => keyring::fails().await,
            #[cfg(not(target_os = "linux"))]
            Self::Keyring => Some("it is only on Linux".to_owned()),
            Self::Systemd => {
                let there_and_back = seal(b"ferry").and_then(|sealed| unseal(&sealed));
                match there_and_back {
                    Ok(back) if back.as_slice() == b"ferry" => None,
                    Ok(_) => Some("systemd-creds gave back something else".to_owned()),
                    Err(why) => Some(why),
                }
            }
            Self::File | Self::Memory => None,
        }
    }
}

/// The secrets of one data folder, wherever they are. The core gets this,
/// so that `ferry secrets move` can change the place under a daemon.
pub(crate) struct Secrets {
    /// What `--secrets` or `FERRY_SECRETS` named.
    asked: Option<Choice>,
    now: RwLock<Option<Open>>,
}

#[derive(Clone)]
struct Open {
    choice: Choice,
    store: Arc<dyn SecretStore>,
}

impl Secrets {
    pub(crate) const fn new(asked: Option<Choice>) -> Self {
        Self {
            asked,
            now: RwLock::new(None),
        }
    }

    fn now(&self) -> Option<Open> {
        let now = self.now.read().unwrap_or_else(PoisonError::into_inner);
        now.clone()
    }

    /// What was asked for, if something was.
    pub(crate) const fn asked(&self) -> Option<Choice> {
        self.asked
    }

    /// The place that is used, or asked for while none is.
    pub(crate) fn choice(&self) -> Option<Choice> {
        self.now().map(|now| now.choice).or(self.asked)
    }

    /// Its name. `none` while nothing was chosen.
    pub(crate) fn name(&self) -> &'static str {
        self.choice().map_or("none", Choice::name)
    }

    /// Settles the place for a data folder that is there: what was asked
    /// for, or what is remembered, or the first that works, which is then
    /// remembered. `Some` when nobody had chosen and it has just been done,
    /// for somebody to be told.
    pub(crate) async fn settle(&self, data_dir: &Path) -> Result<Option<Choice>, FerryError> {
        let remembered = remembered(data_dir)?;
        let (choice, chosen) = match (self.asked, remembered) {
            (Some(asked), _) => (asked, false),
            (None, Some(remembered)) => (remembered, false),
            // From before the place was remembered.
            (None, None) if data_dir.join(FILE_NAME).is_file() => (Choice::File, false),
            (None, None) => (first_that_works().await, true),
        };
        if remembered.is_none() && choice != Choice::Memory {
            remember(data_dir, choice)?;
        }
        self.turn_to(choice, choice.open(data_dir));
        Ok(chosen.then_some(choice))
    }

    /// Uses this place from now on.
    fn turn_to(&self, choice: Choice, store: Arc<dyn SecretStore>) {
        *self.now.write().unwrap_or_else(PoisonError::into_inner) = Some(Open { choice, store });
    }

    /// Moves the secrets with these names to another place: copies each and
    /// reads it back, uses and remembers the new place, and only then
    /// deletes the old ones. When anything fails before that, nothing has
    /// changed but for copies that the next move writes over. Returns how
    /// many there were, and how many stayed in the old place as well.
    pub(crate) async fn move_to(
        &self,
        to: Choice,
        data_dir: &Path,
        names: &[String],
    ) -> Result<(usize, usize), FerryError> {
        let old = self.store()?;
        let new = to.open(data_dir);
        let mut moved = Vec::new();
        for name in names {
            let Some(secret) = old.get(name.clone()).await?.map(Zeroizing::new) else {
                continue;
            };
            new.set(name.clone(), secret.as_str().to_owned()).await?;
            let back = new.get(name.clone()).await?.map(Zeroizing::new);
            if back.as_deref() != Some(&*secret) {
                return Err(FerryError::internal(
                    "cli.secrets.move",
                    "a secret did not come back as it was stored; the old place is still used",
                ));
            }
            moved.push(name);
        }
        remember(data_dir, to)?;
        self.turn_to(to, new);
        let mut left = 0;
        for name in &moved {
            if old.delete((*name).clone()).await.is_err() {
                left += 1;
            }
        }
        Ok((moved.len(), left))
    }

    fn store(&self) -> Result<Arc<dyn SecretStore>, FerryError> {
        self.now().map(|now| now.store).ok_or_else(|| {
            FerryError::internal("cli.secrets.unsettled", "no place for secrets was settled")
        })
    }
}

#[async_trait::async_trait]
impl SecretStore for Secrets {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        self.store()?.get(name).await
    }
    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        self.store()?.set(name, value).await
    }
    async fn delete(&self, name: String) -> Result<(), FerryError> {
        self.store()?.delete(name).await
    }
}

async fn first_that_works() -> Choice {
    for choice in IN_ORDER {
        if choice.fails().await.is_none() {
            return choice;
        }
    }
    Choice::File
}

/// The place that is remembered for a data folder.
pub(crate) fn remembered(data_dir: &Path) -> Result<Option<Choice>, FerryError> {
    let path = data_dir.join(REMEMBERED);
    match std::fs::read_to_string(&path) {
        // Never another place instead: the secrets would seem to be gone.
        Ok(name) => Choice::named(name.trim()).map(Some).map_err(|why| {
            FerryError::new(ErrorKind::Corrupt, "cli.secrets.place")
                .with_path(path.to_string_lossy())
                .with_message(why)
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(FerryError::from_io("cli.secrets.place", &path, &error)),
    }
}

fn remember(data_dir: &Path, choice: Choice) -> Result<(), FerryError> {
    let path = data_dir.join(REMEMBERED);
    write_private(&path, format!("{}\n", choice.name()).as_bytes())
        .map_err(|error| FerryError::from_io("cli.secrets.place", &path, &error))
}

/// The data folder by its own name, which two ways to it share.
fn absolute(data_dir: &Path) -> PathBuf {
    std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_owned())
}

/// Writes a file that only its owner can read, whole or not at all.
fn write_private(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut partial = path.to_owned().into_os_string();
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
        file.write_all(content)?;
        file.sync_all()?;
        std::fs::rename(&partial, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// What `systemd-creds` is told the sealed thing is called. It refuses to
/// open it under another name.
const CREDENTIAL: &str = "--name=ferry-secrets";

/// Seals bytes for this user on this computer. Called each time from here
/// and not through the service's file (`LoadCredentialEncrypted=`), which
/// Debian 13's systemd refuses for a user's service.
fn seal(plain: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    systemd_creds("encrypt", plain)
}

fn unseal(sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    systemd_creds("decrypt", sealed)
}

fn systemd_creds(what: &str, input: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut child = Command::new("systemd-creds")
        .args(["--user", what, CREDENTIAL, "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("systemd-creds: {error}"))?;
    // It reads all of its input before it prints, and the secrets are small.
    if let Some(mut stdin) = child.stdin.take() {
        // One that ended early says why below.
        let _ = stdin.write_all(input);
    }
    let mut output = Zeroizing::new(Vec::new());
    if let Some(mut stdout) = child.stdout.take() {
        stdout
            .read_to_end(&mut output)
            .map_err(|error| format!("systemd-creds: {error}"))?;
    }
    let ended = child
        .wait_with_output()
        .map_err(|error| format!("systemd-creds: {error}"))?;
    if ended.status.success() {
        Ok(output)
    } else {
        let why = String::from_utf8_lossy(&ended.stderr);
        Err(format!("systemd-creds: {}", why.trim()))
    }
}

/// Secrets in one file that only its owner can read.
///
/// The file is JSON, a flat object of name to value, written whole to a
/// new file and moved into place, so an interruption leaves the old file.
/// It is created with mode 0600, and a file found with wider permissions
/// is refused, the way `ssh` refuses a private key. Sealed, the same JSON
/// goes through `systemd-creds` and is never on the disk in clear.
pub(crate) struct FileSecrets {
    path: PathBuf,
    sealed: bool,
}

impl FileSecrets {
    pub(crate) const fn new(path: PathBuf) -> Self {
        let sealed = false;
        Self { path, sealed }
    }

    const fn sealed(path: PathBuf) -> Self {
        let sealed = true;
        Self { path, sealed }
    }

    fn io(&self, code: &str, error: &std::io::Error) -> FerryError {
        FerryError::from_io(code, &self.path, error)
    }

    fn read(&self) -> Result<BTreeMap<String, Zeroizing<String>>, FerryError> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(BTreeMap::new());
            }
            Err(error) => return Err(self.io("cli.secrets.file.read", &error)),
        };
        self.check_private()?;
        let bytes = if self.sealed {
            unseal(&bytes).map_err(|why| {
                FerryError::new(ErrorKind::Locked, "cli.secrets.systemd.open")
                    .with_path(self.path.to_string_lossy())
                    .with_message(why)
            })?
        } else {
            bytes
        };
        let parsed: BTreeMap<String, String> = serde_json::from_slice(&bytes).map_err(|_| {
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
        let mut text = Zeroizing::new(
            serde_json::to_vec_pretty(&plain)
                .map_err(|error| FerryError::internal("cli.secrets.file.write", error))?,
        );
        text.push(b'\n');
        if self.sealed {
            text = seal(&text).map_err(|why| {
                FerryError::new(ErrorKind::Locked, "cli.secrets.systemd.seal").with_message(why)
            })?;
        }
        write_private(&self.path, &text).map_err(|error| self.io("cli.secrets.file.write", &error))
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
        Self {
            service: format!("ferry-cli.{}", directory_tag(&absolute(data_dir))),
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
    fn a_place_is_asked_for_by_its_name() {
        let of = Choice::asked;
        assert_eq!(of(Some("file"), Some("memory")), Ok(Some(Choice::File)));
        assert_eq!(of(None, Some("memory")), Ok(Some(Choice::Memory)));
        assert_eq!(of(None, None), Ok(None));
        assert_eq!(of(None, Some("")), Ok(None));
        assert!(of(Some("vault"), None).is_err());
        assert_eq!(
            of(Some("keychain"), None).is_ok(),
            cfg!(target_os = "macos")
        );
        assert_eq!(of(Some("keyring"), None).is_ok(), cfg!(target_os = "linux"));
        for choice in IN_ORDER.into_iter().chain([Choice::Memory]) {
            if let Ok(named) = Choice::named(choice.name()) {
                assert_eq!(named, choice);
            }
        }
    }

    #[test]
    fn the_place_is_remembered_and_another_one_never_taken_instead() {
        let dir = tempfile::tempdir().unwrap();
        block_on(async {
            // Asked for once, it stays without being asked for.
            let secrets = Secrets::new(Some(Choice::File));
            assert_eq!(secrets.settle(dir.path()).await?, None);
            secrets.set("a".into(), "1".into()).await?;
            let secrets = Secrets::new(None);
            assert_eq!(secrets.name(), "none");
            assert_eq!(secrets.settle(dir.path()).await?, None);
            assert_eq!(secrets.choice(), Some(Choice::File));
            assert_eq!(secrets.get("a".into()).await?.as_deref(), Some("1"));
            // For one command only.
            let secrets = Secrets::new(Some(Choice::Memory));
            secrets.settle(dir.path()).await?;
            assert_eq!(secrets.get("a".into()).await?, None);
            assert_eq!(remembered(dir.path())?, Some(Choice::File));
            // Not this program's word: nothing else is used for it.
            std::fs::write(dir.path().join(REMEMBERED), "elsewhere\n").unwrap();
            let error = Secrets::new(None).settle(dir.path()).await.unwrap_err();
            assert_eq!(error.detail().code, "cli.secrets.place");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_file_of_secrets_from_before_is_still_used() {
        let dir = tempfile::tempdir().unwrap();
        block_on(async {
            let before = FileSecrets::new(dir.path().join(FILE_NAME));
            before.set("a".into(), "1".into()).await?;
            let secrets = Secrets::new(None);
            assert_eq!(secrets.settle(dir.path()).await?, None);
            assert_eq!(secrets.choice(), Some(Choice::File));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn nothing_moves_unless_all_of_it_arrives() {
        let dir = tempfile::tempdir().unwrap();
        let names = ["a", "b", "none"].map(str::to_owned);
        block_on(async {
            let secrets = Secrets::new(Some(Choice::File));
            secrets.settle(dir.path()).await?;
            secrets.set("a".into(), "1".into()).await?;
            secrets.set("b".into(), "zwei \"2\"\n".into()).await?;
            // The new place refuses: a folder is where its file would be.
            let sealed = dir.path().join(SEALED_NAME);
            std::fs::create_dir(&sealed).unwrap();
            let moved = secrets.move_to(Choice::Systemd, dir.path(), &names).await;
            assert!(moved.is_err());
            assert_eq!(secrets.choice(), Some(Choice::File));
            assert_eq!(remembered(dir.path())?, Some(Choice::File));
            assert_eq!(secrets.get("a".into()).await?.as_deref(), Some("1"));

            let moved = secrets.move_to(Choice::Memory, dir.path(), &names).await?;
            assert_eq!(moved, (2, 0));
            assert_eq!(
                secrets.get("b".into()).await?.as_deref(),
                Some("zwei \"2\"\n")
            );
            let old = FileSecrets::new(dir.path().join(FILE_NAME));
            assert_eq!(old.get("a".into()).await?, None);
            Ok(())
        })
        .unwrap();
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
