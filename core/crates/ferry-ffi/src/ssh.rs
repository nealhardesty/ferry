//! A computer over SSH at the boundary (SPEC §8.12): its settings, its
//! keys, and a terminal on it.
//!
//! Files on such a computer need nothing here: a location on the
//! connection is a location like any other. What is particular to SSH is
//! whose computer it is ([`ssh_host_key`]), the keys a person signs in
//! with ([`ssh_make_key`], [`ssh_read_key`]), and the terminal
//! ([`Core::open_terminal`]).
//!
//! **What is typed or shown in a terminal is never logged, kept, or put in
//! an error.** Nothing in this module writes any of it anywhere but into
//! the connection and the answer of [`TerminalSession::next_output`].

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::core::Core;
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

#[cfg(feature = "ssh")]
mod carry;
pub(crate) mod files;
#[cfg(feature = "ssh")]
mod mosh;
#[cfg(feature = "ssh")]
mod plain;
pub(crate) mod terminal;
#[cfg(feature = "ssh")]
mod tmux;

pub use terminal::{
    TerminalDetails, TerminalSession, TerminalSize, TerminalStart, TerminalState, TerminalSupport,
    TerminalTmux, TerminalTmuxSession, TerminalWay,
};

/// What carries the terminals of a connection (SPEC §8.12). What does not
/// work leads to the next way: mosh, tmux, SSH alone.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, uniffi::Enum,
)]
#[serde(rename_all = "snake_case")]
pub enum SshTerminal {
    /// The first that works: mosh, tmux, SSH alone.
    #[default]
    Automatic,
    /// mosh, and the next that works without it.
    Mosh,
    /// tmux over SSH, and SSH alone without it.
    Tmux,
    /// SSH alone: every terminal a new shell.
    Plain,
}

/// How a connection to a computer over SSH signs in.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, uniffi::Enum,
)]
#[serde(rename_all = "snake_case")]
pub enum SshSignIn {
    /// With a password, which is the connection's secret. It also answers a
    /// server that asks its question in its own words, when it asks for one
    /// thing only.
    #[default]
    Password,
    /// With a private key, which is the connection's secret:
    /// [`SshKey::private_key`].
    Key,
}

const fn ssh_port() -> u16 {
    22
}

/// A computer over SSH (SPEC §8.12). The password or the private key is not
/// here: it is the connection's secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SshSettings {
    /// The address used at home: a name or an IP address.
    pub host: String,
    /// The address used away from home, such as a Tailscale name
    /// (SPEC §8.8). Tried when the first does not answer. It is the same
    /// computer, so it has the same key.
    #[serde(default)]
    #[uniffi(default = None)]
    pub away_host: Option<String>,
    /// The TCP port. 22 unless the server is unusual.
    #[serde(default = "ssh_port")]
    #[uniffi(default = 22)]
    pub port: u16,
    /// Who to sign in as.
    pub user: String,
    /// How to sign in.
    #[serde(default)]
    pub sign_in: SshSignIn,
    /// The public half of the key signed in with, as one line:
    /// [`SshKey::public_key`]. Not secret. It is kept so that it can be
    /// shown and copied at any time; signing in does not read it.
    #[serde(default)]
    #[uniffi(default = None)]
    pub public_key: Option<String>,
    /// The key of the computer that the person accepted:
    /// [`SshHostKey::key`]. Without one nothing is sent and every use
    /// answers `store.ssh.host-key.unknown`; with another than the computer
    /// shows, `store.ssh.host-key.changed`.
    #[serde(default)]
    #[uniffi(default = None)]
    pub host_key: Option<String>,
    /// Where paths on this connection begin. `None` or empty: the home
    /// folder. `/`: the whole computer. Anything else is that folder, from
    /// the home folder when it does not begin with `/`.
    ///
    /// Changing it on a saved connection changes what every path on it
    /// means, so [`Core::update_connection`] refuses it while a sync or a
    /// vault uses the connection (code `connection.ssh.folder.in-use`).
    #[serde(default)]
    #[uniffi(default = None)]
    pub folder: Option<String>,
    /// What carries a terminal. 0.13.0 kept a switch for mosh here instead.
    #[serde(default, alias = "mosh", deserialize_with = "known_terminal")]
    pub terminal: SshTerminal,
    /// How the files are reached, once that was found. Ferry keeps it by
    /// itself: what a draft for a saved connection has here is not looked
    /// at. SFTP and the other two may show other folders under the same
    /// path, so a change between them waits for
    /// [`Core::accept_ssh_files`].
    #[serde(default, deserialize_with = "known_files")]
    #[uniffi(default = None)]
    pub files: Option<SshFiles>,
}

