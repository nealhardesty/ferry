//! What the core has set up, as a setup file would say it, and making the
//! core have what a file says (ARCHITECTURE §15.4).
//!
//! Every step looks at the core again and does what is still missing, so
//! doing it twice is the same as doing it once. **Nothing here removes a
//! connection, a vault, a named location or a sync**: what is no longer in
//! the file is set aside (SPEC §28.4).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ferry_ffi::{
    AccountRecord, ConnectionDraft, ConnectionRecord, ConnectionSettings, Core, FerryError,
    LocationDraft, LocationKind, LocationRecord, RepoRecord, RepoSettings, RepoSignIn, SyncDraft,
    SyncOverview, SyncTrigger, VaultSettings, VaultStatus, new_sync_draft,
};
use serde::{Deserialize, Serialize};

use crate::file::State;
use crate::place::{Home, Place, name_problem};
use crate::setup::{Connection, Kind, Repository, Setup, Sync, Vault, trigger_of};

/// Something of the file that could not be made true yet. It is tried
/// again; everything else goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    /// What it is.
    pub kind: Kind,
    /// Its name.
    pub name: String,
    /// The line it begins on.
    pub line: usize,
    /// Why, and what to do about it.
    pub why: String,
    /// The vault that has to be open first.
    #[serde(default)]
    pub vault: Option<String>,
    /// It waits for a run to end, so it is worth trying again at once.
    #[serde(default)]
    pub soon: bool,
}

impl fmt::Display for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} \"{}\" (line {}) waits: {}",
            self.kind.word(),
            self.name,
            self.line,
            self.why
        )
    }
}

/// What was done about one table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Did {
    /// It is new.
    Added,
    /// It is different now.
    Changed,
    /// It has a new name, and is otherwise what it was.
    Renamed,
    /// It is no longer in the file, or not for this computer: it does not
    /// run, and is kept.
    SetAside,
    /// It was set aside and is in the file again.
    BackAgain,
}

/// One thing that making the file true did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Done {
    /// What.
    pub did: Did,
    /// To what.
    pub kind: Kind,
    /// Its name now.
    pub name: String,
    /// More about it, in words. Empty for nothing.
    pub note: String,
}

impl fmt::Display for Done {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let did = match self.did {
            Did::Added => "added",
            Did::Changed => "changed",
            Did::Renamed => "renamed",
            Did::SetAside => "set aside",
            Did::BackAgain => "back again",
        };
        write!(f, "{did}: {} \"{}\"", self.kind.word(), self.name)?;
        if !self.note.is_empty() {
            write!(f, ", {}", self.note)?;
        }
        Ok(())
    }
}

/// What making a file true came to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// What was done, in order.
    pub done: Vec<Done>,
    /// What waits.
    pub held: Vec<Held>,
}

impl Report {
    fn did(&mut self, did: Did, kind: Kind, name: &str, note: impl Into<String>) {
        self.done.push(Done {
            did,
            kind,
            name: name.to_owned(),
            note: note.into(),
        });
    }
}

/// What the core has.
pub(crate) struct Made {
    accounts: Vec<AccountRecord>,
    connections: Vec<ConnectionRecord>,
    pub(crate) locations: Vec<LocationRecord>,
    vaults: Vec<VaultStatus>,
    syncs: Vec<SyncOverview>,
    /// The repositories, and when each syncs by itself.
    repos: Vec<(RepoRecord, Vec<SyncTrigger>)>,
}

impl Made {
    pub(crate) async fn look(core: &Core) -> Result<Self, FerryError> {
        let mut repos = Vec::new();
        for repo in core.repos().await? {
            let when = core.repo_when(repo.id)?;
            repos.push((repo, when));
        }
        Ok(Self {
            repos,
            accounts: core.accounts().await?,
            connections: core.connections().await?,
            locations: core.locations().await?,
            vaults: core.vaults().await?,
            syncs: core.syncs().await?,
        })
    }

    /// The locations that lead somewhere, by ID.
    pub(crate) fn had(&self) -> Vec<i64> {
        let there = self.locations.iter().filter(|l| !l.waits_to_be_picked);
        there.map(|location| location.id).collect()
    }

    /// Whether a location is, or is in, a folder that came with a backup and
    /// that nobody has picked here yet (SPEC §13). It leads nowhere, so the
    /// file cannot say where it is: the entry is written once it is picked.
    fn waits(&self, id: i64) -> bool {
        let Some(location) = self.locations.iter().find(|location| location.id == id) else {
            return false;
        };
        let vault = || {
            let vault = self
                .vaults
                .iter()
                .find(|status| Some(status.vault.id) == location.vault_id)?;
            Some(vault.vault.storage_location_id)
        };
        location.waits_to_be_picked
            || location
                .parent_location_id
                .or_else(vault)
                .is_some_and(|within| self.waits(within))
    }

    /// A location that was made for a folder written out in the file has no
    /// name of its own: it is called what the file calls the folder, which
    /// no name can be ([`name_problem`]).
    fn is_unnamed(&self, location: &LocationRecord) -> bool {
        match location.kind {
            LocationKind::Device => location.name.starts_with(['/', '~']),
            LocationKind::Remote => {
                let connection = self.connection_name(location.connection_id);
                location.name == format!("{connection}:{}", location.path.trim_matches('/'))
            }
            LocationKind::ICloud | LocationKind::Vault => false,
        }
    }

