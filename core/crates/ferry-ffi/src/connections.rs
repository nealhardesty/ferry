//! Connections: a server, a bucket, a drive (ARCHITECTURE §9.2,
//! "Connections"; SPEC §8).
//!
//! A connection's settings live in the database; its password or secret key
//! lives in the app's secret store under `connection.<id>.secret` and is
//! never returned (ARCHITECTURE §9.1). A [`ConnectionRecord`] only says
//! whether there is one.
//!
//! Testing a connection is a run with a report a person can read: which
//! address answered, how the sign-in went, what the server offers. The same
//! test works on a draft, before anything is saved, because that is when
//! the Add Connection screen needs it.

use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use ferry_db::{ConnectionId, ConnectionSpec, Through};
use ferry_store::{RelPath, Store};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::backends::{self, BackendInfo};
use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::elsewhere::leads_elsewhere;
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::job::{Job, JobContext, job_handle};
use crate::registry::connection_secret;
use crate::runtime;
use crate::ssh::SshSettings;

/// The protocol of a connection (SPEC §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionKind {
    /// An SMB server (SPEC §8.3).
    Smb,
    /// An S3 bucket or a compatible one (SPEC §8.4).
    S3,
    /// A Google Drive (SPEC §8.5).
    GoogleDrive,
    /// A WebDAV server (SPEC §8.6).
    WebDav,
    /// A computer over SSH: its files and a terminal (SPEC §8.12).
    Ssh,
}

impl From<ferry_db::ConnectionKind> for ConnectionKind {
    fn from(kind: ferry_db::ConnectionKind) -> Self {
        match kind {
            ferry_db::ConnectionKind::Smb => Self::Smb,
            ferry_db::ConnectionKind::S3 => Self::S3,
            ferry_db::ConnectionKind::GoogleDrive => Self::GoogleDrive,
            ferry_db::ConnectionKind::WebDav => Self::WebDav,
            ferry_db::ConnectionKind::Ssh => Self::Ssh,
        }
    }
}

/// What is known about reaching a connection. Unreachable is waiting, not
/// failed (SPEC §16.3).
///
/// It follows real use (SPEC §8.10): every request made through the
/// connection keeps it, not only [`Core::test_connection`]. A failure that
/// says nothing about the connection (a missing path, a refusal on one
/// folder) leaves it as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    /// Never reached: nothing has been asked of it yet, by a test or by
    /// use. Not a fault.
    Unknown,
    /// The last request it was sent was answered, whether a test, a
    /// listing, a transfer or a sync run made it.
    Ok,
    /// The last request could not reach it. Waiting, not failed.
    Unreachable,
    /// Its credentials were refused.
    NeedsSignIn,
}

impl From<ferry_db::ConnectionState> for ConnectionState {
    fn from(state: ferry_db::ConnectionState) -> Self {
        match state {
            ferry_db::ConnectionState::Unknown => Self::Unknown,
            ferry_db::ConnectionState::Ok => Self::Ok,
            ferry_db::ConnectionState::Unreachable => Self::Unreachable,
            ferry_db::ConnectionState::NeedsSignIn => Self::NeedsSignIn,
        }
    }
}

impl ConnectionState {
    fn to_db(self) -> ferry_db::ConnectionState {
        match self {
            Self::Unknown => ferry_db::ConnectionState::Unknown,
            Self::Ok => ferry_db::ConnectionState::Ok,
            Self::Unreachable => ferry_db::ConnectionState::Unreachable,
            Self::NeedsSignIn => ferry_db::ConnectionState::NeedsSignIn,
        }
    }
}

/// How an SMB connection signs in (SPEC §8.3).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, uniffi::Enum,
)]
#[serde(rename_all = "snake_case")]
pub enum SmbSignIn {
    /// A named account with a password.
    #[default]
    Account,
    /// The server's guest account.
    Guest,
    /// No name at all. Some servers take this and refuse guest, and some
    /// the reverse.
    Anonymous,
}

const fn smb_port() -> u16 {
    445
}

/// An SMB server (SPEC §8.3, §8.11): all of its shares, or one of them.
/// The password is not here: it is the connection's secret.
///
/// Which of the two is said by [`share`](Self::share): empty for **All
/// shares**, a share's name for **One share**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SmbSettings {
    /// The address used at home: a name or an IP address.
    pub host: String,
    /// The address used away from home, such as a Tailscale name
    /// (SPEC §8.8). Tried when the first does not answer.
    #[serde(default)]
    pub away_host: Option<String>,
    /// The TCP port. 445 unless the server is unusual.
    #[serde(default = "smb_port")]
    #[uniffi(default = 445)]
    pub port: u16,
    /// Empty: **All shares** (SPEC §8.11), the default. The top of the
    /// connection lists the shares this account can open, each as a
    /// folder whose [`BrowseItem::is_share`](crate::BrowseItem) is set,
    /// and a path begins with a share's name.
    ///
    /// A share's name: **One share**. The connection is that share, and a
    /// path has no share in it. For a server that does not let the
    /// account list its shares, and for a person who wants only one.
    /// [`ConnectionReport::shares`] of a test is the list to choose from.
    ///
    /// Changing this on a saved connection changes what every path on it
    /// means, so [`Core::update_connection`] refuses it while a sync or a
    /// vault uses the connection (code `connection.smb.share.in-use`).
    #[serde(default)]
    #[uniffi(default = "")]
    pub share: String,
    /// The user name, for [`SmbSignIn::Account`].
    #[serde(default)]
    pub user: Option<String>,
    /// The domain or workgroup. Empty for a home server.
    #[serde(default)]
    pub domain: Option<String>,
    /// How to sign in.
    #[serde(default)]
    pub sign_in: SmbSignIn,
}

/// An S3 bucket (SPEC §8.4). The secret key is not here: it is the
/// connection's secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct S3Settings {
    /// A custom endpoint, for MinIO, Backblaze B2, Wasabi, Cloudflare R2 or
    /// a NAS. `None`: AWS.
    #[serde(default)]
    pub endpoint: Option<String>,
    /// The region. `None`: `us-east-1`.
    #[serde(default)]
    pub region: Option<String>,
    /// The bucket.
    pub bucket: String,
    /// A key prefix every location on this connection sits under.
    #[serde(default)]
    pub prefix: Option<String>,
    /// The access key ID. It names the key and is not secret.
    pub access_key_id: String,
    /// `https://bucket.endpoint/key` instead of the default
    /// `https://endpoint/bucket/key`. AWS prefers it and some providers
    /// require it.
    #[serde(default)]
    pub virtual_host_style: bool,
}

