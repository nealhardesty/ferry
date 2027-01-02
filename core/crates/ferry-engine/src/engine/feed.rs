//! Scanning a side from its change feed (SPEC §6.23).
//!
//! A store with a change feed can say what changed since a cursor. Applied
//! to the listing as it was at that cursor, that gives the listing as it
//! is now without walking every folder. The engine trusts this only as
//! far as it can check it:
//!
//! * Only changes to **files** are applied. Anything about a folder, and
//!   anything the feed describes in a way this code does not expect,
//!   means "list in full": a folder that moves takes everything inside it
//!   along, and the feed says nothing of that.
//! * A listing made this way **never justifies removing anything**. When
//!   the plan made from it would trash a file or remove a folder, the
//!   caller lists both sides in full and plans again
//!   ([`Engine::prepare`]).
//! * It is thrown away at the first sign of disagreement with the store
//!   (an item that found its file changed, a failed item), after a week,
//!   and after fifty uses, so an error cannot outlive those.

use std::collections::hash_map::Entry as MapEntry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ferry_db::{Location, LocationKind, ScanRow};
use ferry_store::{
    Ability, CancelToken, Change, ChangeCursor, ContentHash, Entry, EntryKind, HashAlgorithm,
    RelPath, Store, StoreExt, StoreId, Timestamp, Version,
};
use serde::{Deserialize, Serialize};

use super::Engine;
use crate::filter::is_internal_path;
use crate::names::split_parent;
use crate::plan::key_of;

/// How a listing was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Made {
    /// Every folder was listed.
    Full,
    /// The kept listing, with the feed's changes applied.
    Feed,
}

/// An entry as it is kept between runs.
#[derive(Serialize, Deserialize)]
struct Kept {
    k: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    m: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    v: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    h: Option<(u8, Vec<u8>)>,
    /// Bit 0 hidden, bit 1 read-only, bit 2 damaged.
    #[serde(default, skip_serializing_if = "is_zero")]
    f: u8,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's signature")]
const fn is_zero(n: &u8) -> bool {
    *n == 0
}

fn row_of(entry: &Entry) -> Option<ScanRow> {
    let k = match entry.kind {
        EntryKind::File => 0,
        EntryKind::Folder => 1,
        EntryKind::Link => 2,
        EntryKind::Other => 3,
        // A kind this build does not know cannot be kept faithfully.
        _ => return None,
    };
    let h = match &entry.hash {
        None => None,
        Some(hash) => Some((
            match hash.algorithm {
                HashAlgorithm::Md5 => 0,
                HashAlgorithm::Sha1 => 1,
                HashAlgorithm::Sha256 => 2,
                HashAlgorithm::Crc32c => 3,
                _ => return None,
            },
            hash.digest.to_vec(),
        )),
    };
    let kept = Kept {
        k,
        s: entry.size,
        m: entry.modified.map(Timestamp::as_millis),
        v: entry.version.as_ref().map(|v| v.as_str().to_owned()),
        h,
        f: u8::from(entry.hidden) | u8::from(entry.read_only) << 1 | u8::from(entry.damaged) << 2,
    };
    Some(ScanRow {
        path: entry.path.as_str().to_owned(),
        store_id: entry.store_id.as_ref().map(|id| id.as_str().to_owned()),
        entry: serde_json::to_string(&kept).ok()?,
    })
}

fn entry_of(row: &ScanRow) -> Option<Entry> {
    let kept: Kept = serde_json::from_str(&row.entry).ok()?;
    let kind = match kept.k {
        0 => EntryKind::File,
        1 => EntryKind::Folder,
        2 => EntryKind::Link,
        3 => EntryKind::Other,
        _ => return None,
    };
    let mut entry = Entry::new(RelPath::new(&row.path).ok()?, kind);
    entry.size = kept.s;
    entry.modified = kept.m.map(Timestamp::from_millis);
    entry.version = kept.v.map(Version::new);
    entry.store_id = row.store_id.as_ref().map(StoreId::new);
    entry.hash = match kept.h {
        None => None,
        Some((algorithm, digest)) => Some(ContentHash::new(
            match algorithm {
                0 => HashAlgorithm::Md5,
                1 => HashAlgorithm::Sha1,
                2 => HashAlgorithm::Sha256,
                3 => HashAlgorithm::Crc32c,
                _ => return None,
            },
            digest,
        )),
    };
    entry.hidden = kept.f & 1 != 0;
    entry.read_only = kept.f & 2 != 0;
    entry.damaged = kept.f & 4 != 0;
    Some(entry)
}

/// A kept listing with the feed's changes being applied to it.
struct Listing {
    by_path: HashMap<String, Entry>,
    /// Where each stable ID is.
    by_id: HashMap<String, String>,
    removed: Vec<String>,
    put: Vec<String>,
    /// Paths a change named that the listing did not have. Each is looked
    /// at once every change is applied ([`Listing::check`]).
    strangers: Vec<RelPath>,
}

/// Why a feed could not be used. For the log and the tests; the answer
/// is the same for each: list in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// No listing is kept, or the kept one cannot be read.
    NothingKept,
    /// The kept listing is old, or has been used often enough.
    Due,
    /// The store no longer answers for the cursor.
    Reset,
    /// A change is about a folder, or about something that is not a file.
    NotAFile,
    /// A change does not fit the kept listing.
    DoesNotFit,
    /// More changes than it is worth applying.
    TooMany,
}