    /// The locations a person named.
    fn named(&self) -> impl Iterator<Item = &LocationRecord> {
        self.locations.iter().filter(|location| {
            !location.hidden
                && matches!(location.kind, LocationKind::Device | LocationKind::Remote)
                && !self.is_unnamed(location)
                // It carries the name of its repository.
                && !self.repos.iter().any(|(repo, _)| {
                    repo.location_id == location.id && repo.name == location.name
                })
        })
    }

    pub(crate) fn connection_name(&self, id: Option<i64>) -> String {
        self.connections
            .iter()
            .find(|connection| Some(connection.id) == id)
            .map(|connection| connection.name.clone())
            .unwrap_or_default()
    }

    /// Where a location is, said without the names of other locations.
    fn flat(&self, id: i64) -> Option<Place> {
        let location = self.locations.iter().find(|location| location.id == id)?;
        if let (Some(parent), Some(path)) = (location.parent_location_id, &location.parent_path) {
            return Some(self.flat(parent)?.join(path));
        }
        let root = |name: String| Place::In {
            name,
            path: String::new(),
        };
        Some(match location.kind {
            LocationKind::Device | LocationKind::ICloud => Place::here(&location.path),
            LocationKind::Remote => {
                root(self.connection_name(location.connection_id)).join(&location.path)
            }
            LocationKind::Vault => root(
                self.vaults
                    .iter()
                    .find(|status| Some(status.vault.id) == location.vault_id)
                    .map(|status| status.vault.name.clone())
                    .unwrap_or_default(),
            ),
        })
    }

    /// Where a location is, as a person would write it.
    fn place(&self, id: i64) -> Option<Place> {
        let location = self.locations.iter().find(|location| location.id == id)?;
        if let (Some(parent), Some(path)) = (location.parent_location_id, &location.parent_path) {
            return Some(self.place(parent)?.join(path));
        }
        if self.named().any(|named| named.id == id) {
            return Some(Place::In {
                name: location.name.clone(),
                path: String::new(),
            });
        }
        self.flat(id)
    }

    fn connection(&self, record: &ConnectionRecord) -> Connection {
        Connection {
            settings: record.settings.clone(),
            account: self
                .accounts
                .iter()
                .find(|account| Some(account.id) == record.account_id)
                .map(|account| account.display_name.clone()),
        }
        .tidied()
    }

    fn sides(overview: &SyncOverview) -> Vec<i64> {
        std::iter::once(overview.sync.settings.hub_location_id)
            .chain(overview.targets.iter().map(|target| target.location_id))
            .collect()
    }

    fn sync(&self, overview: &SyncOverview) -> Sync {
        let settings = &overview.sync.settings;
        let folders = Self::sides(overview)
            .into_iter()
            .filter_map(|side| self.place(side))
            .collect();
        let mut sync = Sync::new(folders, settings.mode);
        sync.when = settings.triggers.iter().map(written_one_way).collect();
        sync.conflicts = settings.conflict_rule;
        sync.skip = settings
            .filter_text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect();
        sync.enabled = settings.enabled;
        sync.guard_percent = settings.guard_percent;
        sync.trash = settings.use_trash;
        sync.trash_days = settings.trash_days;
        sync.review_first_run = settings.review_first_run;
        sync.include_git = settings.include_git;
        sync.max_file_size = settings.max_file_size;
        if let Some(conditions) = &settings.conditions {
            sync.conditions = conditions.clone();
        }
        sync
    }

    /// All of it as a setup, and the ID behind each name. What is set aside
    /// is left out.
    pub(crate) fn setup(&self, state: &State) -> (Setup, BTreeMap<(Kind, String), i64>) {
        let mut setup = Setup::default();
        let mut ids = BTreeMap::new();
        for record in &self.connections {
            if !state.is_aside(Kind::Connection, record.id) {
                ids.insert((Kind::Connection, record.name.clone()), record.id);
                setup
                    .connections
                    .insert(record.name.clone(), self.connection(record));
            }
        }
        for location in self.named() {
            if !state.is_aside(Kind::Location, location.id)
                && !self.waits(location.id)
                && let Some(place) = self.flat(location.id)
            {
                ids.insert((Kind::Location, location.name.clone()), location.id);
                setup.locations.insert(location.name.clone(), place);
            }
        }
        for status in &self.vaults {
            let vault = &status.vault;
            if !state.is_aside(Kind::Vault, vault.id)
                && !self.waits(vault.storage_location_id)
                && let Some(within) = self.place(vault.storage_location_id)
            {
                ids.insert((Kind::Vault, vault.name.clone()), vault.id);
                setup.vaults.insert(
                    vault.name.clone(),
                    Vault {
                        within,
                        stored: vault.keep_password,
                    },
                );
            }
        }
        for overview in &self.syncs {
            let record = &overview.sync;
            let waits = Self::sides(overview)
                .into_iter()
                .any(|side| self.waits(side));
            if !state.is_aside(Kind::Sync, record.id) && !waits {
                ids.insert((Kind::Sync, record.settings.name.clone()), record.id);
                setup
                    .syncs
                    .insert(record.settings.name.clone(), self.sync(overview));
            }
        }
        for (repo, when) in &self.repos {
            if !state.is_aside(Kind::Repository, repo.id) {
                ids.insert((Kind::Repository, repo.name.clone()), repo.id);
                setup
                    .repositories
                    .insert(repo.name.clone(), Self::repository(repo, when));
            }
        }
        (setup, ids)
    }

