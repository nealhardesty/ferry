//! Folders that changed, and the files in a synced folder that are
//! Ferry's own.
//!
//! # A folder changed
//!
//! Browse keeps listings: `ferry-ops` keeps them in the database, and for
//! the inside of a vault the core keeps them in memory (`files.rs`).
//! Whatever writes into a folder owes two things, in this order: the kept
//! listing of that folder is dropped, and [`Event::FolderChanged`] is
//! sent, so an open screen asks again and gets the truth.
//!
//! The queue does that itself (`ferry-ops`, through
//! [`Stores::folder_changed`](ferry_ops::Stores::folder_changed)). A sync
//! run does not go through the queue, so its folders arrive here, from the
//! engine's [`FoldersChanged`](ferry_engine::Event::FoldersChanged): a few
//! events a run, each folder once, never one per file.
//!
//! **One folder can be known by several places** (SPEC §6.21). A side of
//! a sync that is a folder inside a location is a hidden location of its
//! own, and Browse reaches that folder through the place it is in. So a
//! folder a run wrote into is announced as every place it is: the hidden
//! location and its path, and the parent location and the path there.
//!
//! # Ferry's own files (SPEC §17.5)
//!
//! The root of every side of a sync holds `.ferry-id`, the marker that
//! says the folder is the one the snapshot was taken from (SPEC §6.19),
//! and may hold `.ferry-trash`, where the sync's runs put what they
//! replace and remove (SPEC §6.8). They are ordinary hidden files to a
//! listing, and Browse shows hidden files by default. A row for one is
//! marked `is_ferry_internal`, and the file calls refuse to write over,
//! rename or delete one, with the code [`FERRY_OWN`]: only the sync's own
//! screens change them (Trash, Restore, removing the sync).
//!
//! Both rules hold only **while a sync uses the folder**. When the sync
//! is removed its marker and its trash are what they look like, files a
//! person may want to look into and delete, and they are listed and
//! deleted like any others.

use ferry_db::{LocationId, PairId, Side};
use ferry_engine::filter::{MARKER_FILE, TRASH_DIR};

use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;
use crate::ops::BrowseItem;

/// The code of a refusal to change one of Ferry's own files in a synced
/// folder through a file call (SPEC §17.5).
pub(crate) const FERRY_OWN: &str = "files.ferry-own";

/// The code of a refusal to rename or remove a location that Ferry made
/// for a sync's side (SPEC §6.21).
pub(crate) const LOCATION_HIDDEN: &str = "location.hidden";

fn join(parent: &str, child: &str) -> String {
    match (parent.is_empty(), child.is_empty()) {
        (true, _) => child.to_owned(),
        (_, true) => parent.to_owned(),
        _ => format!("{parent}/{child}"),
    }
}

/// `path` as a path under `root`, when it is at or under it.
fn under<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    if root.is_empty() {
        Some(path)
    } else if path == root {
        Some("")
    } else {
        path.strip_prefix(root)?.strip_prefix('/')
    }
}

/// The roots a path would have to be a side of for it to be one of
/// Ferry's own: the folder holding a `.ferry-id`, and the folder holding
/// any `.ferry-trash` the path is or lies under. From the names alone.
fn candidate_roots(path: &str) -> Vec<&str> {
    let mut roots = Vec::new();
    let mut at = 0;
    for segment in path.split('/') {
        let end = at + segment.len();
        let root = path[..at].trim_end_matches('/');
        if segment == TRASH_DIR || (segment == MARKER_FILE && end == path.len()) {
            roots.push(root);
        }
        at = end + 1;
    }
    roots
}

impl Shared {
    /// Every place a folder of a location is known by: itself, the
    /// location it is a folder of, and the sync folders of it that hold
    /// the folder (SPEC §6.21).
    fn places_of(&self, location_id: i64, folder: &str) -> Vec<(i64, String)> {
        let mut places = vec![(location_id, folder.to_owned())];
        if let Ok(location) = self.db.location(LocationId(location_id))
            && let (Some(parent), Some(root)) =
                (location.parent_location_id, location.parent_path.as_deref())
        {
            places.push((parent.0, join(root, folder)));
        }
        for child in self
            .db
            .sub_locations(LocationId(location_id))
            .unwrap_or_default()
        {
            if let Some(inside) = child
                .parent_path
                .as_deref()
                .and_then(|root| under(root, folder))
            {
                places.push((child.id.0, inside.to_owned()));
            }
        }
        places
    }

    /// Something other than the queue changed what is in a folder, or
    /// below it when `below` is set: its kept listings go, for every
    /// place it is known by, and each is told.
    pub(crate) fn folder_written(&self, location_id: i64, folder: &str, below: bool) {
        self.drop_and_tell(location_id, folder, below);
        // SPEC §5.3: a change for the syncs that carry the folder.
        self.note_change(location_id, None);
    }