/// A WebDAV server (SPEC §8.6). The password is not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct WebDavSettings {
    /// The address of the folder, such as
    /// `https://cloud.example/remote.php/dav/files/me`.
    pub url: String,
    /// The user name. `None`: no sign-in.
    #[serde(default)]
    pub user: Option<String>,
    /// The SHA-256 fingerprint of a home server's own certificate, once the
    /// user has accepted it (SPEC §8.7).
    #[serde(default)]
    pub pinned_certificate: Option<String>,
}

/// A Google Drive (SPEC §8.5). It signs in through the connection's
/// account.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Record)]
pub struct DriveSettings {
    /// The ID of the folder to treat as the top. `None`: My Drive.
    #[serde(default)]
    pub root_folder_id: Option<String>,
}

/// A connection's settings, by kind.
// As JSON: one object with one key, the kind (`{"smb": {…}}`). Each
// variant's one field is named for its kind, so "untagged" writes that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(untagged)]
pub enum ConnectionSettings {
    /// An SMB server.
    Smb {
        /// Its settings.
        smb: SmbSettings,
    },
    /// An S3 bucket.
    S3 {
        /// Its settings.
        s3: S3Settings,
    },
    /// A WebDAV server.
    WebDav {
        /// Its settings.
        webdav: WebDavSettings,
    },
    /// A Google Drive.
    GoogleDrive {
        /// Its settings.
        drive: DriveSettings,
    },
    /// A computer over SSH.
    Ssh {
        /// Its settings.
        ssh: SshSettings,
    },
}

impl ConnectionSettings {
    /// The kind these settings are for.
    #[must_use]
    pub fn kind(&self) -> ConnectionKind {
        match self {
            Self::Smb { .. } => ConnectionKind::Smb,
            Self::S3 { .. } => ConnectionKind::S3,
            Self::WebDav { .. } => ConnectionKind::WebDav,
            Self::GoogleDrive { .. } => ConnectionKind::GoogleDrive,
            Self::Ssh { .. } => ConnectionKind::Ssh,
        }
    }

    fn addresses(&self) -> (Option<String>, Option<String>) {
        match self {
            Self::Smb { smb } => (Some(smb.host.clone()), smb.away_host.clone()),
            Self::S3 { s3 } => (s3.endpoint.clone(), None),
            Self::WebDav { webdav } => (Some(webdav.url.clone()), None),
            Self::GoogleDrive { .. } => (None, None),
            Self::Ssh { ssh } => (Some(ssh.host.clone()), ssh.away_host.clone()),
        }
    }
}

/// A connection as the user fills it in: to add, to change, or only to
/// test.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConnectionDraft {
    /// The name shown in the interface and used in conflict copies
    /// (SPEC §6.7).
    pub name: String,
    /// The settings.
    pub settings: ConnectionSettings,
    /// The password or secret key. When changing a connection, `None`
    /// keeps the one already stored. It goes to the app's secret store and
    /// nowhere else (ARCHITECTURE §9.1).
    #[uniffi(default = None)]
    pub secret: Option<String>,
    /// The account it signs in with, for Drive.
    #[uniffi(default = None)]
    pub account_id: Option<i64>,
}

impl fmt::Debug for ConnectionDraft {
    /// Never prints the secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionDraft")
            .field("name", &self.name)
            .field("settings", &self.settings)
            .field("secret", &self.secret.as_ref().map(|_| "***"))
            .field("account_id", &self.account_id)
            .finish()
    }
}

/// A saved connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ConnectionRecord {
    /// Its ID.
    pub id: i64,
    /// The name shown in the interface.
    pub name: String,
    /// The protocol.
    pub kind: ConnectionKind,
    /// The settings.
    pub settings: ConnectionSettings,
    /// Whether a password or secret key is stored for it. The secret
    /// itself is never returned.
    pub has_secret: bool,
    /// The account it signs in with, for Drive.
    pub account_id: Option<i64>,
    /// What is known about reaching it.
    pub state: ConnectionState,
    /// The error code behind the state, such as `store.unreachable`.
    pub state_code: Option<String>,
    /// When it last answered, in Unix milliseconds: `None` until it has
    /// been reached. Kept by real use as the state is, and written at
    /// most every five minutes while requests keep succeeding, so it can
    /// be that much behind (SPEC §8.10).
    pub last_success_ms: Option<i64>,
    /// Whether this build has the backend for it.
    pub backend_built: bool,
    /// When it was added, in Unix milliseconds.
    pub created_ms: i64,
    /// When its definition last changed, in Unix milliseconds.
    pub updated_ms: i64,
}

impl ConnectionRecord {
    pub(crate) fn from_db(connection: &ferry_db::Connection) -> Result<Self, FerryError> {
        let settings = backends::settings_of(connection)?;
        let kind = settings.kind();
        Ok(Self {
            id: connection.id.0,
            name: connection.name.clone(),
            kind,
            settings,
            has_secret: connection.secret_ref.is_some(),
            account_id: connection.account_id.map(|id| id.0),
            state: connection.state.into(),
            state_code: connection.state_detail.clone(),
            last_success_ms: connection.last_success_at,
            backend_built: backends::is_built(kind),
            created_ms: connection.created_at,
            updated_ms: connection.updated_at,
        })
    }
}

/// A share a server offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ShareInfo {
    /// The share's name: what goes in [`SmbSettings::share`] for a
    /// connection to one share.
    pub name: String,
    /// The server's description of it. Often empty.
    pub comment: String,
}

/// Which shares an SMB connection is for (SPEC §8.11). Said by
/// [`SmbSettings::share`]; this is the same answer by name, from
/// [`smb_mode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum SmbMode {
    /// Every share the account can open, each a folder at the top.
    AllShares,
    /// The one share the settings name, which is the top.
    OneShare,
}

/// Which shares these settings are for: [`SmbMode::AllShares`] when no
/// share is named.
#[uniffi::export]
#[must_use]
pub fn smb_mode(settings: SmbSettings) -> SmbMode {
    if backends::smb_all_shares(&settings) {
        SmbMode::AllShares
    } else {
        SmbMode::OneShare
    }
}