    fn repository(repo: &RepoRecord, when: &[SyncTrigger]) -> Repository {
        Repository {
            folder: Place::here(&repo.path),
            when: if when.is_empty() {
                vec![SyncTrigger::Manual]
            } else {
                when.iter().map(written_one_way).collect()
            },
            computers: None,
            not_on: Vec::new(),
        }
    }

    /// Takes syncs and repositories that are set aside but run out of what is aside,
    /// and with them whatever their folders are in. Setting one aside
    /// switches it off, so a command has switched it on since.
    pub(crate) fn take_back(&self, state: &mut State) {
        let (whole, ids) = self.setup(&State::default());
        let mut back: Vec<(Kind, String)> = self
            .syncs
            .iter()
            .filter(|has| has.sync.settings.enabled && state.is_aside(Kind::Sync, has.sync.id))
            .map(|has| (Kind::Sync, has.sync.settings.name.clone()))
            .chain(
                self.repos
                    .iter()
                    .filter(|(repo, when)| {
                        !when.is_empty() && state.is_aside(Kind::Repository, repo.id)
                    })
                    .map(|(repo, _)| (Kind::Repository, repo.name.clone())),
            )
            .collect();
        while let Some((kind, name)) = back.pop() {
            if let Some(id) = ids.get(&(kind, name.clone())) {
                state.aside.retain(|aside| *aside != (kind, *id));
            }
            let places: Vec<&Place> = match kind {
                Kind::Sync => whole
                    .syncs
                    .get(&name)
                    .iter()
                    .flat_map(|sync| &sync.folders)
                    .collect(),
                Kind::Vault => whole
                    .vaults
                    .get(&name)
                    .map(|v| &v.within)
                    .into_iter()
                    .collect(),
                Kind::Location => whole.locations.get(&name).into_iter().collect(),
                _ => Vec::new(),
            };
            for place in places {
                // Each is inside the one before it, so this ends.
                if let Place::In { name, .. } = place {
                    back.extend(
                        [Kind::Connection, Kind::Location, Kind::Vault]
                            .map(|kind| (kind, name.clone()))
                            .into_iter()
                            .filter(|key| ids.contains_key(key)),
                    );
                }
            }
        }
    }

    /// Every ID there is, with its kind and name.
    pub(crate) fn all(&self) -> Vec<(Kind, i64, &str)> {
        let mut all: Vec<(Kind, i64, &str)> = Vec::new();
        all.extend(
            self.connections
                .iter()
                .map(|record| (Kind::Connection, record.id, record.name.as_str())),
        );
        all.extend(
            self.named()
                .map(|record| (Kind::Location, record.id, record.name.as_str())),
        );
        all.extend(
            self.vaults
                .iter()
                .map(|status| (Kind::Vault, status.vault.id, status.vault.name.as_str())),
        );
        all.extend(self.syncs.iter().map(|overview| {
            (
                Kind::Sync,
                overview.sync.id,
                overview.sync.settings.name.as_str(),
            )
        }));
        all.extend(
            self.repos
                .iter()
                .map(|(repo, _)| (Kind::Repository, repo.id, repo.name.as_str())),
        );
        all
    }
}

/// A trigger as the file's reader has it: the fields of cron apart by one
/// space.
fn written_one_way(trigger: &SyncTrigger) -> SyncTrigger {
    match trigger {
        SyncTrigger::Cron { expr } => {
            trigger_of(&format!("cron {expr}")).unwrap_or_else(|_| trigger.clone())
        }
        other => other.clone(),
    }
}

/// Gives everything in the core a name that a file can say: no name twice,
/// and none with a ":". Returns what was renamed, in words.
pub(crate) async fn give_names(core: &Core) -> Result<Vec<String>, FerryError> {
    let mut said = Vec::new();
    let made = Made::look(core).await?;
    let mut places = BTreeSet::new();
    let mut syncs = BTreeSet::new();
    let mut repositories = BTreeSet::new();
    for (kind, id, name) in made.all() {
        let taken = match kind {
            Kind::Sync => &mut syncs,
            Kind::Repository => &mut repositories,
            _ => &mut places,
        };
        let mut wanted = name.trim().replace(':', "-");
        wanted.retain(|letter| !letter.is_control());
        let mut wanted = wanted.trim_start_matches(['/', '~']).trim().to_owned();
        if name_problem(&wanted).is_some() {
            wanted = kind.word().to_owned();
        }
        let base = wanted.clone();
        let mut number = 2;
        while taken.contains(&wanted) {
            wanted = format!("{base} {number}");
            number += 1;
        }
        taken.insert(wanted.clone());
        if wanted != name {
            rename(core, &made, kind, id, &wanted).await?;
            said.push(format!(
                "the {} \"{name}\" is called \"{wanted}\" now: the setup file needs a name for \
                 each, without \":\"",
                kind.word()
            ));
        }
    }
    Ok(said)
}