/// How Ferry reaches the files of a computer over SSH (SPEC §8.12): the
/// first way that works, found by itself and then kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "kebab-case")]
pub enum SshFiles {
    /// Its SFTP server. Code `sftp`.
    Sftp,
    /// Its SFTP server, which is installed and not offered: Ferry starts it.
    /// Code `sftp-program`.
    SftpProgram,
    /// Its own commands, such as `ls`, `mv` and `scp`. Code `commands`.
    Commands,
    /// One that a later version of Ferry wrote, read from a backup. Where a
    /// sync remembers files over it, a person is asked as for
    /// `store.ssh.files-another-way`. [`Core::ssh_files`] never answers it.
    /// Code `unknown`.
    Unknown,
}

/// Reads a setting that a later version of Ferry may have written: a value
/// this one does not know is no reason to lose the connection.
fn known_or<'de, T, D>(unknown: T, from: D) -> Result<T, D::Error>
where
    T: serde::de::DeserializeOwned,
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).unwrap_or(unknown))
}

/// A terminal as it was saved. The switch of 0.13.0 on is mosh. Off says
/// nothing: it was saved so for everybody who never touched it, and they get
/// what a new connection gets.
fn known_terminal<'de, D: serde::Deserializer<'de>>(from: D) -> Result<SshTerminal, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Switch(bool),
        Terminal(SshTerminal),
    }
    Ok(match known_or(None, from)? {
        Some(Saved::Switch(true)) => SshTerminal::Mosh,
        Some(Saved::Terminal(terminal)) => terminal,
        Some(Saved::Switch(false)) | None => SshTerminal::Automatic,
    })
}

fn known_files<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<SshFiles>, D::Error> {
    known_or(Some(SshFiles::Unknown), from)
}

#[cfg(feature = "ssh")]
impl SshFiles {
    pub(crate) const fn words(self) -> &'static str {
        match self {
            Self::Sftp => "over SFTP",
            Self::SftpProgram => "over SFTP, which Ferry starts on the computer",
            Self::Commands => "with the computer's own commands, as it has no SFTP",
            Self::Unknown => "in a way that this version of Ferry does not know",
        }
    }
}

/// The stable code of a way to the files, for a log or a report.
#[must_use]
#[uniffi::export]
pub fn ssh_files_code(way: SshFiles) -> String {
    match way {
        SshFiles::Sftp => "sftp",
        SshFiles::SftpProgram => "sftp-program",
        SshFiles::Commands => "commands",
        SshFiles::Unknown => "unknown",
    }
    .to_owned()
}

#[cfg(feature = "ssh")]
impl From<ferry_store::backend::ssh::FilesWay> for SshFiles {
    fn from(way: ferry_store::backend::ssh::FilesWay) -> Self {
        use ferry_store::backend::ssh::FilesWay;
        match way {
            FilesWay::SftpProgram => Self::SftpProgram,
            FilesWay::Commands => Self::Commands,
            FilesWay::Unknown => Self::Unknown,
            _ => Self::Sftp,
        }
    }
}

#[cfg(feature = "ssh")]
impl From<SshFiles> for ferry_store::backend::ssh::FilesWay {
    fn from(way: SshFiles) -> Self {
        match way {
            SshFiles::Sftp => Self::Sftp,
            SshFiles::SftpProgram => Self::SftpProgram,
            SshFiles::Commands => Self::Commands,
            SshFiles::Unknown => Self::Unknown,
        }
    }
}

/// The key a computer shows to prove which one it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SshHostKey {
    /// The key as one line, `ssh-ed25519 AAAA…`: what goes into
    /// [`SshSettings::host_key`] once the person accepts it.
    pub key: String,
    /// Its kind, as `ssh` names it: `ED25519`, `ECDSA`, `RSA`.
    pub kind: String,
    /// Its fingerprint, `SHA256:…`, as `ssh` shows it.
    pub fingerprint: String,
}

