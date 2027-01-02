//! What a setup file says, and the lines that say it.

use std::collections::BTreeMap;

use ferry_ffi::{
    ConflictRule, ConnectionSettings, SmbSignIn, SshSignIn, SshTerminal, SyncConditions, SyncMode,
    SyncTrigger, new_sync_draft,
};
use serde::{Deserialize, Serialize};

use crate::place::{Home, Place};

/// The kinds of table in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// `[connection.NAME]`
    Connection,
    /// `[location.NAME]`
    Location,
    /// `[vault.NAME]`
    Vault,
    /// `[sync.NAME]`
    Sync,
    /// `[repository.NAME]`
    Repository,
}

impl Kind {
    /// Every kind, in the order they depend on each other.
    pub const ALL: [Self; 5] = [
        Self::Connection,
        Self::Location,
        Self::Vault,
        Self::Sync,
        Self::Repository,
    ];

    /// The word for it, in the file and to a person.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Connection => "connection",
            Self::Location => "location",
            Self::Vault => "vault",
            Self::Sync => "sync",
            Self::Repository => "repository",
        }
    }
}

/// `[connection.NAME]`. The password or key is never here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// Its settings, as the core has them.
    pub settings: ConnectionSettings,
    /// The name of the account it signs in with.
    pub account: Option<String>,
}

/// `[vault.NAME]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vault {
    /// Where its encrypted files are.
    pub within: Place,
    /// Its password is kept, so that syncs open it by themselves.
    pub stored: bool,
}

/// `[sync.NAME]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sync {
    /// Its folders, the first folder first.
    pub folders: Vec<Place>,
    /// How it syncs.
    pub mode: SyncMode,
    /// When it runs by itself.
    pub when: Vec<SyncTrigger>,
    /// What a conflict does.
    pub conflicts: ConflictRule,
    /// What it leaves out, one pattern each.
    pub skip: Vec<String>,
    /// It is switched on.
    pub enabled: bool,
    /// A run that would delete more than this waits for approval.
    pub guard_percent: u8,
    /// What a run deletes goes to trash.
    pub trash: bool,
    /// For how many days.
    pub trash_days: u32,
    /// Its first run always waits for approval.
    pub review_first_run: bool,
    /// `.git` folders are synced too.
    pub include_git: bool,
    /// Larger files are left out.
    pub max_file_size: Option<u64>,
    /// What must hold before it runs by itself.
    pub conditions: SyncConditions,
    /// The computers it is for. `None`: all.
    pub computers: Option<Vec<String>>,
    /// The computers it is not for.
    pub not_on: Vec<String>,
}

/// No condition: any network, on battery too (SPEC §28.6).
pub(crate) const fn no_conditions() -> SyncConditions {
    SyncConditions {
        wifi_only: false,
        wifi_names: Vec::new(),
        charging: false,
        tailscale: false,
        not_low_power: false,
    }
}

/// When a new sync runs: on change, and every 15 minutes for the other end
/// (SPEC §28.6).
#[must_use]
pub fn usual_when() -> Vec<SyncTrigger> {
    vec![
        SyncTrigger::OnChange { delay_secs: 5 },
        SyncTrigger::Every { minutes: 15 },
    ]
}

/// When a repository in the file syncs: once it has been left alone for half
/// a minute, or every pause in writing would be a commit, and every 15
/// minutes for what the server has.
#[must_use]
pub fn usual_repository_when() -> Vec<SyncTrigger> {
    vec![
        SyncTrigger::OnChange { delay_secs: 30 },
        SyncTrigger::Every { minutes: 15 },
    ]
}

impl Sync {
    /// A sync of these folders that says nothing else.
    #[must_use]
    pub fn new(folders: Vec<Place>, mode: SyncMode) -> Self {
        let usual = new_sync_draft(String::new(), 0, Vec::new(), mode);
        Self {
            folders,
            mode,
            when: usual_when(),
            conflicts: usual.conflict_rule,
            skip: Vec::new(),
            enabled: usual.enabled,
            guard_percent: usual.guard_percent,
            trash: usual.use_trash,
            trash_days: usual.trash_days,
            review_first_run: usual.review_first_run,
            include_git: usual.include_git,
            max_file_size: usual.max_file_size,
            conditions: no_conditions(),
            computers: None,
            not_on: Vec::new(),
        }
    }

    /// Whether it is for the computer of this name.
    #[must_use]
    pub fn is_for(&self, computer: &str) -> bool {
        runs_on(computer, self.computers.as_deref(), &self.not_on)
    }
}