async fn rename(
    core: &Core,
    made: &Made,
    kind: Kind,
    id: i64,
    name: &str,
) -> Result<(), FerryError> {
    match kind {
        Kind::Connection => {
            if let Some(record) = made.connections.iter().find(|record| record.id == id) {
                let draft = ConnectionDraft {
                    name: name.to_owned(),
                    settings: record.settings.clone(),
                    secret: None,
                    account_id: record.account_id,
                };
                core.update_connection(id, draft).await?;
            }
        }
        Kind::Location => {
            core.rename_location(id, name.to_owned()).await?;
        }
        Kind::Vault => {
            if let Some(status) = made.vaults.iter().find(|status| status.vault.id == id) {
                let settings = VaultSettings {
                    name: name.to_owned(),
                    lock_after_secs: status.vault.lock_after_secs,
                    keep_password: status.vault.keep_password,
                    unattended: status.vault.unattended,
                };
                core.update_vault(id, settings, None).await?;
            }
        }
        Kind::Sync => {
            if let Some(overview) = made.syncs.iter().find(|overview| overview.sync.id == id) {
                let mut draft = overview.sync.settings.clone();
                name.clone_into(&mut draft.name);
                core.update_sync(id, draft).await?;
            }
        }
        Kind::Repository => {
            if let Some((repo, when)) = made.repos.iter().find(|(repo, _)| repo.id == id) {
                let settings = RepoSettings {
                    name: name.to_owned(),
                    auto_sync: repo.auto_sync.clone(),
                    author_name: repo.author_name.clone(),
                    author_email: repo.author_email.clone(),
                    commit_message: repo.commit_message.clone(),
                };
                core.update_repo(id, settings).await?;
                // An app's settings know one time only.
                core.set_repo_when(id, when.clone())?;
            }
        }
    }
    Ok(())
}

/// Why an entry has to wait.
struct Why {
    words: String,
    vault: Option<String>,
    soon: bool,
}

impl From<String> for Why {
    fn from(words: String) -> Self {
        Self {
            words,
            vault: None,
            soon: false,
        }
    }
}

impl From<&str> for Why {
    fn from(words: &str) -> Self {
        words.to_owned().into()
    }
}

impl From<FerryError> for Why {
    fn from(error: FerryError) -> Self {
        let detail = error.detail();
        ferry_ffi::error_words(detail.code.clone())
            .or(detail.message)
            .unwrap_or_else(|| detail.code.clone())
            .into()
    }
}

fn running() -> Why {
    Why {
        words: "a run that uses it ends first".to_owned(),
        vault: None,
        soon: true,
    }
}

/// The one of `all` that fits, if it is exactly one.
fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    all.next().filter(|_| all.next().is_none())
}

/// Makes the core have what the file says.
pub(crate) struct Making<'a> {
    pub core: &'a Core,
    pub file: &'a Setup,
    /// What the file said before, if it was ever used here.
    pub before: Option<&'a Setup>,
    pub state: &'a mut State,
    pub home: &'a Home,
    pub computer: &'a str,
    pub report: Report,
}