/// A key to sign in with, just made or just read.
///
/// `Debug` does not show the private half.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct SshKey {
    /// The private half, without a passphrase. It goes into
    /// [`ConnectionDraft::secret`](crate::ConnectionDraft::secret) and
    /// nowhere else.
    pub private_key: String,
    /// The public half as one line, for `authorized_keys` on the computer
    /// and for [`SshSettings::public_key`].
    pub public_key: String,
    /// Its fingerprint, `SHA256:…`.
    pub fingerprint: String,
    /// Its kind: `ED25519`, `ECDSA`, `RSA`.
    pub kind: String,
}

impl fmt::Debug for SshKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SshKey")
            .field("private_key", &"***")
            .field("public_key", &self.public_key)
            .field("fingerprint", &self.fingerprint)
            .field("kind", &self.kind)
            .finish()
    }
}

/// What this kind of connection is called where a sentence names it.
#[cfg_attr(feature = "ssh", allow(dead_code))]
pub(crate) const WHAT: &str = "a computer over SSH";

/// Asks a computer for its key, and signs in to nothing: no user name, no
/// password and no path is sent. The first half of adding one: show
/// [`SshHostKey::fingerprint`], and when the person accepts it put
/// [`SshHostKey::key`] into [`SshSettings::host_key`]. Also how the app
/// learns the new key after `store.ssh.host-key.changed`, to show both.
///
/// The computer has proven by then that it holds the key.
///
/// # Errors
///
/// `Unreachable` when nothing answers there, or what answers does not speak
/// SSH; `Unsupported`, code `store.ssh.encryption`, when the two have no
/// way of encrypting in common.
#[uniffi::export]
pub async fn ssh_host_key(host: String, port: u16) -> Result<SshHostKey, FerryError> {
    runtime::run(async move {
        if host.trim().is_empty() {
            return Err(
                FerryError::new(ErrorKind::Conflict, "connection.ssh.host.empty")
                    .with_message("a computer over SSH needs an address"),
            );
        }
        library::host_key(&host, port).await
    })
    .await
}

/// Makes a new key to sign in with (Ed25519). `comment` ends the public
/// line, so that a person finds it again on the computer.
///
/// # Errors
///
/// `Unsupported`, code `store.backend.not-built`, in a build without SSH.
#[uniffi::export]
pub fn ssh_make_key(comment: String) -> Result<SshKey, FerryError> {
    library::make_key(&comment)
}

/// Reads a private key a person already has, in the forms OpenSSH, PKCS#8
/// and PEM. What comes back has no passphrase any more: it is kept as a
/// password is, in the platform's secret store.
///
/// # Errors
///
/// `Auth`, code `connection.ssh.key.passphrase`, when the key has a
/// passphrase and none was given; `Auth`, code
/// `connection.ssh.key.wrong-passphrase`, when it is not that one;
/// `Unsupported`, code `connection.ssh.key.unreadable`, when the text is
/// not a private key Ferry can read.
#[uniffi::export]
pub fn ssh_read_key(text: String, passphrase: Option<String>) -> Result<SshKey, FerryError> {
    // Both are wiped when this returns; the copies the binding made on its
    // way here are not ours to wipe.
    let (text, passphrase) = (Zeroizing::new(text), passphrase.map(Zeroizing::new));
    library::read_key(&text, passphrase.as_ref().map(|secret| secret.as_str()))
}

/// The fingerprint of a public key kept as one line, `SHA256:…`: of
/// [`SshSettings::host_key`], to show the accepted key beside a changed
/// one, or of [`SshSettings::public_key`]. `None` when it is not a key.
#[uniffi::export]
#[must_use]
pub fn ssh_fingerprint(public_key: String) -> Option<String> {
    library::fingerprint(&public_key)
}

/// The store's side of the functions above.
#[cfg(feature = "ssh")]
mod library {
    use ferry_store::backend::ssh::{self, HostKey, KeyProblem, SignInKey, SshConfig};

    use super::{ErrorKind, FerryError, SshHostKey, SshKey};

    fn given(key: SignInKey) -> SshKey {
        SshKey {
            private_key: key.private_key.as_str().to_owned(),
            public_key: key.public_key,
            fingerprint: key.fingerprint,
            kind: key.kind,
        }
    }