/// One line of a connection test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReportLine {
    /// What was looked at, such as `Sign-in`. Stable English; the apps may
    /// show it under Details as it is.
    pub label: String,
    /// What was found, such as `signed and encrypted, SMB 3.1.1`.
    pub value: String,
    /// Whether this line is good news.
    pub ok: bool,
}

/// What a connection test found, for a person to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ConnectionReport {
    /// Whether the connection can be used as it stands.
    pub ok: bool,
    /// What this says about reaching it.
    pub state: ConnectionState,
    /// One sentence: `Connected to nas.local as neal: 4 shares.`
    pub summary: String,
    /// The findings, in the order they were made.
    pub lines: Vec<ReportLine>,
    /// The shares the server offers, where the protocol can list them.
    pub shares: Vec<ShareInfo>,
    /// Why it failed; `None` when it worked.
    pub failure: Option<FerryError>,
    /// How long the test took, in milliseconds.
    pub millis: u64,
}

job_handle!(
    /// A connection test in progress: cancel it, or wait for its report.
    /// A connection that cannot be reached is not an error of the run: it
    /// is a report with `ok` false and the failure in it.
    ConnectionTestRun => ConnectionReport
);

/// A server's certificate as it presented it, before anyone has decided
/// to trust it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ServerCertificate {
    /// Its SHA-256 fingerprint as 64 hex digits: what
    /// `WebDavSettings::pinned_certificate` takes.
    pub fingerprint: String,
    /// The same, as people compare it: `AB:CD:…`.
    pub fingerprint_shown: String,
    /// The certificate in DER form, for an app that wants to show its
    /// subject and dates.
    pub der: Vec<u8>,
}

#[cfg(any(feature = "webdav", feature = "s3", feature = "drive"))]
async fn fetch_certificate(url: &str) -> Result<ServerCertificate, FerryError> {
    let found = ferry_store::backend::net::fetch_certificate(url.trim()).await?;
    Ok(ServerCertificate {
        fingerprint: found.fingerprint.to_hex(),
        fingerprint_shown: found.fingerprint.to_string(),
        der: found.der,
    })
}

#[cfg(not(any(feature = "webdav", feature = "s3", feature = "drive")))]
#[allow(clippy::unused_async)]
async fn fetch_certificate(_: &str) -> Result<ServerCertificate, FerryError> {
    Err(backends::not_built("HTTP"))
}

/// What a test needs: the settings and the secret to try them with.
struct Candidate {
    settings: ConnectionSettings,
    secret: Option<Zeroizing<String>>,
    /// The account a Drive signs in through.
    account_id: Option<i64>,
}

fn line(label: &str, value: impl Into<String>, ok: bool) -> ReportLine {
    ReportLine {
        label: label.to_owned(),
        value: value.into(),
        ok,
    }
}

fn state_for(error: &FerryError) -> ConnectionState {
    match error.kind() {
        ErrorKind::Auth => ConnectionState::NeedsSignIn,
        ErrorKind::Unreachable => ConnectionState::Unreachable,
        _ => ConnectionState::Unknown,
    }
}

/// What a person would call the far end.
fn target_name(settings: &ConnectionSettings) -> String {
    match settings {
        ConnectionSettings::Smb { smb } => smb.host.clone(),
        ConnectionSettings::S3 { s3 } => format!("bucket {}", s3.bucket),
        ConnectionSettings::WebDav { webdav } => webdav.url.clone(),
        ConnectionSettings::GoogleDrive { .. } => "Google Drive".to_owned(),
        ConnectionSettings::Ssh { ssh } => ssh.host.clone(),
    }
}

/// A kind of connection, as a person calls it.
const fn kind_name(kind: ConnectionKind) -> &'static str {
    match kind {
        ConnectionKind::Smb => "SMB",
        ConnectionKind::S3 => "S3",
        ConnectionKind::GoogleDrive => "Google Drive",
        ConnectionKind::WebDav => "WebDAV",
        ConnectionKind::Ssh => "Computer over SSH",
    }
}

fn failure_words(error: &FerryError) -> &'static str {
    match error.detail().code.as_str() {
        "store.ssh.no-files" => return "it allows a terminal only, and no files",
        "store.ssh.files-another-way" => {
            return "it no longer gives its files as before, and another way may show other folders";
        }
        "store.ssh.files-failed" => return "its SFTP did not start",
        _ => {}
    }
    match error.kind() {
        ErrorKind::Auth => "the sign-in was refused",
        ErrorKind::Unreachable => "it did not answer",
        ErrorKind::NotFound => "the share or folder was not found",
        ErrorKind::Permission => "access was refused",
        ErrorKind::Unsupported => "this build cannot use it",
        ErrorKind::Quota => "it is full or limiting requests",
        ErrorKind::Cancelled => "the test was canceled",
        _ => "something went wrong",
    }
}

/// Lists the root of a freshly built backend, which is what proves the
/// address, the sign-in and the share or bucket all at once.
async fn list_root(store: &dyn Store, job: &JobContext) -> Result<(usize, bool), FerryError> {
    const ENOUGH: usize = 1000;
    let mut entries = job
        .until_cancelled(async { Ok(store.list(&RelPath::root()).await?) })
        .await?;
    let mut count = 0;
    while count < ENOUGH {
        job.check()?;
        match entries.next().await {
            Some(Ok(_)) => count += 1,
            Some(Err(error)) => return Err(error.into()),
            None => return Ok((count, false)),
        }
    }
    Ok((count, true))
}

#[cfg(feature = "smb")]
async fn smb_shares(
    smb: &SmbSettings,
    secret: Option<Zeroizing<String>>,
) -> Result<Vec<ShareInfo>, FerryError> {
    let config = backends::smb_config(smb, secret, &RelPath::root())?;
    let shares = ferry_store::backend::smb::list_shares(&config).await?;
    Ok(shares
        .into_iter()
        .map(|share| ShareInfo {
            name: share.name,
            comment: share.comment,
        })
        .collect())
}

#[cfg(not(feature = "smb"))]
async fn smb_shares(
    _: &SmbSettings,
    _: Option<Zeroizing<String>>,
) -> Result<Vec<ShareInfo>, FerryError> {
    Err(backends::not_built("SMB"))
}

/// The shares of the server in `candidate`, where the protocol lists them.
async fn shares_of(candidate: &Candidate) -> Result<Vec<ShareInfo>, FerryError> {
    match &candidate.settings {
        ConnectionSettings::Smb { smb } => smb_shares(smb, candidate.secret.clone()).await,
        other => Err(
            FerryError::new(ErrorKind::Unsupported, "connection.shares.unsupported")
                .with_message(format!("{:?} has nothing to list", other.kind())),
        ),
    }
}

