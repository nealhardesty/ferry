//! Folders a sync skips because of a `.syncignore` file in them
//! (SPEC §6.14, §6.15).
//!
//! Two halves. The first is a run's: finding the files the listings show,
//! reading them, and settling what became of the folders the last run
//! skipped. The second is the user's: putting the file in a folder, taking
//! it away, removing the copies of a skipped folder, and making a sync with
//! folders switched off from the start.
//!
//! What a file means is decided in [`crate::filter`] and in the planner.
//! Here it is only fetched, and one rule is kept: **a file that is listed
//! and cannot be read is never taken for one that is not there.**

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, PoisonError};

use ferry_db::{
    EntryKind as RowKind, ItemAction, ItemOutcome, Location, LocationId, NewExclusion, NewRunItem,
    PairId, RunId, RunResult, RunTrigger, Side, SnapshotEntry, SyncId, SyncPair, SyncSpec,
    UnixMillis,
};
use ferry_store::{
    Ability, Body, CancelToken, Entry, EntryKind, ErrorKind, HashAlgorithm, Precondition, RelPath,
    Store, StoreExt, WriteOptions,
};
use futures_util::{StreamExt, stream};

use super::apply::{hash_file, still};
use super::hidden::HiddenNames;
use super::sure;
use super::{CreatedSync, Engine, prepare};
use crate::error::{Error, Result};
use crate::filter::{
    Filter, FilterMemo, IGNORE_FILE, IGNORE_FILE_LIMIT, ignore_text, is_ignore_name,
    is_internal_path, skip_text, skips_everything, unskip_text,
};
use crate::names::{join, split_parent, temp_id, temp_name};
use crate::plan::{
    Excluded, IgnoreFile, Reason, SkippedFolder, key_of, pair_case_sensitive, unchanged,
};

/// How many `.syncignore` files are read at once.
const AT_ONCE: usize = 8;
/// How many texts are remembered.
const CACHE_LIMIT: usize = 2_000;
/// A file changed more recently than this is read every time: a second
/// change within one tick of the store's clock would not show.
const SETTLED_MS: i64 = 60_000;

/// What the files said when they were last read, by location and path, with
/// the entry they were read as. In memory only.
pub(super) type IgnoreCache = HashMap<(LocationId, String), (Entry, String)>;

/// One side to look for `.syncignore` files on.
pub(super) type IgnoreSide<'a> = (Side, &'a Arc<dyn Store>, &'a Location, &'a [Entry]);

/// What reading the files came to.
pub(super) enum IgnoreRead {
    /// Every file the listings show, but for those in a folder that is out
    /// in any case.
    Files(Vec<IgnoreFile>),
    /// The file at the top of this side cannot be read.
    Top(Side),
}

/// What became of the folders that were skipped at the last run.
#[derive(Debug, Default)]
pub(super) struct Remembered {
    /// Gone from the side whose file skipped them; still skipped.
    pub(super) gone: Vec<SkippedFolder>,
    /// Synced again: the folder is there without the file. With the key
    /// the snapshot has for each.
    pub(super) resumed: Vec<(ferry_db::SkippedFolder, String)>,
    /// Rows that a plan which does not name them again replaces.
    pub(super) dropped: Vec<ferry_db::SkippedFolder>,
}

impl Remembered {
    /// Whether a snapshot row is of a folder that has been resumed.
    pub(super) fn has_resumed(&self, key: &str) -> bool {
        self.resumed.iter().any(|(_, dir)| within(key, dir))
    }
}

/// What a side has at the key of a folder that was skipped.
#[derive(Clone, Copy, Default)]
struct There {
    folder: bool,
    /// Something that is not a folder.
    other: bool,
    /// A `.syncignore` in the folder.
    file: bool,
}

/// Whether `key` is `dir` or below it.
fn within(key: &str, dir: &str) -> bool {
    dir.is_empty()
        || key
            .strip_prefix(dir)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Whether a failure says something about reaching the store, and not
/// about the one file.
fn is_about_the_store(error: &ferry_store::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Unreachable
            | ErrorKind::Locked
            | ErrorKind::Auth
            | ErrorKind::Cancelled
            | ErrorKind::Quota
    )
}

/// Reads a `.syncignore`. `Ok(None)`: it is there and cannot be read.
///
/// # Errors
///
/// Only a failure to reach the store at all.
pub(super) async fn read_ignore(
    store: &Arc<dyn Store>,
    entry: &Entry,
) -> ferry_store::Result<Option<String>> {
    if entry.kind != EntryKind::File
        || entry.damaged
        || entry.size.is_some_and(|size| size > IGNORE_FILE_LIMIT)
    {
        return Ok(None);
    }
    match store.read_all(&entry.path).await {
        Ok(bytes) if bytes.len() as u64 > IGNORE_FILE_LIMIT => Ok(None),
        Ok(bytes) => Ok(ignore_text(&bytes)),
        Err(error) if is_about_the_store(&error) => Err(error),
        // Gone since the listing counts as unreadable too: the next run
        // sees the folder without it, and decides then.
        Err(_) => Ok(None),
    }
}

