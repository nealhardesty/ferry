//! From a connection's settings to a live backend (ARCHITECTURE §7).
//!
//! Each network backend of `ferry-store` sits behind a cargo feature of the
//! same name, and this crate has a feature for each. The exported API does
//! not change with them: a connection whose backend was not built is still
//! listed and edited, and answers `Unsupported`, code
//! `store.backend.not-built`, when used. [`built`] says which are present.
//!
//! The shape of a connection's settings in the database is defined here
//! (ARCHITECTURE §8: "JSON columns belong to the crate that reads them"):
//! each kind's settings record, as JSON. Nothing secret is in it.

use std::sync::Arc;

use ferry_db::ConnectionKind as DbKind;
use ferry_store::layer::LayerConfig;
use ferry_store::{Abilities, RelPath, Store};
use zeroize::Zeroizing;

use crate::connections::{
    ConnectionKind, ConnectionSettings, S3Settings, SmbSettings, WebDavSettings,
};
use crate::error::{ErrorKind, FerryError};

/// A backend and whether this build has it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct BackendInfo {
    /// The kind of connection.
    pub kind: ConnectionKind,
    /// Whether this build can use such a connection.
    pub built: bool,
}

/// Every kind of connection, and whether this build has its backend.
pub(crate) fn built() -> Vec<BackendInfo> {
    vec![
        BackendInfo {
            kind: ConnectionKind::Smb,
            built: cfg!(feature = "smb"),
        },
        BackendInfo {
            kind: ConnectionKind::S3,
            built: cfg!(feature = "s3"),
        },
        BackendInfo {
            kind: ConnectionKind::GoogleDrive,
            built: cfg!(feature = "drive"),
        },
        BackendInfo {
            kind: ConnectionKind::WebDav,
            built: cfg!(feature = "webdav"),
        },
        BackendInfo {
            kind: ConnectionKind::Ssh,
            built: cfg!(feature = "ssh"),
        },
    ]
}

/// Whether this build has the backend for `kind`.
pub(crate) fn is_built(kind: ConnectionKind) -> bool {
    built()
        .iter()
        .any(|backend| backend.kind == kind && backend.built)
}

/// The error for a backend this build lacks.
pub(crate) fn not_built(what: &str) -> FerryError {
    FerryError::new(ErrorKind::Unsupported, "store.backend.not-built")
        .with_message(format!("this build of Ferry cannot connect to {what}"))
}

/// The error for a connection that needs a secret the secret store no
/// longer has.
#[cfg_attr(
    not(any(feature = "smb", feature = "s3", feature = "ssh")),
    allow(dead_code)
)]
pub(crate) fn secret_missing(what: &str) -> FerryError {
    FerryError::new(ErrorKind::Auth, "connection.secret.missing")
        .with_message(format!("the {what} is not in the secret store"))
}

/// A stored connection's settings, typed.
///
/// # Errors
///
/// `Corrupt`, code `connection.settings.unreadable`, when the stored JSON
/// is not this kind's settings.
pub(crate) fn settings_of(
    connection: &ferry_db::Connection,
) -> Result<ConnectionSettings, FerryError> {
    settings_from(connection.kind, connection.settings.clone())
}

/// As [`settings_of`], for settings that are not in the database.
pub(crate) fn settings_from(
    kind: DbKind,
    json: serde_json::Value,
) -> Result<ConnectionSettings, FerryError> {
    let unreadable = |error: serde_json::Error| {
        FerryError::new(ErrorKind::Corrupt, "connection.settings.unreadable").with_message(error)
    };
    Ok(match kind {
        DbKind::Smb => ConnectionSettings::Smb {
            smb: serde_json::from_value(json).map_err(unreadable)?,
        },
        DbKind::S3 => ConnectionSettings::S3 {
            s3: serde_json::from_value(json).map_err(unreadable)?,
        },
        DbKind::WebDav => ConnectionSettings::WebDav {
            webdav: serde_json::from_value(json).map_err(unreadable)?,
        },
        DbKind::GoogleDrive => ConnectionSettings::GoogleDrive {
            drive: serde_json::from_value(json).map_err(unreadable)?,
        },
        DbKind::Ssh => ConnectionSettings::Ssh {
            ssh: serde_json::from_value(json).map_err(unreadable)?,
        },
    })
}

