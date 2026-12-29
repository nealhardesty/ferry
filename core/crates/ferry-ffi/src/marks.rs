//! The sync marks and the favourite flag on Browse's rows (SPEC §17.2).
//!
//! **How the app gets them:** it does nothing. Every row [`Core::browse`]
//! returns already carries `mark` and `is_favourite`; there is no second
//! call to make and nothing to join.
//!
//! Two things fill `mark`, in this order:
//!
//! 1. *The overlay* ([`Shared::overlay_for`], SPEC §6.16), for a folder
//!    that is a sync's **target**: it lists the hub's folder beside the
//!    target's, which is the only way to know what is not here, and marks
//!    conflicts, kept copies, and placeholders for what is excluded or not
//!    yet fetched. It talks to both stores, and is kept for thirty
//!    seconds.
//! 2. *The snapshot* (this file), for every row the overlay left bare, in
//!    a hub as much as in a target: the row is compared with what the last
//!    run recorded for it. That is a few indexed reads of the database and
//!    **no call to any store**, so it costs the same offline.
//!
//! What the snapshot can say about a row that is here:
//!
//! | The row | Mark |
//! |---|---|
//! | has an open conflict | `Conflict` |
//! | is left out by the sync's filter | `Skipped` |
//! | is in a folder a `.syncignore` on this side skips | `KeptNotSyncing` |
//! | is as the last run recorded it | `Synced` |
//! | changed since, or was never recorded | `WaitingToUpload` |
//! | the same, in the target of a mirror | `WaitingToDownload`: the hub's copy will replace it |
//! | is new in the target of a mirror | none: a mirror leaves it alone |
//!
//! A folder is `Synced` when the last run recorded it; what is inside is
//! marked when the folder is opened. A hub with several targets shows the
//! most urgent mark any of them gives. What the snapshot cannot say is
//! that the *other* side changed: that takes a listing, which is the
//! overlay's and the run's work.
//!
//! A folder inside a location that is a sync's side by way of a hidden
//! location (SPEC §6.21) is marked when it is browsed through its parent
//! too: the path is carried over.

use std::collections::{HashMap, HashSet};

use ferry_db::{LocationId, Side, SnapshotEntry, SyncMode};
use ferry_engine::filter::{Filter, is_internal_name, is_temp_name};
use ferry_store::{RelPath, Timestamp};

use crate::core::{Core, Shared};
use crate::error::FerryError;
use crate::ops::{BrowseItem, ItemKind, ItemMark};
use crate::runtime;

/// A folder being browsed, as a folder of a location that may be a
/// sync's side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SideAt {
    /// The location that is, or may be, a side.
    pub(crate) location: LocationId,
    /// The browsed folder's path inside it.
    pub(crate) dir: String,
}

/// What one pair's snapshot says about one row. Ordered: the later wins
/// when several pairs speak.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Said {
    /// A `.syncignore` in the hub keeps it out of this pair.
    LeftOut,
    Synced,
    Skipped,
    Download,
    Upload,
    Conflict,
}

