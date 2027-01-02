//! What a connection to a computer over SSH needs (SPEC §8.12).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use zeroize::Zeroizing;

use super::session::FilesWay;
use crate::error::Result;

/// Keeps the way to the files that was found, for the next connection.
#[derive(Clone)]
pub(super) struct Keep(pub(super) Arc<dyn Fn(FilesWay) -> Result<()> + Send + Sync>);

impl fmt::Debug for Keep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Keep")
    }
}

/// The port SSH uses unless told otherwise.
pub const DEFAULT_PORT: u16 = 22;

/// How to sign in.
///
/// What is secret is wiped from memory when the value is dropped and never
/// printed. The SSH library takes a password as an ordinary string for the
/// moment it sends it, and does not wipe that copy (SPEC §8.12).
#[derive(Clone)]
#[non_exhaustive]
pub enum SshCredentials {
    /// With a password.
    Password(Zeroizing<String>),
    /// With a private key without a passphrase, in OpenSSH's form, as
    /// [`read_key`](super::read_key) and [`make_key`](super::make_key)
    /// return it.
    Key(Zeroizing<String>),
}

impl SshCredentials {
    /// A password.
    #[must_use]
    pub fn password(password: impl Into<String>) -> Self {
        Self::Password(Zeroizing::new(password.into()))
    }

    /// A private key.
    #[must_use]
    pub fn key(private_key: impl Into<String>) -> Self {
        Self::Key(Zeroizing::new(private_key.into()))
    }
}

impl fmt::Debug for SshCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Password(_) => "Password(***)",
            Self::Key(_) => "Key(***)",
        })
    }
}

/// Everything needed to reach one computer and sign in to it.
#[derive(Clone, Debug)]
pub struct SshConfig {
    pub(super) host: String,
    pub(super) away_host: Option<String>,
    pub(super) port: u16,
    pub(super) user: String,
    pub(super) credentials: SshCredentials,
    pub(super) host_key: Option<String>,
    pub(super) folder: Option<String>,
    pub(super) files_way: Option<FilesWay>,
    pub(super) keep: Option<Keep>,
    pub(super) connect_timeout: Duration,
    pub(super) connect_timeout_away: Duration,
    pub(super) response_timeout: Duration,
    pub(super) keep_alive: Duration,
}

impl SshConfig {
    /// How long reaching a computer and signing in may each take.
    pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
    /// The same over Tailscale: a relayed connection is slower to start
    /// (SPEC §8.8).
    pub const CONNECT_TIMEOUT_TAILNET: Duration = Duration::from_secs(20);
    /// How long one request may go unanswered before the connection counts
    /// as lost.
    pub const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
    /// The same over Tailscale.
    pub const RESPONSE_TIMEOUT_TAILNET: Duration = Duration::from_secs(60);
    /// How long a quiet connection waits before asking whether the computer
    /// is still there. Two questions without an answer end it.
    pub const KEEP_ALIVE: Duration = Duration::from_secs(20);

    /// `user` on `host`, port 22, with no key accepted yet: until
    /// [`with_host_key`](Self::with_host_key) every use is refused before
    /// anything is sent.
    #[must_use]
    pub fn new(
        host: impl Into<String>,
        user: impl Into<String>,
        credentials: SshCredentials,
    ) -> Self {
        Self {
            host: host.into().trim().to_owned(),
            away_host: None,
            port: DEFAULT_PORT,
            user: user.into(),
            credentials,
            host_key: None,
            folder: None,
            files_way: None,
            keep: None,
            connect_timeout: Self::CONNECT_TIMEOUT,
            connect_timeout_away: Self::CONNECT_TIMEOUT,
            response_timeout: Self::RESPONSE_TIMEOUT,
            keep_alive: Self::KEEP_ALIVE,
        }
    }

    /// Another TCP port.
    #[must_use]
    pub fn with_port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// The address away from home (SPEC §8.8), tried when the first does not
    /// answer. Empty is none.
    #[must_use]
    pub fn with_away_host(mut self, host: impl Into<String>) -> Self {
        let host = host.into().trim().to_owned();
        self.away_host = (!host.is_empty()).then_some(host);
        self
    }

    /// The computer's key, as the person accepted it: one line,
    /// `ssh-ed25519 AAAA…`.
    #[must_use]
    pub fn with_host_key(mut self, key: impl Into<String>) -> Self {
        self.host_key = Some(key.into());
        self
    }

    /// Where paths begin: empty for the home folder, `/`, or a folder, from
    /// the home folder when it does not begin with `/`.
    #[must_use]
    pub fn with_folder(mut self, folder: impl Into<String>) -> Self {
        self.folder = Some(folder.into());
        self
    }

    /// The way to the files that was found before. SFTP and the other two
    /// may show other folders under the same path, so neither takes the
    /// other's place by itself (SPEC §8.12).
    #[must_use]
    pub fn with_files_way(mut self, way: FilesWay) -> Self {
        self.files_way = Some(way);
        self
    }

    /// Calls `keep` with the way that was found, when it is not the one
    /// that is known, before anything is done over it. Should `keep` fail,
    /// nothing is.
    #[must_use]
    pub fn on_files_way(
        mut self,
        keep: impl Fn(FilesWay) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.keep = Some(Keep(Arc::new(keep)));
        self
    }

    /// How patient to be with the home address, with the away one, and with
    /// one request.
    #[must_use]
    pub fn with_timeouts(mut self, home: Duration, away: Duration, response: Duration) -> Self {
        self.connect_timeout = home;
        self.connect_timeout_away = away;
        self.response_timeout = response;
        self
    }

    /// Where paths begin, as the computer is asked for it: `.` for the home
    /// folder. `~` at the start is the home folder, as people write it.
    pub(super) fn base(&self) -> String {
        let folder = self.folder.as_deref().unwrap_or_default();
        let folder = match folder.strip_prefix('~') {
            Some("") => "",
            Some(rest) if rest.starts_with('/') => rest.trim_start_matches('/'),
            _ => folder,
        };
        match folder {
            "" => ".".to_owned(),
            folder if folder.starts_with('/') => folder.to_owned(),
            folder => format!("./{folder}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_secret_is_printed() {
        let password = SshConfig::new("h", "u", SshCredentials::password("pass-phrase-1"));
        let key = SshConfig::new("h", "u", SshCredentials::key("private-half"));
        assert!(!format!("{password:?}").contains("pass-phrase-1"));
        assert!(!format!("{key:?}").contains("private-half"));
    }

    #[test]
    fn where_paths_begin() {
        let base = |folder: &str| {
            SshConfig::new("h", "u", SshCredentials::password(""))
                .with_folder(folder)
                .base()
        };
        assert_eq!(base(""), ".");
        assert_eq!(base("~"), ".");
        assert_eq!(base("~/"), ".");
        assert_eq!(base("~/a b"), "./a b");
        assert_eq!(base("/"), "/");
        assert_eq!(base("/srv/x"), "/srv/x");
        // A name that begins with a dash is a name.
        assert_eq!(base("-rf"), "./-rf");
        assert_eq!(base("~ann"), "./~ann");
    }
}
