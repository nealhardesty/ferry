//! One path of a sync: whether it is as the last run left it (SPEC §28.6),
//! and why it is or is not synced (`ferry why`, SPEC §28.9).

use std::sync::Arc;
use std::time::Duration;

use ferry_db::{Location, PairId, RunItem, Side, SnapshotEntry, SyncId, SyncIssue, UnixMillis};
use ferry_store::{Ability, Entry, EntryKind, RelPath, Store, StoreExt};

use super::Engine;
use super::skip::{file_in, read_ignore};
use crate::error::Result;
use crate::filter::{Because, Explained, Filter, is_internal_path};
use crate::plan::{key_of, unchanged};

/// How long a side is waited for that only has to say which files it
/// leaves out.
const PATIENCE: Duration = Duration::from_secs(10);

/// What keeps a file out of a sync.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeftOut {
    /// A rule about its name or its folder.
    Rule(Explained),
    /// It is larger than the sync's limit.
    TooLarge {
        /// The limit, in bytes.
        limit: u64,
    },
    /// It was last changed before the sync's limit.
    TooOld {
        /// The limit.
        since: UnixMillis,
    },
}

/// One path in one pair of a sync, and what is known about it.
#[derive(Clone, Debug)]
pub struct PathReport {
    /// The sync.
    pub sync: SyncId,
    /// The pair.
    pub pair: PairId,
    /// The side the path was asked about.
    pub side: Side,
    /// What leaves it out. `None`: nothing does.
    pub out: Option<LeftOut>,
    /// It is there, on that side.
    pub there: bool,
    /// It is a folder.
    pub is_folder: bool,
    /// What the last run that touched it left, when it is synced.
    pub known: Option<SnapshotEntry>,
    /// It has not changed since.
    pub as_left: bool,
    /// Why it cannot be synced, when a run found that.
    pub issue: Option<SyncIssue>,
    /// Its conflict waits for an answer.
    pub in_conflict: bool,
    /// What a run last did with it, of the runs that are remembered.
    pub last: Option<RunItem>,
    /// The sides that did not answer, so that a rule in a file there may
    /// be missing here.
    pub unread: Vec<Side>,
}

/// The keys a path may have in a snapshot, the likely one first.
fn keys(path: &RelPath) -> [String; 2] {
    [key_of(path, true), key_of(path, false)]
}

impl Engine {
    /// The locations of a pair: the hub's, and the target's.
    fn sides(&self, pair: PairId) -> Result<(ferry_db::SyncPair, [Location; 2])> {
        let db = &self.inner.db;
        let pair = db.pair(pair)?;
        let hub = db.location(db.sync(pair.sync_id)?.hub_location_id)?;
        let target = db.location(pair.target_location_id)?;
        Ok((pair, [hub, target]))
    }

    fn remembered(&self, pair: PairId, path: &RelPath) -> Result<Option<SnapshotEntry>> {
        for key in keys(path) {
            if let Some(row) = self.inner.db.snapshot_entry(pair, &key)? {
                return Ok(Some(row));
            }
        }
        Ok(None)
    }

    /// The filter that decides about `path`: the sync's own, with the
    /// `.syncignore` files of the folders it is in.
    async fn filter_for(
        &self,
        pair: PairId,
        sides: &[(Side, Arc<dyn Store>)],
        path: &RelPath,
        is_dir: bool,
        case_sensitive: bool,
    ) -> Result<Filter> {
        let db = &self.inner.db;
        let sync = db.sync(db.pair(pair)?.sync_id)?;
        let with_git = db.carries_git(&sync)?;
        let mut filter = Filter::for_sync(&sync.filter_text, None, with_git, !case_sensitive);
        let whole = path.as_str();
        let mut dirs = vec![""];
        dirs.extend(whole.match_indices('/').map(|(at, _)| &whole[..at]));
        if is_dir && !whole.is_empty() {
            dirs.push(whole);
        }
        for (side, store) in sides {
            for dir in &dirs {
                // A folder that is not there has none.
                let Ok(Some(entry)) = store.try_stat(&file_in(dir)?).await else {
                    continue;
                };
                if entry.kind != EntryKind::File {
                    continue;
                }
                let key = match RelPath::new(*dir) {
                    Ok(dir) => key_of(&dir, case_sensitive),
                    Err(_) => String::new(),
                };
                match read_ignore(store, &entry).await? {
                    Some(text) => filter.nest(*side, &key, &text),
                    None => filter.hold(&key),
                }
            }
        }
        Ok(filter)
    }

    /// Whether what is at `path` on a side now is what the last run left
    /// there, or is nothing the sync has to do with. Then a watcher that
    /// reports it has reported the run, and not a person.
    ///
    /// Only this side is asked. In doubt the answer is no: that costs a
    /// run, which compares everything.
    ///
    /// # Errors
    ///
    /// When the side cannot be read, or the database.
    pub async fn is_as_left(&self, pair: PairId, side: Side, path: &RelPath) -> Result<bool> {
        if path.as_str().is_empty() || is_internal_path(path.as_str()) {
            // The top folder itself: what is in it is reported by name.
            return Ok(true);
        }
        let (_, [hub, target]) = self.sides(pair)?;
        let location = if side == Side::Hub { hub } else { target };
        let store = self.inner.stores.open(&location).await?;
        let now = store.try_stat(path).await?;
        let row = self.remembered(pair, path)?;
        match (&now, &row) {
            (None, None) => return Ok(true),
            (Some(entry), Some(row)) if matches(entry, row, side) => return Ok(true),
            (_, Some(_)) => return Ok(false),
            (Some(_), None) => {}
        }
        // Not synced, which may be meant so.
        let is_dir = now.is_some_and(|entry| entry.kind == EntryKind::Folder);
        let case_sensitive = store.abilities().has(Ability::CaseSensitive);
        let filter = self
            .filter_for(pair, &[(side, store)], path, is_dir, case_sensitive)
            .await?;
        Ok(filter.excludes(path.as_str(), is_dir) || self.told_out(pair, path)?.is_some())
    }