/// The path of a folder's `.syncignore`.
pub(super) fn file_in(dir: &str) -> ferry_store::Result<RelPath> {
    RelPath::new(join(dir, IGNORE_FILE))
}

/// A folder a sync skips, as last known (SPEC §6.15).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkipRow {
    /// The pair.
    pub pair: PairId,
    /// The side whose file says so.
    pub side: Side,
    /// The folder, as that side spells it. `""`: the side's top.
    pub path: String,
    /// The folder is gone from that side, file and all, and the other side
    /// still has it.
    pub gone: bool,
    /// When it was first known to be skipped.
    pub since: UnixMillis,
}

/// What syncing a folder again changed ([`Engine::unskip_folder`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resumed {
    /// `.syncignore` files deleted, or edited where they held patterns of
    /// the user's too.
    pub files: u64,
    /// Exclusions in the database taken back.
    pub exclusions: u64,
    /// The folder is still out, because this folder above it is.
    pub inside: Option<String>,
}

/// What removing the copies of a skipped folder did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopiesReport {
    /// Copies removed from targets.
    pub removed: u64,
    /// Bytes that freed.
    pub freed: u64,
    /// Copies that stay: not shown to be the hub's.
    pub kept: Vec<String>,
}

/// A sync made with folders switched off ([`Engine::create_sync_skipping`]).
#[derive(Clone, Debug)]
pub struct SyncWithSkips {
    /// The sync.
    pub created: CreatedSync,
    /// Folders skipped by a file in them.
    pub by_file: Vec<String>,
    /// Folders left out in the database, because the hub is read-only.
    pub by_exclusion: Vec<String>,
}

/// A `.syncignore` as it was before it was written, to put it back.
struct Written {
    file: RelPath,
    before: Option<String>,
    now: String,
}

impl Engine {
    // ---- a run's half ------------------------------------------------------

    /// Reads the `.syncignore` files two listings show (SPEC §6.14).
    ///
    /// A file inside a folder that is excluded by hand, or that a file
    /// above it skips, says nothing that counts and is not read. No other
    /// folder is passed over: a pattern that leaves a folder out may turn
    /// out to be overruled.
    pub(super) async fn read_ignore_files(
        &self,
        sides: [IgnoreSide<'_>; 2],
        excluded: &[Excluded],
        case_sensitive: bool,
        cancel: &CancelToken,
    ) -> std::result::Result<IgnoreRead, (Side, ferry_store::Error)> {
        let mut files = Vec::new();
        for (side, store, location, entries) in sides {
            // Outermost first, so that what is below a skipped folder is
            // known not to matter before it is asked for.
            let mut by_depth: BTreeMap<usize, Vec<(String, Entry)>> = BTreeMap::new();
            for entry in entries {
                if !is_ignore_name(entry.name(), case_sensitive)
                    || entry.kind == EntryKind::Folder
                    || is_internal_path(entry.path.as_str())
                {
                    continue;
                }
                let key = key_of(&entry.path, case_sensitive);
                let dir = split_parent(&key).0.to_owned();
                if excluded.iter().any(|x| x.covers(&dir)) {
                    continue;
                }
                by_depth
                    .entry(entry.path.depth())
                    .or_default()
                    .push((dir, entry.clone()));
            }
            if by_depth.is_empty() {
                continue;
            }
            // Knows only of folders that are out as a whole.
            let mut whole = Filter::for_sync("", None, true, !case_sensitive);
            for found in by_depth.into_values() {
                let wanted: Vec<(String, Entry)> = {
                    let memo = FilterMemo::new(&whole);
                    found
                        .into_iter()
                        .filter(|(dir, _)| !memo.skipped_above(dir))
                        .collect()
                };
                let read: Vec<(String, Entry, ferry_store::Result<Option<String>>)> =
                    stream::iter(wanted)
                        .map(|(dir, entry)| async move {
                            let text = cancel
                                .run(self.ignore_text_of(store, location, &entry))
                                .await;
                            (dir, entry, text)
                        })
                        .buffered(AT_ONCE)
                        .collect()
                        .await;
                for (dir, entry, text) in read {
                    let text = text.map_err(|error| (side, error))?;
                    match &text {
                        None if dir.is_empty() => return Ok(IgnoreRead::Top(side)),
                        None => whole.hold(&dir),
                        Some(text) if skips_everything(text) => whole.skip(&dir),
                        Some(_) => {}
                    }
                    files.push(IgnoreFile { side, entry, text });
                }
            }
        }
        Ok(IgnoreRead::Files(files))
    }

    /// What one file says, from memory when it is the file that was read
    /// before: the same identity, size, time and version.
    async fn ignore_text_of(
        &self,
        store: &Arc<dyn Store>,
        location: &Location,
        entry: &Entry,
    ) -> ferry_store::Result<Option<String>> {
        let settled = entry.modified.is_some_and(|modified| {
            self.inner.clock.now().saturating_sub(modified.as_millis()) > SETTLED_MS
        });
        let key = (location.id, entry.path.as_str().to_owned());
        if settled
            && let Some((was, text)) = self
                .inner
                .ignore_texts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&key)
            && was == entry
        {
            return Ok(Some(text.clone()));
        }
        let text = read_ignore(store, entry).await?;
        if settled && let Some(text) = &text {
            let mut kept = self
                .inner
                .ignore_texts
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if kept.len() >= CACHE_LIMIT {
                kept.clear();
            }
            kept.insert(key, (entry.clone(), text.clone()));
        }
        Ok(text)
    }