/// What the lines `computers` and `not_on` say of a computer.
fn runs_on(computer: &str, computers: Option<&[String]>, not_on: &[String]) -> bool {
    let named = |list: &[String]| list.iter().any(|name| name.eq_ignore_ascii_case(computer));
    !named(not_on) && computers.is_none_or(named)
}

/// `[repository.NAME]` (SPEC §28.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// Its folder.
    pub folder: Place,
    /// When it syncs by itself.
    pub when: Vec<SyncTrigger>,
    /// The computers it is for. `None`: all.
    pub computers: Option<Vec<String>>,
    /// The computers it is not for.
    pub not_on: Vec<String>,
}

impl Repository {
    /// Whether it is for a computer of this name.
    #[must_use]
    pub fn is_for(&self, computer: &str) -> bool {
        runs_on(computer, self.computers.as_deref(), &self.not_on)
    }
}

/// Everything a setup file says.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// The connections by name.
    pub connections: BTreeMap<String, Connection>,
    /// The named locations.
    pub locations: BTreeMap<String, Place>,
    /// The vaults.
    pub vaults: BTreeMap<String, Vault>,
    /// The syncs.
    pub syncs: BTreeMap<String, Sync>,
    /// The Git repositories.
    pub repositories: BTreeMap<String, Repository>,
    /// Windows is kept from stopping this WSL system (SPEC §28.3).
    pub keep_wsl_running: Option<bool>,
    /// On which line each table begins. Empty for a setup that was not read
    /// from a file.
    pub lines: BTreeMap<(Kind, String), usize>,
}

/// Two setups are the same when they say the same, wherever it stands.
impl PartialEq for Setup {
    fn eq(&self, other: &Self) -> bool {
        self.connections == other.connections
            && self.locations == other.locations
            && self.vaults == other.vaults
            && self.syncs == other.syncs
            && self.repositories == other.repositories
            && self.keep_wsl_running == other.keep_wsl_running
    }
}

impl Setup {
    /// Whether the file has this sync or repository for other computers
    /// only.
    #[must_use]
    pub fn is_elsewhere(&self, kind: Kind, name: &str, computer: &str) -> bool {
        let here = match kind {
            Kind::Sync => self.syncs.get(name).map(|sync| sync.is_for(computer)),
            Kind::Repository => self
                .repositories
                .get(name)
                .map(|repo| repo.is_for(computer)),
            _ => None,
        };
        here == Some(false)
    }

    /// Whether it sets nothing up.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        Kind::ALL.iter().all(|kind| self.names(*kind).is_empty())
    }

    /// The names of one kind.
    #[must_use]
    pub fn names(&self, kind: Kind) -> Vec<&String> {
        match kind {
            Kind::Connection => self.connections.keys().collect(),
            Kind::Location => self.locations.keys().collect(),
            Kind::Vault => self.vaults.keys().collect(),
            Kind::Sync => self.syncs.keys().collect(),
            Kind::Repository => self.repositories.keys().collect(),
        }
    }

    /// Whether there is one of this kind and name.
    #[must_use]
    pub fn has(&self, kind: Kind, name: &str) -> bool {
        self.names(kind).iter().any(|known| *known == name)
    }

    /// The lines of one table. Empty when there is none.
    #[must_use]
    pub fn settings(&self, kind: Kind, name: &str, home: &Home) -> Vec<Setting> {
        match kind {
            Kind::Connection => self.connections.get(name).map(connection_settings),
            Kind::Location => self
                .locations
                .get(name)
                .map(|place| vec![Setting::always("folder", place.write(home))]),
            Kind::Vault => self.vaults.get(name).map(|vault| {
                vec![
                    Setting::always("in", vault.within.write(home)),
                    Setting::unless(
                        "unlock",
                        if vault.stored { "stored" } else { "ask" },
                        !vault.stored,
                    ),
                ]
            }),
            Kind::Sync => self.syncs.get(name).map(|sync| sync_settings(sync, home)),
            Kind::Repository => self.repositories.get(name).map(|repository| {
                vec![
                    Setting::always("folder", repository.folder.write(home)),
                    Setting::unless(
                        "when",
                        words_of(&repository.when),
                        repository.when == usual_repository_when(),
                    ),
                    Setting::maybe("computers", repository.computers.clone()),
                    Setting::list("not_on", &repository.not_on),
                ]
            }),
        }
        .unwrap_or_default()
    }
}