    fn drop_and_tell(&self, location_id: i64, folder: &str, below: bool) {
        for (place, path) in self.places_of(location_id, folder) {
            // The database's listing, and through `CoreStores` the one
            // kept in memory for a vault.
            self.ops.forget_folder(LocationId(place), &path, below);
            self.bus.emit(Event::FolderChanged {
                location_id: place,
                path,
            });
        }
    }

    /// The location of one side of a pair.
    fn side_location(&self, pair: PairId, side: Side) -> Option<i64> {
        let pair = self.db.pair(pair).ok()?;
        Some(match side {
            Side::Hub => self.db.sync(pair.sync_id).ok()?.spec.hub_location_id.0,
            Side::Target => pair.target_location_id.0,
        })
    }

    /// A sync's run wrote into these folders of one side of a pair.
    pub(crate) fn sync_wrote(
        &self,
        pair: PairId,
        side: Side,
        folders: &[String],
        everything: bool,
    ) {
        let Some(location) = self.side_location(pair, side) else {
            return;
        };
        let sync = self.db.pair(pair).ok().map(|pair| pair.sync_id);
        if everything {
            // More folders than are worth naming. Nothing kept about the
            // side is trusted, and whoever shows any of it reads again.
            self.drop_and_tell(location, "", true);
            self.note_change(location, sync);
            self.bus.emit(Event::Missed {
                count: ferry_engine::FOLDERS_PER_EVENT as u64,
            });
            return;
        }
        for folder in folders {
            self.drop_and_tell(location, folder, false);
        }
        if !folders.is_empty() {
            // The sync's own writes are no change to it; they are one to
            // any other sync that shares the folder (SPEC §6.12).
            self.note_change(location, sync);
        }
    }

    /// The engine said more than was heard, so which folders its runs
    /// wrote into is not known: every listing kept of a location that a
    /// sync uses is dropped.
    pub(crate) fn forget_sync_listings(&self) {
        let Ok(locations) = self.db.locations() else {
            return;
        };
        for location in locations {
            let used = self
                .db
                .location_use(location.id)
                .is_ok_and(|uses| uses.syncs_as_hub + uses.sync_targets > 0);
            if used {
                for (place, path) in self.places_of(location.id.0, "") {
                    self.ops.forget_folder(LocationId(place), &path, true);
                }
            }
        }
    }

    /// Whether `root`, a folder of a location, is a side of a sync: the
    /// location itself when it is one, or a sync folder of it.
    fn is_side_root(&self, location_id: i64, root: &str) -> bool {
        let used = |id: LocationId| {
            self.db
                .location_use(id)
                .is_ok_and(|uses| uses.syncs_as_hub + uses.sync_targets > 0)
        };
        if root.is_empty() && used(LocationId(location_id)) {
            return true;
        }
        self.db
            .sub_locations(LocationId(location_id))
            .unwrap_or_default()
            .iter()
            .any(|child| child.parent_path.as_deref() == Some(root) && used(child.id))
    }

    /// Whether a path of a location is one of Ferry's own files in a
    /// folder a sync uses: the identity marker at a side's root, that
    /// side's trash, or anything in the trash (SPEC §17.5).
    pub(crate) fn is_ferry_own(&self, location_id: i64, path: &str) -> bool {
        let path = path.trim_matches('/');
        candidate_roots(path)
            .into_iter()
            .any(|root| self.is_side_root(location_id, root))
    }

    /// Refuses a file call that would change one of Ferry's own files.
    ///
    /// # Errors
    ///
    /// `Conflict`, code [`FERRY_OWN`].
    pub(crate) fn refuse_ferry_own(&self, location_id: i64, path: &str) -> Result<(), FerryError> {
        if self.is_ferry_own(location_id, path) {
            return Err(FerryError::new(ErrorKind::Conflict, FERRY_OWN)
                .with_retryable(false)
                .with_path(path)
                .with_message(
                    "this is one of Ferry's own files for a sync of this folder; it is changed \
                     from the sync's screens, and can be deleted once the sync is removed",
                ));
        }
        Ok(())
    }

    /// As [`refuse_ferry_own`](Self::refuse_ferry_own), for something
    /// about to be put into `folder` under `name`.
    pub(crate) fn refuse_ferry_own_in(
        &self,
        location_id: i64,
        folder: &str,
        name: &str,
    ) -> Result<(), FerryError> {
        self.refuse_ferry_own(location_id, &join(folder.trim_matches('/'), name))
    }