    pub(super) async fn host_key(host: &str, port: u16) -> Result<SshHostKey, FerryError> {
        let patience = if crate::backends::is_tailnet_host(host) {
            SshConfig::CONNECT_TIMEOUT_TAILNET
        } else {
            SshConfig::CONNECT_TIMEOUT
        };
        let found = ssh::host_key(host, port, patience).await?;
        Ok(SshHostKey {
            key: found.key,
            kind: found.kind,
            fingerprint: found.fingerprint,
        })
    }

    pub(super) fn fingerprint(line: &str) -> Option<String> {
        HostKey::read(line).map(|key| key.fingerprint)
    }

    pub(super) fn make_key(comment: &str) -> Result<SshKey, FerryError> {
        Ok(given(ssh::make_key(comment)?))
    }

    pub(super) fn read_key(text: &str, passphrase: Option<&str>) -> Result<SshKey, FerryError> {
        ssh::read_key(text, passphrase)
            .map(given)
            .map_err(|problem| {
                let (kind, code) = match problem {
                    KeyProblem::NeedsPassphrase => {
                        (ErrorKind::Auth, "connection.ssh.key.passphrase")
                    }
                    KeyProblem::WrongPassphrase => {
                        (ErrorKind::Auth, "connection.ssh.key.wrong-passphrase")
                    }
                    _ => (ErrorKind::Unsupported, "connection.ssh.key.unreadable"),
                };
                FerryError::new(kind, code)
                    .with_retryable(false)
                    .with_message(problem)
            })
    }
}

#[cfg(not(feature = "ssh"))]
mod library {
    use super::{FerryError, SshHostKey, SshKey, WHAT};
    use crate::backends::not_built;

    pub(super) async fn host_key(_host: &str, _port: u16) -> Result<SshHostKey, FerryError> {
        Err(not_built(WHAT))
    }

    pub(super) fn fingerprint(_line: &str) -> Option<String> {
        None
    }

    pub(super) fn make_key(_comment: &str) -> Result<SshKey, FerryError> {
        Err(not_built(WHAT))
    }

    pub(super) fn read_key(_text: &str, _pass: Option<&str>) -> Result<SshKey, FerryError> {
        Err(not_built(WHAT))
    }
}

#[uniffi::export]
impl Core {
    /// How the files of this connection's computer are reached, for the
    /// connection's details. Signs in if nothing has yet.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `store.ssh.no-files`, when there is no way, and
    /// code `connection.terminal.unsupported` for a connection that is not
    /// over SSH; otherwise as using the connection fails.
    pub async fn ssh_files(&self, connection_id: i64) -> Result<SshFiles, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.ssh_settings_of(connection_id)?;
            shared.ssh_files(connection_id).await
        })
        .await
    }

    /// A person's answer to `store.ssh.files-another-way`, and to
    /// `store.ssh.files-failed` when it lasts: the computer no longer gives
    /// its files in the way the connection knows, and from now on the one
    /// that works is used. Returns which that is.
    ///
    /// The other way may show other folders under the same paths. So this is
    /// a connection led elsewhere (SPEC §6.19): runs under way end, and each
    /// sync on it begins with a first run, which deletes nothing, shows its
    /// plan and waits. When the known way works after all nothing changes.
    ///
    /// # Errors
    ///
    /// As [`ssh_files`](Self::ssh_files).
    pub async fn accept_ssh_files(&self, connection_id: i64) -> Result<SshFiles, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.ssh_settings_of(connection_id)?;
            shared.accept_ssh_files(connection_id).await
        })
        .await
    }

    /// What a terminal on this connection's computer can be. Signs in if
    /// nothing has yet; what was found is remembered until the connection is
    /// lost.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `connection.terminal.unsupported`, for a
    /// connection that is not over SSH; otherwise as using the connection
    /// fails.
    pub async fn terminal_support(
        &self,
        connection_id: i64,
    ) -> Result<TerminalSupport, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.ssh_settings_of(connection_id)?;
            shared.terminal_support(connection_id).await
        })
        .await
    }

    /// Opens a terminal on this connection's computer, starting in `folder`:
    /// a path of the connection, as Browse has it. `None` is where paths
    /// begin. `start` says which session it shows where tmux carries it.
    ///
    /// Comes back at once, with the session
    /// [`Connecting`](TerminalState::Connecting), so that the screen can say
    /// so and [`TerminalSession::end`] can give up. A connection that cannot
    /// be made ends the session: its state then carries the error.
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown connection; `Unsupported`, code
    /// `connection.terminal.unsupported`, for one that is not over SSH.
    pub async fn open_terminal(
        &self,
        connection_id: i64,
        folder: Option<String>,
        start: TerminalStart,
        size: TerminalSize,
    ) -> Result<Arc<TerminalSession>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.ssh_settings_of(connection_id)?;
            let folder = crate::convert::rel_path(folder.as_deref().unwrap_or_default())?;
            shared.open_terminal(connection_id, folder, start, size)
        })
        .await
    }
}