/// What was negotiated, as lines of a report.
#[cfg(feature = "smb")]
fn session_lines(
    smb: &SmbSettings,
    info: &ferry_store::backend::smb::SmbSessionInfo,
    lines: &mut Vec<ReportLine>,
) {
    lines.push(line(
        "Address",
        format!(
            "{} ({})",
            info.address.socket_text(),
            if info.away { "away" } else { "home" }
        ),
        true,
    ));
    lines.push(line("Dialect", info.dialect.clone(), true));
    let security = match (info.signed, info.encrypted) {
        (_, true) => "encrypted",
        (true, false) => "signed, not encrypted",
        (false, false) => "neither signed nor encrypted",
    };
    lines.push(line("Security", security, info.signed || info.encrypted));
    lines.push(line(
        "Signed in as",
        if info.guest {
            "guest".to_owned()
        } else {
            smb.user.clone().unwrap_or_default()
        },
        true,
    ));
}

#[cfg(feature = "smb")]
async fn smb_session_lines(
    smb: &SmbSettings,
    secret: Option<Zeroizing<String>>,
    lines: &mut Vec<ReportLine>,
) -> Result<(), FerryError> {
    use ferry_store::backend::smb::SmbStore;
    let config = backends::smb_config(smb, secret, &RelPath::root())?;
    let store = SmbStore::connect(config).await?;
    let info = store.session().await?;
    session_lines(smb, &info, lines);
    store.disconnect().await;
    Ok(())
}

/// Signs in to all of a server's shares, lists the ones the account can
/// open, and says what was negotiated. Returns how many there are.
#[cfg(feature = "smb")]
async fn smb_openable(
    smb: &SmbSettings,
    secret: Option<Zeroizing<String>>,
    lines: &mut Vec<ReportLine>,
) -> Result<usize, FerryError> {
    use ferry_store::StoreExt;
    let server = backends::smb_server(smb, secret)?;
    let outcome = async {
        let top = match server.list_all(&RelPath::root()).await {
            Ok(top) => top,
            // The shares cannot be listed, and none is named: nothing
            // can be shown. The code says what to do about it.
            Err(error) => return Err(FerryError::from(error)),
        };
        if let Some(first) = top.first() {
            let info = server
                .share_store(first.name(), RelPath::root())
                .session()
                .await?;
            session_lines(smb, &info, lines);
        }
        Ok(top.len())
    }
    .await;
    server.disconnect().await;
    outcome
}

#[cfg(not(feature = "smb"))]
async fn smb_openable(
    _: &SmbSettings,
    _: Option<Zeroizing<String>>,
    _: &mut Vec<ReportLine>,
) -> Result<usize, FerryError> {
    Err(backends::not_built("SMB"))
}

#[cfg(not(feature = "smb"))]
async fn smb_session_lines(
    _: &SmbSettings,
    _: Option<Zeroizing<String>>,
    _: &mut Vec<ReportLine>,
) -> Result<(), FerryError> {
    Ok(())
}

/// Signs in to a computer over SSH, says what was found, and returns where
/// its paths begin. A connection of its own, so that an earlier refusal is
/// not repeated from memory: a person asked.
#[cfg(feature = "ssh")]
async fn ssh_lines(
    ssh: &crate::ssh::SshSettings,
    secret: Option<Zeroizing<String>>,
    lines: &mut Vec<ReportLine>,
) -> Result<Arc<dyn Store>, FerryError> {
    use ferry_store::backend::ssh::HostKey;

    let server = backends::ssh_server(ssh, secret)?;
    let info = server.sign_in().await?;
    lines.push(line(
        "Address",
        format!(
            "{} ({})",
            info.peer,
            if info.away { "away" } else { "home" }
        ),
        true,
    ));
    if let Some(key) = ssh.host_key.as_deref().and_then(HostKey::read) {
        lines.push(line(
            "Computer's key",
            format!("{}, as accepted", key.fingerprint),
            true,
        ));
    }
    lines.push(line("Signed in as", ssh.user.trim(), true));
    let terminal = if server.has_shell().await? {
        "yes"
    } else {
        "no, this account has files only"
    };
    lines.push(line("Terminal", terminal, true));
    let files = crate::ssh::SshFiles::from(server.files_way().await?);
    lines.push(line("Files", files.words(), true));
    Ok(backends::ssh_on_server(&server, &RelPath::root(), None))
}

#[cfg(not(feature = "ssh"))]
async fn ssh_lines(
    _: &crate::ssh::SshSettings,
    _: Option<Zeroizing<String>>,
    _: &mut Vec<ReportLine>,
) -> Result<Arc<dyn Store>, FerryError> {
    Err(backends::not_built(crate::ssh::WHAT))
}

/// Whether a list of shares that failed like this ends the test of a
/// connection to one share. A sign-in that was refused does: tried again with
/// the same password it only brings the account closer to being locked. All
/// else is for the share itself to say, a server that does not answer too.
const fn ends_the_test(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::Auth | ErrorKind::Cancelled)
}