/// Settings as the JSON the database keeps, with the kind beside it.
pub(crate) fn settings_json(settings: &ConnectionSettings) -> (DbKind, serde_json::Value) {
    let (kind, json) = match settings {
        ConnectionSettings::Smb { smb } => (DbKind::Smb, serde_json::to_value(smb)),
        ConnectionSettings::S3 { s3 } => (DbKind::S3, serde_json::to_value(s3)),
        ConnectionSettings::WebDav { webdav } => (DbKind::WebDav, serde_json::to_value(webdav)),
        ConnectionSettings::GoogleDrive { drive } => {
            (DbKind::GoogleDrive, serde_json::to_value(drive))
        }
        ConnectionSettings::Ssh { ssh } => (DbKind::Ssh, serde_json::to_value(ssh)),
    };
    (kind, json.unwrap_or(serde_json::Value::Null))
}

/// Whether a host is reached over Tailscale (SPEC §8.8): a `.ts.net` name
/// or an address in the tailnet ranges.
pub(crate) fn is_tailnet_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.ends_with(".ts.net") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (64..128).contains(&b)
        }
        Ok(std::net::IpAddr::V6(v6)) => {
            let s = v6.segments();
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
        Err(_) => false,
    }
}

/// The host of a URL, without a URL parser: what lies between the scheme
/// and the first `/`, less any user name and port. Good enough to ask
/// whether it is a tailnet host; nothing is connected to by it.
pub(crate) fn host_of_url(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(v6) = host.strip_prefix('[') {
        return v6.split(']').next().unwrap_or(v6);
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

/// How much of a connection is reached over Tailscale (SPEC §8.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tailnet {
    /// None of its addresses.
    No,
    /// Its away address: the home address may still answer.
    Away,
    /// Every address it has. With Tailscale off there is nothing to try.
    Only,
}

/// Which of a connection's addresses are tailnet hosts.
pub(crate) fn tailnet_of(connection: &ferry_db::Connection) -> Tailnet {
    let hosts: Vec<String> = match settings_of(connection) {
        Ok(ConnectionSettings::Smb { smb }) => std::iter::once(smb.host)
            .chain(smb.away_host)
            .filter(|host| !host.trim().is_empty())
            .collect(),
        Ok(ConnectionSettings::Ssh { ssh }) => std::iter::once(ssh.host)
            .chain(ssh.away_host)
            .filter(|host| !host.trim().is_empty())
            .collect(),
        Ok(ConnectionSettings::WebDav { webdav }) => vec![host_of_url(&webdav.url).to_owned()],
        Ok(ConnectionSettings::S3 { s3 }) => s3
            .endpoint
            .iter()
            .map(|endpoint| host_of_url(endpoint).to_owned())
            .collect(),
        _ => Vec::new(),
    };
    let tailnet = hosts.iter().filter(|host| is_tailnet_host(host)).count();
    if tailnet == 0 {
        Tailnet::No
    } else if tailnet == hosts.len() {
        Tailnet::Only
    } else {
        Tailnet::Away
    }
}

/// The addresses among those the app reported that are Tailscale's
/// (SPEC §8.8): `100.64.0.0/10` and `fd7a:115c:a1e0::/48`. Anything else
/// in the list is not counted, so a platform that reports every address
/// of an interface does no harm. What the core cannot check is which
/// interface an address is on: the app reports the addresses of VPN
/// interfaces only, never the mobile one, because carriers use the same
/// IPv4 range.
pub(crate) fn tailscale_up(addresses: &[String]) -> bool {
    addresses.iter().any(|address| {
        let address = address.split(['%', '/']).next().unwrap_or(address);
        address.parse::<std::net::IpAddr>().is_ok() && is_tailnet_host(address)
    })
}

/// The layer settings for a connection (ARCHITECTURE §6.4): two requests at
/// a time for Drive, a longer timeout for a host reached only over
/// Tailscale.
pub(crate) fn layer_config(connection: &ferry_db::Connection) -> LayerConfig {
    match settings_of(connection) {
        Ok(ConnectionSettings::GoogleDrive { .. }) => LayerConfig::drive(),
        Ok(ConnectionSettings::Smb { smb }) if is_tailnet_host(&smb.host) => {
            LayerConfig::tailscale()
        }
        Ok(ConnectionSettings::Ssh { ssh }) if is_tailnet_host(&ssh.host) => {
            LayerConfig::tailscale()
        }
        _ => LayerConfig::default(),
    }
}

/// Builds the backend for `settings`, rooted at `root`, declaring the
/// abilities a probe found when there are any. Does not wrap it in the
/// layers, and does not connect: a backend connects on first use.
///
/// # Errors
///
/// `Unsupported`, code `store.backend.not-built`; `Auth`, code
/// `connection.secret.missing`; or the backend's own refusal of its
/// settings.
pub(crate) async fn open(
    settings: &ConnectionSettings,
    secret: Option<Zeroizing<String>>,
    root: &RelPath,
    probed: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    match settings {
        ConnectionSettings::Smb { smb } => open_smb(smb, secret, root, probed),
        ConnectionSettings::S3 { s3 } => open_s3(s3, secret, root, probed),
        ConnectionSettings::WebDav { webdav } => open_webdav(webdav, secret, root, probed),
        // A Drive is opened through its account (`drive.rs`), which the
        // caller has: `Shared::open_backend`.
        ConnectionSettings::GoogleDrive { .. } => Err(FerryError::internal(
            "connection.drive.unexpected",
            "a Google Drive is opened through its account",
        )),
        ConnectionSettings::Ssh { ssh } => open_ssh(ssh, secret, root, probed),
    }
}

// ------------------------------------------------------------------- SMB

/// Who an SMB connection signs in as.
///
/// `SmbCredentials::account_in` takes three strings, the domain first.
/// They were once passed here user first, which sent the password as the
/// user name; so the variant is built by its field names, where an order
/// cannot be got wrong, and a test below holds each to its place.
#[cfg(feature = "smb")]
pub(crate) fn smb_credentials(
    smb: &SmbSettings,
    secret: Option<Zeroizing<String>>,
) -> Result<ferry_store::backend::smb::SmbCredentials, FerryError> {
    use crate::connections::SmbSignIn;
    use ferry_store::backend::smb::SmbCredentials;

    Ok(match smb.sign_in {
        SmbSignIn::Guest => SmbCredentials::Guest,
        SmbSignIn::Anonymous => SmbCredentials::Anonymous,
        SmbSignIn::Account => {
            let user = smb
                .user
                .clone()
                .filter(|user| !user.is_empty())
                .ok_or_else(|| {
                    FerryError::new(ErrorKind::Auth, "connection.smb.user.missing")
                        .with_message("an SMB account needs a user name")
                })?;
            let password = secret.ok_or_else(|| secret_missing("SMB password"))?;
            SmbCredentials::Account {
                user,
                password: Zeroizing::new(password.as_str().to_owned()),
                domain: smb.domain.clone().unwrap_or_default().trim().to_owned(),
            }
        }
    })
}

/// The SMB client's settings for these connection settings.
#[cfg(feature = "smb")]
pub(crate) fn smb_config(
    smb: &SmbSettings,
    secret: Option<Zeroizing<String>>,
    root: &RelPath,
) -> Result<ferry_store::backend::smb::SmbConfig, FerryError> {
    use ferry_store::backend::smb::{SmbAddress, SmbConfig};

    let credentials = smb_credentials(smb, secret)?;
    let mut config = SmbConfig::new(smb.host.trim(), smb.share.trim())
        .with_port(smb.port)
        .with_root(root.clone())
        .with_credentials(credentials);
    if let Some(away) = smb
        .away_host
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
    {
        config = config.with_away_address(SmbAddress::new(away).with_port(smb.port));
    }
    Ok(config)
}

/// Whether these settings are for all of a server's shares (SPEC §8.11):
/// no share is named. With a share named, the connection is that share.
pub(crate) fn smb_all_shares(smb: &SmbSettings) -> bool {
    smb.share.trim().is_empty()
}

/// Whether a stored connection is an SMB one for all of a server's
/// shares. Anything else, and anything unreadable, is not.
pub(crate) fn is_all_shares(connection: &ferry_db::Connection) -> bool {
    matches!(
        settings_of(connection),
        Ok(ConnectionSettings::Smb { smb }) if smb_all_shares(&smb)
    )
}

/// The server of an all-shares connection: one connection to it, which
/// every location on it shares (`registry.rs` keeps it).
#[cfg(feature = "smb")]
pub(crate) fn smb_server(
    smb: &SmbSettings,
    secret: Option<Zeroizing<String>>,
) -> Result<ferry_store::backend::smb::SmbServer, FerryError> {
    use ferry_store::backend::smb::SmbServer;
    Ok(SmbServer::new(smb_config(smb, secret, &RelPath::root())?))
}

/// What a location at `root` on an all-shares connection opens as
/// (SPEC §8.11): the server itself at the top, and below it the folder's
/// own share, exactly as a connection to that one share would open it.
/// So a sync's side, which is always inside a share, is a single-share
/// store with that share's own identities, free space and probe.
#[cfg(feature = "smb")]
pub(crate) fn smb_on_server(
    server: &ferry_store::backend::smb::SmbServer,
    root: &RelPath,
    probed: Option<Abilities>,
) -> Arc<dyn Store> {
    let mut names = root.segments();
    let Some(share) = names.next() else {
        return Arc::new(server.clone());
    };
    let inside = RelPath::from_segments(names).unwrap_or_else(|_| RelPath::root());
    let mut store = server.share_store(share, inside);
    if let Some(abilities) = probed {
        store = store.with_abilities(abilities);
    }
    Arc::new(store)
}

#[cfg(feature = "smb")]
fn open_smb(
    smb: &SmbSettings,
    secret: Option<Zeroizing<String>>,
    root: &RelPath,
    probed: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    use ferry_store::backend::smb::SmbStore;
    if smb_all_shares(smb) {
        return Ok(smb_on_server(&smb_server(smb, secret)?, root, probed));
    }
    let mut store = SmbStore::new(smb_config(smb, secret, root)?);
    if let Some(abilities) = probed {
        store = store.with_abilities(abilities);
    }
    Ok(Arc::new(store))
}

#[cfg(not(feature = "smb"))]
fn open_smb(
    _: &SmbSettings,
    _: Option<Zeroizing<String>>,
    _: &RelPath,
    _: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    Err(not_built("SMB"))
}

// ------------------------------------------------------------------- SSH

/// The computer of an SSH connection: one connection to it, which every
/// location and every terminal shares (`registry.rs` keeps it). Nothing is
/// contacted yet.
#[cfg(feature = "ssh")]
pub(crate) fn ssh_server(
    ssh: &crate::ssh::SshSettings,
    secret: Option<Zeroizing<String>>,
) -> Result<ferry_store::backend::ssh::SshServer, FerryError> {
    Ok(ferry_store::backend::ssh::SshServer::new(ssh_config(
        ssh, secret,
    )?)?)
}

/// What such a computer is reached with.
#[cfg(feature = "ssh")]
pub(crate) fn ssh_config(
    ssh: &crate::ssh::SshSettings,
    secret: Option<Zeroizing<String>>,
) -> Result<ferry_store::backend::ssh::SshConfig, FerryError> {
    use crate::ssh::SshSignIn;
    use ferry_store::backend::ssh::{SshConfig, SshCredentials};

    let credentials = match (ssh.sign_in, secret) {
        (SshSignIn::Password, Some(password)) => SshCredentials::password(password.as_str()),
        (SshSignIn::Key, Some(key)) => SshCredentials::key(key.as_str()),
        (SshSignIn::Password, None) => return Err(secret_missing("SSH password")),
        (SshSignIn::Key, None) => return Err(secret_missing("SSH key")),
    };
    // Each address with its own patience: the slower start is Tailscale's,
    // whichever of the two it is (SPEC §8.8).
    let patience = |host: &str| {
        if is_tailnet_host(host) {
            SshConfig::CONNECT_TIMEOUT_TAILNET
        } else {
            SshConfig::CONNECT_TIMEOUT
        }
    };
    let away = ssh.away_host.as_deref().unwrap_or_default();
    let response = if is_tailnet_host(&ssh.host) || is_tailnet_host(away) {
        SshConfig::RESPONSE_TIMEOUT_TAILNET
    } else {
        SshConfig::RESPONSE_TIMEOUT
    };
    let mut config = SshConfig::new(ssh.host.as_str(), ssh.user.trim(), credentials)
        .with_port(ssh.port)
        .with_away_host(away)
        .with_timeouts(patience(&ssh.host), patience(away), response);
    if let Some(key) = ssh.host_key.as_deref().filter(|key| !key.trim().is_empty()) {
        config = config.with_host_key(key);
    }
    if let Some(folder) = &ssh.folder {
        config = config.with_folder(folder.as_str());
    }
    if let Some(way) = ssh.files {
        config = config.with_files_way(way.into());
    }
    Ok(config)
}

/// What a location at `root` on a computer opens as.
#[cfg(feature = "ssh")]
pub(crate) fn ssh_on_server(
    server: &ferry_store::backend::ssh::SshServer,
    root: &RelPath,
    probed: Option<Abilities>,
) -> Arc<dyn Store> {
    let store = server.store_at(root.clone());
    Arc::new(match probed {
        Some(abilities) => store.with_abilities(&abilities),
        None => store,
    })
}

#[cfg(feature = "ssh")]
fn open_ssh(
    ssh: &crate::ssh::SshSettings,
    secret: Option<Zeroizing<String>>,
    root: &RelPath,
    probed: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    Ok(ssh_on_server(&ssh_server(ssh, secret)?, root, probed))
}

#[cfg(not(feature = "ssh"))]
fn open_ssh(
    _: &crate::ssh::SshSettings,
    _: Option<Zeroizing<String>>,
    _: &RelPath,
    _: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    Err(not_built(crate::ssh::WHAT))
}

// -------------------------------------------------------------------- S3

/// A location's key prefix: the connection's own, then the location's root.
#[cfg(any(feature = "s3", test))]
pub(crate) fn s3_prefix(connection_prefix: Option<&str>, root: &RelPath) -> String {
    let base = connection_prefix.unwrap_or("").trim_matches('/');
    match (base.is_empty(), root.is_root()) {
        (true, true) => String::new(),
        (true, false) => root.as_str().to_owned(),
        (false, true) => base.to_owned(),
        (false, false) => format!("{base}/{root}"),
    }
}

#[cfg(feature = "s3")]
fn open_s3(
    s3: &S3Settings,
    secret: Option<Zeroizing<String>>,
    root: &RelPath,
    probed: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    use ferry_store::ProbeReport;
    use ferry_store::backend::s3::{Addressing, S3Config, S3Store};

    let secret = secret.ok_or_else(|| secret_missing("S3 secret key"))?;
    let mut config = S3Config::new(s3.bucket.trim(), s3.access_key_id.trim(), secret.as_str())
        .with_prefix(s3_prefix(s3.prefix.as_deref(), root))
        .with_addressing(if s3.virtual_host_style {
            Addressing::VirtualHost
        } else {
            Addressing::Path
        });
    if let Some(endpoint) = s3
        .endpoint
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        config = config.with_endpoint(endpoint);
    }
    if let Some(region) = s3
        .region
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        config = config.with_region(region);
    }
    let mut store = S3Store::new(config)?;
    if let Some(abilities) = probed {
        store = store.with_probed(&ProbeReport::declared(abilities));
    }
    Ok(Arc::new(store))
}

