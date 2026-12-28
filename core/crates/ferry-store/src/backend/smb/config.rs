//! How to reach one SMB share (SPEC §8.3): addresses, share, credentials,
//! and the patience a link deserves (SPEC §8.8).

use std::fmt;
use std::net::IpAddr;
use std::time::Duration;

use zeroize::Zeroizing;

use crate::path::RelPath;

/// The standard SMB port.
pub const DEFAULT_PORT: u16 = 445;

/// Who signs in (SPEC §8.3: sign-in is NTLM).
///
/// The password is wiped from memory when the value is dropped and is never
/// printed: `Debug` shows `***` (ARCHITECTURE §5.3). The SMB client keeps
/// its own copy for as long as a connection lives, so that it can sign in
/// again after a drop; that copy goes when the store is dropped.
#[derive(Clone)]
#[non_exhaustive]
pub enum SmbCredentials {
    /// A named account.
    Account {
        /// The user name.
        user: String,
        /// The password.
        password: Zeroizing<String>,
        /// The domain or workgroup. Empty for a home server.
        domain: String,
    },
    /// The server's guest account: the name `Guest` with no password.
    Guest,
    /// No name at all (a null session, as `smbclient -N`). Some servers
    /// take this and refuse [`Guest`](Self::Guest), and some the reverse.
    Anonymous,
}

impl SmbCredentials {
    /// A named account with no domain.
    #[must_use]
    pub fn account(user: impl Into<String>, password: impl Into<String>) -> Self {
        Self::Account {
            user: user.into(),
            password: Zeroizing::new(password.into()),
            domain: String::new(),
        }
    }

    /// A named account in a domain or workgroup.
    #[must_use]
    pub fn account_in(
        domain: impl Into<String>,
        user: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        Self::Account {
            user: user.into(),
            password: Zeroizing::new(password.into()),
            domain: domain.into(),
        }
    }

    /// Whether this is a sign-in without an account.
    #[must_use]
    pub fn is_guest(&self) -> bool {
        !matches!(self, Self::Account { .. })
    }

    /// The (user, password, domain) the client is given.
    pub(super) fn parts(&self) -> (&str, &str, &str) {
        match self {
            Self::Account {
                user,
                password,
                domain,
            } => (user, password.as_str(), domain),
            Self::Guest => ("Guest", "", ""),
            Self::Anonymous => ("", "", ""),
        }
    }
}

impl fmt::Debug for SmbCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Account { user, domain, .. } => f
                .debug_struct("Account")
                .field("user", user)
                .field("password", &"***")
                .field("domain", domain)
                .finish(),
            Self::Guest => f.write_str("Guest"),
            Self::Anonymous => f.write_str("Anonymous"),
        }
    }
}

/// When the connection is encrypted (SPEC §8.3: "encryption is used when
/// the server supports it").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SmbEncryption {
    /// Encrypt whenever the server can, and go on signed but in the clear
    /// when it cannot (an SMB 2 server, encryption switched off, a guest
    /// session). The default, and what SPEC §8.3 asks for.
    #[default]
    WhenOffered,
    /// Encrypt or fail. A server that cannot encrypt is `Unsupported`.
    Required,
    /// Encrypt only when the server or the share demands it.
    WhenDemanded,
}

/// One address of a server: the host as the user typed it, and a port.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SmbAddress {
    /// A name or an IP address.
    pub host: String,
    /// The TCP port.
    pub port: u16,
}

impl SmbAddress {
    /// `host` on the standard port.
    #[must_use]
    pub fn new(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: DEFAULT_PORT,
        }
    }

    /// This address on another port.
    #[must_use]
    pub fn with_port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// Whether this is a tailnet host (SPEC §8.8): an address in
    /// `100.64.0.0/10` or `fd7a:115c:a1e0::/48`, or a name ending
    /// `.ts.net`.
    #[must_use]
    pub fn is_tailnet(&self) -> bool {
        is_tailnet_host(&self.host)
    }

    /// `host:port` in the form a socket address is written, with an IPv6
    /// address in brackets.
    #[must_use]
    pub fn socket_text(&self) -> String {
        let host = self.host.trim_start_matches('[').trim_end_matches(']');
        if host.contains(':') {
            format!("[{host}]:{}", self.port)
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

impl fmt::Display for SmbAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.socket_text())
    }
}

/// Whether `host` is reached over Tailscale (SPEC §8.8). The range alone
/// says nothing about whether Tailscale is *connected*; that is the app's
/// to find out. Here it only decides how patient to be.
#[must_use]
pub fn is_tailnet_host(host: &str) -> bool {
    let host = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            // 100.64.0.0/10
            IpAddr::V4(v4) => {
                let [a, b, ..] = v4.octets();
                a == 100 && (64..128).contains(&b)
            }
            // fd7a:115c:a1e0::/48
            IpAddr::V6(v6) => {
                let s = v6.segments();
                s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
            }
        };
    }
    let lower = host.to_ascii_lowercase();
    lower == "ts.net" || lower.ends_with(".ts.net")
}

