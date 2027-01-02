//! What only Ferry on a computer needs of the core, for syncs that run
//! with nobody there (SPEC §28.6): changes reported by a watcher, pauses,
//! and why a file is or is not synced (§28.9).
//!
//! None of it is part of the boundary to the apps: no call here is
//! exported, and the command-line tool is the only caller.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use ferry_db::{LocationId, Side, SyncId};
use ferry_engine::filter::Because;
use ferry_engine::{LeftOut, PathReport};
use ferry_store::{RelPath, Store, StoreExt as _};
use serde::{Deserialize, Serialize};

use crate::background::change_delay;
use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;
use crate::files::{FileEntry, ListRequest, sorted};
use crate::runtime;
use crate::sync_runs::{RunTrigger, SyncAction, SyncItemState};

impl Core {
    /// Locks every unlocked vault but these.
    #[doc(hidden)]
    pub fn lock_vaults_except(&self, stay: &BTreeSet<i64>) {
        for (id, vault) in self.shared.registry.vault_handles() {
            if !stay.contains(&id) && !vault.is_locked() {
                // An error means that the vault was removed from Ferry.
                let _ = self.lock_vault(id);
            }
        }
    }

    /// The names under which the secret store may have something of this
    /// core's, for moving them to another store. What is set aside is among
    /// them. Not the app lock's, which a computer does not have.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    #[doc(hidden)]
    pub async fn secret_names(&self) -> Result<Vec<String>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let mut names = Vec::new();
            for connection in shared.db.connections()? {
                names.push(crate::registry::connection_secret(connection.id.0));
            }
            for vault in shared.db.vaults()? {
                names.push(crate::registry::vault_secret(vault.id.0));
            }
            for account in shared.db.accounts()? {
                names.push(crate::registry::account_secret(account.id.0));
                names.push(crate::drive::client_secret_name(account.id.0));
            }
            Ok(names)
        })
        .await
    }
}

/// The reason of a sync that is owed a run and paused.
pub(crate) const PAUSED: &str = "paused";

/// The reason of a sync with a folder that is not there ([`Core::note_away`]).
pub(crate) const FOLDER_AWAY: &str = "folder_away";

/// Where the pauses are kept. Not a setting: nobody sets it by name, and
/// it is not copied to another computer with the setup.
const PAUSES: &str = "computer.paused";

/// How many changed paths are looked at one by one, each with one question
/// to this computer's own disk. That is less than a run, which reads every
/// folder on both sides, and it ends at the first path that is news. The
/// limit is for the memory the names take.
const ONE_BY_ONE: usize = 50_000;

/// How long a watcher's reports are gathered before they are looked at.
const GATHER: Duration = Duration::from_millis(300);

/// How long something is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pause {
    /// Until then, in Unix milliseconds. `None`: until somebody resumes it.
    pub until_ms: Option<i64>,
}

/// What is paused (SPEC §28.6).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pauses {
    /// All syncs.
    pub all: Option<Pause>,
    /// Single ones, by their number.
    pub syncs: BTreeMap<i64, Pause>,
}

impl Pauses {
    /// What holds one sync: the pause that lasts longer.
    #[must_use]
    pub fn of(&self, sync_id: i64) -> Option<Pause> {
        let lasts = |pause: &Pause| pause.until_ms.unwrap_or(i64::MAX);
        self.all
            .into_iter()
            .chain(self.syncs.get(&sync_id).copied())
            .max_by_key(lasts)
    }

    /// When the next one ends by itself.
    #[must_use]
    pub fn next_end(&self) -> Option<i64> {
        let all = self.all.iter().chain(self.syncs.values());
        all.filter_map(|pause| pause.until_ms).min()
    }

    fn without_ended(mut self, now: i64) -> Self {
        let lasts = |pause: &Pause| pause.until_ms.is_none_or(|until| until > now);
        self.all = self.all.filter(lasts);
        self.syncs.retain(|_, pause| lasts(pause));
        self
    }
}

/// What a watcher reported of a sync's folders since somebody last looked.
#[derive(Debug, Default)]
pub(crate) struct Reported {
    /// More than is worth looking at, or nobody knows what.
    everything: bool,
    /// By the location it was reported in.
    paths: BTreeSet<(i64, String)>,
    /// When the last of it was.
    last_ms: i64,
}