#[cfg(not(feature = "s3"))]
fn open_s3(
    _: &S3Settings,
    _: Option<Zeroizing<String>>,
    _: &RelPath,
    _: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    Err(not_built("S3"))
}

// ------------------------------------------------------------- WebDAV

/// The address of a location's folder: the connection's address with the
/// location's path added, each part percent-encoded.
#[cfg_attr(not(feature = "webdav"), allow(dead_code))]
fn webdav_url(base: &str, root: &RelPath) -> String {
    let mut url = base.trim().trim_end_matches('/').to_owned();
    for part in root.as_str().split('/').filter(|part| !part.is_empty()) {
        url.push('/');
        for byte in part.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                url.push(char::from(byte));
            } else {
                url.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    url
}

#[cfg(feature = "webdav")]
fn open_webdav(
    webdav: &WebDavSettings,
    secret: Option<Zeroizing<String>>,
    root: &RelPath,
    probed: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    use ferry_store::ProbeReport;
    use ferry_store::backend::net::{CertFingerprint, TlsOptions};
    use ferry_store::backend::webdav::{WebDavConfig, WebDavStore};

    let mut config = WebDavConfig::new(webdav_url(&webdav.url, root));
    match (
        webdav
            .user
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty()),
        secret,
    ) {
        (Some(user), Some(password)) => config = config.with_password(user, password.as_str()),
        (Some(_), None) => return Err(secret_missing("WebDAV password")),
        // A secret with no user is a bearer token (an app password some
        // servers hand out that way).
        (None, Some(token)) => config = config.with_bearer(token.as_str()),
        (None, None) => {}
    }
    if let Some(pin) = webdav
        .pinned_certificate
        .as_deref()
        .map(str::trim)
        .filter(|pin| !pin.is_empty())
    {
        config = config.with_tls(TlsOptions::new().with_pinned(CertFingerprint::from_hex(pin)?));
    }
    let mut store = WebDavStore::new(config)?;
    if let Some(abilities) = probed {
        store = store.with_probed(&ProbeReport::declared(abilities));
    }
    Ok(Arc::new(store))
}