impl From<Said> for ItemMark {
    fn from(said: Said) -> Self {
        match said {
            Said::LeftOut => Self::KeptNotSyncing,
            Said::Synced => Self::Synced,
            Said::Skipped => Self::Skipped,
            Said::Download => Self::WaitingToDownload,
            Said::Upload => Self::WaitingToUpload,
            Said::Conflict => Self::Conflict,
        }
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// The form two names are compared in when a side may ignore case.
fn folded(path: &str) -> String {
    RelPath::new(path).map_or_else(
        |_| path.to_lowercase(),
        |path| path.key(false).as_str().to_owned(),
    )
}

/// Whether a row is as the snapshot recorded its side (SPEC §6.1): the
/// size, then the version tag where both have one, else the modified
/// time to within the tolerance.
fn unchanged(item: &BrowseItem, record: &ferry_db::SideState) -> bool {
    if item.size != record.size {
        return false;
    }
    if let (Some(now), Some(then)) = (&item.version, &record.version) {
        return now == then;
    }
    if let (Some(now), Some(then)) = (item.modified_ms, record.modified) {
        return Timestamp::from_millis(now).same_as(Timestamp::from_millis(then));
    }
    true
}

/// One pair's view of a folder, read from the database.
struct PairView {
    side: Side,
    mode: SyncMode,
    exact: HashMap<String, SnapshotEntry>,
    by_fold: HashMap<String, String>,
    conflicts: HashSet<String>,
    excluded: Vec<(String, bool)>,
    /// Folders skipped by a `.syncignore`, by folded key, and whether the
    /// file is on the side being looked at.
    skipped: Vec<(String, bool)>,
    filter: Filter,
}

impl PairView {
    fn says(&self, dir: &str, item: &BrowseItem) -> Option<Said> {
        let path = join(dir, &item.name);
        let folder = item.kind == ItemKind::Folder;
        if self.conflicts.contains(&path) || self.conflicts.contains(&folded(&path)) {
            return Some(Said::Conflict);
        }
        // Left out of this target on purpose (SPEC §6.15): the overlay
        // says so in a target, and in the hub this target has no say.
        let key = folded(&path);
        let left_out = self.excluded.iter().any(|(excluded, is_folder)| {
            key == *excluded || (*is_folder && key.starts_with(&format!("{excluded}/")))
        });
        if left_out {
            return None;
        }
        // Skipped by a file (SPEC §6.15): said where the file is. When
        // another pair does sync it, that is what shows.
        let mut skips = self.skipped.iter().filter(|(skipped, _)| {
            skipped.is_empty() || key == *skipped || key.starts_with(&format!("{skipped}/"))
        });
        if let Some((_, first)) = skips.next() {
            let here = *first || skips.any(|(_, here)| *here);
            return here.then_some(Said::LeftOut);
        }
        if self.filter.excludes(&path, folder) {
            return Some(Said::Skipped);
        }
        let pending = match (self.side, self.mode) {
            (Side::Target, SyncMode::Mirror) => Said::Download,
            _ => Said::Upload,
        };
        let row = self
            .exact
            .get(&path)
            .or_else(|| self.by_fold.get(&key).and_then(|at| self.exact.get(at)));
        match row {
            Some(_) if folder => Some(Said::Synced),
            Some(row) => {
                let record = match self.side {
                    Side::Hub => &row.hub,
                    Side::Target => &row.target,
                };
                Some(if unchanged(item, record) {
                    Said::Synced
                } else {
                    pending
                })
            }
            // New here. A mirror does not take what is new in its target.
            None if pending == Said::Download => None,
            None => Some(Said::Upload),
        }
    }
}

impl Shared {
    /// The sync sides a browsed folder lies in: the location itself, and
    /// any folder of it that is a hidden location of its own and holds
    /// the browsed folder (SPEC §6.21).
    pub(crate) fn sides_at(&self, location_id: i64, path: &str) -> Vec<SideAt> {
        let mut sides = vec![SideAt {
            location: LocationId(location_id),
            dir: path.to_owned(),
        }];
        for child in self
            .db
            .sub_locations(LocationId(location_id))
            .unwrap_or_default()
        {
            let Some(root) = child.parent_path.as_deref() else {
                continue;
            };
            let dir = if root.is_empty() || path == root {
                Some(if root.is_empty() { path } else { "" })
            } else {
                path.strip_prefix(root)
                    .and_then(|rest| rest.strip_prefix('/'))
            };
            if let Some(dir) = dir {
                sides.push(SideAt {
                    location: child.id,
                    dir: dir.to_owned(),
                });
            }
        }
        sides
    }

    fn pair_views(&self, side: &SideAt) -> Vec<PairView> {
        let Ok(pairs) = self.db.pairs_at_location(side.location) else {
            return Vec::new();
        };
        let mut views = Vec::new();
        for pair in pairs.into_iter().filter(|pair| pair.enabled) {
            let Ok(sync) = self.db.sync(pair.sync_id) else {
                continue;
            };
            let role = if pair.target_location_id == side.location {
                Side::Target
            } else {
                Side::Hub
            };
            let mut rows = self
                .db
                .snapshot_children(pair.id, &side.dir)
                .unwrap_or_default();
            // Where a side ignores case the snapshot's paths are folded,
            // and the folder is browsed as it is spelled.
            let key = folded(&side.dir);
            if rows.is_empty() && key != side.dir {
                rows = self.db.snapshot_children(pair.id, &key).unwrap_or_default();
            }
            let mut exact = HashMap::with_capacity(rows.len());
            let mut by_fold = HashMap::with_capacity(rows.len());
            for row in rows {
                by_fold.insert(folded(&row.path), row.path.clone());
                exact.insert(row.path.clone(), row);
            }
            let conflicts = self
                .db
                .open_conflict_paths(pair.id)
                .unwrap_or_default()
                .into_iter()
                .map(|(path, _)| path)
                .collect();
            let excluded = self
                .db
                .exclusions_of_pair(pair.id)
                .unwrap_or_default()
                .into_iter()
                .map(|x| (folded(&x.path), x.kind == ferry_db::EntryKind::Folder))
                .collect();
            let with_git = self.db.carries_git(&sync).unwrap_or(false);
            views.push(PairView {
                side: role,
                mode: sync.spec.mode,
                exact,
                by_fold,
                conflicts,
                excluded,
                skipped: self
                    .db
                    .skipped_folders_of_pair(pair.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|skip| (folded(&skip.path), skip.side == role))
                    .collect(),
                // Without the hub's `.syncignore`, which is a file in a
                // store. A row it leaves out reads as waiting until then.
                filter: Filter::for_sync(&sync.spec.filter_text, None, with_git, true),
            });
        }
        views
    }

    /// Fills the mark of every row that has none, from the snapshots of
    /// the syncs the folder is in. Database reads only.
    pub(crate) fn mark_from_snapshots(
        &self,
        location_id: i64,
        path: &str,
        items: &mut [BrowseItem],
    ) {
        for side in self.sides_at(location_id, path) {
            let views = self.pair_views(&side);
            if views.is_empty() {
                continue;
            }
            for item in items.iter_mut() {
                if item.mark.is_some()
                    || item.source.is_some()
                    || !matches!(item.kind, ItemKind::File | ItemKind::Folder)
                    || is_internal_name(&item.name)
                    || is_temp_name(&item.name)
                {
                    continue;
                }
                let said = views
                    .iter()
                    .filter_map(|view| view.says(&side.dir, item))
                    .max();
                if let Some(said) = said {
                    item.mark = Some(said.into());
                }
            }
        }
    }

    /// Sets `is_favourite` on the rows that are favourites.
    pub(crate) fn mark_favourites(&self, items: &mut [BrowseItem]) {
        let Ok(favourites) = self.db.favourites() else {
            return;
        };
        if favourites.is_empty() {
            return;
        }
        let pinned: HashSet<(i64, &str)> = favourites
            .iter()
            .map(|favourite| (favourite.location_id.0, favourite.path.as_str()))
            .collect();
        for item in items {
            item.is_favourite = pinned.contains(&(item.location_id, item.path.as_str()));
        }
    }

    /// Everything a page of Browse rows is given after it is listed.
    pub(crate) fn decorate(&self, location_id: i64, path: &str, items: &mut [BrowseItem]) {
        self.mark_from_snapshots(location_id, path, items);
        self.mark_favourites(items);
        self.mark_ferry_own(location_id, path, items);
        self.mark_shares(location_id, path, items);
    }

    /// Sets `is_share` on the rows at the top of an SMB connection to all
    /// of a server's shares (SPEC §8.11): every folder there is a share.
    fn mark_shares(&self, location_id: i64, path: &str, items: &mut [BrowseItem]) {
        if !path.is_empty() || !self.is_all_shares_top(location_id) {
            return;
        }
        for item in items {
            item.is_share = item.kind == crate::ops::ItemKind::Folder;
        }
    }

    /// Whether a location is the top of an SMB connection to all of a
    /// server's shares: the place where the shares are, and where nothing
    /// else can be.
    pub(crate) fn is_all_shares_top(&self, location_id: i64) -> bool {
        let Ok(location) = self.db.location(ferry_db::LocationId(location_id)) else {
            return false;
        };
        if location.kind != ferry_db::LocationKind::Remote || !location.root_path.is_empty() {
            return false;
        }
        location
            .connection_id
            .and_then(|id| self.db.connection(id).ok())
            .is_some_and(|connection| crate::backends::is_all_shares(&connection))
    }
}

#[uniffi::export]
impl Core {
    /// Whether a file or folder is a favourite. One read of the database.
    /// Rows from [`Core::browse`] already say so in `is_favourite`; this
    /// is for a place that did not come from a listing: a search hit, a
    /// recent, the item a viewer has open.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn is_favourite(&self, location_id: i64, path: String) -> Result<bool, FerryError> {
        let shared = std::sync::Arc::clone(&self.shared);
        runtime::run(async move {
            Ok(shared
                .db
                .favourite_at(LocationId(location_id), path.trim_matches('/'))?
                .is_some())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
