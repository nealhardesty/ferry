//! Folders a sync skips because of a `.syncignore` file in them
//! (SPEC §6.14, §6.15), through the boundary: putting the file in a
//! folder, taking it away, listing what is skipped, and making a sync with
//! folders switched off from the start.
//!
//! The file in the folder is what counts. Deleting it with any program, on
//! any device, syncs the folder again just as [`Core::unskip_folder`]
//! does. Single files are still left out in the database
//! ([`Core::exclude`]).

use std::sync::Arc;

use ferry_db::{LocationId, PairId, SyncId};
use serde::Serialize;

use crate::core::{Core, Shared};
use crate::error::FerryError;
use crate::runtime;
use crate::syncs::{SyncCreated, SyncDraft, SyncSide};

/// A folder a sync skips because of a file in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SkippedFolder {
    /// The sync.
    pub sync_id: i64,
    /// The pair it is skipped in. A file on the hub is about every pair
    /// of the sync, and there is a record for each.
    pub pair_id: i64,
    /// The side whose file says so.
    pub side: SyncSide,
    /// That side's location.
    pub location_id: i64,
    /// The folder, as that side spells it. Empty: the side's top.
    pub path: String,
    /// The folder is gone from that side, and its file with it, and the
    /// other side still has it. It stays skipped, so that nothing is
    /// deleted there.
    pub is_gone: bool,
    /// When it was first known to be skipped.
    pub since_ms: i64,
}

/// What syncing a folder again came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct UnskipOutcome {
    /// `.syncignore` files deleted, or edited where they hold patterns of
    /// the user's own.
    pub files: u64,
    /// Exclusions in the database taken back.
    pub exclusions: u64,
    /// The folder is still not synced, because this folder above it is
    /// skipped.
    pub still_inside: Option<String>,
}

/// What removing the copies of a skipped folder did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct CopiesRemoved {
    /// Copies removed from targets. They are not in trash: the hub has
    /// them.
    pub removed: u64,
    /// Bytes that freed.
    pub freed: u64,
    /// Copies that stay, because they were not shown to be the hub's.
    pub kept: Vec<String>,
}