/// Runs the test and writes the report. Never fails: a failure is the
/// report.
async fn examine(
    shared: Arc<Shared>,
    candidate: Candidate,
    job: JobContext,
) -> Result<ConnectionReport, FerryError> {
    let began = Instant::now();
    let mut lines = Vec::new();
    let mut shares = Vec::new();
    let target = target_name(&candidate.settings);
    let kind = candidate.settings.kind();
    lines.push(line("Kind", kind_name(kind), backends::is_built(kind)));

    let outcome: Result<String, FerryError> = async {
        job.check()?;
        if let ConnectionSettings::Smb { smb } = &candidate.settings {
            let all = backends::smb_all_shares(smb);
            // The share list is useful even when it is refused: plenty of
            // servers let an account use a share and not list them. And a
            // list that fails says nothing about a share that is named:
            // Samba's fails now and then (SPEC §27).
            match job
                .until_cancelled(smb_shares(smb, candidate.secret.clone()))
                .await
            {
                Ok(found) => {
                    lines.push(line("Shares", format!("{} offered", found.len()), true));
                    shares = found;
                }
                Err(error) if error.kind() == ErrorKind::Permission => {
                    lines.push(line(
                        "Shares",
                        "the server does not let this account list them",
                        true,
                    ));
                }
                Err(error) if all || ends_the_test(error.kind()) => return Err(error),
                Err(_) => {
                    lines.push(line("Shares", "the server could not list them", true));
                }
            }
            if all {
                // All shares (SPEC §8.11): the top lists the ones this
                // account can open, which proves the address and the
                // sign-in, and each share by opening it.
                let found = job
                    .until_cancelled(smb_openable(smb, candidate.secret.clone(), &mut lines))
                    .await?;
                lines.push(line(
                    "Listing",
                    format!("{found} shares this account can open"),
                    found > 0,
                ));
                return Ok(match found {
                    0 => {
                        format!("Connected to {target}, but it has no share this account can open.")
                    }
                    1 => format!("Connected to {target}: 1 share."),
                    count => format!("Connected to {target}: {count} shares."),
                });
            }
            job.until_cancelled(smb_session_lines(smb, candidate.secret.clone(), &mut lines))
                .await?;
        }
        let store = if let ConnectionSettings::Ssh { ssh } = &candidate.settings {
            // One sign-in for the whole test: a computer counts them.
            job.until_cancelled(ssh_lines(ssh, candidate.secret.clone(), &mut lines))
                .await?
        } else {
            shared
                .open_backend(
                    &candidate.settings,
                    candidate.secret.clone(),
                    candidate.account_id,
                    &RelPath::root(),
                    None,
                )
                .await?
        };
        let (count, more) = list_root(store.as_ref(), &job).await?;
        let listed = if more {
            format!("more than {count} entries at the top")
        } else {
            format!("{count} entries at the top")
        };
        lines.push(line("Listing", listed.clone(), true));
        Ok(format!("Connected to {target}: {listed}."))
    }
    .await;

    let millis = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(match outcome {
        Ok(summary) => ConnectionReport {
            ok: true,
            state: ConnectionState::Ok,
            summary,
            lines,
            shares,
            failure: None,
            millis,
        },
        Err(error) if error.kind() == ErrorKind::Cancelled => return Err(error),
        Err(error) => {
            let words = failure_words(&error);
            lines.push(line("Result", words, false));
            ConnectionReport {
                ok: false,
                state: state_for(&error),
                summary: format!("Could not use {target}: {words}."),
                lines,
                shares,
                failure: Some(error),
                millis,
            }
        }
    })
}

impl Shared {
    fn validate_draft(draft: &ConnectionDraft) -> Result<(), FerryError> {
        let invalid = |code: &str, message: &str| {
            Err(FerryError::new(ErrorKind::Unsupported, code).with_message(message))
        };
        if draft.name.trim().is_empty() {
            return invalid("connection.name.empty", "a connection needs a name");
        }
        match &draft.settings {
            ConnectionSettings::Smb { smb } if smb.host.trim().is_empty() => invalid(
                "connection.smb.host.empty",
                "an SMB connection needs a server address",
            ),
            ConnectionSettings::S3 { s3 } if s3.bucket.trim().is_empty() => invalid(
                "connection.s3.bucket.empty",
                "an S3 connection needs a bucket",
            ),
            ConnectionSettings::S3 { s3 } if s3.access_key_id.trim().is_empty() => invalid(
                "connection.s3.key.empty",
                "an S3 connection needs an access key ID",
            ),
            ConnectionSettings::WebDav { webdav } if webdav.url.trim().is_empty() => invalid(
                "connection.webdav.url.empty",
                "a WebDAV connection needs an address",
            ),
            ConnectionSettings::Ssh { ssh } if ssh.host.trim().is_empty() => invalid(
                "connection.ssh.host.empty",
                "a computer over SSH needs an address",
            ),
            ConnectionSettings::Ssh { ssh } if ssh.user.trim().is_empty() => invalid(
                "connection.ssh.user.empty",
                "a computer over SSH needs a user name",
            ),
            _ => Ok(()),
        }
    }

    fn spec_from(draft: &ConnectionDraft, secret_ref: Option<String>) -> ConnectionSpec {
        let (kind, settings) = backends::settings_json(&draft.settings);
        let (home, away) = draft.settings.addresses();
        let mut spec = ConnectionSpec::new(kind, draft.name.trim());
        spec.settings = settings;
        spec.secret_ref = secret_ref;
        spec.account_id = draft.account_id.map(ferry_db::AccountId);
        spec.home_address = home;
        spec.away_address = away;
        spec
    }