    /// The folder or file above or at `path` that somebody left out by
    /// itself (SPEC §6.15).
    fn told_out(&self, pair: PairId, path: &RelPath) -> Result<Option<String>> {
        let key = key_of(path, false);
        Ok(self
            .inner
            .db
            .exclusions_of_pair(pair)?
            .into_iter()
            .map(|out| out.path)
            .find(|out| {
                RelPath::new(out).is_ok_and(|out| {
                    key.strip_prefix(&key_of(&out, false))
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                })
            }))
    }

    /// Why `path` is or is not synced by one pair, and what was last done
    /// with it.
    ///
    /// # Errors
    ///
    /// When the database cannot be read, or the side that was asked about.
    pub async fn explain(&self, pair: PairId, side: Side, path: &RelPath) -> Result<PathReport> {
        let db = &self.inner.db;
        let (row, locations) = self.sides(pair)?;
        let sync = db.sync(row.sync_id)?;
        let mut stores = Vec::new();
        let mut unread = Vec::new();
        for (at, location) in [Side::Hub, Side::Target].into_iter().zip(&locations) {
            match tokio::time::timeout(PATIENCE, self.inner.stores.open(location)).await {
                Ok(Ok(store)) => stores.push((at, store)),
                _ => unread.push(at),
            }
        }
        let case_sensitive = stores.len() == 2
            && stores
                .iter()
                .all(|(_, store)| store.abilities().has(Ability::CaseSensitive));
        let mut entry = None;
        if let Some((_, store)) = stores.iter().find(|(at, _)| *at == side) {
            entry = store.try_stat(path).await?;
        }
        let known = self.remembered(pair, path)?;
        let is_folder = match (&entry, &known) {
            (Some(entry), _) => entry.kind == EntryKind::Folder,
            (None, Some(row)) => row.kind == ferry_db::EntryKind::Folder,
            (None, None) => false,
        };
        let told = self.told_out(pair, path)?.map(|at| Explained {
            at,
            because: Because::Told,
        });
        let explained = async |stores: &[(Side, Arc<dyn Store>)]| -> Result<Option<Explained>> {
            let filter = self.filter_for(pair, stores, path, is_folder, case_sensitive);
            Ok(filter.await?.explain(path.as_str(), is_folder))
        };
        let rule = match told {
            Some(told) => Some(told),
            None => match explained(&stores).await? {
                // A `.syncignore` is synced itself. Whoever asks about one
                // side means the copy there.
                Some(far) if far.is_in_a_file_of(side.other()) => {
                    stores.retain(|(at, _)| *at == side);
                    let near = explained(&stores).await?;
                    let same = near.filter(|near| near.says_the_same(&far));
                    Some(same.unwrap_or(far))
                }
                rule => rule,
            },
        };
        let too_much = |entry: &Entry| {
            if entry.kind == EntryKind::Folder {
                return None;
            }
            if let (Some(limit), Some(size)) = (sync.max_file_size, entry.size)
                && size > limit
            {
                return Some(LeftOut::TooLarge { limit });
            }
            if let (Some(since), Some(modified)) = (sync.oldest_modified, entry.modified)
                && modified.as_millis() < since
            {
                return Some(LeftOut::TooOld { since });
            }
            None
        };
        let out = rule
            .map(LeftOut::Rule)
            .or_else(|| entry.as_ref().and_then(too_much));
        let keys = keys(path);
        let mut last = None;
        let mut issue = None;
        for key in &keys {
            last = last.or(db.last_item_at(pair, key)?);
            issue = issue.or(db.issue_at(pair, key)?);
        }
        let in_conflict = db
            .open_conflict_paths(pair)?
            .iter()
            .any(|(at, _)| keys.contains(at) || at == path.as_str());
        Ok(PathReport {
            sync: sync.id,
            pair,
            side,
            out,
            there: entry.is_some(),
            is_folder,
            as_left: match (&entry, &known) {
                (Some(entry), Some(row)) => matches(entry, row, side),
                _ => false,
            },
            known,
            issue,
            in_conflict,
            last,
            unread,
        })
    }
}

/// Whether an entry is what a snapshot's row says of its side.
fn matches(entry: &Entry, row: &SnapshotEntry, side: Side) -> bool {
    match (entry.kind, row.kind) {
        // A folder's own time changes with what is in it, and that is
        // reported by itself.
        (EntryKind::Folder, ferry_db::EntryKind::Folder) => true,
        (EntryKind::File, ferry_db::EntryKind::File) => {
            let was = match side {
                Side::Hub => &row.hub,
                Side::Target => &row.target,
            };
            unchanged(entry, was, row.hash.as_ref())
        }
        _ => false,
    }
}