impl Listing {
    fn load(rows: &[ScanRow]) -> Option<Self> {
        let mut by_path = HashMap::with_capacity(rows.len());
        let mut by_id = HashMap::new();
        for row in rows {
            let entry = entry_of(row)?;
            if let Some(id) = &row.store_id {
                by_id.insert(id.clone(), row.path.clone());
            }
            by_path.insert(row.path.clone(), entry);
        }
        Some(Self {
            by_path,
            by_id,
            removed: Vec::new(),
            put: Vec::new(),
            strangers: Vec::new(),
        })
    }

    fn drop_path(&mut self, path: &str) {
        if let Some(old) = self.by_path.remove(path) {
            if let Some(id) = &old.store_id
                && self.by_id.get(id.as_str()).is_some_and(|at| at == path)
            {
                self.by_id.remove(id.as_str());
            }
            self.removed.push(path.to_owned());
        }
    }

    /// Removes a path and everything the listing has below it.
    fn drop_tree(&mut self, path: &str) {
        let below = format!("{path}/");
        let inside: Vec<String> = self
            .by_path
            .keys()
            .filter(|known| known.starts_with(&below))
            .cloned()
            .collect();
        for known in inside {
            self.put.retain(|p| *p != known);
            self.drop_path(&known);
        }
        self.put.retain(|p| p != path);
        self.drop_path(path);
    }

    /// A change to one of Ferry's own names: the sync trash, a temporary
    /// file (SPEC §6.7). No plan is ever made from these, so they are
    /// followed as told, folders included; being wrong about them cannot
    /// reach a user's file. Without this, the first file a run moves to
    /// the trash on a day (which makes that day's folder) would cost a
    /// full listing.
    fn apply_own(&mut self, change: Change) {
        match change {
            Change::Upserted(entry) => {
                let path = entry.path.as_str().to_owned();
                if let Some(id) = &entry.store_id
                    && let Some(at) = self.by_id.get(id.as_str()).cloned()
                    && at != path
                {
                    self.drop_tree(&at);
                }
                if self
                    .by_path
                    .get(&path)
                    .is_some_and(|old| old.kind != entry.kind)
                {
                    self.drop_tree(&path);
                } else {
                    self.drop_path(&path);
                }
                self.removed.retain(|gone| *gone != path);
                if let Some(id) = &entry.store_id {
                    self.by_id.insert(id.as_str().to_owned(), path.clone());
                }
                self.by_path.insert(path.clone(), entry);
                self.put.retain(|known| *known != path);
                self.put.push(path);
            }
            Change::Removed { path, .. } => self.drop_tree(path.as_str()),
            _ => {}
        }
    }