    /// Settles what became of every folder the last run skipped, or the
    /// user has skipped since (SPEC §6.14, "When the file comes or goes").
    ///
    /// A file the listing left out though its folder is there is asked for
    /// directly, and added to `files` if it is there after all.
    pub(super) async fn recall_skips(
        &self,
        pair: PairId,
        sides: [(Side, &Arc<dyn Store>, &[Entry]); 2],
        files: &mut Vec<IgnoreFile>,
        case_sensitive: bool,
    ) -> Result<std::result::Result<Remembered, (Side, ferry_store::Error)>> {
        let mut out = Remembered::default();
        let rows = self.inner.db.skipped_folders_of_pair(pair)?;
        if rows.is_empty() {
            return Ok(Ok(out));
        }
        let keyed: Vec<(ferry_db::SkippedFolder, String)> = rows
            .into_iter()
            .filter_map(|row| {
                let path = RelPath::new(&row.path).ok()?;
                let key = key_of(&path, case_sensitive);
                Some((row, key))
            })
            .collect();
        let wanted: HashSet<&str> = keyed.iter().map(|(_, key)| key.as_str()).collect();
        let look = |entries: &[Entry]| {
            let mut there: HashMap<String, There> = HashMap::new();
            for entry in entries {
                let key = key_of(&entry.path, case_sensitive);
                if wanted.contains(key.as_str()) {
                    let at = there.entry(key.clone()).or_default();
                    match entry.kind {
                        EntryKind::Folder => at.folder = true,
                        _ => at.other = true,
                    }
                }
                // A folder no entry was listed for is there if something
                // in it is.
                let mut above = split_parent(&key).0;
                let direct = above;
                while !above.is_empty() {
                    if wanted.contains(above) {
                        let at = there.entry(above.to_owned()).or_default();
                        at.folder = true;
                        at.file |= above == direct && is_ignore_name(entry.name(), case_sensitive);
                    }
                    above = split_parent(above).0;
                }
                if direct.is_empty() && is_ignore_name(entry.name(), case_sensitive) {
                    there.entry(String::new()).or_default().file = true;
                }
            }
            there.entry(String::new()).or_default().folder = true;
            there
        };
        let there = [look(sides[0].2), look(sides[1].2)];
        for (row, key) in keyed {
            let (mine, theirs) = match row.side {
                Side::Hub => (0, 1),
                Side::Target => (1, 0),
            };
            let read = files.iter().find(|file| {
                file.side == row.side
                    && split_parent(&key_of(&file.entry.path, case_sensitive)).0 == key
            });
            if let Some(file) = read {
                match &file.text {
                    // The plan names it again, unless a folder above is
                    // what counts now.
                    Some(text) if skips_everything(text) => out.dropped.push(row),
                    Some(_) => out.resumed.push((row, key)),
                    None => {}
                }
                continue;
            }
            let here = there[mine].get(&key).copied().unwrap_or_default();
            let over = there[theirs].get(&key).copied().unwrap_or_default();
            if here.file {
                // Listed and not read: it lies in a folder that is out.
                out.dropped.push(row);
                continue;
            }
            let store = sides[mine].1;
            if here.folder {
                let at = match file_in(&row.path) {
                    Ok(at) => at,
                    Err(error) => return Ok(Err((row.side, error))),
                };
                match store.try_stat(&at).await {
                    Ok(None) => out.resumed.push((row, key)),
                    Ok(Some(entry)) => {
                        let text = match read_ignore(store, &entry).await {
                            Ok(text) => text,
                            Err(error) => return Ok(Err((row.side, error))),
                        };
                        match &text {
                            Some(text) if skips_everything(text) => out.dropped.push(row),
                            Some(_) => out.resumed.push((row, key)),
                            None => {}
                        }
                        files.push(IgnoreFile {
                            side: sides[mine].0,
                            entry,
                            text,
                        });
                    }
                    Err(error) if is_about_the_store(&error) => {
                        return Ok(Err((row.side, error)));
                    }
                    // It cannot be said whether it is there: left alone.
                    Err(_) => out.gone.push(SkippedFolder {
                        side: row.side,
                        path: row.path,
                        gone: false,
                    }),
                }
                continue;
            }
            if over.folder && !here.other && store.abilities().has(Ability::EmptyFolders) {
                out.gone.push(SkippedFolder {
                    side: row.side,
                    path: row.path,
                    gone: true,
                });
            } else {
                out.resumed.push((row, key));
            }
        }
        Ok(Ok(out))
    }