/// A value in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Value {
    /// Text.
    Text(String),
    /// Yes or no.
    Switch(bool),
    /// A whole number.
    Number(i64),
    /// A list of texts.
    List(Vec<String>),
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}
impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}
impl From<bool> for Value {
    fn from(on: bool) -> Self {
        Self::Switch(on)
    }
}
impl From<i64> for Value {
    fn from(number: i64) -> Self {
        Self::Number(number)
    }
}
impl From<Vec<String>> for Value {
    fn from(list: Vec<String>) -> Self {
        Self::List(list)
    }
}

/// One line of a table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Setting {
    /// Before the `=`.
    pub key: &'static str,
    /// After it. `None`: there is none, and no word for that.
    pub value: Option<Value>,
    /// It is what a missing line means.
    pub is_default: bool,
}

impl Setting {
    fn always(key: &'static str, value: impl Into<Value>) -> Self {
        Self::unless(key, value, false)
    }

    fn unless(key: &'static str, value: impl Into<Value>, is_default: bool) -> Self {
        Self {
            key,
            value: Some(value.into()),
            is_default,
        }
    }

    fn maybe(key: &'static str, value: Option<impl Into<Value>>) -> Self {
        Self {
            key,
            is_default: value.is_none(),
            value: value.map(Into::into),
        }
    }

    fn list(key: &'static str, list: &[String]) -> Self {
        Self::unless(key, list.to_vec(), list.is_empty())
    }

    /// What the file has to say for it: nothing for a default.
    pub(crate) fn written(&self) -> Option<&Value> {
        self.value.as_ref().filter(|_| !self.is_default)
    }
}

/// Text as the core keeps it: empty is none.
fn text(value: &Option<String>) -> Option<String> {
    value.clone().filter(|text| !text.trim().is_empty())
}

fn connection_settings(connection: &Connection) -> Vec<Setting> {
    let mut settings = match &connection.settings {
        ConnectionSettings::Smb { smb } => vec![
            Setting::always("kind", "smb"),
            Setting::always("address", smb.host.clone()),
            Setting::maybe("away_address", text(&smb.away_host)),
            Setting::unless("port", i64::from(smb.port), smb.port == 445),
            Setting::unless("share", smb.share.clone(), smb.share.is_empty()),
            Setting::unless(
                "sign_in",
                match smb.sign_in {
                    SmbSignIn::Account => "account",
                    SmbSignIn::Guest => "guest",
                    SmbSignIn::Anonymous => "anonymous",
                },
                smb.sign_in == SmbSignIn::default(),
            ),
            Setting::maybe("user", text(&smb.user)),
            Setting::maybe("domain", text(&smb.domain)),
        ],
        ConnectionSettings::S3 { s3 } => vec![
            Setting::always("kind", "s3"),
            Setting::maybe("address", text(&s3.endpoint)),
            Setting::maybe("region", text(&s3.region)),
            Setting::always("bucket", s3.bucket.clone()),
            Setting::maybe("prefix", text(&s3.prefix)),
            Setting::always("key_id", s3.access_key_id.clone()),
            Setting::unless(
                "bucket_in_address",
                s3.virtual_host_style,
                !s3.virtual_host_style,
            ),
        ],
        ConnectionSettings::WebDav { webdav } => vec![
            Setting::always("kind", "webdav"),
            Setting::always("address", webdav.url.clone()),
            Setting::maybe("user", text(&webdav.user)),
            Setting::maybe("certificate", text(&webdav.pinned_certificate)),
        ],
        ConnectionSettings::GoogleDrive { drive } => vec![
            Setting::always("kind", "drive"),
            Setting::maybe("folder_id", text(&drive.root_folder_id)),
        ],
        ConnectionSettings::Ssh { ssh } => vec![
            Setting::always("kind", "ssh"),
            Setting::always("address", ssh.host.clone()),
            Setting::maybe("away_address", text(&ssh.away_host)),
            Setting::unless("port", i64::from(ssh.port), ssh.port == 22),
            Setting::always("user", ssh.user.clone()),
            Setting::unless(
                "sign_in",
                match ssh.sign_in {
                    SshSignIn::Password => "password",
                    SshSignIn::Key => "key",
                },
                ssh.sign_in == SshSignIn::default(),
            ),
            Setting::maybe("public_key", text(&ssh.public_key)),
            Setting::maybe("host_key", text(&ssh.host_key)),
            Setting::maybe("folder", text(&ssh.folder)),
            Setting::unless(
                "terminal",
                word(TERMINALS, ssh.terminal),
                ssh.terminal == SshTerminal::default(),
            ),
        ],
    };
    settings.push(Setting::maybe("account", text(&connection.account)));
    settings
}