/// Why one file or folder is synced by one pair of folders, or is not.
#[derive(Debug, Clone, Serialize)]
pub struct WhyPath {
    /// The sync.
    pub sync_id: i64,
    /// Its name.
    pub sync_name: String,
    /// It is switched on.
    pub enabled: bool,
    /// It is paused.
    pub paused: Option<Pause>,
    /// The path in the sync's folders.
    pub path: String,
    /// It was asked about in the first folder, and not in another one.
    pub in_first_folder: bool,
    /// The location it was asked about in.
    pub location_id: i64,
    /// The location on the other side.
    pub other_location_id: i64,
    /// What leaves it out. `None`: nothing does.
    pub left_out: Option<WhyNot>,
    /// It is there.
    pub there: bool,
    /// It is a folder.
    pub is_folder: bool,
    /// When both sides were last made the same, in Unix milliseconds.
    /// `None`: no run has synced it.
    pub synced_ms: Option<i64>,
    /// It has not changed since.
    pub unchanged: bool,
    /// Why it cannot be synced, as a code.
    pub problem: Option<String>,
    /// Its conflict waits for an answer.
    pub in_conflict: bool,
    /// What a run last did with it.
    pub last: Option<LastDone>,
    /// The other side did not answer: a `.syncignore` there is not known.
    pub other_side_unread: bool,
}

/// What a run did with a file.
#[derive(Debug, Clone, Serialize)]
pub struct LastDone {
    /// The run, in the history.
    pub run_id: i64,
    /// What started it.
    pub trigger: Option<RunTrigger>,
    /// When, in Unix milliseconds.
    pub at_ms: Option<i64>,
    /// What it did.
    pub action: SyncAction,
    /// How that went.
    pub state: SyncItemState,
    /// It did it in the first folder.
    pub in_first_folder: bool,
    /// Why it failed, as a code.
    pub error_code: Option<String>,
}

/// What leaves a file out of a sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum WhyNot {
    /// It is one of Ferry's own.
    Own,
    /// A pattern that Ferry always has.
    BuiltIn {
        /// The folder or file it matches.
        at: String,
        /// The pattern.
        pattern: String,
    },
    /// It is in a `.git` folder, and the sync does not include those.
    Git {
        /// The folder.
        at: String,
    },
    /// A pattern of the sync.
    Setting {
        /// The folder or file it matches.
        at: String,
        /// Which pattern it is, from 1.
        line: u64,
        /// The pattern.
        pattern: String,
    },
    /// A line in a `.syncignore`.
    File {
        /// The folder or file it matches.
        at: String,
        /// The location the file is in.
        location_id: i64,
        /// The file, in that location.
        file: String,
        /// The line.
        line: u64,
        /// The pattern.
        pattern: String,
    },
    /// Somebody left it out by itself (`ferry sync exclude`).
    Told {
        /// The folder or file that was left out.
        at: String,
    },
    /// The `.syncignore` of this folder cannot be read.
    Unreadable {
        /// The folder.
        at: String,
    },
    /// It is larger than the sync's limit.
    TooLarge {
        /// The limit, in bytes.
        limit: u64,
    },
    /// It was last changed before the sync's limit.
    TooOld {
        /// The limit, in Unix milliseconds.
        since_ms: i64,
    },
}

impl WhyNot {
    fn from(out: LeftOut, sides: [i64; 2]) -> Self {
        let rule = match out {
            LeftOut::TooLarge { limit } => return Self::TooLarge { limit },
            LeftOut::TooOld { since } => return Self::TooOld { since_ms: since },
            LeftOut::Rule(rule) => rule,
        };
        let at = rule.at;
        let number = |line: usize| u64::try_from(line).unwrap_or(0);
        match rule.because {
            Because::Own => Self::Own,
            Because::BuiltIn { pattern } => Self::BuiltIn { at, pattern },
            Because::Git => Self::Git { at },
            Because::Setting { line, pattern } => Self::Setting {
                at,
                line: number(line),
                pattern,
            },
            Because::File {
                side,
                dir,
                line,
                pattern,
            } => Self::File {
                at,
                location_id: sides[usize::from(side == Side::Target)],
                file: ferry_engine::names::join(&dir, ferry_engine::filter::IGNORE_FILE),
                line: number(line),
                pattern,
            },
            Because::Told => Self::Told { at },
            Because::Held => Self::Unreadable { at },
        }
    }
}