    // ---- the user's half ---------------------------------------------------

    /// Folders a sync skips because of a file in them, as the last run
    /// found them and the user has asked since. Reads the database only.
    ///
    /// # Errors
    ///
    /// When the database cannot be read.
    pub fn skipped_folders(&self, sync: SyncId) -> Result<Vec<SkipRow>> {
        Ok(self
            .inner
            .db
            .skipped_folders(sync)?
            .into_iter()
            .map(|row| SkipRow {
                pair: row.pair_id,
                side: row.folder.side,
                path: row.folder.path,
                gone: row.folder.gone,
                since: row.since,
            })
            .collect())
    }

    /// Skips a folder by putting a `.syncignore` in it (SPEC §6.15): on the
    /// hub, for every target, when `pair` is `None`; otherwise on that
    /// pair's target, for it alone. Copies already made stay.
    ///
    /// It does not wait for a run that is at work: the run looks for the
    /// file before it removes or replaces anything.
    ///
    /// # Errors
    ///
    /// `skip.read-only` when that side cannot be written: an exclusion in
    /// the database is what is left. `skip.top` for the top folder,
    /// `skip.not-a-folder`, `skip.unreadable` when the folder has a
    /// `.syncignore` that cannot be read; otherwise the store's own.
    pub async fn skip_folder(&self, sync: SyncId, pair: Option<PairId>, path: &str) -> Result<()> {
        let db = &self.inner.db;
        let sync = db.sync(sync)?;
        let pairs = self.chosen_pairs(sync.id, pair)?;
        let (side, location) = match pair {
            None => (Side::Hub, sync.hub_location_id),
            Some(_) => (Side::Target, pairs[0].target_location_id),
        };
        let location = db.location(location)?;
        let store = self.inner.stores.open(&location).await?;
        self.write_skip(location.id, &store, path).await?;
        let now = self.inner.clock.now();
        for pair in &pairs {
            db.note_skipped_folder(pair.id, side, path, now)?;
        }
        Ok(())
    }

    fn chosen_pairs(&self, sync: SyncId, pair: Option<PairId>) -> Result<Vec<SyncPair>> {
        let pairs: Vec<SyncPair> = self
            .inner
            .db
            .pairs(sync)?
            .into_iter()
            .filter(|p| pair.is_none_or(|id| p.id == id))
            .collect();
        if pairs.is_empty() && pair.is_some() {
            return Err(Error::invalid(
                "no_pair",
                "the pair does not belong to the sync",
            ));
        }
        Ok(pairs)
    }

    /// Puts the text that skips a folder into its `.syncignore`. `None`
    /// when the file skips the folder already.
    async fn write_skip(
        &self,
        location: LocationId,
        store: &Arc<dyn Store>,
        path: &str,
    ) -> Result<Option<Written>> {
        let dir = RelPath::new(path)?;
        if dir.is_root() {
            return Err(Error::invalid(
                "skip.top",
                "the top folder of a sync cannot be skipped: switch the sync off instead",
            ));
        }
        if store.stat(&dir).await?.kind != EntryKind::Folder {
            return Err(Error::invalid("skip.not-a-folder", "that is not a folder"));
        }
        let file = file_in(path)?;
        let old = store.try_stat(&file).await?;
        let before = match &old {
            None => None,
            Some(entry) => Some(read_ignore(store, entry).await?.ok_or_else(unreadable)?),
        };
        if before.as_deref().is_some_and(skips_everything) {
            return Ok(None);
        }
        let now = skip_text(before.as_deref());
        self.put_text(location, store, &file, &now, old.as_ref())
            .await
            .map_err(read_only)?;
        Ok(Some(Written { file, before, now }))
    }