/// A sync made with folders skipped from the start.
#[derive(Debug, Clone, PartialEq, Serialize, uniffi::Record)]
pub struct SyncCreatedSkipping {
    /// The sync, as [`Core::add_sync`] gives it.
    pub created: SyncCreated,
    /// Folders that now have a `.syncignore`, or had one already.
    pub by_file: Vec<String>,
    /// Folders left out in the database, because the first folder cannot
    /// be written to.
    pub by_exclusion: Vec<String>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

impl Shared {
    /// A folder is skipped, or synced again: what it lists has changed by
    /// a file, and its own row, in the folder above, has another mark.
    fn skip_changed(&self, location: i64, path: &str) {
        self.folder_written(location, path, false);
        self.drop_and_tell(location, parent(path), false);
    }
}

#[uniffi::export]
impl Core {
    /// The folders a sync skips because of a `.syncignore` in them, as the
    /// last run found them and as was asked since. A file put there by
    /// another program shows after the next run. No store is asked.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn skipped_folders(&self, sync_id: i64) -> Result<Vec<SkippedFolder>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let id = SyncId(sync_id);
            let sync = shared.db.sync(id)?;
            let pairs = shared.db.pairs(id)?;
            Ok(shared
                .engine()?
                .skipped_folders(id)?
                .into_iter()
                .filter_map(|row| {
                    let pair = pairs.iter().find(|pair| pair.id == row.pair)?;
                    let location = match row.side {
                        ferry_db::Side::Hub => sync.spec.hub_location_id,
                        ferry_db::Side::Target => pair.target_location_id,
                    };
                    Some(SkippedFolder {
                        sync_id,
                        pair_id: row.pair.0,
                        side: row.side.into(),
                        location_id: location.0,
                        path: row.path,
                        is_gone: row.gone,
                        since_ms: row.since,
                    })
                })
                .collect())
        })
        .await
    }

    /// Skips a folder (SPEC §6.15): puts a `.syncignore` in it, on the hub
    /// when `pair_id` is `None`, which skips it in every pair, and
    /// otherwise on that pair's target, which skips it in that pair. The
    /// copies stay. It does not wait for a run that is at work.
    ///
    /// The file is in the folder, so it speaks for every sync that carries
    /// the folder, not only this one.
    ///
    /// # Errors
    ///
    /// Code `sync.skip.read-only` when that side cannot be written:
    /// [`Core::exclude`] is what is left. `sync.skip.top` for the top
    /// folder, `sync.skip.not-a-folder`, `sync.skip.unreadable` when the
    /// folder has a `.syncignore` that cannot be read; `NotFound`; a
    /// store's own.
    pub async fn skip_folder(
        &self,
        sync_id: i64,
        pair_id: Option<i64>,
        path: String,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .engine()?
                .skip_folder(SyncId(sync_id), pair_id.map(PairId), &path)
                .await?;
            let location = match pair_id {
                Some(pair) => shared.db.pair(PairId(pair))?.target_location_id,
                None => shared.db.sync(SyncId(sync_id))?.spec.hub_location_id,
            };
            shared.skip_changed(location.0, &path);
            shared.syncs_changed();
            Ok(())
        })
        .await
    }

    /// Syncs a folder again: deletes the `.syncignore` that skips it, on
    /// the hub and on the targets asked about, and takes back an exclusion
    /// of it. A file with patterns of the user's own keeps them. The next
    /// run matches the folder's files as a first run does and deletes
    /// nothing.
    ///
    /// # Errors
    ///
    /// `sync.skip.read-only`, `sync.skip.unreadable`; `NotFound`; a
    /// store's own when the side with the file cannot be reached.
    pub async fn unskip_folder(
        &self,
        sync_id: i64,
        pair_id: Option<i64>,
        path: String,
    ) -> Result<UnskipOutcome, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let done = shared
                .engine()?
                .unskip_folder(SyncId(sync_id), pair_id.map(PairId), &path)
                .await?;
            if done.files + done.exclusions > 0 {
                let sync = shared.db.sync(SyncId(sync_id))?;
                shared.skip_changed(sync.spec.hub_location_id.0, &path);
                for pair in shared.db.pairs(SyncId(sync_id))? {
                    if pair_id.is_none_or(|id| id == pair.id.0) {
                        shared.skip_changed(pair.target_location_id.0, &path);
                    }
                }
            }
            shared.syncs_changed();
            Ok(UnskipOutcome {
                files: done.files,
                exclusions: done.exclusions,
                still_inside: done.inside,
            })
        })
        .await
    }

    /// Removes the targets' copies of a folder that is not synced, to free
    /// space (SPEC §6.15): **without trash**, and only copies shown to be
    /// the hub's. The rest are kept and reported. Nothing happens on the
    /// hub, and the folder stays skipped.
    ///
    /// # Errors
    ///
    /// `sync.skip.not-skipped` when the folder is synced after all;
    /// `Locked`, code `sync.locked.skipping_unreadable`, as for
    /// [`Core::exclude`]; `NotFound`; a store's own.
    pub async fn remove_skipped_copies(
        &self,
        sync_id: i64,
        pair_id: Option<i64>,
        path: String,
    ) -> Result<CopiesRemoved, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let done = shared
                .engine()?
                .remove_skipped_copies(SyncId(sync_id), pair_id.map(PairId), &path)
                .await?;
            for pair in shared.db.pairs(SyncId(sync_id))? {
                if pair_id.is_none_or(|id| id == pair.id.0) {
                    let target = pair.target_location_id.0;
                    shared.folder_written(target, &path, true);
                    shared.folder_written(target, parent(&path), false);
                }
            }
            shared.syncs_changed();
            Ok(CopiesRemoved {
                removed: done.removed,
                freed: done.freed,
                kept: done.kept,
            })
        })
        .await
    }

    /// Which of these folders have a `.syncignore` that skips them
    /// already, or are in one that has, for a screen that offers to skip
    /// more. A folder that cannot be asked about is not named.
    ///
    /// # Errors
    ///
    /// `NotFound`; a store's own when the location cannot be opened.
    pub async fn already_skipped(
        &self,
        location_id: i64,
        folders: Vec<String>,
    ) -> Result<Vec<String>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            Ok(shared
                .engine()?
                .skipped_among(LocationId(location_id), &folders)
                .await?)
        })
        .await
    }

    /// Makes a sync as [`Core::add_sync`] does, with folders of its hub
    /// skipped from the start: each gets its `.syncignore` before the sync
    /// exists, so no run can come first. Where the hub cannot be written
    /// to, they are left out in the database instead.
    ///
    /// # Errors
    ///
    /// As [`Core::add_sync`] and [`Core::skip_folder`]. No sync is made
    /// then, and the files this call wrote are taken away again.
    pub async fn add_sync_skipping(
        &self,
        draft: SyncDraft,
        skip: Vec<String>,
    ) -> Result<SyncCreatedSkipping, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let hub = draft.hub_location_id;
            let (spec, targets) = shared.checked_draft(draft)?;
            let done = shared
                .engine()?
                .create_sync_skipping(&spec, &targets, &skip)
                .await?;
            for path in &done.by_file {
                shared.skip_changed(hub, path);
            }
            shared.syncs_changed();
            Ok(SyncCreatedSkipping {
                created: shared.sync_created(done.created)?,
                by_file: done.by_file,
                by_exclusion: done.by_exclusion,
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests;