    /// Applies one change, or says why the feed cannot be used.
    fn apply(&mut self, change: Change) -> Result<(), Refusal> {
        if change
            .path()
            .is_some_and(|path| is_internal_path(path.as_str()))
        {
            // Unless it is a user's item that was moved in among them:
            // that is a removal from where it was.
            let from_outside = match &change {
                Change::Upserted(entry) => entry
                    .store_id
                    .as_ref()
                    .and_then(|id| self.by_id.get(id.as_str()))
                    .filter(|at| !is_internal_path(at))
                    .cloned(),
                _ => None,
            };
            if let Some(at) = from_outside {
                if self
                    .by_path
                    .get(&at)
                    .is_some_and(|old| old.kind != EntryKind::File)
                {
                    return Err(Refusal::NotAFile);
                }
                self.put.retain(|known| *known != at);
                self.drop_path(&at);
            }
            self.apply_own(change);
            return Ok(());
        }
        match change {
            Change::Upserted(entry) => {
                let path = entry.path.as_str().to_owned();
                if entry.kind != EntryKind::File {
                    // A folder the listing has at this very path under
                    // this very identity has not moved: something about
                    // it changed, and nothing about what is inside it.
                    // Anything else about a folder is not followed here.
                    let same = entry.kind == EntryKind::Folder
                        && entry.store_id.is_some()
                        && self.by_path.get(&path).is_some_and(|old| {
                            old.kind == EntryKind::Folder && old.store_id == entry.store_id
                        });
                    if !same {
                        return Err(Refusal::NotAFile);
                    }
                    self.by_path.insert(path.clone(), entry);
                    self.put.retain(|known| *known != path);
                    self.put.push(path);
                    return Ok(());
                }
                if self
                    .by_path
                    .get(&path)
                    .is_some_and(|old| old.kind != EntryKind::File)
                {
                    return Err(Refusal::NotAFile);
                }
                // Its folder must be one the listing knows: a file in a
                // folder nobody mentioned means a folder arrived whole.
                if let Some(parent) = entry.path.parent().filter(|p| !p.is_root())
                    && self
                        .by_path
                        .get(parent.as_str())
                        .is_none_or(|folder| folder.kind != EntryKind::Folder)
                {
                    return Err(Refusal::DoesNotFit);
                }
                // An identity the listing has elsewhere: the file moved.
                // A store that did not see where it was says only where
                // it is, and an item is in one place.
                if let Some(id) = &entry.store_id
                    && let Some(at) = self.by_id.get(id.as_str()).cloned()
                    && at != path
                {
                    if self
                        .by_path
                        .get(&at)
                        .is_some_and(|old| old.kind != EntryKind::File)
                    {
                        return Err(Refusal::NotAFile);
                    }
                    self.put.retain(|known| *known != at);
                    self.drop_path(&at);
                }
                if !self.by_path.contains_key(&path) {
                    self.strangers.push(entry.path.clone());
                }
                self.drop_path(&path);
                self.removed.retain(|gone| *gone != path);
                if let Some(id) = &entry.store_id {
                    self.by_id.insert(id.as_str().to_owned(), path.clone());
                }
                self.by_path.insert(path.clone(), entry);
                self.put.retain(|known| *known != path);
                self.put.push(path);
                Ok(())
            }
            Change::Removed { path, store_id } => {
                let Some(old) = self.by_path.get(path.as_str()) else {
                    if store_id
                        .as_ref()
                        .is_some_and(|id| self.by_id.contains_key(id.as_str()))
                    {
                        // An item the listing has under another name.
                        return Err(Refusal::DoesNotFit);
                    }
                    // Created and removed since the listing: never seen.
                    // Or the listing has it, spelled another way.
                    self.strangers.push(path);
                    return Ok(());
                };
                if old.kind != EntryKind::File {
                    return Err(Refusal::NotAFile);
                }
                if let (Some(was), Some(now)) = (&old.store_id, &store_id)
                    && was != now
                {
                    // Something else was removed from a path that now
                    // means another item.
                    return Err(Refusal::DoesNotFit);
                }
                let path = path.as_str().to_owned();
                self.put.retain(|known| *known != path);
                self.drop_path(&path);
                Ok(())
            }
            Change::Gone { store_id } => {
                let Some(path) = self.by_id.get(store_id.as_str()).cloned() else {
                    // Never in this listing.
                    return Ok(());
                };
                if is_internal_path(&path) {
                    self.drop_tree(&path);
                    return Ok(());
                }
                if self
                    .by_path
                    .get(&path)
                    .is_some_and(|old| old.kind != EntryKind::File)
                {
                    return Err(Refusal::NotAFile);
                }
                self.put.retain(|known| *known != path);
                self.drop_path(&path);
                Ok(())
            }
            // A kind of change this build does not know.
            _ => Err(Refusal::DoesNotFit),
        }
    }

    /// Whether the listing can be believed now that every change is in it.
    ///
    /// * A store that does not tell `Docs` from `docs` may name an item
    ///   by either. What a change called by a name the listing does not
    ///   have, and the listing has under another spelling, is the same
    ///   item: the change went past it.
    /// * Where the listing holds something below a path that was removed,
    ///   a folder went that it did not list.
    fn check(&self, case_sensitive: bool) -> Result<(), Refusal> {
        if self.strangers.is_empty() {
            return Ok(());
        }
        let mut known: HashMap<String, &str> = HashMap::new();
        for entry in self.by_path.values() {
            let mut at = Some(entry.path.clone());
            while let Some(path) = at.filter(|path| !path.is_root()) {
                let key = key_of(&path, case_sensitive);
                let listed = self
                    .by_path
                    .get_key_value(path.as_str())
                    .map_or("", |(listed, _)| listed.as_str());
                match known.entry(key) {
                    MapEntry::Vacant(free) => {
                        free.insert(listed);
                    }
                    // Two spellings of one name: neither is the other's.
                    MapEntry::Occupied(mut taken) if *taken.get() != listed => {
                        taken.insert("");
                    }
                    MapEntry::Occupied(_) => break,
                }
                at = path.parent();
            }
        }
        for path in &self.strangers {
            if known
                .get(key_of(path, case_sensitive).as_str())
                .is_some_and(|listed| *listed != path.as_str())
            {
                return Err(Refusal::DoesNotFit);
            }
        }
        Ok(())
    }

    /// The same for a store that holds no empty folders: one that lost the
    /// last thing in it is gone, and no change says so.
    fn check_emptied(&self) -> Result<(), Refusal> {
        let left: HashSet<&str> = self
            .removed
            .iter()
            .filter(|path| !is_internal_path(path))
            .map(|path| split_parent(path).0)
            .filter(|folder| !folder.is_empty() && self.by_path.contains_key(*folder))
            .collect();
        if left.is_empty() {
            return Ok(());
        }
        let filled: HashSet<&str> = self
            .by_path
            .keys()
            .map(|path| split_parent(path).0)
            .collect();
        if left.is_subset(&filled) {
            Ok(())
        } else {
            Err(Refusal::DoesNotFit)
        }
    }