    async fn add_connection(&self, draft: ConnectionDraft) -> Result<ConnectionRecord, FerryError> {
        self.ensure_running()?;
        Self::validate_draft(&draft)?;
        let created = self
            .db
            .create_connection(&Self::spec_from(&draft, None), now_ms())?;
        let mut connection = created;
        if let Some(secret) = draft.secret.clone().filter(|secret| !secret.is_empty()) {
            let name = connection_secret(connection.id.0);
            if let Err(error) = self.services.secrets.set(name.clone(), secret).await {
                // A connection whose password could not be kept would fail
                // every time it is used: do not leave it behind.
                let _ = self.db.delete_connection(connection.id);
                return Err(error);
            }
            connection = self.db.update_connection(
                connection.id,
                &Self::spec_from(&draft, Some(name)),
                now_ms(),
            )?;
        }
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Connections,
        });
        ConnectionRecord::from_db(&connection)
    }

    async fn update_connection(
        &self,
        id: i64,
        mut draft: ConnectionDraft,
    ) -> Result<ConnectionRecord, FerryError> {
        self.ensure_running()?;
        Self::validate_draft(&draft)?;
        let existing = self.db.connection(ConnectionId(id))?;
        crate::ssh::files::carry_over(&existing, &mut draft);
        if ConnectionKind::from(existing.kind) != draft.settings.kind() {
            return Err(
                FerryError::new(ErrorKind::Unsupported, "connection.kind.fixed").with_message(
                    "a connection's kind cannot change: add a new connection instead",
                ),
            );
        }
        self.refuse_share_change_in_use(&existing, &draft.settings)?;
        // SPEC §6.19. Taken before the secret is replaced: no run signs in
        // to the old server with the new one's password.
        let through = Through::Connection(existing.id);
        let moving = if leads_elsewhere(&existing, &draft) {
            Some(self.still_through(through).await?)
        } else {
            None
        };
        let mut secret_ref = existing.secret_ref.clone();
        if let Some(secret) = draft.secret.clone() {
            let name = connection_secret(id);
            if secret.is_empty() {
                self.services.secrets.delete(name).await?;
                secret_ref = None;
            } else {
                self.services.secrets.set(name.clone(), secret).await?;
                secret_ref = Some(name);
            }
        }
        let spec = Self::spec_from(&draft, secret_ref.clone());
        let updated = match moving {
            None => {
                // The way to a computer's files may have been found since.
                let updated = self.db.change_connection(existing.id, now_ms(), |now| {
                    crate::ssh::files::carry_over(now, &mut draft);
                    Some(Self::spec_from(&draft, secret_ref))
                })?;
                // Whatever was built from the old settings is stale.
                self.registry.forget_connection(id, &self.locations_on(id)?);
                updated
            }
            Some(still) => {
                self.lead_elsewhere(still, through, || {
                    let updated = self.db.redirect_connection(existing.id, &spec, now_ms())?;
                    self.registry.forget_connection(id, &self.locations_on(id)?);
                    Ok(updated)
                })
                .await?
            }
        };
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Connections,
        });
        ConnectionRecord::from_db(&updated)
    }

    /// Changing which shares an SMB connection is for (all of them, one,
    /// or another one) changes what every path on it means: `photos`
    /// inside the one share becomes `photos` at the top of the server,
    /// where the shares are. A sync whose side was re-rooted like that
    /// would find the side empty, or find another folder of the same
    /// name. So the change is refused while a sync or a vault uses any
    /// location on the connection (SPEC §8.11). With nothing using it the
    /// change is made, and its locations show what their paths now mean.
    fn refuse_share_change_in_use(
        &self,
        existing: &ferry_db::Connection,
        settings: &ConnectionSettings,
    ) -> Result<(), FerryError> {
        let (code, message) = match (backends::settings_of(existing), settings) {
            (Ok(ConnectionSettings::Smb { smb: before }), ConnectionSettings::Smb { smb: after })
                // Servers compare share names without regard to case.
                if before.share.trim().to_lowercase() != after.share.trim().to_lowercase() =>
            {
                (
                    "connection.smb.share.in-use",
                    "Syncs use this connection, and changing its shares would change \
                     where they point. Add a new connection for the other shares, or \
                     remove the syncs first.",
                )
            }
            // Where paths begin on a computer over SSH, for the same reason
            // (SPEC §8.12).
            (Ok(ConnectionSettings::Ssh { ssh: before }), ConnectionSettings::Ssh { ssh: after })
                if before.folder.as_deref().unwrap_or_default()
                    != after.folder.as_deref().unwrap_or_default() =>
            {
                (
                    "connection.ssh.folder.in-use",
                    "Syncs use this connection, and changing its folder would change \
                     where they point. Add a new connection for the other folder, or \
                     remove the syncs first.",
                )
            }
            _ => return Ok(()),
        };
        for location in self.db.locations()? {
            if location.connection_id != Some(existing.id) {
                continue;
            }
            if !self.db.location_use(location.id)?.deletable() {
                return Err(FerryError::new(ErrorKind::Conflict, code)
                    .with_retryable(false)
                    .with_message(message));
            }
        }
        Ok(())
    }

    async fn remove_connection(&self, id: i64) -> Result<(), FerryError> {
        self.ensure_running()?;
        let existing = self.db.connection(ConnectionId(id))?;
        // The database refuses while a location is on it (ARCHITECTURE §8).
        self.db.delete_connection(existing.id).map_err(|error| {
            let error = FerryError::from(error);
            if error.kind() == ErrorKind::Conflict {
                FerryError::new(ErrorKind::Conflict, "connection.in-use")
                    .with_retryable(false)
                    .with_message("locations still use this connection; remove them first")
            } else {
                error
            }
        })?;
        self.registry.forget_connection(id, &[]);
        if let Some(name) = existing.secret_ref.clone() {
            self.services.secrets.delete(name).await?;
        }
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Connections,
        });
        Ok(())
    }

    async fn saved_candidate(&self, id: i64) -> Result<Candidate, FerryError> {
        let connection = self.db.connection(ConnectionId(id))?;
        let mut settings = backends::settings_of(&connection)?;
        if let ConnectionSettings::Ssh { ssh } = &mut settings {
            self.know_the_way(id, ssh)?;
        }
        Ok(Candidate {
            settings,
            secret: self.connection_secret(&connection).await?,
            account_id: connection.account_id.map(|id| id.0),
        })
    }

    /// Records what a test of a saved connection found, and says so.
    fn record_state(&self, id: i64, report: &ConnectionReport) {
        let code = report.failure.as_ref().map(|error| error.detail().code);
        // The same record real use keeps (`reach.rs`, SPEC §8.10): a test
        // that failed for a reason that says nothing about the connection
        // does not take away what is known.
        self.note_connection(id, report.state.to_db(), code.as_deref(), true);
    }
}

#[uniffi::export]
impl Core {
    /// Every kind of connection, and whether this build has its backend.
    #[must_use]
    pub fn backends(&self) -> Vec<BackendInfo> {
        backends::built()
    }