    /// Writes a small text file whole, or not at all: a `.syncignore` that
    /// is cut short says something nobody meant.
    async fn put_text(
        &self,
        location: LocationId,
        store: &Arc<dyn Store>,
        file: &RelPath,
        text: &str,
        replaces: Option<&Entry>,
    ) -> ferry_store::Result<()> {
        let can = store.abilities();
        if !can.has(Ability::Write) {
            return Err(ferry_store::Error::permission("the folder is read-only").with_path(file));
        }
        let body = || Body::from_bytes(text.as_bytes().to_vec());
        let size = text.len() as u64;
        if can.has(Ability::AtomicWrites) || !can.has(Ability::Rename) {
            let precondition = match replaces {
                None if can.has(Ability::WriteIfAbsent) => Precondition::Absent,
                Some(old) if can.has(Ability::WriteIfVersion) => old
                    .version
                    .clone()
                    .map_or(Precondition::None, Precondition::Version),
                _ => Precondition::None,
            };
            let options = WriteOptions::new()
                .expect_size(size)
                .precondition(precondition);
            let Err(error) = store.write(file, body(), options).await else {
                return Ok(());
            };
            // It may be written all the same. Then it counts, whatever was
            // answered, and is not to be told as a failure.
            let now = match store.try_stat(file).await {
                Ok(Some(entry)) => read_ignore(store, &entry).await.ok().flatten(),
                _ => None,
            };
            return if now.as_deref() == Some(text) {
                Ok(())
            } else {
                Err(error)
            };
        }
        let (parent, name) = split_parent(file.as_str());
        let now = self.inner.clock.now();
        let id = temp_id(&format!("{now:x}"), now);
        let temp = RelPath::new(join(
            parent,
            &temp_name(name, &id, can.names.max_name_bytes as usize),
        ))?;
        let noted = HiddenNames::of(&self.inner.db, location).begin(&temp)?;
        let options = WriteOptions::new().expect_size(size);
        if let Err(error) = store.write(&temp, body(), options).await {
            noted.remove(store, &temp).await;
            return Err(error);
        }
        // The old file stands aside under the name that is put back by
        // itself if this is cut off (SPEC §17.5).
        let aside = RelPath::new(join(
            parent,
            &format!(".{name}{}{id}", crate::filter::BACKUP_INFIX),
        ))?;
        if replaces.is_some()
            && let Err(error) = sure::rename(store, file, &aside).await
        {
            // If it went and the store would not say, it comes back.
            let _ = store.rename(&aside, file).await;
            noted.remove(store, &temp).await;
            return Err(error);
        }
        if let Err(error) = sure::rename(store, &temp, file).await {
            if replaces.is_some() {
                let _ = sure::rename(store, &aside, file).await;
            }
            noted.remove(store, &temp).await;
            return Err(error);
        }
        noted.gone();
        if replaces.is_some() {
            let _ = store.delete(&aside).await;
        }
        Ok(())
    }

    /// Takes the text that skips its folder out of a `.syncignore`, and the
    /// file with it when no pattern is left. `false` when there is no file
    /// or it does not skip its folder.
    async fn take_skip(
        &self,
        location: LocationId,
        store: &Arc<dyn Store>,
        dir: &str,
    ) -> Result<bool> {
        let file = file_in(dir)?;
        let Some(entry) = store.try_stat(&file).await? else {
            return Ok(false);
        };
        let text = read_ignore(store, &entry).await?.ok_or_else(unreadable)?;
        if !skips_everything(&text) {
            return Ok(false);
        }
        match unskip_text(&text) {
            None => sure::delete(store, &file).await.map_err(read_only)?,
            Some(rest) => self
                .put_text(location, store, &file, &rest, Some(&entry))
                .await
                .map_err(read_only)?,
        }
        Ok(true)
    }

    /// Syncs a folder again (SPEC §6.15): takes away the file that skips
    /// it, on the hub and on the targets the question is about (`pair`, or
    /// all), and any exclusion of it in the database. The next run treats
    /// the folder as a first run does.
    ///
    /// # Errors
    ///
    /// `skip.read-only` and `skip.unreadable` as for
    /// [`Engine::skip_folder`]; a store's own when a side whose file is
    /// known to skip the folder cannot be reached.
    pub async fn unskip_folder(
        &self,
        sync: SyncId,
        pair: Option<PairId>,
        path: &str,
    ) -> Result<Resumed> {
        let db = &self.inner.db;
        let sync = db.sync(sync)?;
        let pairs = self.chosen_pairs(sync.id, pair)?;
        let folded = |path: &str| {
            RelPath::new(path).map_or_else(|_| path.to_owned(), |path| key_of(&path, false))
        };
        let wanted = folded(path);
        let mut known: Vec<(PairId, ferry_db::SkippedFolder)> = Vec::new();
        for pair in &pairs {
            for folder in db.skipped_folders_of_pair(pair.id)? {
                known.push((pair.id, folder));
            }
        }
        let mut out = Resumed::default();

        // The hub, then each target. A side nothing is known of is looked
        // at if it can be, and passed over if not.
        let mut sides = vec![(Side::Hub, None, sync.hub_location_id)];
        for pair in &pairs {
            sides.push((Side::Target, Some(pair.id), pair.target_location_id));
        }
        for (side, of, location) in sides {
            let mut spelled: Vec<&str> = known
                .iter()
                .filter(|(pair, folder)| {
                    folder.side == side
                        && !folder.gone
                        && of.is_none_or(|of| of == *pair)
                        && folded(&folder.path) == wanted
                })
                .map(|(_, folder)| folder.path.as_str())
                .collect();
            let is_known = !spelled.is_empty();
            spelled.push(path);
            spelled.dedup();
            let location = db.location(location)?;
            let store = match self.inner.stores.open(&location).await {
                Ok(store) => store,
                Err(error) if is_known => return Err(error.into()),
                Err(_) => continue,
            };
            for dir in spelled {
                match self.take_skip(location.id, &store, dir).await {
                    Ok(true) => {
                        out.files += 1;
                        break;
                    }
                    Ok(false) => {}
                    Err(Error::Store(_)) if !is_known => {}
                    Err(error) => return Err(error),
                }
            }
        }
        // A file on the hub spoke for every pair.
        for pair in db.pairs(sync.id)? {
            let rows: Vec<(ferry_db::SkippedFolder, String)> = db
                .skipped_folders_of_pair(pair.id)?
                .into_iter()
                .filter(|folder| {
                    folded(&folder.path) == wanted
                        && (folder.side == Side::Hub || pairs.iter().any(|p| p.id == pair.id))
                })
                .flat_map(|folder| {
                    // The snapshot's key is folded or not by the pair;
                    // both are dropped, and one of them is there.
                    let exact = RelPath::new(&folder.path)
                        .map_or_else(|_| folder.path.clone(), |path| key_of(&path, true));
                    [(folder.clone(), exact), (folder, wanted.clone())]
                })
                .collect();
            if !rows.is_empty() {
                db.resume_skipped_folders(pair.id, &rows)?;
            }
        }
        for exclusion in db.exclusions(sync.id)? {
            let about = exclusion
                .pair_id
                .is_none_or(|id| pairs.iter().any(|pair| pair.id == id));
            if about && folded(&exclusion.path) == wanted {
                db.remove_exclusion(exclusion.id)?;
                out.exclusions += 1;
            }
        }
        // Still out, because of a folder above it?
        let above = |outer: &str| {
            let outer = folded(outer);
            outer != wanted && within(&wanted, &outer)
        };
        out.inside = known
            .iter()
            .map(|(_, folder)| folder.path.clone())
            .chain(
                db.exclusions(sync.id)?
                    .into_iter()
                    .filter(|x| {
                        x.kind == RowKind::Folder
                            && x.pair_id
                                .is_none_or(|id| pairs.iter().any(|pair| pair.id == id))
                    })
                    .map(|x| x.path),
            )
            .filter(|outer| above(outer))
            .min_by_key(String::len);
        Ok(out)
    }