impl Shared {
    // ------------------------------------------------------------- pauses

    /// What is paused now.
    pub(crate) fn pauses(&self) -> Pauses {
        self.db
            .setting_json(PAUSES)
            .ok()
            .flatten()
            .and_then(|kept| serde_json::from_value::<Pauses>(kept).ok())
            .unwrap_or_default()
            .without_ended(now_ms())
    }

    /// Why a sync starts no run by itself now, whatever it is owed.
    pub(crate) fn rests(&self, sync: SyncId) -> Option<&'static str> {
        if self.pauses().of(sync.0).is_some() {
            return Some(PAUSED);
        }
        let away = self
            .background
            .away
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if away.is_empty() {
            return None;
        }
        let first = self.db.sync(sync).ok().map(|sync| sync.hub_location_id);
        let pairs = self.db.pairs(sync).unwrap_or_default();
        let others = pairs
            .iter()
            .filter(|pair| pair.enabled)
            .map(|pair| pair.target_location_id);
        first
            .into_iter()
            .chain(others)
            .any(|side| away.contains(&side.0))
            .then_some(FOLDER_AWAY)
    }

    fn keep_pauses(&self, mut pauses: Pauses) -> Result<(), FerryError> {
        let syncs = self.db.syncs()?;
        pauses
            .syncs
            .retain(|id, _| syncs.iter().any(|sync| sync.id.0 == *id));
        let kept = serde_json::to_value(&pauses)
            .map_err(|error| FerryError::internal("sync.pause", error))?;
        self.db.set_setting_json(PAUSES, &kept, now_ms())?;
        self.bus.emit(Event::SyncsChanged);
        Ok(())
    }

    // ------------------------------------------------------- what changed

    /// A watcher reported changes in a location: these paths, or with none
    /// named anything at all.
    fn reported(&self, location_id: i64, paths: Option<&[String]>) {
        if self.root.is_cancelled() {
            return;
        }
        let location = LocationId(location_id);
        for repo in self.db.repos().unwrap_or_default() {
            if repo.location_id == location
                && let Some(delay) = Self::repo_change_delay(&repo)
            {
                self.settle_then_sync_repo(repo.id.0, delay);
            }
        }
        let Ok(pairs) = self.db.pairs_at_location(location) else {
            return;
        };
        let syncs: BTreeSet<SyncId> = pairs
            .into_iter()
            .filter(|pair| pair.enabled)
            .map(|pair| pair.sync_id)
            .collect();
        for id in syncs {
            let watches = |sync: ferry_db::Sync| sync.enabled && change_delay(&sync).is_some();
            if !self.db.sync(id).is_ok_and(watches) {
                continue;
            }
            let first = {
                let mut reported = self
                    .background
                    .reported
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let first = !reported.contains_key(&id.0);
                let entry = reported.entry(id.0).or_default();
                entry.last_ms = now_ms();
                match paths {
                    Some(paths) if entry.paths.len() + paths.len() <= ONE_BY_ONE => {
                        let paths = paths.iter().map(|path| (location_id, path.clone()));
                        entry.paths.extend(paths);
                    }
                    _ => entry.everything = true,
                }
                first
            };
            if first {
                self.look_soon(id);
            }
        }
    }

    /// Looks at what was reported of a sync once its run, if there is one,
    /// has ended: only then is it known what the run itself wrote.
    fn look_soon(&self, sync: SyncId) {
        let Ok(handle) = runtime::handle() else {
            return;
        };
        let core = self.this.clone();
        let stop = self.root.clone();
        self.tasks.spawn_on(
            async move {
                let reported = loop {
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = tokio::time::sleep(GATHER) => {}
                    }
                    let Some(shared) = core.upgrade() else { return };
                    if shared.is_running(sync.0) {
                        continue;
                    }
                    let mut all = shared
                        .background
                        .reported
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    break all.remove(&sync.0);
                };
                let (Some(shared), Some(reported)) = (core.upgrade(), reported) else {
                    return;
                };
                let Ok(row) = shared.db.sync(sync) else {
                    return;
                };
                if row.enabled && shared.is_news(sync, &reported).await {
                    shared.changed_at(&row, reported.last_ms);
                }
            },
            handle.handle(),
        );
    }

    /// Whether any of it is something that no run of the sync left there.
    async fn is_news(self: &Arc<Self>, sync: SyncId, reported: &Reported) -> bool {
        if reported.everything {
            return true;
        }
        let (Ok(engine), Ok(pairs)) = (self.engine(), self.db.pairs(sync)) else {
            return true;
        };
        for pair in pairs.into_iter().filter(|pair| pair.enabled) {
            for (location, path) in &reported.paths {
                let side = if pair.target_location_id.0 == *location {
                    Side::Target
                } else if self
                    .db
                    .sync(sync)
                    .is_ok_and(|row| row.hub_location_id.0 == *location)
                {
                    Side::Hub
                } else {
                    continue;
                };
                let Ok(path) = RelPath::new(path.as_str()) else {
                    return true;
                };
                if !matches!(engine.is_as_left(pair.id, side, &path).await, Ok(true)) {
                    return true;
                }
            }
        }
        false
    }

    // ---------------------------------------------------------------- why

    fn why(&self, report: PathReport, path: &str) -> Result<WhyPath, FerryError> {
        let sync = self.db.sync(report.sync)?;
        let pair = self.db.pair(report.pair)?;
        let sides = [sync.hub_location_id.0, pair.target_location_id.0];
        let (here, there) = match report.side {
            Side::Hub => (sides[0], sides[1]),
            Side::Target => (sides[1], sides[0]),
        };
        let last = report.last.map(|item| LastDone {
            run_id: item.run_id.0,
            trigger: self.db.run(item.run_id).ok().map(|run| run.trigger.into()),
            at_ms: item.finished_at.or(item.started_at),
            action: item.action.into(),
            state: item.state.into(),
            in_first_folder: item.side == Some(Side::Hub),
            error_code: item.error_code,
        });
        Ok(WhyPath {
            sync_id: sync.id.0,
            sync_name: sync.name.clone(),
            enabled: sync.enabled,
            paused: self.pauses().of(sync.id.0),
            path: path.to_owned(),
            in_first_folder: report.side == Side::Hub,
            location_id: here,
            other_location_id: there,
            left_out: report.out.map(|out| WhyNot::from(out, sides)),
            there: report.there,
            is_folder: report.is_folder,
            synced_ms: report.known.map(|row| row.synced_at),
            unchanged: report.as_left,
            problem: report.issue.map(|issue| issue.code),
            in_conflict: report.in_conflict,
            last,
            other_side_unread: !report.unread.is_empty(),
        })
    }
}