    fn rows(&self, paths: &[String]) -> Option<Vec<ScanRow>> {
        paths
            .iter()
            .map(|path| self.by_path.get(path).and_then(row_of))
            .collect()
    }

    fn into_entries(self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self.by_path.into_values().collect();
        // A folder sorts before what is inside it.
        entries.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
        entries
    }
}

impl Engine {
    /// Whether a side is scanned by its feed at all: the store has one,
    /// and the location is one whose names may be kept (never the inside
    /// of a vault, SPEC §10.5).
    pub(crate) fn feeds(&self, store: &Arc<dyn Store>, location: &Location) -> bool {
        self.inner.config.change_feed
            && location.kind == LocationKind::Remote
            && store.abilities().has(Ability::ChangeFeed)
    }

    /// Lists a location in full and keeps the listing, current to a
    /// cursor taken **before** the listing began: what changes while the
    /// folders are being walked is then reported again by the feed, which
    /// is harmless, and never missed.
    pub(crate) async fn scan_full(
        &self,
        store: &Arc<dyn Store>,
        location: &Location,
        cancel: &CancelToken,
    ) -> ferry_store::Result<Vec<Entry>> {
        let db = &self.inner.db;
        // Nothing kept while the listing is made: a listing that fails
        // half-way leaves no cursor behind.
        let _ = db.clear_scan(location.id);
        let start = cancel.run(store.changes(None)).await?;
        let entries = cancel.run(store.walk_all(&RelPath::root())).await?;
        let rows: Option<Vec<ScanRow>> = entries.iter().map(row_of).collect();
        if let Some(rows) = rows {
            // Failing to keep it costs the next run a full listing.
            let _ = db.replace_scan(
                location.id,
                &rows,
                start.cursor.as_str(),
                self.inner.clock.now(),
            );
        }
        Ok(entries)
    }

    /// The location's listing from the kept one and the feed, or why not.
    pub(crate) async fn scan_feed(
        &self,
        store: &Arc<dyn Store>,
        location: &Location,
        cancel: &CancelToken,
    ) -> ferry_store::Result<Result<Vec<Entry>, Refusal>> {
        let db = &self.inner.db;
        let config = &self.inner.config;
        let Ok(Some(state)) = db.scan_state(location.id) else {
            return Ok(Err(Refusal::NothingKept));
        };
        let now = self.inner.clock.now();
        if now.saturating_sub(state.full_at) >= config.feed_full_every_ms
            || now < state.full_at
            || state.feed_scans >= config.feed_full_every_scans
        {
            return Ok(Err(Refusal::Due));
        }
        let Some(mut listing) = db
            .load_scan(location.id)
            .ok()
            .as_deref()
            .and_then(Listing::load)
        else {
            return Ok(Err(Refusal::NothingKept));
        };
        // Past this many changes, listing in full is the cheaper way.
        let most = 1000 + listing.by_path.len() / 4;
        let mut cursor = ChangeCursor::new(&state.cursor);
        let mut seen = 0usize;
        loop {
            let page = cancel.run(store.changes(Some(&cursor))).await?;
            if page.reset {
                return Ok(Err(Refusal::Reset));
            }
            seen += page.changes.len();
            if seen > most {
                return Ok(Err(Refusal::TooMany));
            }
            for change in page.changes {
                if let Err(refusal) = listing.apply(change) {
                    return Ok(Err(refusal));
                }
            }
            let stuck = !page.more || page.cursor == cursor;
            cursor = page.cursor;
            if stuck {
                break;
            }
        }
        let can = store.abilities();
        let mut fits = listing.check(can.has(Ability::CaseSensitive));
        if fits.is_ok() && !can.has(Ability::EmptyFolders) {
            fits = listing.check_emptied();
        }
        if let Err(refusal) = fits {
            return Ok(Err(refusal));
        }
        let Some(put) = listing.rows(&listing.put) else {
            return Ok(Err(Refusal::DoesNotFit));
        };
        if db
            .apply_scan_changes(location.id, &listing.removed, &put, cursor.as_str())
            .is_err()
        {
            return Ok(Err(Refusal::NothingKept));
        }
        Ok(Ok(listing.into_entries()))
    }

