//! What a backup file holds.
//!
//! Items refer to each other by numbers that mean something in this file
//! only. Words with a fixed list of values (`kind`, `mode`) are kept as
//! text here; `ferry-ffi` knows the lists.
//!
//! A field that an older build does not know is passed over when it reads
//! the file. A field that it has to know raises [`crate::FORMAT`].

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

/// A password, a token or a private key. Wiped when it is dropped, and
/// never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from).map(Self::new)
    }
}

impl Secret {
    /// Takes a secret in.
    #[must_use]
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    /// The secret itself.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// The kinds of device that Google gives a client ID to. An ID for one
/// does not work on another (SPEC §8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// iPhone and iPad.
    Ios,
    /// Android.
    Android,
    /// A computer: Mac, Linux or Windows.
    Computer,
}

impl DeviceKind {
    /// The device this code runs on.
    #[must_use]
    pub const fn this() -> Self {
        if cfg!(target_os = "ios") {
            Self::Ios
        } else if cfg!(target_os = "android") {
            Self::Android
        } else {
            Self::Computer
        }
    }

    /// Its word in the file.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
            Self::Computer => "computer",
        }
    }
}

/// What made the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeBy {
    /// Ferry's version.
    pub version: String,
    /// What the device is called in Ferry, if it has a name there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// What sort of device it is.
    pub device_kind: DeviceKind,
}

/// A backup: everything a person set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    /// Always [`crate::KIND`].
    pub ferry: String,
    /// The format's number, [`crate::FORMAT`].
    pub format: u32,
    /// When it was made, in Unix milliseconds.
    pub made_at_ms: i64,
    /// What made it.
    pub made_by: MadeBy,
    /// Whether the person wanted the secrets in it. One that could not be
    /// read then is in [`will_be_asked_for`](Self::will_be_asked_for).
    pub with_secrets: bool,
    /// What using this file will ask for, by name: for somebody who reads
    /// the file. Ferry works it out again ([`Setup::asked_for`]).
    #[serde(default)]
    pub will_be_asked_for: Vec<Asked>,
    /// The Google client IDs, by kind of device. An ID whose kind this
    /// build does not know is kept and passed on.
    #[serde(default)]
    pub google_client_ids: BTreeMap<String, String>,
    /// The settings that were changed, by key.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    /// Signed-in accounts.
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// Servers, buckets and drives.
    #[serde(default)]
    pub connections: Vec<Connection>,
    /// Folders.
    #[serde(default)]
    pub locations: Vec<Location>,
    /// Vaults.
    #[serde(default)]
    pub vaults: Vec<Vault>,
    /// Syncs, in the order of their list.
    #[serde(default)]
    pub syncs: Vec<Sync>,
    /// Favorites, in the order of their list.
    #[serde(default)]
    pub favorites: Vec<Favorite>,
    /// Web shares.
    #[serde(default)]
    pub shares: Vec<Share>,
    /// Repositories.
    #[serde(default)]
    pub repositories: Vec<Repository>,
    /// The setup file of the computer it is from, `ferry.toml`, without its
    /// comments: it says more than the lists above, such as which computers
    /// a sync is for. Never a secret. A phone has none and passes it over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_file: Option<String>,
}

/// An account with Google or GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Its number in this file.
    pub id: u32,
    /// `google` or `github`.
    pub kind: String,
    /// The name shown.
    pub name: String,
    /// The account's own name for itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    /// What it was allowed.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// The address it gives for commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_email: Option<String>,
    /// Its sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<Secret>,
    /// The Google client it signed in with, as Ferry keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<Secret>,
}

/// A server, a bucket or a drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    /// Its number in this file.
    pub id: u32,
    /// `smb`, `s3`, `webdav`, `google_drive` or `ssh`.
    pub kind: String,
    /// The name shown.
    pub name: String,
    /// Everything about it that is not secret, as the kind has it.
    pub settings: Value,
    /// The account it signs in with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u32>,
    /// What it signs in with, when that is a secret of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<AskedKind>,
    /// That secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<Secret>,
}