#[cfg(feature = "ssh")]
impl crate::core::Shared {
    async fn ssh_files(&self, connection_id: i64) -> Result<SshFiles, FerryError> {
        let asked = async {
            let server = self.ssh_server_of(connection_id).await?;
            Ok(server.files_way().await?.into())
        };
        asked
            .await
            .inspect_err(|error| self.note_failure(connection_id, error))
    }

    async fn terminal_support(&self, connection_id: i64) -> Result<TerminalSupport, FerryError> {
        let asked = async {
            let server = self.ssh_server_of(connection_id).await?;
            let shell = server.has_shell().await?;
            let mosh = shell && server.has_mosh().await?;
            let tmux = shell
                && matches!(
                    server.tmux(None).await?,
                    ferry_store::backend::ssh::TmuxFound::Here(_)
                );
            Ok(TerminalSupport { shell, mosh, tmux })
        };
        asked
            .await
            .inspect_err(|error| self.note_failure(connection_id, error))
    }

    fn open_terminal(
        self: Arc<Self>,
        connection_id: i64,
        folder: ferry_store::RelPath,
        start: TerminalStart,
        size: TerminalSize,
    ) -> Result<Arc<TerminalSession>, FerryError> {
        let (session, line) = terminal::pair(size, &self.root);
        self.terminals.keep(&session);
        let carried = carry::carry(Arc::clone(&self), connection_id, folder, start, line);
        self.tasks.spawn_on(carried, runtime::handle()?.handle());
        Ok(session)
    }
}

#[cfg(not(feature = "ssh"))]
impl crate::core::Shared {
    async fn ssh_files(&self, _connection: i64) -> Result<SshFiles, FerryError> {
        Err(crate::backends::not_built(WHAT))
    }

    async fn terminal_support(&self, _connection: i64) -> Result<TerminalSupport, FerryError> {
        Err(crate::backends::not_built(WHAT))
    }

    fn open_terminal(
        self: Arc<Self>,
        _connection: i64,
        _folder: ferry_store::RelPath,
        _start: TerminalStart,
        _size: TerminalSize,
    ) -> Result<Arc<TerminalSession>, FerryError> {
        Err(crate::backends::not_built(WHAT))
    }
}

impl crate::core::Shared {
    /// The settings of a connection over SSH.
    pub(crate) fn ssh_settings_of(&self, connection_id: i64) -> Result<SshSettings, FerryError> {
        let connection = self.db.connection(ferry_db::ConnectionId(connection_id))?;
        match crate::backends::settings_of(&connection)? {
            crate::connections::ConnectionSettings::Ssh { ssh } => Ok(ssh),
            _ => Err(
                FerryError::new(ErrorKind::Unsupported, "connection.terminal.unsupported")
                    .with_message("only a computer over SSH has a terminal"),
            ),
        }
    }
}