    /// Removes a target's copies of a folder that is skipped, or every
    /// target's when `pair` is `None`, to free space (SPEC §6.15). Each is
    /// first shown to be the hub's, by the snapshot and a fresh look, or by
    /// reading both files where the snapshot no longer knows the folder.
    /// **They are deleted without trash.** Nothing happens on the hub, and
    /// a `.syncignore` that skips the folder stays, with the folder.
    ///
    /// # Errors
    ///
    /// `skip.not-skipped` when no file and no exclusion leaves the folder
    /// out now; [`SKIPPING_UNREADABLE`](crate::SKIPPING_UNREADABLE) as for
    /// [`Engine::exclude`]; a store's own.
    pub async fn remove_skipped_copies(
        &self,
        sync: SyncId,
        pair: Option<PairId>,
        path: &str,
    ) -> Result<CopiesReport> {
        const REMOVING: &str = "removing the copies of a skipped folder";
        let inner = &*self.inner;
        let db = &inner.db;
        let sync = db.sync(sync)?;
        let pairs = self.chosen_pairs(sync.id, pair)?;
        let hub_location = db.location(sync.hub_location_id)?;
        let dir = RelPath::new(path)?;
        let _held = self.hold(&hub_location, &pairs).await;
        let hub = inner.stores.open(&hub_location).await?;
        prepare::refuse_skipping(&hub, Side::Hub, REMOVING)?;
        let mut targets = Vec::new();
        for pair in &pairs {
            let target = inner
                .stores
                .open(&db.location(pair.target_location_id)?)
                .await?;
            prepare::refuse_skipping(&target, Side::Target, REMOVING)?;
            // What is about to be deleted has no trash behind it, and is
            // brought back by the next run unless the folder really is out.
            let excluded = db
                .exclusions_of_pair(pair.id)?
                .iter()
                .any(|x| x.kind == RowKind::Folder && within(path, &x.path));
            if !excluded && !skipped_now(&hub, path).await? && !skipped_now(&target, path).await? {
                return Err(Error::invalid(
                    "skip.not-skipped",
                    "the folder is synced, so its copies are not removed",
                ));
            }
            targets.push(target);
        }
        let run = db.start_run(sync.id, RunTrigger::Manual, inner.clock.now())?;
        let mut report = CopiesReport::default();
        for (pair, target) in pairs.iter().zip(&targets) {
            self.remove_copies_of(run.id, pair, &hub, target, &dir, &mut report)
                .await?;
        }
        db.finish_run(
            run.id,
            RunResult::Done,
            Some("exclusion"),
            None,
            inner.clock.now(),
        )?;
        Ok(report)
    }