/// The store such a folder is in, and the folder in it. On this computer
/// that is the whole disk: a link on the way is followed by the system.
async fn outside(
    shared: &Arc<Shared>,
    connection_id: Option<i64>,
    path: String,
) -> Result<(Arc<dyn Store>, RelPath), FerryError> {
    match connection_id {
        Some(_) => Ok((
            shared.open_outside(connection_id, String::new()).await?,
            crate::convert::rel_path(&path)?,
        )),
        None => Ok((shared.open_outside(None, path).await?, RelPath::root())),
    }
}

impl Core {
    /// The entries of a folder that is no location: one of this computer, by
    /// its whole path, or one in a connection (SPEC §28.9: a folder is
    /// chosen by looking). Nothing is kept of it.
    ///
    /// # Errors
    ///
    /// As [`Core::list`].
    #[doc(hidden)]
    pub async fn list_outside(
        &self,
        connection_id: Option<i64>,
        path: String,
        request: ListRequest,
    ) -> Result<Vec<FileEntry>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (store, folder) = outside(&shared, connection_id, path).await?;
            let entries = store.list_all(&folder).await?;
            let entries: Vec<FileEntry> = entries.iter().map(FileEntry::from).collect();
            Ok(sorted(&entries, &request))
        })
        .await
    }

    /// Makes such a folder, and its parents.
    ///
    /// # Errors
    ///
    /// As [`Core::create_folder`].
    #[doc(hidden)]
    pub async fn create_outside(
        &self,
        connection_id: Option<i64>,
        path: String,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            // A store makes folders inside itself, so on this computer it is
            // opened at the nearest folder that is there.
            let (store, folder) = match connection_id {
                Some(_) => outside(&shared, connection_id, path).await?,
                None => {
                    let whole = std::path::Path::new(&path);
                    let there = whole.ancestors().find(|at| at.is_dir());
                    let there = there.unwrap_or(whole);
                    let rest = whole.strip_prefix(there).unwrap_or(whole);
                    (
                        shared
                            .open_outside(None, there.to_string_lossy().into_owned())
                            .await?,
                        crate::convert::rel_path(&rest.to_string_lossy())?,
                    )
                }
            };
            Ok(store.create_dir(&folder).await?)
        })
        .await
    }

    /// Changes that a watcher of this computer's folders reports. Unlike
    /// [`Core::note_changed`] it says what changed, so that what a sync's
    /// own run wrote is known for that and starts nothing. `None`: it is
    /// not known what changed, and each sync there has to look.
    #[doc(hidden)]
    pub fn note_reported(&self, location_id: i64, paths: Option<&[String]>) {
        self.shared.reported(location_id, paths);
    }

    /// The locations whose folder on this computer is not there now: a disk
    /// that is not plugged in. Their syncs wait and start nothing by
    /// themselves until another call leaves the location out.
    #[doc(hidden)]
    pub fn note_away(&self, locations: BTreeSet<i64>) {
        *self
            .shared
            .background
            .away
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = locations;
    }

    /// What is paused.
    #[doc(hidden)]
    #[must_use]
    pub fn pauses(&self) -> Pauses {
        self.shared.pauses()
    }

    /// Holds every sync, or one, until a time or until somebody resumes
    /// it: it starts no run by itself. One that is under way ends as it
    /// would, and a person can still run it.
    ///
    /// # Errors
    ///
    /// When it cannot be kept.
    #[doc(hidden)]
    pub fn pause(&self, sync_id: Option<i64>, until_ms: Option<i64>) -> Result<(), FerryError> {
        let mut pauses = self.shared.pauses();
        let pause = Pause { until_ms };
        match sync_id {
            Some(id) => {
                self.shared.db.sync(SyncId(id))?;
                pauses.syncs.insert(id, pause);
            }
            None => pauses.all = Some(pause),
        }
        self.shared.keep_pauses(pauses)
    }

    /// Lets every sync go on, or one. What was missed is one run.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `sync.all_paused`, for one sync while all of them
    /// are paused; or when it cannot be kept.
    #[doc(hidden)]
    pub fn resume(&self, sync_id: Option<i64>) -> Result<(), FerryError> {
        let mut pauses = self.shared.pauses();
        match sync_id {
            Some(_) if pauses.all.is_some() => {
                return Err(FerryError::new(ErrorKind::Conflict, "sync.all_paused")
                    .with_message("all syncs are paused, and go on together"));
            }
            Some(id) => {
                pauses.syncs.remove(&id);
            }
            None => pauses = Pauses::default(),
        }
        self.shared.keep_pauses(pauses)
    }

    /// Why a path of a location is or is not synced, for every pair of
    /// folders that has it. Empty when no sync has that folder.
    ///
    /// # Errors
    ///
    /// When the location cannot be read, or the database.
    #[doc(hidden)]
    pub async fn why(&self, location_id: i64, path: &str) -> Result<Vec<WhyPath>, FerryError> {
        let shared = Arc::clone(&self.shared);
        let path = path.to_owned();
        runtime::run(async move {
            let engine = shared.engine()?.clone();
            let mut all = Vec::new();
            for at in shared.sides_at(location_id, &path) {
                let Ok(inside) = RelPath::new(at.dir.as_str()) else {
                    continue;
                };
                for pair in shared.db.pairs_at_location(at.location)? {
                    if !pair.enabled {
                        continue;
                    }
                    let side = if pair.target_location_id == at.location {
                        Side::Target
                    } else {
                        Side::Hub
                    };
                    let report = engine.explain(pair.id, side, &inside).await?;
                    all.push(shared.why(report, &at.dir)?);
                }
            }
            Ok(all)
        })
        .await
    }
}

#[cfg(test)]
mod tests;