#[cfg(all(test, feature = "ssh"))]
mod lasting;
#[cfg(all(test, feature = "ssh"))]
mod live;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::{ConnectionKind, ConnectionSettings};

    #[test]
    fn settings_saved_with_little_in_them_read_back_with_the_defaults() {
        let ssh: SshSettings = serde_json::from_str(r#"{"host":"pi.local","user":"ann"}"#).unwrap();
        assert_eq!(ssh.port, 22);
        assert_eq!(ssh.sign_in, SshSignIn::Password);
        assert_eq!((ssh.host_key.as_ref(), ssh.folder.as_ref()), (None, None));
        assert_eq!(ssh.terminal, SshTerminal::Automatic);
        // As 0.13.0 wrote it, with a switch for mosh.
        for (mosh, terminal) in [(true, SshTerminal::Mosh), (false, SshTerminal::Automatic)] {
            let old = format!(r#"{{"host":"pi.local","user":"ann","folder":null,"mosh":{mosh}}}"#);
            let old: SshSettings = serde_json::from_str(&old).unwrap();
            assert_eq!(old.terminal, terminal);
            let text = serde_json::to_string(&old).unwrap();
            assert_eq!(serde_json::from_str::<SshSettings>(&text).unwrap(), old);
        }
        assert_eq!(ssh.files, None);
        let text = serde_json::to_string(&ssh).unwrap();
        assert_eq!(serde_json::from_str::<SshSettings>(&text).unwrap(), ssh);
        assert_eq!(ConnectionSettings::Ssh { ssh }.kind(), ConnectionKind::Ssh);
        // And as a later one may write it.
        let later =
            r#"{"host":"pi.local","user":"ann","terminal":"carrier-pigeon","files":{"by":"post"}}"#;
        let ssh: SshSettings = serde_json::from_str(later).unwrap();
        assert_eq!(ssh.terminal, SshTerminal::Automatic);
        assert_eq!(ssh.files, Some(SshFiles::Unknown));
        let text = serde_json::to_string(&ssh).unwrap();
        assert_eq!(serde_json::from_str::<SshSettings>(&text).unwrap(), ssh);
        for odd in ["null", "7", "[]", "{}", "\"\""] {
            let odd =
                format!(r#"{{"host":"pi.local","user":"ann","terminal":{odd},"files":null}}"#);
            let odd: SshSettings = serde_json::from_str(&odd).unwrap();
            assert_eq!((odd.terminal, odd.files), (SshTerminal::Automatic, None));
        }
    }

    #[test]
    fn a_key_does_not_show_its_private_half() {
        let key = SshKey {
            private_key: "the-private-half".to_owned(),
            public_key: "ssh-ed25519 AAAA ann".to_owned(),
            fingerprint: "SHA256:x".to_owned(),
            kind: "ED25519".to_owned(),
        };
        let shown = format!("{key:?}");
        assert!(shown.contains("ssh-ed25519 AAAA ann"));
        assert!(!shown.contains("the-private-half"), "{shown}");
    }

    /// Keys made for this test and used nowhere.
    #[cfg(feature = "ssh")]
    #[test]
    fn a_key_is_made_and_read_back() {
        let made = ssh_make_key("Ferry on\na phone".to_owned()).unwrap();
        assert_eq!(made.kind, "ED25519");
        assert!(made.public_key.starts_with("ssh-ed25519 "));
        assert!(made.public_key.ends_with(" Ferry on a phone"), "{made:?}");
        assert!(made.fingerprint.starts_with("SHA256:"));
        let read = ssh_read_key(made.private_key.clone(), None).unwrap();
        assert!(read == made);
        // A passphrase a key does not need is no error.
        assert!(ssh_read_key(made.private_key.clone(), Some("x".to_owned())).is_ok());
        let shown = ssh_fingerprint(made.public_key.clone());
        assert_eq!(shown.as_ref(), Some(&made.fingerprint));
        assert_eq!(ssh_fingerprint("no key".to_owned()), None);
        let other = ssh_make_key(String::new()).unwrap();
        assert_ne!(other.fingerprint, made.fingerprint);
    }

    #[cfg(feature = "ssh")]
    #[test]
    fn what_is_no_key_is_said_without_repeating_it() {
        for text in ["", "my-secret-text", "ssh-ed25519 AAAA ann"] {
            let error = ssh_read_key(text.to_owned(), None).unwrap_err();
            assert_eq!(error.detail().code, "connection.ssh.key.unreadable");
            assert!(text.is_empty() || !format!("{error:?}").contains(text));
        }
    }

    #[test]
    fn a_computer_without_an_address_is_not_asked() {
        let error = runtime::block_on(ssh_host_key(" ".to_owned(), 22)).unwrap_err();
        assert_eq!(error.detail().code, "connection.ssh.host.empty");
    }
}