    async fn remove_copies_of(
        &self,
        run: RunId,
        pair: &SyncPair,
        hub: &Arc<dyn Store>,
        target: &Arc<dyn Store>,
        dir: &RelPath,
        report: &mut CopiesReport,
    ) -> Result<()> {
        let inner = &*self.inner;
        let db = &inner.db;
        let case_sensitive = pair_case_sensitive(&hub.abilities(), &target.abilities());
        let key = key_of(dir, case_sensitive);
        let rows: HashMap<String, SnapshotEntry> = db
            .snapshot_subtree(pair.id, &key)?
            .into_iter()
            .filter(|row| row.kind == RowKind::File)
            .map(|row| (row.path.clone(), row))
            .collect();
        // Before anything goes: a row left behind would make a missing
        // copy look like a deletion to carry to the hub.
        db.apply_snapshot_changes(
            pair.id,
            &[ferry_db::SnapshotChange::ForgetTree(key.clone())],
        )?;
        let below = |store: &Arc<dyn Store>| {
            let store = Arc::clone(store);
            let dir = dir.clone();
            async move {
                match store.try_stat(&dir).await? {
                    Some(entry) if entry.kind == EntryKind::Folder => store.walk_all(&dir).await,
                    _ => Ok(Vec::new()),
                }
            }
        };
        let theirs = below(target).await?;
        let ours: HashMap<String, Entry> = below(hub)
            .await?
            .into_iter()
            .filter(|entry| entry.kind == EntryKind::File)
            .map(|entry| (key_of(&entry.path, case_sensitive), entry))
            .collect();
        let cancel = CancelToken::new();
        for copy in theirs.iter().filter(|e| e.kind != EntryKind::Folder) {
            let copy_key = key_of(&copy.path, case_sensitive);
            if is_internal_path(&copy_key)
                || (split_parent(&copy_key).0 == key && is_ignore_name(copy.name(), case_sensitive))
            {
                continue;
            }
            let shown = match ours.get(&copy_key).filter(|_| copy.kind == EntryKind::File) {
                Some(original) => {
                    self.is_a_copy(hub, target, original, copy, rows.get(&copy_key), &cancel)
                        .await
                }
                None => false,
            };
            // Reading takes time: nothing may have changed meanwhile.
            let same = shown
                && matches!(target.try_stat(&copy.path).await, Ok(Some(now)) if still(copy, &now));
            if !same {
                report.kept.push(copy.path.as_str().to_owned());
                continue;
            }
            let mut item =
                NewRunItem::new(pair.id, copy_key, ItemAction::Delete, Some(Side::Target));
            item.detail = Some(Reason::ExclusionRemoved.code().to_owned());
            let ids = db.plan_items(run, &[item])?;
            db.begin_item(ids[0], None, inner.clock.now())?;
            match target.delete(&copy.path).await {
                Ok(()) => {
                    db.complete_item(ids[0], &ItemOutcome::unchanged(), inner.clock.now())?;
                    report.removed += 1;
                    report.freed += copy.size.unwrap_or(0);
                }
                Err(error) => {
                    db.fail_item(ids[0], error.code(), inner.clock.now())?;
                    report.kept.push(copy.path.as_str().to_owned());
                }
            }
        }
        // The folders that emptied, and the folder itself unless its file
        // is there.
        let mut folders: Vec<&RelPath> = theirs
            .iter()
            .filter(|entry| entry.kind == EntryKind::Folder)
            .map(|entry| &entry.path)
            .collect();
        folders.push(dir);
        super::ops::delete_emptied(target, folders).await;
        Ok(())
    }

    /// Whether a target's file is shown to hold what the hub's holds, well
    /// enough to delete it with no trash behind it.
    async fn is_a_copy(
        &self,
        hub: &Arc<dyn Store>,
        target: &Arc<dyn Store>,
        ours: &Entry,
        theirs: &Entry,
        row: Option<&SnapshotEntry>,
        cancel: &CancelToken,
    ) -> bool {
        if ours.size != theirs.size {
            return false;
        }
        if let Some(row) = row
            && !(unchanged(ours, &row.hub, row.hash.as_ref())
                && unchanged(theirs, &row.target, row.hash.as_ref()))
        {
            return false;
        }
        let small = theirs.size.unwrap_or(u64::MAX) <= self.inner.config.hash_limit;
        let by_hash = match (&ours.hash, &theirs.hash) {
            (Some(a), Some(b)) if a.algorithm == b.algorithm => Some(a.digest == b.digest),
            (Some(hash), _) if small => {
                match hash_file(target, &theirs.path, hash.algorithm, cancel).await {
                    Ok(Some(digest)) => Some(digest.as_slice() == hash.digest.as_ref()),
                    Ok(None) => None,
                    Err(_) => return false,
                }
            }
            _ => None,
        };
        match (by_hash, row) {
            (Some(same), _) => same,
            // The snapshot and a fresh look at both files.
            (None, Some(_)) => true,
            (None, None) if small => {
                let sha = HashAlgorithm::Sha256;
                matches!(
                    (
                        hash_file(hub, &ours.path, sha, cancel).await,
                        hash_file(target, &theirs.path, sha, cancel).await,
                    ),
                    (Ok(Some(a)), Ok(Some(b))) if a == b
                )
            }
            (None, None) => false,
        }
    }