    /// Every saved connection, by name. A short list: not paged.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn connections(&self) -> Result<Vec<ConnectionRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared
                .db
                .connections()?
                .iter()
                .map(ConnectionRecord::from_db)
                .collect()
        })
        .await
    }

    /// One saved connection.
    ///
    /// # Errors
    ///
    /// `NotFound` when there is none with this ID.
    pub async fn connection(&self, id: i64) -> Result<ConnectionRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            ConnectionRecord::from_db(&shared.db.connection(ConnectionId(id))?)
        })
        .await
    }

    /// Saves a new connection. Its secret goes to the app's secret store.
    /// Nothing is contacted: test the draft first with
    /// [`test_connection_draft`](Self::test_connection_draft).
    ///
    /// # Errors
    ///
    /// `Unsupported` with a `connection.*` code for a draft that is missing
    /// something; whatever the secret store returns when it cannot keep the
    /// secret, in which case nothing is saved.
    pub async fn add_connection(
        &self,
        draft: ConnectionDraft,
    ) -> Result<ConnectionRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.add_connection(draft).await }).await
    }

    /// Changes a connection. A draft without a secret keeps the stored one;
    /// an empty secret removes it. Live connections built from the old
    /// settings are dropped.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unsupported`, code `connection.kind.fixed`, when the
    /// draft is of another kind.
    pub async fn update_connection(
        &self,
        id: i64,
        draft: ConnectionDraft,
    ) -> Result<ConnectionRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.update_connection(id, draft).await }).await
    }

    /// Removes a connection and its secret.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `connection.in-use`, while a location is on it.
    pub async fn remove_connection(&self, id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.remove_connection(id).await }).await
    }

    /// Tests a saved connection: reaches the server, signs in, lists the
    /// top. Records what it found as the connection's state and announces a
    /// change with [`Event::ConnectionStateChanged`].
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown connection. A server that cannot be
    /// reached is not an error here: it is the report.
    pub async fn test_connection(&self, id: i64) -> Result<Arc<ConnectionTestRun>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let candidate = shared.saved_candidate(id).await?;
            let core = Arc::clone(&shared);
            let job = Job::spawn(&shared.tasks, &shared.root, move |job| async move {
                let report = examine(Arc::clone(&core), candidate, job).await?;
                core.record_state(id, &report);
                // What the test proved good may be used again, if the
                // computer had refused it before.
                #[cfg(feature = "ssh")]
                if report.ok
                    && let Some(server) = core.ssh_server_in_use(id)
                {
                    server.ask_again().await;
                }
                Ok(report)
            })?;
            Ok(ConnectionTestRun::new(job))
        })
        .await
    }

    /// Tests a saved connection as it would be after an edit, without
    /// saving the edit: the draft's settings, with the draft's secret
    /// when it gives one and the connection's stored secret when it does
    /// not. The edit screen's Test button: the stored secret is never
    /// shown to the app, so it cannot send it back.
    ///
    /// Nothing is recorded on the connection.
    ///
    /// # Errors
    ///
    /// `NotFound` for a connection that does not exist. A server that
    /// cannot be reached is not an error here: it is the report.
    pub async fn test_connection_edit(
        &self,
        id: i64,
        mut draft: ConnectionDraft,
    ) -> Result<Arc<ConnectionTestRun>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let existing = shared.db.connection(ConnectionId(id))?;
            crate::ssh::files::carry_over(&existing, &mut draft);
            let saved = shared.saved_candidate(id).await?;
            if let Some(secret) = &draft.secret {
                shared.log.scrubber.remember(secret);
            }
            let candidate = Candidate {
                settings: draft.settings.clone(),
                secret: draft
                    .secret
                    .clone()
                    .filter(|secret| !secret.is_empty())
                    .map(Zeroizing::new)
                    .or(saved.secret),
                account_id: draft.account_id.or(saved.account_id),
            };
            let core = Arc::clone(&shared);
            let job = Job::spawn(&shared.tasks, &shared.root, move |job| {
                examine(core, candidate, job)
            })?;
            Ok(ConnectionTestRun::new(job))
        })
        .await
    }

    /// Connects to an `https://` address far enough to see the server's
    /// certificate, and stops: no request, no credential and no path is
    /// sent. The first half of trusting a home server's own certificate
    /// (SPEC §8.7): show the fingerprint, and when the user accepts it,
    /// put `fingerprint` in the connection's `pinned_certificate`.
    ///
    /// # Errors
    ///
    /// `Unsupported` for an address that is not `https://`, and, code
    /// `store.backend.not-built`, in a build with no HTTP backend;
    /// `Unreachable` when the server cannot be reached or does not speak
    /// TLS.
    pub async fn fetch_certificate(&self, url: String) -> Result<ServerCertificate, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            fetch_certificate(&url).await
        })
        .await
    }

    /// Tests a connection that has not been saved. For an SMB draft the
    /// report's `shares` are the ones the server offers, which is the
    /// list to choose from for a connection to one share. With no share
    /// named (all shares, SPEC §8.11) the test signs in and counts the
    /// shares this account can open: that is the whole test, and the
    /// draft can be saved as it is.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`, once the core has stopped.
    pub fn test_connection_draft(
        &self,
        draft: ConnectionDraft,
    ) -> Result<Arc<ConnectionTestRun>, FerryError> {
        self.shared.ensure_running()?;
        if let Some(secret) = &draft.secret {
            self.shared.log.scrubber.remember(secret);
        }
        let candidate = Candidate {
            settings: draft.settings.clone(),
            secret: draft.secret.clone().map(Zeroizing::new),
            account_id: draft.account_id,
        };
        let shared = Arc::clone(&self.shared);
        let job = Job::spawn(&self.shared.tasks, &self.shared.root, move |job| {
            examine(shared, candidate, job)
        })?;
        Ok(ConnectionTestRun::new(job))
    }

    /// The shares a saved connection's server offers (SPEC §8.3).
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `connection.shares.unsupported`, for a protocol
    /// with nothing to list; `Permission` when the server does not let this
    /// account list shares; otherwise as a test would fail.
    pub async fn connection_shares(&self, id: i64) -> Result<Vec<ShareInfo>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let candidate = shared.saved_candidate(id).await?;
            shares_of(&candidate).await
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::testing::started;

    fn smb_draft() -> ConnectionDraft {
        ConnectionDraft {
            name: "Home NAS".into(),
            settings: ConnectionSettings::Smb {
                smb: SmbSettings {
                    host: "127.0.0.1".into(),
                    away_host: None,
                    // Nothing listens here: refused at once.
                    port: 1,
                    share: "media".into(),
                    user: Some("someone".into()),
                    domain: None,
                    sign_in: SmbSignIn::Account,
                },
            },
            secret: Some("hunter2".into()),
            account_id: None,
        }
    }

    fn s3_draft() -> ConnectionDraft {
        ConnectionDraft {
            name: "Backups".into(),
            settings: ConnectionSettings::S3 {
                s3: S3Settings {
                    endpoint: Some("http://127.0.0.1:1".into()),
                    region: None,
                    bucket: "ferry".into(),
                    prefix: None,
                    access_key_id: "AKIDEXAMPLE".into(),
                    virtual_host_style: false,
                },
            },
            secret: Some("s3cr3t-key".into()),
            account_id: None,
        }
    }

    #[test]
    fn a_computer_that_gives_no_files_is_not_blamed_on_the_build() {
        let error = FerryError::from(
            ferry_store::Error::unsupported("no sftp").with_reason(ferry_store::Reason::NoFiles),
        );
        assert_eq!(
            failure_words(&error),
            "it allows a terminal only, and no files"
        );
    }

    #[test]
    fn a_connection_is_saved_with_its_secret_in_the_secret_store_only() {
        let (core, _dir) = started();
        let result = runtime::block_on(async {
            let saved = core.add_connection(smb_draft()).await?;
            assert!(saved.has_secret);
            assert_eq!(saved.kind, ConnectionKind::Smb);
            assert_eq!(saved.state, ConnectionState::Unknown);
            let kept = core
                .shared
                .services
                .secrets
                .get(connection_secret(saved.id))
                .await?;
            assert_eq!(kept.as_deref(), Some("hunter2"));
            Ok(saved)
        });
        let saved = result.unwrap();
        // Nothing the database holds for it contains the password.
        let row = core.shared.db.connection(ConnectionId(saved.id)).unwrap();
        let stored = serde_json::to_string(&row).unwrap();
        assert!(!stored.contains("hunter2"), "{stored}");
        assert_eq!(row.home_address.as_deref(), Some("127.0.0.1"));
        // And neither does anything printed.
        assert!(!format!("{:?}", smb_draft()).contains("hunter2"));
        assert!(!format!("{saved:?}").contains("hunter2"));
    }

    #[test]
    fn changing_a_connection_keeps_removes_or_replaces_its_secret() {
        let (core, _dir) = started();
        let result = runtime::block_on(async {
            let saved = core.add_connection(smb_draft()).await?;
            let name = connection_secret(saved.id);
            let secrets = &core.shared.services.secrets;

            let mut keep = smb_draft();
            keep.secret = None;
            keep.name = "NAS".into();
            let kept = core.update_connection(saved.id, keep).await?;
            assert_eq!(kept.name, "NAS");
            assert!(kept.has_secret);
            assert_eq!(secrets.get(name.clone()).await?.as_deref(), Some("hunter2"));

            let mut replace = smb_draft();
            replace.secret = Some("correct horse".into());
            core.update_connection(saved.id, replace).await?;
            assert_eq!(
                secrets.get(name.clone()).await?.as_deref(),
                Some("correct horse")
            );

            let mut clear = smb_draft();
            clear.secret = Some(String::new());
            let cleared = core.update_connection(saved.id, clear).await?;
            assert!(!cleared.has_secret);
            assert_eq!(secrets.get(name.clone()).await?, None);

            let other_kind = core.update_connection(saved.id, s3_draft()).await;
            assert_eq!(
                other_kind.unwrap_err().detail().code,
                "connection.kind.fixed"
            );
            Ok(())
        });
        result.unwrap();
    }

    #[test]
    fn removing_a_connection_removes_its_secret_and_a_used_one_is_refused() {
        let (core, _dir) = started();
        let result = runtime::block_on(async {
            let saved = core.add_connection(s3_draft()).await?;
            let location = core
                .shared
                .db
                .create_location(
                    &ferry_db::LocationSpec::remote("Photos", ConnectionId(saved.id), "photos"),
                    now_ms(),
                )
                .map_err(FerryError::from)?;
            let refused = core.remove_connection(saved.id).await.unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::Conflict);
            assert_eq!(refused.detail().code, "connection.in-use");

            core.shared
                .db
                .delete_location(location.id)
                .map_err(FerryError::from)?;
            core.remove_connection(saved.id).await?;
            assert!(core.connections().await?.is_empty());
            let secret = core
                .shared
                .services
                .secrets
                .get(connection_secret(saved.id))
                .await?;
            assert_eq!(secret, None);
            assert_eq!(
                core.connection(saved.id).await.unwrap_err().kind(),
                ErrorKind::NotFound
            );
            Ok(())
        });
        result.unwrap();
    }

    #[test]
    fn a_draft_that_is_missing_something_is_refused_with_a_code() {
        let (core, _dir) = started();
        let mut nameless = smb_draft();
        nameless.name = "  ".into();
        let mut hostless = smb_draft();
        if let ConnectionSettings::Smb { smb } = &mut hostless.settings {
            smb.host.clear();
        }
        let codes = runtime::block_on(async {
            let a = core.add_connection(nameless).await.unwrap_err();
            let b = core.add_connection(hostless).await.unwrap_err();
            Ok((a.detail().code, b.detail().code))
        })
        .unwrap();
        assert_eq!(codes.0, "connection.name.empty");
        assert_eq!(codes.1, "connection.smb.host.empty");
    }

    #[test]
    fn testing_a_server_that_is_not_there_is_a_report_not_an_error() {
        let (core, _dir) = started();
        let recorder = Arc::new(crate::events::testing::Recorder::default());
        let result = runtime::block_on(async {
            let _subscription = core.subscribe(recorder.clone())?;
            let saved = core.add_connection(smb_draft()).await?;
            let report = core.test_connection(saved.id).await?.wait().await?;
            let after = core.connection(saved.id).await?;
            core.stop().await;
            Ok((report, after))
        });
        let (report, after) = result.unwrap();
        assert!(!report.ok);
        assert!(report.failure.is_some());
        assert!(report.summary.starts_with("Could not use 127.0.0.1"));
        assert!(!format!("{report:?}").contains("hunter2"));
        if cfg!(feature = "smb") {
            // Refused at once: waiting, not failed (SPEC §16.3).
            assert_eq!(report.state, ConnectionState::Unreachable);
            assert_eq!(after.state, ConnectionState::Unreachable);
            assert!(recorder.events().iter().any(|event| matches!(
                event,
                Event::ConnectionStateChanged {
                    state: ConnectionState::Unreachable,
                    ..
                }
            )));
        } else {
            let failure = report.failure.unwrap();
            assert_eq!(failure.detail().code, "store.backend.not-built");
            assert_eq!(after.state_code.as_deref(), Some("store.backend.not-built"));
        }
    }

    #[test]
    fn a_draft_can_be_tested_without_saving_it() {
        let (core, _dir) = started();
        let result = runtime::block_on(async {
            let report = core.test_connection_draft(s3_draft())?.wait().await?;
            assert!(core.connections().await?.is_empty());
            Ok(report)
        });
        let report = result.unwrap();
        assert!(!report.ok);
        assert!(!format!("{report:?}").contains("s3cr3t-key"));
    }

    #[test]
    fn shares_are_only_listed_where_the_protocol_has_them() {
        let (core, _dir) = started();
        let error = runtime::block_on(async {
            let saved = core.add_connection(s3_draft()).await?;
            Ok(core.connection_shares(saved.id).await.unwrap_err())
        })
        .unwrap();
        assert_eq!(error.detail().code, "connection.shares.unsupported");
    }

    #[test]
    fn every_backend_is_listed() {
        let (core, _dir) = started();
        assert_eq!(core.backends().len(), 5);
    }
}

#[cfg(test)]
mod live;

#[cfg(all(test, feature = "smb"))]
mod all_shares;