impl Making<'_> {
    pub(crate) async fn all(&mut self) -> Result<(), FerryError> {
        for kind in Kind::ALL {
            let mut names: Vec<(usize, String)> = self
                .file
                .names(kind)
                .into_iter()
                .map(|name| (self.line(kind, name), name.clone()))
                .collect();
            names.sort();
            for (line, name) in names {
                let made = Made::look(self.core).await?;
                let result = match kind {
                    Kind::Connection => self.connection(&made, &name).await,
                    Kind::Location => self.location(&made, &name).await,
                    Kind::Vault => self.vault(&made, &name).await,
                    Kind::Sync if !self.file.syncs[&name].is_for(self.computer) => Ok(()),
                    Kind::Sync => self.sync(&made, &name).await,
                    Kind::Repository if !self.file.repositories[&name].is_for(self.computer) => {
                        Ok(())
                    }
                    Kind::Repository => self.repository(&made, &name).await,
                };
                if let Err(why) = result {
                    self.report.held.push(Held {
                        kind,
                        name,
                        line,
                        why: why.words,
                        vault: why.vault,
                        soon: why.soon,
                    });
                }
            }
        }
        self.gone().await?;
        self.sweep().await
    }

    fn line(&self, kind: Kind, name: &str) -> usize {
        self.file
            .lines
            .get(&(kind, name.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    /// Takes an entry that is in the file out of what is set aside.
    fn back(&mut self, kind: Kind, id: i64, name: &str) {
        if self.state.is_aside(kind, id) {
            self.state.aside.retain(|aside| *aside != (kind, id));
            self.report.did(Did::BackAgain, kind, name, "");
        }
    }

    /// Where a folder of the file is, said without the names of locations.
    fn flat(&self, place: &Place) -> Place {
        match place {
            Place::In { name, path } => self
                .file
                .locations
                .get(name)
                .map_or_else(|| place.clone(), |root| root.join(path)),
            Place::Here(_) => place.clone(),
        }
    }

    async fn connection(&mut self, made: &Made, name: &str) -> Result<(), Why> {
        let kind = Kind::Connection;
        let want = &self.file.connections[name];
        let account_id = match &want.account {
            None => None,
            Some(account) => Some(
                made.accounts
                    .iter()
                    .find(|known| known.display_name == *account)
                    .ok_or_else(|| {
                        Why::from(format!(
                            "\"{account}\" is not signed in on this computer: 'ferry drive login' \
                             or 'ferry account add'"
                        ))
                    })?
                    .id,
            ),
        };
        let draft = ConnectionDraft {
            name: name.to_owned(),
            settings: want.settings.clone(),
            // What is stored stays.
            secret: None,
            account_id,
        };
        if let Some(has) = made.connections.iter().find(|has| has.name == name) {
            if made.connection(has) != *want {
                if has.settings.kind() != want.settings.kind() {
                    return Err("the kind of a connection cannot change. Give the new one \
                                another name"
                        .into());
                }
                self.not_running(made, |location| location.connection_id == Some(has.id))?;
                self.core.update_connection(has.id, draft).await?;
                self.report.did(Did::Changed, kind, name, "");
            }
            self.back(kind, has.id, name);
            return Ok(());
        }
        let twin = only(
            made.connections
                .iter()
                .filter(|has| !self.file.connections.contains_key(&has.name))
                .filter(|has| made.connection(has) == *want),
        );
        let alone = only(
            self.file
                .connections
                .iter()
                .filter(|(other, _)| !made.connections.iter().any(|has| has.name == **other))
                .filter(|(_, other)| *other == want),
        );
        if let (Some(has), Some(_)) = (twin, alone) {
            self.core.update_connection(has.id, draft).await?;
            self.back(kind, has.id, name);
            let was = format!("it was \"{}\"", has.name);
            self.report.did(Did::Renamed, kind, name, was);
            // The folders on it are called by its name.
            for location in &made.locations {
                if location.connection_id == Some(has.id)
                    && !location.hidden
                    && made.is_unnamed(location)
                {
                    let called = format!("{name}:{}", location.path.trim_matches('/'));
                    self.core.rename_location(location.id, called).await?;
                }
            }
            return Ok(());
        }
        self.core.add_connection(draft).await?;
        let note = if needs_secret(&want.settings) {
            format!("it needs its password or key: 'ferry secrets ask \"{name}\"'")
        } else {
            String::new()
        };
        self.report.did(Did::Added, kind, name, note);
        Ok(())
    }

    /// Nothing under a run is changed: it ends with the setup it began with.
    fn not_running(&self, made: &Made, uses: impl Fn(&LocationRecord) -> bool) -> Result<(), Why> {
        let in_use = made
            .syncs
            .iter()
            .filter(|overview| overview.running)
            .flat_map(Made::sides)
            .filter_map(|side| made.locations.iter().find(|location| location.id == side))
            .any(uses);
        if in_use { Err(running()) } else { Ok(()) }
    }

    async fn location(&mut self, made: &Made, name: &str) -> Result<(), Why> {
        let kind = Kind::Location;
        let want = self.file.locations[name].clone();
        let is_there = |has: &LocationRecord| made.flat(has.id).as_ref() == Some(&want);
        let same_name = made.named().find(|has| has.name == name);
        if let Some(has) = same_name
            && is_there(has)
        {
            self.back(kind, has.id, name);
            return Ok(());
        }
        // The same folder under a name that is no longer in the file, or
        // under none.
        let twin = made
            .locations
            .iter()
            .filter(|has| !has.hidden && has.kind != LocationKind::Vault && is_there(has))
            .find(|has| made.is_unnamed(has) || !self.file.locations.contains_key(&has.name));
        let note = if same_name.is_some() {
            "it is another folder now"
        } else {
            ""
        };
        // The old folder loses the name only when the new one is there.
        let id = match twin {
            Some(has) => has.id,
            None => self.add(made, &want, want.write(self.home)).await?,
        };
        if let Some(old) = same_name
            && let Some(place) = made.flat(old.id)
        {
            self.core
                .rename_location(old.id, place.write(self.home))
                .await?;
        }
        self.core.rename_location(id, name.to_owned()).await?;
        match twin {
            Some(has) if !made.is_unnamed(has) => {
                self.back(kind, has.id, name);
                let was = format!("it was \"{}\"", has.name);
                self.report.did(Did::Renamed, kind, name, was);
            }
            _ if same_name.is_some() => self.report.did(Did::Changed, kind, name, note),
            _ => self.report.did(Did::Added, kind, name, note),
        }
        Ok(())
    }

    /// Adds a location for a folder of this computer or in a connection.
    async fn add(&self, made: &Made, place: &Place, called: String) -> Result<i64, Why> {
        let (connection_id, path) = match place {
            Place::Here(path) => {
                if !std::path::Path::new(path).is_dir() {
                    return Err(format!(
                        "there is no folder {} here. Make it, or plug its disk in",
                        place.write(self.home)
                    )
                    .into());
                }
                (None, path.clone())
            }
            Place::In { name, path } => {
                let connection = made
                    .connections
                    .iter()
                    .find(|connection| connection.name == *name)
                    .ok_or_else(|| Why::from(format!("\"{name}\" is not set up yet")))?;
                if needs_secret(&connection.settings) && !connection.has_secret {
                    return Err(format!(
                        "\"{name}\" needs its password or key: 'ferry secrets ask \"{name}\"'"
                    )
                    .into());
                }
                (Some(connection.id), path.clone())
            }
        };
        let draft = LocationDraft {
            name: called,
            connection_id,
            path,
            bookmark: None,
            create_folder: false,
            probe: true,
        };
        Ok(self.core.add_location(draft).await?.id)
    }

    async fn vault(&mut self, made: &Made, name: &str) -> Result<(), Why> {
        let kind = Kind::Vault;
        let want = self.file.vaults[name].clone();
        let within = self.flat(&want.within);
        let is_there =
            |has: &&VaultStatus| made.flat(has.vault.storage_location_id).as_ref() == Some(&within);
        let has = match made.vaults.iter().find(|has| has.vault.name == name) {
            Some(has) if is_there(&has) => has.clone(),
            Some(_) => {
                return Err(
                    "the folder of a vault cannot change. Give the new one another name".into(),
                );
            }
            None => {
                let twin = made
                    .vaults
                    .iter()
                    .filter(is_there)
                    .find(|has| !self.file.vaults.contains_key(&has.vault.name));
                match twin {
                    Some(has) => {
                        rename(self.core, made, kind, has.vault.id, name).await?;
                        let was = format!("it was \"{}\"", has.vault.name);
                        self.report.did(Did::Renamed, kind, name, was);
                        self.core.vault(has.vault.id).await?
                    }
                    None => {
                        let storage = made
                            .locations
                            .iter()
                            .filter(|location| !location.hidden)
                            .find(|location| made.flat(location.id).as_ref() == Some(&within));
                        let storage = match storage {
                            Some(location) => location.id,
                            None => self.add(made, &within, within.write(self.home)).await?,
                        };
                        let added = self.core.add_vault(storage, name.to_owned()).await?;
                        self.report.did(Did::Added, kind, name, "");
                        added
                    }
                }
            }
        };
        self.back(kind, has.vault.id, name);
        if has.vault.keep_password && !want.stored {
            let settings = VaultSettings {
                name: name.to_owned(),
                lock_after_secs: has.vault.lock_after_secs,
                keep_password: false,
                unattended: false,
            };
            self.core.update_vault(has.vault.id, settings, None).await?;
            self.report
                .did(Did::Changed, kind, name, "its password is no longer stored");
        } else if want.stored && has.vault.keep_password && !has.vault.unattended {
            let settings = VaultSettings {
                name: name.to_owned(),
                lock_after_secs: has.vault.lock_after_secs,
                keep_password: true,
                unattended: true,
            };
            self.core.update_vault(has.vault.id, settings, None).await?;
        } else if want.stored && !has.vault.keep_password {
            return Err(format!(
                "its password is not stored yet: 'ferry vault unlock \"{name}\" --keep'"
            )
            .into());
        }
        Ok(())
    }

    /// The location a folder of a sync is, made if there is none.
    async fn side(&self, made: &Made, place: &Place, is_first: bool) -> Result<i64, Why> {
        let found = |wanted: &Place, look: &dyn Fn(i64) -> Option<Place>| {
            made.locations
                .iter()
                .find(|location| look(location.id).as_ref() == Some(wanted))
                .map(|location| location.id)
        };
        let flat = self.flat(place);
        if let Some(id) =
            found(place, &|id| made.place(id)).or_else(|| found(&flat, &|id| made.flat(id)))
        {
            return Ok(id);
        }
        let Place::In { name, path } = place else {
            return self.add(made, place, place.write(self.home)).await;
        };
        if self.file.connections.contains_key(name) {
            return self.add(made, place, place.write(self.home)).await;
        }
        // A folder in a vault or a named location (SPEC §6.21).
        let root = made
            .locations
            .iter()
            .find(|location| !location.hidden && location.name == *name)
            .ok_or_else(|| Why::from(format!("\"{name}\" is not set up yet")))?;
        if let Some(status) = made
            .vaults
            .iter()
            .find(|status| Some(status.vault.id) == root.vault_id)
            && !status.unlocked
        {
            return Err(Why {
                words: format!(
                    "the vault \"{name}\" has to be open once to find the folder in it: 'ferry \
                     config apply' asks for its password"
                ),
                vault: Some(name.clone()),
                soon: false,
            });
        }
        let folder = self
            .core
            .add_sync_folder(root.id, path.clone(), !is_first)
            .await?;
        Ok(folder.id)
    }

    async fn sync(&mut self, made: &Made, name: &str) -> Result<(), Why> {
        let kind = Kind::Sync;
        let want = self.file.syncs[name].clone();
        let folders: Vec<Place> = want.folders.iter().map(|place| self.flat(place)).collect();
        let sides_of = |overview: &SyncOverview| -> Vec<Place> {
            Made::sides(overview)
                .into_iter()
                .filter_map(|side| made.flat(side))
                .collect()
        };
        let same = |one: &[Place], two: &[Place]| {
            one.first() == two.first()
                && one.iter().collect::<BTreeSet<_>>() == two.iter().collect::<BTreeSet<_>>()
        };
        let by_name = made.syncs.iter().find(|has| has.sync.settings.name == name);
        let has = by_name.or_else(|| {
            // The same folders and mode under a name that is gone, and no
            // second one that it could as well be.
            let twins = made.syncs.iter().filter(|has| {
                let old = &has.sync.settings;
                let in_file = self.file.syncs.get(&old.name);
                in_file.is_none_or(|sync| !sync.is_for(self.computer))
                    && old.mode == want.mode
                    && same(&sides_of(has), &folders)
            });
            let others = self.file.syncs.iter().filter(|(other, sync)| {
                !made
                    .syncs
                    .iter()
                    .any(|has| has.sync.settings.name == **other)
                    && sync.is_for(self.computer)
                    && sync.mode == want.mode
                    && same(
                        &sync
                            .folders
                            .iter()
                            .map(|at| self.flat(at))
                            .collect::<Vec<_>>(),
                        &folders,
                    )
            });
            only(twins).filter(|_| only(others).is_some())
        });
        let Some(has) = has else {
            return self.new_sync(made, name, &want).await;
        };

        let id = has.sync.id;
        let old = &has.sync.settings;
        let same_folders = same(&sides_of(has), &folders);
        let is_same = {
            let mut now = made.sync(has);
            now.folders.clone_from(&want.folders);
            now.computers.clone_from(&want.computers);
            now.not_on.clone_from(&want.not_on);
            now == want
        };
        if !same_folders || !is_same || old.name != name {
            if has.running {
                return Err(running());
            }
            let mut draft = draft_from(old, name, &want);
            if same_folders {
                self.core.update_sync(id, draft).await?;
            } else {
                // Every folder is found before anything is changed.
                let mut sides = Vec::new();
                for (at, place) in want.folders.iter().enumerate() {
                    sides.push(self.side(made, place, at == 0).await?);
                }
                self.core
                    .check_sync_folders(sides[0], sides[1..].to_vec(), Some(id))
                    .await?;
                // Folders that stay keep what the sync remembers of them.
                for target in &has.targets {
                    if !sides[1..].contains(&target.location_id) {
                        self.core.remove_sync_target(target.pair_id).await?;
                    }
                }
                draft.hub_location_id = sides[0];
                self.core.update_sync(id, draft).await?;
                for side in &sides[1..] {
                    if !has.targets.iter().any(|target| target.location_id == *side) {
                        self.core.add_sync_target(id, *side).await?;
                    }
                }
            }
            let now = self.core.sync(id).await?;
            let has_run = has.targets.iter().any(|target| !target.first_run);
            let note = if now.sync.needs_preview && has_run {
                "its next run shows its changes and waits for approval"
            } else {
                ""
            };
            if old.name != name {
                let was = format!("it was \"{}\"", old.name);
                self.report.did(Did::Renamed, kind, name, was);
            } else if !self.state.is_aside(kind, id) || !same_folders {
                self.report.did(Did::Changed, kind, name, note);
            }
        }
        self.back(kind, id, name);
        Ok(())
    }

    async fn new_sync(&mut self, made: &Made, name: &str, want: &Sync) -> Result<(), Why> {
        let mut sides = Vec::new();
        for (at, place) in want.folders.iter().enumerate() {
            sides.push(self.side(made, place, at == 0).await?);
        }
        let usual = new_sync_draft(name.to_owned(), sides[0], sides[1..].to_vec(), want.mode);
        let mut draft = draft_from(&usual, name, want);
        draft.conditions = Some(want.conditions.clone());
        self.core.add_sync(draft).await?;
        self.report.did(
            Did::Added,
            Kind::Sync,
            name,
            "its first run deletes nothing",
        );
        Ok(())
    }

    /// A folder that is a clone already, and when it syncs by itself.
    async fn repository(&mut self, made: &Made, name: &str) -> Result<(), Why> {
        let kind = Kind::Repository;
        let want = self.file.repositories[name].clone();
        let Place::Here(folder) = self.flat(&want.folder) else {
            return Err("a repository is in a folder of this computer".into());
        };
        let is_there = |repo: &RepoRecord| {
            let real = |path: &str| std::fs::canonicalize(path).ok();
            repo.path == folder || real(&folder).is_some_and(|at| real(&repo.path) == Some(at))
        };
        let (id, when) = match made.repos.iter().find(|(repo, _)| is_there(repo)) {
            Some((repo, when)) => {
                if repo.name != name {
                    if made.repos.iter().any(|(other, _)| other.name == name) {
                        return Err("another repository has this name until now".into());
                    }
                    rename(self.core, made, kind, repo.id, name).await?;
                    let was = format!("it was \"{}\"", repo.name);
                    self.report.did(Did::Renamed, kind, name, was);
                }
                (repo.id, Some(when))
            }
            None if made.repos.iter().any(|(repo, _)| repo.name == name) => {
                return Err(format!(
                    "the folder of a repository cannot change. Give the new one another name, or \
                     give 'ferry repo remove \"{name}\"' first"
                )
                .into());
            }
            None => {
                if !std::path::Path::new(&folder).join(".git").exists() {
                    return Err(format!(
                        "there is no repository in {} yet: 'ferry repo clone' makes one",
                        want.folder.write(self.home)
                    )
                    .into());
                }
                let place = Place::Here(folder);
                let there = made
                    .locations
                    .iter()
                    .find(|location| made.flat(location.id).as_ref() == Some(&place));
                let location = match there {
                    Some(location) => location.id,
                    None => self.add(made, &place, place.write(self.home)).await?,
                };
                let repo = self
                    .core
                    .add_repo(location, String::new(), RepoSignIn::None)
                    .await?;
                if repo.name != name {
                    let now = Made::look(self.core).await?;
                    rename(self.core, &now, kind, repo.id, name).await?;
                }
                let note = if repo.remote_url.is_some() {
                    format!("if its server asks for a sign-in: 'ferry repo set \"{name}\"'")
                } else {
                    format!("it has no address yet: 'ferry repo set \"{name}\" --url'")
                };
                self.report.did(Did::Added, kind, name, note);
                (repo.id, None)
            }
        };
        let same = when.is_some_and(|when| {
            let now: Vec<SyncTrigger> = when.iter().map(written_one_way).collect();
            now == want.when
        });
        if !same {
            self.core.set_repo_when(id, want.when.clone())?;
            if when.is_some() && !self.state.is_aside(kind, id) {
                self.report.did(Did::Changed, kind, name, "");
            }
        }
        self.back(kind, id, name);
        Ok(())
    }

    /// Sets aside what the file no longer has. What the file never had was
    /// made by a command and is not meant: the next change writes it down.
    async fn gone(&mut self) -> Result<(), FerryError> {
        let made = Made::look(self.core).await?;
        for (kind, id, name) in made.all() {
            if self.state.is_aside(kind, id) {
                continue;
            }
            let not_here = self.file.is_elsewhere(kind, name, self.computer);
            let gone = !self.file.has(kind, name)
                && self.before.is_some_and(|before| before.has(kind, name));
            if !not_here && !gone {
                continue;
            }
            // First remembered, then done: it must never look as if
            // somebody had switched it off.
            self.state.aside.push((kind, id));
            let note = match (kind, not_here) {
                (_, true) => "it is not for this computer".to_owned(),
                (Kind::Sync, false) => format!(
                    "it no longer runs. No file was touched, and it goes on where it was if you \
                     put it back. 'ferry sync remove \"{name}\"' forgets it"
                ),
                (Kind::Repository, false) => format!(
                    "it no longer syncs by itself. No file was touched. 'ferry repo remove \
                     \"{name}\"' forgets it"
                ),
                (Kind::Location, false) => String::new(),
                _ => format!(
                    "its password stays stored until 'ferry {} remove \"{name}\"'",
                    kind.word()
                ),
            };
            if kind == Kind::Sync {
                self.core.set_sync_enabled(id, false).await?;
            }
            if kind == Kind::Repository {
                self.core.set_repo_when(id, Vec::new())?;
            }
            self.report.did(Did::SetAside, kind, name, note);
        }
        Ok(())
    }

    /// Lets go of the folders that were only in the file for a sync, and are
    /// in none any more.
    async fn sweep(&mut self) -> Result<(), FerryError> {
        let made = Made::look(self.core).await?;
        for location in &made.locations {
            if location.hidden || !made.is_unnamed(location) || made.waits(location.id) {
                continue;
            }
            // What is in it goes with it: a repository that was cloned into
            // it has a location of its own in there.
            let inside = made
                .locations
                .iter()
                .filter(|inner| inner.parent_location_id == Some(location.id))
                .map(|inner| inner.id);
            let mut in_use = false;
            for id in std::iter::once(location.id).chain(inside) {
                let uses = self.core.location_use(id).await?;
                in_use |= !uses.removable || uses.repos + uses.shares + uses.favourites > 0;
            }
            if !in_use {
                self.core.remove_location(location.id).await?;
            }
        }
        Ok(())
    }
}

/// Whether a connection of these settings signs in with something that is
/// stored apart from them.
#[must_use]
pub fn needs_secret(settings: &ConnectionSettings) -> bool {
    match settings {
        ConnectionSettings::Smb { smb } => {
            smb.sign_in == ferry_ffi::SmbSignIn::Account && smb.user.is_some()
        }
        ConnectionSettings::S3 { .. } | ConnectionSettings::Ssh { .. } => true,
        ConnectionSettings::WebDav { webdav } => webdav.user.is_some(),
        ConnectionSettings::GoogleDrive { .. } => false,
    }
}

/// The sync `old` with what the file says. What a file has no word for
/// stays as it is.
fn draft_from(old: &SyncDraft, name: &str, want: &Sync) -> SyncDraft {
    let mut draft = old.clone();
    name.clone_into(&mut draft.name);
    draft.mode = want.mode;
    draft.conflict_rule = want.conflicts;
    draft.triggers.clone_from(&want.when);
    let skip: Vec<&str> = old
        .filter_text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    if skip != want.skip {
        draft.filter_text = want.skip.iter().map(|line| format!("{line}\n")).collect();
    }
    if draft.conditions.is_some() || want.conditions != crate::setup::no_conditions() {
        draft.conditions = Some(want.conditions.clone());
    }
    draft.include_git = want.include_git;
    draft.max_file_size = want.max_file_size;
    draft.guard_percent = want.guard_percent;
    draft.trash_days = want.trash_days;
    draft.use_trash = want.trash;
    draft.enabled = want.enabled;
    draft.review_first_run = want.review_first_run;
    draft
}