fn sync_settings(sync: &Sync, home: &Home) -> Vec<Setting> {
    let usual = Sync::new(Vec::new(), sync.mode);
    let folders: Vec<String> = sync.folders.iter().map(|place| place.write(home)).collect();
    let conditions = &sync.conditions;
    vec![
        Setting::always("folders", folders),
        Setting::always("mode", mode_word(sync.mode)),
        Setting::unless("when", words_of(&sync.when), sync.when == usual.when),
        Setting::list("skip", &sync.skip),
        Setting::unless(
            "conflicts",
            conflict_word(sync.conflicts),
            sync.conflicts == usual.conflicts,
        ),
        Setting::unless("enabled", sync.enabled, sync.enabled == usual.enabled),
        Setting::unless(
            "guard_percent",
            i64::from(sync.guard_percent),
            sync.guard_percent == usual.guard_percent,
        ),
        Setting::unless("trash", sync.trash, sync.trash == usual.trash),
        Setting::unless(
            "trash_days",
            i64::from(sync.trash_days),
            sync.trash_days == usual.trash_days,
        ),
        Setting::unless(
            "review_first_run",
            sync.review_first_run,
            sync.review_first_run == usual.review_first_run,
        ),
        Setting::unless(
            "include_git",
            sync.include_git,
            sync.include_git == usual.include_git,
        ),
        Setting::maybe(
            "max_file_size",
            sync.max_file_size
                .map(|size| i64::try_from(size).unwrap_or(i64::MAX)),
        ),
        Setting::unless("only_on_power", conditions.charging, !conditions.charging),
        Setting::list("only_on_networks", &conditions.wifi_names),
        Setting::unless("only_on_wifi", conditions.wifi_only, !conditions.wifi_only),
        Setting::unless(
            "only_with_tailscale",
            conditions.tailscale,
            !conditions.tailscale,
        ),
        Setting::unless(
            "not_on_low_power",
            conditions.not_low_power,
            !conditions.not_low_power,
        ),
        Setting::maybe("computers", sync.computers.clone()),
        Setting::list("not_on", &sync.not_on),
    ]
}

// ---------------------------------------------------------------- words

pub(crate) const TERMINALS: &[(&str, SshTerminal)] = &[
    ("automatic", SshTerminal::Automatic),
    ("mosh", SshTerminal::Mosh),
    ("tmux", SshTerminal::Tmux),
    ("plain", SshTerminal::Plain),
];

pub(crate) const MODES: &[(&str, SyncMode)] = &[
    ("two-way", SyncMode::TwoWay),
    ("mirror", SyncMode::Mirror),
    ("add-only", SyncMode::AddOnly),
];

pub(crate) const CONFLICTS: &[(&str, ConflictRule)] = &[
    ("keep-both", ConflictRule::KeepBoth),
    ("newest", ConflictRule::NewestWins),
    ("first-folder", ConflictRule::HubWins),
    ("other-folder", ConflictRule::TargetWins),
];

/// The word for a mode.
#[must_use]
pub fn mode_word(mode: SyncMode) -> &'static str {
    word(MODES, mode)
}

fn conflict_word(rule: ConflictRule) -> &'static str {
    word(CONFLICTS, rule)
}