/// Everything needed to open one location on an SMB server (SPEC §8.3).
///
/// ```
/// use ferry_store::backend::smb::{SmbConfig, SmbCredentials};
///
/// let config = SmbConfig::new("nas.local", "media")
///     .with_away_host("nas.tailnet-name.ts.net")
///     .with_credentials(SmbCredentials::account("alice", "…"));
/// assert_eq!(config.addresses().len(), 2);
/// assert!(config.addresses()[1].is_tailnet());
/// assert!(!format!("{config:?}").contains('…'));
/// ```
#[derive(Clone, Debug)]
pub struct SmbConfig {
    pub(super) home: SmbAddress,
    pub(super) away: Option<SmbAddress>,
    pub(super) share: String,
    pub(super) root: RelPath,
    pub(super) credentials: SmbCredentials,
    pub(super) encryption: SmbEncryption,
    pub(super) connect_timeout: Option<Duration>,
    pub(super) response_timeout: Option<Duration>,
    pub(super) compression: bool,
}

impl SmbConfig {
    /// TCP connect patience on a local network.
    pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
    /// TCP connect patience for a tailnet host: a relayed connection is
    /// slower to start (SPEC §8.8).
    pub const CONNECT_TIMEOUT_TAILNET: Duration = Duration::from_secs(20);
    /// How long one request may go unanswered on a local network. The
    /// timeout layer above enforces "no progress" (ARCHITECTURE §6.4); this
    /// is the client's own backstop, the same length, so that a dead link
    /// is noticed even by a caller that did not wrap the store.
    pub const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
    /// The same for a tailnet host (ARCHITECTURE §6.4: 60 seconds).
    pub const RESPONSE_TIMEOUT_TAILNET: Duration = Duration::from_secs(60);

    /// The share `share` on `host`, port 445, signed in as guest, rooted
    /// at the top of the share.
    #[must_use]
    pub fn new(host: impl Into<String>, share: impl Into<String>) -> Self {
        Self {
            home: SmbAddress::new(host),
            away: None,
            share: share.into(),
            root: RelPath::root(),
            credentials: SmbCredentials::Guest,
            encryption: SmbEncryption::default(),
            connect_timeout: None,
            response_timeout: None,
            compression: false,
        }
    }

    /// Every share of `host` (SPEC §8.11), for
    /// [`SmbServer`](super::SmbServer): port 445, signed in as guest. No
    /// share is named.
    #[must_use]
    pub fn server(host: impl Into<String>) -> Self {
        Self::new(host, "")
    }

    /// Whether no share is named: the settings are for all of the
    /// server's shares.
    #[must_use]
    pub fn is_all_shares(&self) -> bool {
        self.share.is_empty()
    }

    /// Uses another port for the home address.
    #[must_use]
    pub fn with_port(mut self, port: u16) -> Self {
        self.home.port = port;
        self
    }

    /// Adds the away address (SPEC §8.8): tried when the home address does
    /// not answer, on port 445.
    #[must_use]
    pub fn with_away_host(mut self, host: impl Into<String>) -> Self {
        self.away = Some(SmbAddress::new(host));
        self
    }

    /// Adds the away address with its own port.
    #[must_use]
    pub fn with_away_address(mut self, address: SmbAddress) -> Self {
        self.away = Some(address);
        self
    }

    /// Signs in as `credentials`.
    #[must_use]
    pub fn with_credentials(mut self, credentials: SmbCredentials) -> Self {
        self.credentials = credentials;
        self
    }

    /// Roots the location at a folder inside the share.
    #[must_use]
    pub fn with_root(mut self, root: RelPath) -> Self {
        self.root = root;
        self
    }

    /// Chooses when to encrypt.
    #[must_use]
    pub fn with_encryption(mut self, encryption: SmbEncryption) -> Self {
        self.encryption = encryption;
        self
    }

    /// Overrides how long a TCP connect may take, for every address.
    #[must_use]
    pub fn with_connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = Some(timeout);
        self
    }

    /// Overrides how long one request may go unanswered, for every
    /// address.
    #[must_use]
    pub fn with_response_timeout(mut self, timeout: Duration) -> Self {
        self.response_timeout = Some(timeout);
        self
    }

    /// Turns LZ4 compression on (SMB 3.1.1 servers only). Off by default:
    /// photos and video do not compress, and trying costs battery.
    #[must_use]
    pub fn with_compression(mut self, compression: bool) -> Self {
        self.compression = compression;
        self
    }

    /// The same server and sign-in, another share.
    #[must_use]
    pub fn with_share(mut self, share: impl Into<String>) -> Self {
        self.share = share.into();
        self
    }

    /// The addresses, home first.
    #[must_use]
    pub fn addresses(&self) -> Vec<&SmbAddress> {
        std::iter::once(&self.home)
            .chain(self.away.as_ref())
            .collect()
    }

    /// The share's name.
    #[must_use]
    pub fn share(&self) -> &str {
        &self.share
    }

    /// The folder inside the share the location is rooted at.
    #[must_use]
    pub fn root(&self) -> &RelPath {
        &self.root
    }

    /// The sign-in.
    #[must_use]
    pub fn credentials(&self) -> &SmbCredentials {
        &self.credentials
    }

    /// How long a TCP connect to `address` may take.
    #[must_use]
    pub fn connect_timeout_for(&self, address: &SmbAddress) -> Duration {
        self.connect_timeout.unwrap_or(if address.is_tailnet() {
            Self::CONNECT_TIMEOUT_TAILNET
        } else {
            Self::CONNECT_TIMEOUT
        })
    }

    /// How long one request to `address` may go unanswered.
    #[must_use]
    pub fn response_timeout_for(&self, address: &SmbAddress) -> Duration {
        self.response_timeout.unwrap_or(if address.is_tailnet() {
            Self::RESPONSE_TIMEOUT_TAILNET
        } else {
            Self::RESPONSE_TIMEOUT
        })
    }
}