    /// Which of these folders of a location are skipped by a file in them,
    /// for a screen that offers to skip more (SPEC §6.15). A folder that
    /// cannot be asked about is not named.
    ///
    /// # Errors
    ///
    /// When the location does not exist or cannot be opened.
    pub async fn skipped_among(
        &self,
        location: LocationId,
        folders: &[String],
    ) -> Result<Vec<String>> {
        let location = self.inner.db.location(location)?;
        let store = self.inner.stores.open(&location).await?;
        let found: Vec<Option<String>> = stream::iter(folders.to_vec())
            .map(|dir| {
                let store = &store;
                async move { matches!(skipped_now(store, &dir).await, Ok(true)).then_some(dir) }
            })
            .buffered(AT_ONCE)
            .collect()
            .await;
        Ok(found.into_iter().flatten().collect())
    }

    /// Makes a sync with folders of its hub skipped from the start
    /// (SPEC §6.15): the files are written first, so no run can come
    /// between, and are taken away again if the sync is not made. Where the
    /// hub is read-only the folders are excluded in the database instead.
    ///
    /// # Errors
    ///
    /// As [`Engine::create_sync`] and [`Engine::skip_folder`]. Nothing is
    /// made then, and no file is left behind that this call wrote.
    pub async fn create_sync_skipping(
        &self,
        spec: &SyncSpec,
        targets: &[LocationId],
        skip: &[String],
    ) -> Result<SyncWithSkips> {
        let mut by_file = Vec::new();
        let mut by_exclusion = Vec::new();
        let mut written: Vec<Written> = Vec::new();
        self.check_folders(spec.hub_location_id, targets, None)?;
        let store = if skip.is_empty() {
            None
        } else {
            let hub = self.inner.db.location(spec.hub_location_id)?;
            Some(self.inner.stores.open(&hub).await?)
        };
        let mut failed = None;
        if let Some(store) = &store {
            for path in skip {
                match self.write_skip(spec.hub_location_id, store, path).await {
                    Ok(new) => {
                        written.extend(new);
                        by_file.push(path.clone());
                    }
                    Err(Error::Invalid {
                        code: "skip.read-only",
                        ..
                    }) => by_exclusion.push(path.clone()),
                    Err(error) => {
                        failed = Some(error);
                        break;
                    }
                }
            }
        }
        let made = match failed {
            Some(error) => Err(error),
            None => self.create_sync(spec, targets),
        };
        let created = match made {
            Ok(created) => created,
            Err(error) => {
                if let Some(store) = &store {
                    for file in written.iter().rev() {
                        self.put_back(spec.hub_location_id, store, file).await;
                    }
                }
                return Err(error);
            }
        };
        let (db, now) = (&self.inner.db, self.inner.clock.now());
        for path in &by_exclusion {
            db.add_exclusion(
                &NewExclusion {
                    sync_id: created.sync.id,
                    pair_id: None,
                    path: path.clone(),
                    kind: RowKind::Folder,
                    store_id: None,
                    kept_copies: false,
                },
                now,
            )?;
        }
        for path in &by_file {
            for pair in &created.pairs {
                db.note_skipped_folder(pair.id, Side::Hub, path, now)?;
            }
        }
        Ok(SyncWithSkips {
            created,
            by_file,
            by_exclusion,
        })
    }

    /// Undoes a file this call wrote, if it is still as it was written.
    async fn put_back(&self, location: LocationId, store: &Arc<dyn Store>, file: &Written) {
        let Ok(Some(entry)) = store.try_stat(&file.file).await else {
            return;
        };
        if !matches!(read_ignore(store, &entry).await, Ok(Some(text)) if text == file.now) {
            return;
        }
        let _ = match &file.before {
            None => sure::delete(store, &file.file).await,
            Some(text) => {
                self.put_text(location, store, &file.file, text, Some(&entry))
                    .await
            }
        };
    }
}

/// Whether a folder is skipped by a `.syncignore` in it, or in a folder
/// above it, now.
async fn skipped_now(store: &Arc<dyn Store>, dir: &str) -> Result<bool> {
    let mut at = Some(dir);
    while let Some(folder) = at {
        if let Some(entry) = store.try_stat(&file_in(folder)?).await?
            && read_ignore(store, &entry)
                .await?
                .is_some_and(|text| skips_everything(&text))
        {
            return Ok(true);
        }
        at = (!folder.is_empty()).then(|| split_parent(folder).0);
    }
    Ok(false)
}

fn unreadable() -> Error {
    Error::invalid(
        "skip.unreadable",
        "the folder has a .syncignore file that cannot be read",
    )
}

/// A store that refuses the write is one the file cannot be put on.
fn read_only(error: ferry_store::Error) -> Error {
    if matches!(error.kind(), ErrorKind::Permission | ErrorKind::Unsupported) {
        Error::invalid(
            "skip.read-only",
            format!("the folder cannot be written to: {error}"),
        )
    } else {
        error.into()
    }
}