    /// Forgets what is kept for a location, so that it is listed in full
    /// next time: something disagreed with it.
    pub(crate) fn distrust(&self, location: &Location) {
        let _ = self.inner.db.clear_scan(location.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, id: &str, size: u64) -> Entry {
        let mut entry = Entry::new(RelPath::new(path).unwrap(), EntryKind::File);
        entry.size = Some(size);
        entry.modified = Some(Timestamp::from_millis(1_700_000_000_123));
        entry.version = Some(Version::new(format!("v{size}")));
        entry.store_id = Some(StoreId::new(id));
        entry
    }

    fn folder(path: &str, id: &str) -> Entry {
        let mut entry = Entry::new(RelPath::new(path).unwrap(), EntryKind::Folder);
        entry.store_id = Some(StoreId::new(id));
        entry
    }

    fn listing(entries: &[Entry]) -> Listing {
        let rows: Vec<ScanRow> = entries.iter().map(|e| row_of(e).unwrap()).collect();
        Listing::load(&rows).unwrap()
    }

    fn removed(path: &str, id: Option<&str>) -> Change {
        Change::Removed {
            path: RelPath::new(path).unwrap(),
            store_id: id.map(StoreId::new),
        }
    }

    #[test]
    fn an_entry_is_kept_whole() {
        let mut entry = file("a/b.txt", "id-1", 42);
        entry.hash = Some(ContentHash::new(HashAlgorithm::Md5, [1u8, 2, 3]));
        entry.hidden = true;
        entry.damaged = true;
        for entry in [
            entry,
            folder("a", "id-2"),
            Entry::new(RelPath::new("l").unwrap(), EntryKind::Link),
        ] {
            let row = row_of(&entry).unwrap();
            assert_eq!(entry_of(&row).unwrap(), entry);
        }
        let broken = ScanRow {
            path: "a".into(),
            store_id: None,
            entry: "{\"k\":9}".into(),
        };
        assert!(entry_of(&broken).is_none());
        assert!(Listing::load(&[broken]).is_none());
    }

    #[test]
    fn spec_6_23_file_changes_are_applied_in_order() {
        let mut kept = listing(&[folder("d", "f1"), file("d/a", "1", 1), file("b", "2", 2)]);
        kept.apply(Change::Upserted(file("d/a", "1", 10))).unwrap();
        kept.apply(Change::Upserted(file("d/new", "3", 3))).unwrap();
        kept.apply(removed("b", Some("2"))).unwrap();
        // Never seen, so nothing to do.
        kept.apply(removed("ghost", Some("9"))).unwrap();
        // Removed and written again: it is there.
        kept.apply(removed("d/new", Some("3"))).unwrap();
        kept.apply(Change::Upserted(file("d/new", "4", 4))).unwrap();
        // A rename the feed reports as a removal and then an arrival.
        kept.apply(removed("d/a", Some("1"))).unwrap();
        kept.apply(Change::Upserted(file("moved", "1", 10)))
            .unwrap();
        assert_eq!(kept.removed, ["b", "d/a"]);
        assert_eq!(kept.put, ["d/new", "moved"]);
        let paths: Vec<String> = kept
            .into_entries()
            .iter()
            .map(|e| format!("{}={}", e.path.as_str(), e.size.unwrap_or(0)))
            .collect();
        assert_eq!(paths, ["d=0", "d/new=4", "moved=10"]);
    }

    #[test]
    fn spec_6_23_anything_about_a_folder_means_list_in_full() {
        let base = [folder("d", "f1"), file("d/a", "1", 1), file("b", "2", 2)];
        let refused = |change: Change| listing(&base).apply(change).unwrap_err();
        assert_eq!(
            refused(Change::Upserted(folder("new", "f2"))),
            Refusal::NotAFile
        );
        assert_eq!(refused(removed("d", Some("f1"))), Refusal::NotAFile);
        // A file where a folder was, and a file in a folder nobody
        // mentioned.
        assert_eq!(
            refused(Change::Upserted(file("d", "5", 1))),
            Refusal::NotAFile
        );
        assert_eq!(
            refused(Change::Upserted(file("x/y", "6", 1))),
            Refusal::DoesNotFit
        );
        assert_eq!(
            refused(Change::Upserted(file("b/under-a-file", "6", 1))),
            Refusal::DoesNotFit
        );
        // A folder somewhere else, or gone by its identity alone.
        assert_eq!(
            refused(Change::Upserted(folder("e", "f1"))),
            Refusal::NotAFile
        );
        assert_eq!(
            refused(Change::Gone {
                store_id: StoreId::new("f1")
            }),
            Refusal::NotAFile
        );
        // Another item was removed from a path that means this one now.
        assert_eq!(refused(removed("b", Some("77"))), Refusal::DoesNotFit);
        // No ID in the removal: the path is what there is to go by.
        listing(&base).apply(removed("b", None)).unwrap();
        // The same folder at the same path: something about it changed.
        let mut kept = listing(&base);
        kept.apply(Change::Upserted(folder("d", "f1"))).unwrap();
        assert_eq!(kept.put, ["d"]);
        assert!(kept.removed.is_empty());
    }

    #[test]
    fn spec_6_23_ferrys_own_folders_are_followed_as_told() {
        let base = [folder("d", "f1"), file("d/a", "1", 1), file("b", "2", 2)];
        let mut kept = listing(&base);
        // The day's trash folder is made and a file moved into it; a
        // temporary file comes and goes.
        kept.apply(Change::Upserted(folder(".sync-trash", "t1")))
            .unwrap();
        kept.apply(Change::Upserted(folder(".sync-trash/2026-12-25", "t2")))
            .unwrap();
        kept.apply(Change::Upserted(file(".sync-trash/2026-12-25/d/a", "9", 1)))
            .unwrap();
        kept.apply(Change::Upserted(file("d/a.~tmp-1", "10", 5)))
            .unwrap();
        kept.apply(removed("d/a.~tmp-1", Some("10"))).unwrap();
        // A user's file moved into the trash by its identity is gone
        // from where it was.
        kept.apply(Change::Upserted(file(".sync-trash/2026-12-25/b", "2", 2)))
            .unwrap();
        assert!(!kept.by_path.contains_key("b"));
        // The trash emptied: the folder and all in it.
        kept.apply(removed(".sync-trash/2026-12-25", Some("t2")))
            .unwrap();
        let paths: Vec<String> = kept
            .into_entries()
            .iter()
            .map(|e| e.path.as_str().to_owned())
            .collect();
        assert_eq!(paths, [".sync-trash", "d", "d/a"]);
        // A user's folder moved in is still a folder that moved.
        let mut kept = listing(&base);
        assert_eq!(
            kept.apply(Change::Upserted(folder(".sync-trash/d", "f1")))
                .unwrap_err(),
            Refusal::NotAFile
        );
    }

    #[test]
    fn spec_6_23_an_identity_finds_what_the_store_never_saw() {
        let base = [folder("d", "f1"), file("d/a", "1", 1), file("b", "2", 2)];
        // Deleted before the store ever listed it: only the ID is known.
        let mut kept = listing(&base);
        kept.apply(Change::Gone {
            store_id: StoreId::new("2"),
        })
        .unwrap();
        kept.apply(Change::Gone {
            store_id: StoreId::new("never-seen"),
        })
        .unwrap();
        assert_eq!(kept.removed, ["b"]);
        // Moved: the store says where it is, the listing knows where it
        // was.
        kept.apply(Change::Upserted(file("d/a2", "1", 1))).unwrap();
        assert_eq!(kept.removed, ["b", "d/a"]);
        assert_eq!(kept.put, ["d/a2"]);
        let paths: Vec<String> = kept
            .into_entries()
            .iter()
            .map(|e| e.path.as_str().to_owned())
            .collect();
        assert_eq!(paths, ["d", "d/a2"]);
    }

    // ---- the whole path, against a simulated store ----

    use ferry_db::{ConnectionKind, ConnectionSpec, Db, LocationSpec};
    use ferry_store::Abilities;
    use ferry_store::backend::sim::SimStore;

    use crate::engine::{EngineConfig, Stores};

    struct NoStores;

    #[async_trait::async_trait]
    impl Stores for NoStores {
        async fn open(&self, _: &Location) -> ferry_store::Result<Arc<dyn Store>> {
            Err(ferry_store::Error::not_found("no stores here"))
        }
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn world() -> (Engine, Location) {
        let db = Db::open_in_memory().unwrap();
        let connection = db
            .create_connection(
                &ConnectionSpec::new(ConnectionKind::GoogleDrive, "Drive"),
                1,
            )
            .unwrap();
        let location = db
            .create_location(&LocationSpec::remote("Drive", connection.id, ""), 1)
            .unwrap();
        let engine = Engine::new(db, Arc::new(NoStores), EngineConfig::default());
        (engine, location)
    }

    fn sorted(mut entries: Vec<Entry>) -> Vec<Entry> {
        entries.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
        entries
    }

    /// The entries two listings do not share, briefly.
    fn differing(got: &[Entry], want: &[Entry]) -> String {
        let brief = |e: &Entry| {
            format!(
                "{} {:?} {:?} {:?}",
                e.path.as_str(),
                e.kind,
                e.store_id,
                e.version
            )
        };
        let only = |a: &[Entry], b: &[Entry]| -> Vec<String> {
            a.iter().filter(|e| !b.contains(e)).map(brief).collect()
        };
        format!(
            "only from the feed {:?}; only from the walk {:?}",
            only(got, want),
            only(want, got)
        )
    }

    const FOLDERS: [&str; 5] = ["", "a", "b", "a/x", "b/y"];
    const NAMES: [&str; 6] = ["1", "2", "3", "4", "5", "6"];

    fn some_path(rng: &mut Rng) -> RelPath {
        let folder = FOLDERS[rng.below(FOLDERS.len() as u64) as usize];
        let name = NAMES[rng.below(NAMES.len() as u64) as usize];
        if folder.is_empty() {
            RelPath::new(name).unwrap()
        } else {
            RelPath::new(format!("{folder}/{name}")).unwrap()
        }
    }

    /// One thing done to the store behind the engine's back. Whether it
    /// worked does not matter: the feed and the listing must agree
    /// either way.
    async fn meddle(sim: &SimStore, rng: &mut Rng, calm: bool) {
        // Another program may spell a name as it likes, where the store
        // does not care.
        let loose = !sim.abilities().has(Ability::CaseSensitive);
        let spelled = |rng: &mut Rng, path: &str| {
            let path = if loose && rng.below(4) == 0 {
                path.to_uppercase()
            } else {
                path.to_owned()
            };
            RelPath::new(path).unwrap()
        };
        let path = some_path(rng);
        let path = spelled(rng, path.as_str());
        let kind = if calm { rng.below(60) } else { rng.below(100) };
        match kind {
            0..=29 => {
                if let Some(parent) = path.parent() {
                    let _ = sim.mkdir(&parent);
                }
                let _ = sim.put(&path, format!("content {}", rng.next()));
            }
            30..=44 => {
                // A file only: a folder goes in the wild half.
                if sim.get(&path).is_some() {
                    sim.remove(&path);
                }
            }
            45..=54 => {
                let to = some_path(rng);
                let to = spelled(rng, to.as_str());
                if sim.get(&path).is_some() && sim.get(&to).is_none() {
                    let _ = sim.rename(&path, &to).await;
                }
            }
            55..=59 => {
                sim.touch(
                    &path,
                    Timestamp::from_millis(1_600_000_000_000 + rng.below(1 << 30) as i64),
                );
            }
            60..=69 => {
                let folder = FOLDERS[1 + rng.below(4) as usize];
                sim.remove(&spelled(rng, folder));
            }
            70..=84 => {
                let from = FOLDERS[1 + rng.below(4) as usize];
                let to = ["c", "a/moved", "b/moved", "d"][rng.below(4) as usize];
                let (from, to) = (spelled(rng, from), spelled(rng, to));
                let _ = sim.rename(&from, &to).await;
            }
            85..=92 => {
                let _ = sim.mkdir(
                    &RelPath::new(["c", "d", "a/new", "b/y/z"][rng.below(4) as usize]).unwrap(),
                );
            }
            _ => {
                // A file where a folder was, or a folder where a file was.
                sim.remove(&path);
                let _ = sim.mkdir(&path);
            }
        }
    }

    /// SPEC §6.23: whenever the feed is accepted, the listing it gives
    /// is the listing a full walk gives, entry for entry; and so is what
    /// is kept for next time. Seeds alternate between a store with
    /// stable IDs and one without, every fifth store takes one spelling of
    /// a name for another, every third holds no empty folders, and rounds are calm (files only) or wild
    /// (folders moved, removed, replaced).
    #[tokio::test]
    async fn spec_6_23_a_listing_from_the_feed_is_the_listing_from_a_walk() {
        let cancel = CancelToken::new();
        let mut accepted = 0u32;
        let mut refused = 0u32;
        for seed in 1..=300u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut abilities = Abilities::all();
            if seed % 2 != 0 {
                abilities = abilities.without(Ability::StableIds);
            }
            let loose = seed % 5 == 0;
            if loose {
                abilities = abilities.without(Ability::CaseSensitive);
            }
            if seed % 3 == 0 {
                abilities = abilities.without(Ability::EmptyFolders);
            }
            let sim = SimStore::with_abilities(abilities);
            sim.set_feed_page(1 + rng.below(7) as usize);
            let store: Arc<dyn Store> = Arc::new(sim.clone());
            let (engine, location) = world();
            assert!(engine.feeds(&store, &location));
            for _ in 0..12 {
                meddle(&sim, &mut rng, true).await;
            }
            let full = engine.scan_full(&store, &location, &cancel).await.unwrap();
            assert_eq!(
                sorted(full),
                sorted(store.walk_all(&RelPath::root()).await.unwrap())
            );

            for round in 0..12 {
                let calm = round % 3 != 2;
                for _ in 0..rng.below(6) {
                    meddle(&sim, &mut rng, calm).await;
                }
                let truth = sorted(store.walk_all(&RelPath::root()).await.unwrap());
                match engine.scan_feed(&store, &location, &cancel).await.unwrap() {
                    Ok(entries) => {
                        accepted += 1;
                        assert!(
                            entries == truth,
                            "seed {seed} round {round}: the feed's listing differs: {}",
                            differing(&entries, &truth)
                        );
                    }
                    Err(_) => {
                        refused += 1;
                        let full = engine.scan_full(&store, &location, &cancel).await.unwrap();
                        assert_eq!(sorted(full), truth);
                    }
                }
                // What is kept is the truth too, whichever way it came.
                let rows = engine.inner.db.load_scan(location.id).unwrap();
                let kept = Listing::load(&rows).unwrap().into_entries();
                assert!(
                    kept == truth,
                    "seed {seed} round {round}: what is kept differs: {}",
                    differing(&kept, &truth)
                );
            }
        }
        // Not vacuous either way.
        assert!(accepted > 1000, "accepted {accepted}, refused {refused}");
        assert!(refused > 100, "accepted {accepted}, refused {refused}");
    }

    /// A change may call an item by another spelling than the listing. To
    /// take it for something never seen would leave the listing wrong until
    /// the next walk.
    #[test]
    fn spec_6_23_a_name_spelled_another_way_means_list_in_full() {
        let known = [
            folder("docs", "f1"),
            file("docs/a", "1", 1),
            file("b", "2", 2),
        ];
        let after = |change: Change, case_sensitive: bool| {
            let mut kept = listing(&known);
            kept.apply(change)?;
            kept.check(case_sensitive)
        };
        for change in [
            removed("Docs", None),
            removed("DOCS/A", None),
            removed("B", None),
            Change::Upserted(file("B", "9", 3)),
        ] {
            assert_eq!(after(change.clone(), false), Err(Refusal::DoesNotFit));
            assert_eq!(after(change, true), Ok(()));
        }
        // Its identity says which it is, whatever the store says of names.
        for case_sensitive in [false, true] {
            let change = removed("Docs", Some("f1"));
            assert_eq!(after(change, case_sensitive), Err(Refusal::DoesNotFit));
            let change = Change::Upserted(file("c", "9", 3));
            assert_eq!(after(change, case_sensitive), Ok(()));
            assert_eq!(after(removed("c", None), case_sensitive), Ok(()));
        }
        // A folder went that was never listed, and the files in it were.
        let bare = [file("d/a", "1", 1), file("d/x/b", "2", 2)];
        for gone in ["d", "d/x"] {
            let mut kept = listing(&bare);
            kept.apply(removed(gone, None)).unwrap();
            assert_eq!(kept.check(true), Err(Refusal::DoesNotFit));
        }
    }

    #[tokio::test]
    async fn spec_6_23_a_kept_listing_is_not_used_for_ever() {
        let cancel = CancelToken::new();
        let sim = SimStore::new();
        let store: Arc<dyn Store> = Arc::new(sim.clone());
        let (engine, location) = world();
        let scan = |engine: &Engine| {
            let (engine, store, location, cancel) = (
                engine.clone(),
                store.clone(),
                location.clone(),
                cancel.clone(),
            );
            async move { engine.scan_feed(&store, &location, &cancel).await.unwrap() }
        };
        // Nothing kept yet.
        assert_eq!(scan(&engine).await.unwrap_err(), Refusal::NothingKept);
        sim.put(&RelPath::new("a").unwrap(), "1").unwrap();
        engine.scan_full(&store, &location, &cancel).await.unwrap();
        assert_eq!(scan(&engine).await.unwrap().len(), 1);

        // The store forgot the cursor.
        sim.expire_feed();
        assert_eq!(scan(&engine).await.unwrap_err(), Refusal::Reset);

        // Fifty uses, then a full listing is due.
        let db = &engine.inner.db;
        engine.scan_full(&store, &location, &cancel).await.unwrap();
        for _ in 0..50 {
            scan(&engine).await.unwrap();
        }
        assert_eq!(db.scan_state(location.id).unwrap().unwrap().feed_scans, 50);
        assert_eq!(scan(&engine).await.unwrap_err(), Refusal::Due);

        // A week, likewise; and a clock that went backwards.
        let rows = db.load_scan(location.id).unwrap();
        let now = engine.inner.clock.now();
        db.replace_scan(location.id, &rows, "sim-0", now - 7 * 24 * 60 * 60 * 1000)
            .unwrap();
        assert_eq!(scan(&engine).await.unwrap_err(), Refusal::Due);
        db.replace_scan(location.id, &rows, "sim-0", now + 60_000)
            .unwrap();
        assert_eq!(scan(&engine).await.unwrap_err(), Refusal::Due);

        // Distrusted: nothing kept.
        engine.scan_full(&store, &location, &cancel).await.unwrap();
        engine.distrust(&location);
        assert_eq!(scan(&engine).await.unwrap_err(), Refusal::NothingKept);

        // More changes than are worth applying.
        engine.scan_full(&store, &location, &cancel).await.unwrap();
        for n in 0..1002 {
            sim.put(&RelPath::new("a").unwrap(), format!("{n}"))
                .unwrap();
        }
        assert_eq!(scan(&engine).await.unwrap_err(), Refusal::TooMany);

        // And only where it may be: not a store without a feed, not a
        // location on this device, not when switched off.
        let plain: Arc<dyn Store> = Arc::new(SimStore::with_abilities(
            Abilities::all().without(Ability::ChangeFeed),
        ));
        assert!(!engine.feeds(&plain, &location));
        let device = db
            .create_location(&LocationSpec::device("Here", "/here"), 1)
            .unwrap();
        assert!(!engine.feeds(&store, &device));
        let off = Engine::new(
            db.clone(),
            Arc::new(NoStores),
            EngineConfig {
                change_feed: false,
                ..EngineConfig::default()
            },
        );
        assert!(!off.feeds(&store, &location));
    }
}