fn word<T: PartialEq>(words: &[(&'static str, T)], value: T) -> &'static str {
    words
        .iter()
        .find(|(_, known)| *known == value)
        .map_or("", |(word, _)| word)
}

/// The entries of `when`, as the file has them.
#[must_use]
pub fn words_of(when: &[SyncTrigger]) -> Vec<String> {
    when.iter()
        .map(|trigger| match trigger {
            SyncTrigger::Manual => "by hand".to_owned(),
            SyncTrigger::OnOpen => "open".to_owned(),
            SyncTrigger::OnChange { delay_secs: 5 } => "change".to_owned(),
            SyncTrigger::OnChange { delay_secs } => format!("change after {delay_secs} seconds"),
            SyncTrigger::Every { minutes } => format!("every {minutes} minutes"),
            SyncTrigger::Daily { hour, minute } => format!("{hour:02}:{minute:02}"),
            SyncTrigger::Cron { expr } => format!("cron {expr}"),
            SyncTrigger::Automation => "automation".to_owned(),
        })
        .collect()
}

/// Reads one entry of `when`.
///
/// # Errors
///
/// Says how it is written.
pub fn trigger_of(text: &str) -> Result<SyncTrigger, String> {
    let bad = || {
        Err(format!(
            "\"{text}\" is not a time to sync: write \"change\", \"every 15 minutes\", \
             \"02:00\" or \"cron 0 3 * * 0\""
        ))
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    Ok(match words.as_slice() {
        ["change"] => SyncTrigger::OnChange { delay_secs: 5 },
        ["change", "after", secs, "seconds" | "second"] => match secs.parse() {
            Ok(delay_secs) => SyncTrigger::OnChange { delay_secs },
            Err(_) => return bad(),
        },
        ["open"] => SyncTrigger::OnOpen,
        ["by", "hand"] => SyncTrigger::Manual,
        ["automation"] => SyncTrigger::Automation,
        ["every", "hour"] => SyncTrigger::Every { minutes: 60 },
        ["every", "day"] => SyncTrigger::Every { minutes: 24 * 60 },
        ["every", number, unit] => {
            let times = match *unit {
                "minutes" | "minute" => 1,
                "hours" | "hour" => 60,
                "days" | "day" => 24 * 60,
                _ => return bad(),
            };
            match number
                .parse::<u32>()
                .ok()
                .and_then(|n| n.checked_mul(times))
            {
                Some(minutes) if minutes >= 15 => SyncTrigger::Every { minutes },
                Some(_) => return Err("the shortest is \"every 15 minutes\"".to_owned()),
                None => return bad(),
            }
        }
        ["cron", fields @ ..] => {
            let expr = fields.join(" ");
            if !ferry_ffi::cron_is_valid(&expr) {
                return Err(format!(
                    "\"{expr}\" is not a cron time: it has five parts, minute, hour, day, month \
                     and weekday, as in \"cron 0 3 * * 0\""
                ));
            }
            SyncTrigger::Cron { expr }
        }
        [time] => {
            let Some((hour, minute)) = time.split_once(':') else {
                return bad();
            };
            match (hour.parse::<u8>(), minute.parse::<u8>()) {
                (Ok(hour @ 0..=23), Ok(minute @ 0..=59)) => SyncTrigger::Daily { hour, minute },
                (Ok(_), Ok(_)) => {
                    return Err(format!(
                        "\"{text}\" is no time of day: they go from \"00:00\" to \"23:59\""
                    ));
                }
                _ => return bad(),
            }
        }
        _ => return bad(),
    })
}

impl Connection {
    /// The same with nothing written two ways: an empty text is none.
    pub(crate) fn tidied(mut self) -> Self {
        match &mut self.settings {
            ConnectionSettings::Smb { smb } => {
                smb.away_host = text(&smb.away_host);
                smb.user = text(&smb.user);
                smb.domain = text(&smb.domain);
            }
            ConnectionSettings::S3 { s3 } => {
                s3.endpoint = text(&s3.endpoint);
                s3.region = text(&s3.region);
                s3.prefix = text(&s3.prefix);
            }
            ConnectionSettings::WebDav { webdav } => {
                webdav.user = text(&webdav.user);
                webdav.pinned_certificate = text(&webdav.pinned_certificate);
            }
            ConnectionSettings::GoogleDrive { drive } => {
                drive.root_folder_id = text(&drive.root_folder_id);
            }
            ConnectionSettings::Ssh { ssh } => {
                ssh.away_host = text(&ssh.away_host);
                ssh.public_key = text(&ssh.public_key);
                ssh.host_key = text(&ssh.host_key);
                ssh.folder = text(&ssh.folder);
                // What Ferry found by itself is none of the file's.
                ssh.files = None;
            }
        }
        self.account = text(&self.account);
        self
    }

    /// What in its settings is a secret and must not be written down, if
    /// anything is: an address with a password in it.
    #[must_use]
    pub fn secret_within(&self) -> Option<&'static str> {
        connection_settings(self)
            .iter()
            .filter_map(Setting::written)
            .any(|value| matches!(value, Value::Text(text) if holds_secret(text)))
            .then_some("an address with a password in it, or a private key")
    }
}

/// Whether a text is a secret by its look: an address with a password
/// (`https://user:password@host`), or a private key.
pub(crate) fn holds_secret(text: &str) -> bool {
    let in_address = text.split_once("://").is_some_and(|(_, rest)| {
        rest.split(['/', '?', '#'])
            .next()
            .and_then(|server| server.rsplit_once('@'))
            .is_some_and(|(user, _)| user.contains(':'))
    });
    in_address || text.contains("PRIVATE KEY")
}
