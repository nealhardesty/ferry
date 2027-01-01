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

use crate::core::Core;
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

pub(crate) mod terminal;

pub use terminal::{TerminalSession, TerminalSize, TerminalState, TerminalSupport};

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
    /// Whether a terminal uses mosh where the computer has it.
    #[serde(default)]
    #[uniffi(default = false)]
    pub mosh: bool,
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
        let _ = (host, port);
        Err(crate::backends::not_built(WHAT))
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
    let _ = comment;
    Err(crate::backends::not_built(WHAT))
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
    let _ = (text, passphrase);
    Err(crate::backends::not_built(WHAT))
}

#[uniffi::export]
impl Core {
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
            Err(crate::backends::not_built(WHAT))
        })
        .await
    }

    /// Opens a terminal on this connection's computer, starting in `folder`:
    /// a path of the connection, as Browse has it. `None` is where paths
    /// begin.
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
        size: TerminalSize,
    ) -> Result<Arc<TerminalSession>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let _ = (folder, size);
            shared.ssh_settings_of(connection_id)?;
            Err(crate::backends::not_built(WHAT))
        })
        .await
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
        assert!(!ssh.mosh);
        let text = serde_json::to_string(&ssh).unwrap();
        assert_eq!(serde_json::from_str::<SshSettings>(&text).unwrap(), ssh);
        assert_eq!(ConnectionSettings::Ssh { ssh }.kind(), ConnectionKind::Ssh);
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
}