/// A folder Ferry works with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// Its number in this file.
    pub id: u32,
    /// `device`, `remote` or `vault` (the inside of one).
    pub kind: String,
    /// The name shown.
    pub name: String,
    /// The connection it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<u32>,
    /// The vault it is the inside of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<u32>,
    /// Its path on the connection or in the vault. Not there for a device
    /// folder, whose path means nothing on another device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// For a device folder: where it was, for the person who picks it
    /// again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// For a device folder: what it is recognized by when this file, or a
    /// later one, is used where the folder is already set up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// For a folder that is only a side of a sync: the location it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// And its path in there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_path: Option<String>,
}

/// A vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    /// Its number in this file.
    pub id: u32,
    /// The name shown.
    pub name: String,
    /// The location of its encrypted files.
    pub location: u32,
    /// Locks after this many seconds without use. Not there: as Settings
    /// say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_after_secs: Option<u32>,
    /// Its password was kept on the device.
    #[serde(default)]
    pub keep_password: bool,
    /// And could be used without the person.
    #[serde(default)]
    pub unattended: bool,
    /// The kept password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<Secret>,
}

/// One target of a sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncTarget {
    /// Its location.
    pub location: u32,
    /// Whether runs include it.
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// Something left out of a sync by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusion {
    /// Its path in the sync's first folder.
    pub path: String,
    /// `file` or `folder`.
    pub kind: String,
    /// The one target it is left out of. Not there: every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<u32>,
}

const fn yes() -> bool {
    true
}

/// A sync. What it learned from its runs is not here: wherever this file
/// is used, its first run is a first run (SPEC §7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sync {
    /// Its number in this file.
    pub id: u32,
    /// The name shown.
    pub name: String,
    /// Its first folder.
    pub hub: u32,
    /// Its targets, in order.
    pub targets: Vec<SyncTarget>,
    /// `mirror`, `two_way` or `add_only`.
    pub mode: String,
    /// What it does with a conflict.
    pub conflict_rule: String,
    /// How it starts.
    pub triggers: Value,
    /// Its conditions. Not there: as Settings say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Value>,
    /// Its filter.
    #[serde(default)]
    pub filter: String,
    /// `.git` folders too.
    #[serde(default)]
    pub include_git: bool,
    /// The largest file it takes, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_file_size: Option<u64>,
    /// The oldest file it takes, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest_modified_ms: Option<i64>,
    /// The largest file it takes on mobile data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobile_max_size: Option<u64>,
    /// The share of files a run may remove before it stops and asks.
    pub guard_percent: u8,
    /// How long trash is kept.
    pub trash_days: u32,
    /// Whether there is trash.
    pub use_trash: bool,
    /// Every first run shows its plan.
    #[serde(default)]
    pub review_first_run: bool,
    /// Whether it was switched on. It comes back switched off in any case.
    #[serde(default)]
    pub was_on: bool,
    /// What is left out of it.
    #[serde(default)]
    pub exclusions: Vec<Exclusion>,
}

/// A favorite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favorite {
    /// The location it is in.
    pub location: u32,
    /// Its path there.
    pub path: String,
    /// `file` or `folder`.
    pub kind: String,
    /// The name shown.
    pub name: String,
}

/// A web share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct Share {
    /// The location it is in.
    pub location: u32,
    /// Its path there.
    pub path: String,
    /// One file and not a folder.
    #[serde(default)]
    pub is_file: bool,
    /// The name in its address.
    pub name: String,
    /// `listing` or `site`.
    pub kind: String,
    /// `open`, `password` or `secret_link`.
    pub access: String,
    /// Uploads allowed.
    #[serde(default)]
    pub allow_upload: bool,
    /// WebDAV too.
    #[serde(default)]
    pub webdav: bool,
    /// Hidden files too.
    #[serde(default)]
    pub hidden_files: bool,
    /// Served at the top.
    #[serde(default)]
    pub is_home: bool,
    /// When it ends, in Unix milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<i64>,
    /// Its password, or the secret part of its link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<Secret>,
}