    /// Refuses a copy, move or import that would put something into a
    /// sync's trash, or over one of Ferry's own files: `names` are the
    /// paths of what is brought, of which the last part is the name each
    /// would have in `folder`.
    ///
    /// # Errors
    ///
    /// `Conflict`, code [`FERRY_OWN`].
    pub(crate) fn refuse_into_ferry_own(
        &self,
        location_id: i64,
        folder: &str,
        names: &[String],
    ) -> Result<(), FerryError> {
        self.refuse_ferry_own(location_id, folder)?;
        for name in names {
            let name = name
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(name);
            if name == MARKER_FILE || name == TRASH_DIR {
                self.refuse_ferry_own_in(location_id, folder, name)?;
            }
        }
        Ok(())
    }

    /// How many of a folder's hidden rows that were left out are Ferry's
    /// own (SPEC §17.5), by the rule [`mark_ferry_own`](Self::mark_ferry_own)
    /// marks the ones that are shown: all of them inside a sync's trash,
    /// the marker and the trash folder at a side's root, none elsewhere.
    /// `reserved`: how many of the hidden rows have one of those two names.
    pub(crate) fn hidden_ferry_own(
        &self,
        location_id: i64,
        folder: &str,
        hidden: u32,
        reserved: u32,
    ) -> u32 {
        if hidden == 0 {
            return 0;
        }
        let folder = folder.trim_matches('/');
        if !candidate_roots(folder).is_empty() && self.is_ferry_own(location_id, folder) {
            hidden
        } else if reserved > 0 && self.is_side_root(location_id, folder) {
            reserved
        } else {
            0
        }
    }

    /// Marks the rows of a page that are Ferry's own (SPEC §17.5).
    pub(crate) fn mark_ferry_own(&self, location_id: i64, folder: &str, items: &mut [BrowseItem]) {
        // Everything in a sync's trash is, so the folder answers for all
        // its rows at once; elsewhere only two names can be.
        let folder = folder.trim_matches('/');
        if !candidate_roots(folder).is_empty() && self.is_ferry_own(location_id, folder) {
            for item in items {
                item.is_ferry_internal = true;
            }
            return;
        }
        if !items
            .iter()
            .any(|item| item.name == MARKER_FILE || item.name == TRASH_DIR)
        {
            return;
        }
        if self.is_side_root(location_id, folder) {
            for item in items
                .iter_mut()
                .filter(|item| item.name == MARKER_FILE || item.name == TRASH_DIR)
            {
                item.is_ferry_internal = true;
            }
        }
    }

    /// Refuses to rename or remove a location Ferry made for a sync's
    /// side. Such a location is never shown as a place; the sync that
    /// uses it, and the sweep of unused ones, are what remove it.
    ///
    /// # Errors
    ///
    /// `Conflict`, code [`LOCATION_HIDDEN`].
    pub(crate) fn refuse_hidden_location(
        &self,
        location: &ferry_db::Location,
    ) -> Result<(), FerryError> {
        if location.hidden {
            return Err(FerryError::new(ErrorKind::Conflict, LOCATION_HIDDEN)
                .with_retryable(false)
                .with_message(
                    "this is a folder Ferry keeps for a sync, not a place of its own: it goes \
                     when the sync that uses it is changed or removed",
                ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod names {
    use super::*;

    #[test]
    fn roots_are_read_from_names_alone() {
        assert!(candidate_roots("").is_empty());
        assert!(candidate_roots("Photos/2026/a.jpg").is_empty());
        assert_eq!(candidate_roots(".ferry-id"), [""]);
        assert_eq!(candidate_roots("Photos/.ferry-id"), ["Photos"]);
        // A folder that only has the marker's name is not one.
        assert!(candidate_roots(".ferry-id/inside.txt").is_empty());
        assert_eq!(candidate_roots(".ferry-trash"), [""]);
        assert_eq!(
            candidate_roots("a/b/.ferry-trash/2026-12-23/x/y.txt"),
            ["a/b"]
        );
        // A marker that was itself moved to trash, and a trash in a trash.
        assert_eq!(
            candidate_roots(".ferry-trash/d/.ferry-trash/.ferry-id"),
            ["", ".ferry-trash/d", ".ferry-trash/d/.ferry-trash"]
        );
        assert!(candidate_roots("my.ferry-trash/x").is_empty());
    }

    #[test]
    fn a_path_under_a_root_is_told_from_one_beside_it() {
        assert_eq!(under("", "a/b"), Some("a/b"));
        assert_eq!(under("a", "a"), Some(""));
        assert_eq!(under("a", "a/b"), Some("b"));
        assert_eq!(under("a", "ab/c"), None);
        assert_eq!(under("a/b", "a"), None);
        assert_eq!(join("", "x"), "x");
        assert_eq!(join("a", ""), "a");
        assert_eq!(join("a", "x"), "a/x");
    }
}