#[cfg(not(feature = "webdav"))]
fn open_webdav(
    _: &WebDavSettings,
    _: Option<Zeroizing<String>>,
    _: &RelPath,
    _: Option<Abilities>,
) -> Result<Arc<dyn Store>, FerryError> {
    Err(not_built("WebDAV"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::SmbSignIn;

    fn smb() -> SmbSettings {
        SmbSettings {
            host: "nas.local".into(),
            away_host: Some("nas.tailnet.ts.net".into()),
            port: 445,
            share: "media".into(),
            user: Some("someone".into()),
            domain: None,
            sign_in: SmbSignIn::Account,
        }
    }

    /// The regression test for the password sent as the user name: each
    /// of the three strings is in its own place.
    #[cfg(feature = "smb")]
    #[test]
    fn an_smb_account_is_its_user_its_password_and_its_domain_each_in_its_place() {
        use ferry_store::backend::smb::SmbCredentials;
        let mut settings = smb();
        settings.domain = Some("WORKGROUP".into());
        let secret = Some(Zeroizing::new("synthetic-password".to_owned()));
        match smb_credentials(&settings, secret.clone()).unwrap() {
            SmbCredentials::Account {
                user,
                password,
                domain,
                ..
            } => {
                assert_eq!(user, "someone");
                assert_eq!(password.as_str(), "synthetic-password");
                assert_eq!(domain, "WORKGROUP");
            }
            _ => panic!("an account signs in as an account"),
        }
        settings.domain = None;
        match smb_credentials(&settings, secret).unwrap() {
            SmbCredentials::Account {
                user,
                password,
                domain,
                ..
            } => {
                assert_eq!(user, "someone");
                assert_eq!(password.as_str(), "synthetic-password");
                assert_eq!(domain, "");
            }
            _ => panic!("an account signs in as an account"),
        }
        // No password: refused here, and nothing is sent anywhere.
        let none = smb_credentials(&settings, None).err().unwrap();
        assert_eq!(none.detail().code, "connection.secret.missing");
        settings.sign_in = SmbSignIn::Guest;
        assert!(smb_credentials(&settings, None).unwrap().is_guest());
    }

    #[test]
    fn tailnet_hosts_are_recognised() {
        assert!(is_tailnet_host("nas.tailnet.ts.net"));
        assert!(is_tailnet_host("NAS.Tailnet.TS.net."));
        assert!(is_tailnet_host("100.64.0.1"));
        assert!(is_tailnet_host("100.127.255.254"));
        assert!(is_tailnet_host("fd7a:115c:a1e0::1"));
        assert!(!is_tailnet_host("100.128.0.1"));
        assert!(!is_tailnet_host("192.168.1.2"));
        assert!(!is_tailnet_host("nas.local"));
        // Only addresses count as "Tailscale is up", and only its own.
        assert!(tailscale_up(&[
            "192.168.1.4".into(),
            "100.101.102.103".into()
        ]));
        assert!(tailscale_up(&["fd7a:115c:a1e0::12%utun4".into()]));
        assert!(tailscale_up(&["100.64.0.9/32".into()]));
        assert!(!tailscale_up(&[]));
        assert!(!tailscale_up(&["192.168.1.4".into(), "fe80::1".into()]));
        assert!(!tailscale_up(&["phone.tailnet.ts.net".into()]));
        for (url, host) in [
            ("https://nas.tailnet.ts.net/dav/", "nas.tailnet.ts.net"),
            ("http://user:pw@100.64.0.7:8080/x", "100.64.0.7"),
            ("https://[fd7a:115c:a1e0::5]:443/", "fd7a:115c:a1e0::5"),
            ("nas.local:9000", "nas.local"),
            ("https://s3.example.com", "s3.example.com"),
        ] {
            assert_eq!(host_of_url(url), host);
        }
    }

    #[test]
    fn a_webdav_location_is_its_connections_address_and_its_path() {
        let root = RelPath::new("My Files/café").unwrap();
        assert_eq!(
            webdav_url("https://dav.example/remote.php/dav/ ", &root),
            "https://dav.example/remote.php/dav/My%20Files/caf%C3%A9"
        );
        assert_eq!(
            webdav_url("https://dav.example/", &RelPath::root()),
            "https://dav.example"
        );
    }

    #[test]
    fn settings_round_trip_through_the_database_form() {
        let settings = ConnectionSettings::Smb { smb: smb() };
        let (kind, json) = settings_json(&settings);
        assert_eq!(kind, DbKind::Smb);
        assert_eq!(json["host"], "nas.local");
        let mut spec = ferry_db::ConnectionSpec::new(kind, "NAS");
        spec.settings = json;
        let db = ferry_db::Db::open_in_memory().unwrap();
        let stored = db.create_connection(&spec, 1).unwrap();
        assert_eq!(settings_of(&stored).unwrap(), settings);
    }

    #[test]
    fn settings_of_another_shape_are_corrupt_not_a_panic() {
        let mut spec = ferry_db::ConnectionSpec::new(DbKind::S3, "bucket");
        spec.settings = serde_json::json!({"host": 5});
        let db = ferry_db::Db::open_in_memory().unwrap();
        let stored = db.create_connection(&spec, 1).unwrap();
        let error = settings_of(&stored).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Corrupt);
        assert_eq!(error.detail().code, "connection.settings.unreadable");
    }

    #[test]
    fn a_key_prefix_joins_the_connections_and_the_locations() {
        let root = RelPath::root();
        let sub = RelPath::new("photos/2026").unwrap();
        assert_eq!(s3_prefix(None, &root), "");
        assert_eq!(s3_prefix(Some("/backups/"), &root), "backups");
        assert_eq!(s3_prefix(None, &sub), "photos/2026");
        assert_eq!(s3_prefix(Some("backups"), &sub), "backups/photos/2026");
    }

    #[test]
    fn a_tailnet_only_server_gets_the_longer_timeout() {
        let db = ferry_db::Db::open_in_memory().unwrap();
        let mut away = smb();
        away.host = "nas.tailnet.ts.net".into();
        let (kind, json) = settings_json(&ConnectionSettings::Smb { smb: away });
        let mut spec = ferry_db::ConnectionSpec::new(kind, "NAS");
        spec.settings = json;
        let stored = db.create_connection(&spec, 1).unwrap();
        assert_eq!(
            layer_config(&stored).timeout,
            LayerConfig::TAILSCALE_TIMEOUT
        );
    }

    #[test]
    fn the_list_of_backends_names_every_kind_once() {
        let kinds: Vec<_> = built().into_iter().map(|b| b.kind).collect();
        assert_eq!(kinds.len(), 5);
        assert!(is_built(ConnectionKind::Smb) == cfg!(feature = "smb"));
    }

    #[cfg(feature = "smb")]
    #[test]
    fn an_smb_account_without_its_password_is_an_auth_error() {
        let error = smb_config(&smb(), None, &RelPath::root()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Auth);
        assert_eq!(error.detail().code, "connection.secret.missing");
        let mut guest = smb();
        guest.sign_in = SmbSignIn::Guest;
        assert!(smb_config(&guest, None, &RelPath::root()).is_ok());
    }

    #[cfg(not(feature = "smb"))]
    #[test]
    fn a_backend_that_was_not_built_says_so() {
        let result = crate::runtime::block_on(open(
            &ConnectionSettings::Smb { smb: smb() },
            None,
            &RelPath::root(),
            None,
        ));
        let error = result.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(error.detail().code, "store.backend.not-built");
    }
}