/// A repository, to be cloned again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    /// The name of its folder.
    pub name: String,
    /// Its address, without a user name or token.
    pub address: String,
    /// The branch that was checked out.
    pub branch: String,
    /// The account it signs in with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u32>,
    /// Whose token it signs in with, when it has one of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_name: Option<String>,
    /// It has a token of its own.
    #[serde(default)]
    pub own_token: bool,
    /// That token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<Secret>,
    /// The fingerprint of the one certificate to trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_certificate: Option<String>,
}

/// What sort of secret will be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskedKind {
    /// A password, or the secret key of a bucket.
    Password,
    /// An SSH private key.
    SshKey,
    /// Signing in to an account again.
    SignIn,
    /// The password of a vault.
    VaultPassword,
    /// The password or link of a web share.
    SharePassword,
    /// The token of a repository.
    Token,
}

/// One thing that will be asked for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Asked {
    /// What it is.
    pub kind: AskedKind,
    /// What it is for, by the name the person gave it.
    pub name: String,
}

impl Setup {
    /// A backup with nothing in it.
    #[must_use]
    pub fn new(made_at_ms: i64, made_by: MadeBy, with_secrets: bool) -> Self {
        Self {
            ferry: crate::KIND.to_owned(),
            format: crate::FORMAT,
            made_at_ms,
            made_by,
            with_secrets,
            will_be_asked_for: Vec::new(),
            google_client_ids: BTreeMap::new(),
            settings: BTreeMap::new(),
            accounts: Vec::new(),
            connections: Vec::new(),
            locations: Vec::new(),
            vaults: Vec::new(),
            syncs: Vec::new(),
            favorites: Vec::new(),
            shares: Vec::new(),
            repositories: Vec::new(),
            setup_file: None,
        }
    }

    /// Shows every secret in it to `see`, each JSON value inside one too:
    /// for a log that must never write one.
    pub fn secrets(&self, mut see: impl FnMut(&str)) {
        let of_accounts = self
            .accounts
            .iter()
            .flat_map(|account| [&account.token, &account.client]);
        let others = self
            .connections
            .iter()
            .map(|connection| &connection.secret)
            .chain(self.vaults.iter().map(|vault| &vault.password))
            .chain(self.shares.iter().map(|share| &share.secret))
            .chain(self.repositories.iter().map(|repository| &repository.token));
        for secret in of_accounts.chain(others).flatten() {
            see(secret.expose());
        }
    }

    /// Every secret that is not in the file and that using it will ask
    /// for. The password of a vault is among them also when Ferry never
    /// kept it: without it the vault is lost.
    #[must_use]
    pub fn asked_for(&self) -> Vec<Asked> {
        let asked = |kind, name: &str| Asked {
            kind,
            name: name.to_owned(),
        };
        let accounts = self
            .accounts
            .iter()
            .filter(|account| account.token.is_none())
            .map(|account| asked(AskedKind::SignIn, &account.name));
        let connections = self
            .connections
            .iter()
            .filter(|connection| connection.secret.is_none())
            .filter_map(|connection| Some(asked(connection.asks?, &connection.name)));
        let vaults = self
            .vaults
            .iter()
            .filter(|vault| vault.password.is_none())
            .map(|vault| asked(AskedKind::VaultPassword, &vault.name));
        let shares = self
            .shares
            .iter()
            .filter(|share| share.access != "open" && share.secret.is_none())
            .map(|share| asked(AskedKind::SharePassword, &share.name));
        let repositories = self
            .repositories
            .iter()
            .filter(|repository| repository.own_token && repository.token.is_none())
            .map(|repository| asked(AskedKind::Token, &repository.name));
        accounts
            .chain(connections)
            .chain(vaults)
            .chain(shares)
            .chain(repositories)
            .collect()
    }
}
