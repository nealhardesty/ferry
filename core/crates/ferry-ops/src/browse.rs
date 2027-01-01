//! What Browse needs to show a folder (SPEC §16, §17.4).
//!
//! A list opens at once from the listing cache and is then checked against
//! the store in the background: stale-while-revalidate, with an event when
//! the check finishes (SPEC §16.4). Offline, the cached contents are what
//! there is, and the event says why.
//!
//! # The merged listing
//!
//! Inside a sync target, excluded items are shown in their place as
//! placeholders, and every row carries a sync mark (SPEC §6.16, §17.2).
//! That knowledge is the engine's, and this crate may not depend on the
//! engine (ARCHITECTURE §4). So the caller supplies it: `ferry-ffi` asks
//! the engine for the folder's [`Overlay`] and passes it in
//! [`ListRequest::overlay`]. This crate merges, sorts and pages; it never
//! writes anything for a placeholder.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering as Atomic};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use ferry_db::{
    EntryKind as DbKind, Favourite, FolderView, IconSize, LocationId, Recent, SortKey, ViewKind,
    keys,
};
use ferry_store::{
    CancelToken, Entry, EntryKind, Error, ErrorKind, RelPath, Result, Store, StoreId, Timestamp,
    Version, fold_name,
};
use futures_util::StreamExt;
use tokio::sync::mpsc;

use crate::error::{DbResultExt, OpsError, OpsResult, rel};
use crate::event::OpsEvent;
use crate::names::{fold_for_people, natural_cmp};
use crate::ops::Ops;
use crate::types::{Item, ItemKind, ItemRef, Mark, is_listable};

/// How a list is ordered (SPEC §17.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SortSpec {
    /// Name, date, size or kind.
    pub key: SortKey,
    /// Largest, newest or last first.
    pub descending: bool,
    /// Folders before files, whatever the direction.
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self {
            key: SortKey::Name,
            descending: false,
            folders_first: true,
        }
    }
}

/// A folder's view settings with every default filled in: what the folder
/// remembers, then what the location remembers, then Settings (SPEC §17.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedView {
    /// List, icons, tree or slideshow.
    pub view: ViewKind,
    /// The order.
    pub sort: SortSpec,
    /// The size of icons in the icon view.
    pub icon_size: IconSize,
    /// Whether hidden files are shown. Remembered for each location.
    pub show_hidden: bool,
}

/// Where a list's contents may come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListMode {
    /// Answer from the cache at once when the folder is cached, and check
    /// the store in the background. Ask the store first only when nothing
    /// is cached. The default (SPEC §16.4).
    #[default]
    CacheThenRefresh,
    /// Ask the store now and wait: pull to refresh. If the store cannot be
    /// asked and the folder is cached, the cached list comes back with
    /// [`Listing::refresh_error`] set.
    Refresh,
    /// Never ask the store.
    CacheOnly,
}

/// What the engine knows about one name in a sync target's folder
/// (SPEC §6.16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayEntry {
    /// The name, as the hub writes it.
    pub name: String,
    /// The mark to draw.
    pub mark: Mark,
    /// Set when the item is not on this side at all: what to show in its
    /// place, and where it really is.
    pub placeholder: Option<Placeholder>,
}

/// An item that is elsewhere, shown in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    /// File or folder.
    pub kind: ItemKind,
    /// Its size at the source.
    pub size: Option<u64>,
    /// Its modified time at the source.
    pub modified: Option<i64>,
    /// Where opening it goes.
    pub source: ItemRef,
}

/// The engine's view of one folder, supplied by the caller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlay {
    /// One entry for each name the engine has something to say about.
    pub entries: Vec<OverlayEntry>,
}

/// A request for one page of a folder.
#[derive(Clone, Debug)]
pub struct ListRequest {
    /// The location.
    pub location: LocationId,
    /// The folder. Empty for the root.
    pub path: String,
    /// The order, or `None` for what the folder remembers.
    pub sort: Option<SortSpec>,
    /// Whether hidden files are included, or `None` for what the location
    /// remembers.
    pub show_hidden: Option<bool>,
    /// Cache or store.
    pub mode: ListMode,
    /// Marks and placeholders for a sync target (SPEC §6.16).
    pub overlay: Option<Overlay>,
    /// The first row wanted.
    pub offset: u32,
    /// How many rows. Zero means all of them.
    pub limit: u32,
}

impl ListRequest {
    /// The whole folder, as it remembers being shown.
    #[must_use]
    pub fn new(location: LocationId, path: impl Into<String>) -> Self {
        Self {
            location,
            path: path.into(),
            sort: None,
            show_hidden: None,
            mode: ListMode::default(),
            overlay: None,
            offset: 0,
            limit: 0,
        }
    }

    /// One page of it.
    #[must_use]
    pub fn page(mut self, offset: u32, limit: u32) -> Self {
        self.offset = offset;
        self.limit = limit;
        self
    }

    /// In this order.
    #[must_use]
    pub fn sorted(mut self, sort: SortSpec) -> Self {
        self.sort = Some(sort);
        self
    }

    /// With or without hidden files.
    #[must_use]
    pub fn hidden(mut self, show: bool) -> Self {
        self.show_hidden = Some(show);
        self
    }

    /// From the cache, the store, or both.
    #[must_use]
    pub fn mode(mut self, mode: ListMode) -> Self {
        self.mode = mode;
        self
    }

    /// With the engine's marks and placeholders.
    #[must_use]
    pub fn overlay(mut self, overlay: Overlay) -> Self {
        self.overlay = Some(overlay);
        self
    }
}

/// One page of a folder, and what the list needs to know about the rest.
#[derive(Clone, Debug)]
pub struct Listing {
    /// The location.
    pub location: LocationId,
    /// The folder.
    pub path: String,
    /// The rows of this page, in order.
    pub items: Vec<Item>,
    /// Rows in the whole list, after hidden files were left out.
    pub total: u32,
    /// Where this page starts.
    pub offset: u32,
    /// Where the next page starts, when there is one.
    pub next_offset: Option<u32>,
    /// Hidden entries that were left out.
    pub hidden_count: u32,
    /// How many of those have a name a sync keeps for itself at the root
    /// of each side ([`ferry_store::own::is_sync_reserved_name`]): 0, 1
    /// or 2. Whether they are Ferry's is for whoever knows the syncs.
    pub hidden_reserved: u32,
    /// When the store was last asked for this folder, Unix milliseconds.
    pub listed_at: i64,
    /// The contents came from the cache, not from the store just now.
    pub from_cache: bool,
    /// The store is being asked in the background; a
    /// [`ListingRefreshed`](OpsEvent::ListingRefreshed) or
    /// [`ListingRefreshFailed`](OpsEvent::ListingRefreshFailed) follows.
    pub refreshing: bool,
    /// The store could not be asked just now and this is the cached list:
    /// the reason for the offline banner (SPEC §16.4).
    pub refresh_error: Option<OpsError>,
    /// How the list was ordered and filtered.
    pub view: ResolvedView,
}

// ------------------------------------------------------------------ state

/// Folders listed recently, kept decoded so that paging and re-sorting do
/// not go back to the database.
#[derive(Default)]
pub(crate) struct ListingState {
    memo: Mutex<Memo>,
    refreshing: Mutex<HashSet<(LocationId, String)>>,
    /// Goes up whenever a listing is dropped because its folder changed.
    /// A listing that was being fetched meanwhile may show the folder as
    /// it was, so it is handed to whoever asked and not kept.
    dropped: AtomicU64,
}

#[derive(Default)]
struct Memo {
    folders: HashMap<(LocationId, String), Held>,
    order: VecDeque<(LocationId, String)>,
}

#[derive(Clone)]
struct Held {
    entries: Arc<Vec<Entry>>,
    listed_at: i64,
    /// When this process last got the list from the store itself.
    fetched: Option<Instant>,
    sorted: Option<(SortSpec, bool, Arc<Sorted>)>,
}

struct Sorted {
    items: Vec<Item>,
    hidden_count: u32,
    hidden_reserved: u32,
}

const MEMO_FOLDERS: usize = 24;

impl Memo {
    fn get(&mut self, key: &(LocationId, String)) -> Option<Held> {
        let held = self.folders.get(key)?.clone();
        self.touch(key);
        Some(held)
    }

    fn touch(&mut self, key: &(LocationId, String)) {
        if let Some(at) = self.order.iter().position(|k| k == key) {
            self.order.remove(at);
        }
        self.order.push_back(key.clone());
    }

    fn put(&mut self, key: (LocationId, String), held: Held) {
        self.folders.insert(key.clone(), held);
        self.touch(&key);
        while self.order.len() > MEMO_FOLDERS {
            if let Some(old) = self.order.pop_front() {
                self.folders.remove(&old);
            }
        }
    }

    fn forget_one(&mut self, location: LocationId, dir: &str) {
        let key = (location, dir.to_owned());
        self.folders.remove(&key);
        self.order.retain(|k| *k != key);
    }

    fn forget(&mut self, location: LocationId, dir: &str) {
        let below = format!("{dir}/");
        self.folders.retain(|(loc, path), _| {
            *loc != location || !(dir.is_empty() || path == dir || path.starts_with(&below))
        });
        let folders = &self.folders;
        self.order.retain(|key| folders.contains_key(key));
    }
}

// ------------------------------------------------------------------ codec

const CODEC_TAG: &[u8; 4] = b"FLC1";

/// Packs a folder's entries for the `listing_cache` table. Names only: the
/// folder's own path is the row's key. Content hashes are not kept; a list
/// does not show them.
pub(crate) fn encode_listing(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + entries.len() * 48);
    out.extend_from_slice(CODEC_TAG);
    for entry in entries {
        let kind = match entry.kind {
            EntryKind::File => 0u8,
            EntryKind::Folder => 1,
            EntryKind::Link => 2,
            _ => 3,
        };
        let flags = kind
            | u8::from(entry.hidden) << 2
            | u8::from(entry.read_only) << 3
            | u8::from(entry.size.is_some()) << 4
            | u8::from(entry.modified.is_some()) << 5
            | u8::from(entry.version.is_some()) << 6
            | u8::from(entry.store_id.is_some()) << 7;
        out.push(flags);
        put_text(&mut out, entry.name());
        if let Some(size) = entry.size {
            out.extend_from_slice(&size.to_le_bytes());
        }
        if let Some(modified) = entry.modified {
            out.extend_from_slice(&modified.as_millis().to_le_bytes());
        }
        if let Some(version) = &entry.version {
            put_text(&mut out, version.as_str());
        }
        if let Some(id) = &entry.store_id {
            put_text(&mut out, id.as_str());
        }
    }
    out
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&text.as_bytes()[..len as usize]);
}

/// Unpacks a cached listing. `None` when the bytes are not ours or are
/// damaged: the cache can be lost at any time without harm
/// (ARCHITECTURE §8), so a bad row is simply not a hit.
pub(crate) fn decode_listing(dir: &RelPath, bytes: &[u8]) -> Option<Vec<Entry>> {
    let mut rest = bytes.strip_prefix(CODEC_TAG.as_slice())?;
    let mut entries = Vec::new();
    while let Some((&flags, tail)) = rest.split_first() {
        rest = tail;
        let kind = match flags & 0b11 {
            0 => EntryKind::File,
            1 => EntryKind::Folder,
            2 => EntryKind::Link,
            _ => EntryKind::Other,
        };
        let name = take_text(&mut rest)?;
        let path = dir.join(name).ok()?;
        let mut entry = Entry::new(path, kind)
            .with_hidden(flags & 1 << 2 != 0)
            .with_read_only(flags & 1 << 3 != 0);
        if flags & 1 << 4 != 0 {
            entry = entry.with_size(Some(u64::from_le_bytes(take_array(&mut rest)?)));
        }
        if flags & 1 << 5 != 0 {
            let millis = i64::from_le_bytes(take_array(&mut rest)?);
            entry = entry.with_modified(Some(Timestamp::from_millis(millis)));
        }
        if flags & 1 << 6 != 0 {
            entry = entry.with_version(Some(Version::new(take_text(&mut rest)?)));
        }
        if flags & 1 << 7 != 0 {
            entry = entry.with_store_id(Some(StoreId::new(take_text(&mut rest)?)));
        }
        entries.push(entry);
    }
    Some(entries)
}

fn take_array<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (head, tail) = rest.split_first_chunk::<N>()?;
    *rest = tail;
    Some(*head)
}

fn take_text<'a>(rest: &mut &'a [u8]) -> Option<&'a str> {
    let len = u32::from_le_bytes(take_array(rest)?) as usize;
    if rest.len() < len {
        return None;
    }
    let (head, tail) = rest.split_at(len);
    *rest = tail;
    std::str::from_utf8(head).ok()
}

// ---------------------------------------------------------------- sorting

struct SortRow {
    folder: bool,
    name: String,
    item: Item,
}

/// Orders rows as SPEC §17.4 says. Ties fall to the name and then to the
/// exact path, so the order is the same every time.
pub(crate) fn sort_items(items: Vec<Item>, sort: SortSpec) -> Vec<Item> {
    let mut rows: Vec<SortRow> = items
        .into_iter()
        .map(|item| SortRow {
            folder: item.is_folder(),
            name: fold_for_people(&item.name),
            item,
        })
        .collect();
    rows.sort_by(|a, b| compare_rows(a, b, sort));
    rows.into_iter().map(|row| row.item).collect()
}

fn compare_rows(a: &SortRow, b: &SortRow, sort: SortSpec) -> Ordering {
    if sort.folders_first && a.folder != b.folder {
        return b.folder.cmp(&a.folder);
    }
    let by_name = || natural_cmp(&a.name, &b.name).then_with(|| a.item.path.cmp(&b.item.path));
    let primary = match sort.key {
        SortKey::Name => Ordering::Equal,
        SortKey::Date => known_first(a.item.modified, b.item.modified),
        SortKey::Size => known_first(a.item.size, b.item.size),
        SortKey::Kind => a.item.extension.cmp(&b.item.extension),
    };
    let ordering = primary.then_with(by_name);
    if sort.descending {
        // An unknown date or size stays last in both directions.
        match (sort.key, primary) {
            (SortKey::Date, _) if a.item.modified.is_none() != b.item.modified.is_none() => {
                ordering
            }
            (SortKey::Size, _) if a.item.size.is_none() != b.item.size.is_none() => ordering,
            _ => ordering.reverse(),
        }
    } else {
        ordering
    }
}

fn known_first<T: Ord>(a: Option<T>, b: Option<T>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Lays an overlay over the rows that are really there (SPEC §6.16): a
/// name that exists gets its mark; a name that does not, and has a
/// placeholder, gets a row. Names are matched in one Unicode form
/// (SPEC §6.5).
pub(crate) fn merge_overlay(
    location: LocationId,
    dir: &RelPath,
    mut items: Vec<Item>,
    overlay: &Overlay,
) -> Vec<Item> {
    let key = |name: &str| fold_name(name, true, false);
    let index: HashMap<String, usize> = items
        .iter()
        .enumerate()
        .map(|(at, item)| (key(&item.name), at))
        .collect();
    for entry in &overlay.entries {
        if let Some(&at) = index.get(&key(&entry.name)) {
            items[at].mark = Some(entry.mark);
            continue;
        }
        let (Some(placeholder), Ok(path)) = (&entry.placeholder, dir.join(&entry.name)) else {
            continue;
        };
        let folder = placeholder.kind == ItemKind::Folder;
        items.push(Item {
            location,
            path: path.as_str().to_owned(),
            name: entry.name.clone(),
            kind: placeholder.kind,
            size: placeholder.size,
            modified: placeholder.modified,
            version: None,
            store_id: None,
            hidden: entry.name.starts_with('.'),
            read_only: true,
            extension: if folder {
                String::new()
            } else {
                crate::names::extension(&entry.name)
            },
            mark: Some(entry.mark),
            source: Some(placeholder.source.clone()),
            damaged: false,
        });
    }
    items
}

fn same_contents(a: &[Entry], b: &[Entry]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    fn by_path(entries: &[Entry]) -> Vec<&Entry> {
        let mut sorted: Vec<&Entry> = entries.iter().collect();
        sorted.sort_by(|x, y| x.path.as_str().cmp(y.path.as_str()));
        sorted
    }
    by_path(a)
        .into_iter()
        .zip(by_path(b))
        .all(|(x, y)| same_row(x, y))
}

fn same_row(a: &Entry, b: &Entry) -> bool {
    a.path == b.path
        && a.kind == b.kind
        && a.size == b.size
        && a.modified == b.modified
        && a.version == b.version
        && a.store_id == b.store_id
        && a.hidden == b.hidden
        && a.read_only == b.read_only
}

// -------------------------------------------------------------------- api

/// Listing folders.
impl Ops {
    /// One page of a folder (ARCHITECTURE §9.2: Browse, list and merged
    /// list).
    ///
    /// With the default [`ListMode`], a cached folder answers at once and
    /// is checked in the background; an event says when the check is done
    /// and whether anything changed.
    ///
    /// # Errors
    ///
    /// The store's error when the folder is not cached and cannot be
    /// listed: `NotFound`, `Unreachable`, `Auth`, `Locked`
    /// (SPEC §16.4 has a state for each).
    pub async fn list(&self, request: ListRequest) -> OpsResult<Listing> {
        let location = request.location;
        self.list_inner(request)
            .await
            .map_err(|error| OpsError::from(error).in_location(location))
    }

    async fn list_inner(&self, request: ListRequest) -> Result<Listing> {
        let dir = rel(&request.path)?;
        let key = (request.location, request.path.clone());
        let mut view = self.resolve_view(request.location, &request.path)?;
        if let Some(sort) = request.sort {
            view.sort = sort;
        }
        if let Some(show) = request.show_hidden {
            view.show_hidden = show;
        }

        let cached = self.held(&key, &dir)?;
        let mut refreshing = false;
        let mut refresh_error = None;
        let mut from_cache = true;
        let held = match (request.mode, cached) {
            (ListMode::CacheOnly, Some(held)) => held,
            (ListMode::CacheOnly, None) => {
                return Err(Error::not_found("this folder has not been listed yet").with_path(&dir));
            }
            (ListMode::CacheThenRefresh, Some(held)) => {
                let fresh = held
                    .fetched
                    .is_some_and(|at| at.elapsed() < self.inner.config.fresh_for);
                if !fresh && request.offset == 0 {
                    refreshing = self.refresh_in_background(request.location, dir.clone());
                }
                held
            }
            (ListMode::Refresh, Some(held)) => match self.fetch(request.location, &dir).await {
                Ok((fresh, _)) => {
                    from_cache = false;
                    fresh
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    self.forget_listing(request.location, &request.path);
                    return Err(error);
                }
                Err(error) => {
                    refresh_error = Some(OpsError::from(error).in_location(request.location));
                    held
                }
            },
            (_, None) => {
                from_cache = false;
                self.fetch(request.location, &dir).await?.0
            }
        };

        let sorted = self.sorted(&key, &held, &dir, view, request.overlay.as_ref());
        let total = u32::try_from(sorted.items.len()).unwrap_or(u32::MAX);
        let start = request.offset.min(total) as usize;
        let end = if request.limit == 0 {
            sorted.items.len()
        } else {
            (start + request.limit as usize).min(sorted.items.len())
        };
        Ok(Listing {
            location: request.location,
            path: request.path,
            items: sorted.items[start..end].to_vec(),
            total,
            offset: request.offset.min(total),
            next_offset: (end < sorted.items.len()).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
            hidden_count: sorted.hidden_count,
            hidden_reserved: sorted.hidden_reserved,
            listed_at: held.listed_at,
            from_cache,
            refreshing,
            refresh_error,
            view,
        })
    }

    /// Opens a folder that may be large or slow and hands its rows over as
    /// the store produces them, unsorted, so the first rows are on screen
    /// before the last have arrived (SPEC §23). When the stream ends the
    /// folder is cached, and [`Ops::list`] gives the sorted pages at once.
    ///
    /// # Errors
    ///
    /// The store's error when the folder cannot be opened at all.
    pub async fn open_listing(&self, location: LocationId, path: &str) -> OpsResult<ListingStream> {
        let dir = rel(path)?;
        let store = self.store(location).await?;
        let token = CancelToken::new();
        let mut stream = token.run(store.list(&dir)).await?;
        let (sender, receiver) = mpsc::channel(4);
        let ops = self.clone();
        let task_token = token.clone();
        tokio::spawn(async move {
            let mut all = Vec::new();
            let mut batch = Vec::new();
            let outcome = loop {
                // Take what is ready without waiting, so a fast store fills
                // a batch and a slow one still delivers its first rows.
                let next = if batch.is_empty() {
                    task_token.run(async { Ok(stream.next().await) }).await
                } else {
                    match futures_util::future::poll_immediate(stream.next()).await {
                        Some(next) => Ok(next),
                        None => {
                            let rows = std::mem::take(&mut batch);
                            if sender.send(Ok(rows)).await.is_err() {
                                break Err(Error::cancelled());
                            }
                            continue;
                        }
                    }
                };
                match next {
                    Ok(Some(Ok(entry))) => {
                        if is_listable(&entry) {
                            batch.push(Item::from_entry(location, &entry));
                            all.push(entry);
                        }
                        if batch.len() >= 500 {
                            let rows = std::mem::take(&mut batch);
                            if sender.send(Ok(rows)).await.is_err() {
                                break Err(Error::cancelled());
                            }
                        }
                    }
                    Ok(Some(Err(error))) | Err(error) => break Err(error),
                    Ok(None) => break Ok(()),
                }
            };
            match outcome {
                Ok(()) => {
                    if !batch.is_empty() {
                        let _ = sender.send(Ok(batch)).await;
                    }
                    let _ = ops.remember(location, &dir, all, None).await;
                }
                Err(error) if error.kind() == ErrorKind::Cancelled => {}
                Err(error) => {
                    let _ = sender.send(Err(OpsError::from(error))).await;
                }
            }
        });
        Ok(ListingStream { receiver, token })
    }

    /// One item's details, asked of the store now (ARCHITECTURE §9.2:
    /// Browse, stat).
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    pub async fn stat(&self, location: LocationId, path: &str) -> OpsResult<Item> {
        let store = self.store(location).await?;
        let entry = store.stat(&rel(path)?).await?;
        Ok(Item::from_entry(location, &entry))
    }

    /// Whether a folder can be shown without the store, and when the store
    /// was last asked. Lets a list decide between the cached contents and
    /// a blank spinner before it calls [`Ops::list`].
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn cached_at(&self, location: LocationId, path: &str) -> OpsResult<Option<i64>> {
        let dir = rel(path)?;
        Ok(self
            .held(&(location, path.to_owned()), &dir)?
            .map(|held| held.listed_at))
    }

    // ------------------------------------------------------- view settings

    /// A folder's view settings with the defaults filled in
    /// (ARCHITECTURE §9.2: Browse, folder view settings).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn view(&self, location: LocationId, path: &str) -> OpsResult<ResolvedView> {
        Ok(self.resolve_view(location, path)?)
    }

    /// What a folder itself remembers, with `None` where it follows the
    /// defaults.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn folder_view(&self, location: LocationId, path: &str) -> OpsResult<FolderView> {
        Ok(self.inner.db.folder_view(location, path)?)
    }

    /// Remembers a folder's view settings. A view with every field `None`
    /// forgets them.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn set_folder_view(
        &self,
        location: LocationId,
        path: &str,
        view: &FolderView,
    ) -> OpsResult<()> {
        self.inner
            .db
            .set_folder_view(location, path, view, self.now())?;
        self.forget_sorted(location, path);
        Ok(())
    }

    /// Remembers whether hidden files are shown in a location: one switch
    /// for each location (SPEC §17.4), kept with the root folder's view.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn set_show_hidden(&self, location: LocationId, show: bool) -> OpsResult<()> {
        let mut view = self.inner.db.folder_view(location, "")?;
        view.show_hidden = Some(show);
        self.inner
            .db
            .set_folder_view(location, "", &view, self.now())?;
        Ok(())
    }

    fn resolve_view(&self, location: LocationId, path: &str) -> Result<ResolvedView> {
        let db = &self.inner.db;
        let own = db.folder_view(location, path).store_err()?;
        let root = if path.is_empty() {
            own
        } else {
            db.folder_view(location, "").store_err()?
        };
        let default_view = db.setting(&keys::DEFAULT_VIEW).store_err()?;
        let default_icons = db.setting(&keys::ICON_SIZE).store_err()?;
        Ok(ResolvedView {
            view: own
                .view
                .or_else(|| ViewKind::parse(&default_view))
                .unwrap_or(ViewKind::List),
            sort: SortSpec {
                key: own.sort_key.unwrap_or(SortKey::Name),
                descending: own.sort_descending.unwrap_or(false),
                folders_first: match own.folders_first {
                    Some(first) => first,
                    None => db.setting(&keys::FOLDERS_FIRST).store_err()?,
                },
            },
            icon_size: own
                .icon_size
                .or_else(|| IconSize::parse(&default_icons))
                .unwrap_or(IconSize::Medium),
            show_hidden: match own.show_hidden.or(root.show_hidden) {
                Some(show) => show,
                None => db.setting(&keys::SHOW_HIDDEN).store_err()?,
            },
        })
    }

    // ------------------------------------------------- recents, favourites

    /// Notes that a file was opened or a folder visited, for Recents
    /// (SPEC §16.2). Returns `false` when Settings say not to keep it.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn note_recent(&self, location: LocationId, path: &str, folder: bool) -> OpsResult<bool> {
        let kind = if folder { DbKind::Folder } else { DbKind::File };
        Ok(self
            .inner
            .db
            .record_recent(location, path, kind, self.now())?)
    }

    /// Recently opened files and visited folders, newest first
    /// (ARCHITECTURE §9.2: Browse, recents). `folders`: `Some(true)` for
    /// folders only, `Some(false)` for files only. Nothing while Keep
    /// recents is off (SPEC §18): what was noted before is hidden, not
    /// erased.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn recents(&self, folders: Option<bool>, limit: u32) -> OpsResult<Vec<Recent>> {
        let kind = folders.map(|f| if f { DbKind::Folder } else { DbKind::File });
        if !self.inner.db.setting(&keys::RECENTS_ENABLED)? {
            return Ok(Vec::new());
        }
        Ok(self.inner.db.recents(kind, limit)?)
    }

    /// Takes one entry out of Recents.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn remove_recent(&self, location: LocationId, path: &str) -> OpsResult<bool> {
        Ok(self.inner.db.remove_recent(location, path)?)
    }

    /// Empties Recents.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_recents(&self) -> OpsResult<()> {
        Ok(self.inner.db.clear_recents()?)
    }

    /// Pins a folder or a file (ARCHITECTURE §9.2: Browse, favourites).
    /// The store is asked what it is, so a favourite is never made for
    /// something that is not there.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is at the path.
    pub async fn add_favourite(&self, location: LocationId, path: &str) -> OpsResult<Favourite> {
        let store = self.store(location).await?;
        let entry = store.stat(&rel(path)?).await?;
        let kind = if entry.is_folder() {
            DbKind::Folder
        } else {
            DbKind::File
        };
        let name = if path.is_empty() {
            self.inner.db.location(location)?.spec.name
        } else {
            entry.name().to_owned()
        };
        Ok(self
            .inner
            .db
            .add_favourite(location, path, kind, &name, self.now())?)
    }

    /// The favourites, in the order the user set.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn favourites(&self) -> OpsResult<Vec<Favourite>> {
        Ok(self.inner.db.favourites()?)
    }

    /// Whether a place is pinned.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn is_favourite(&self, location: LocationId, path: &str) -> OpsResult<bool> {
        Ok(self.inner.db.favourite_at(location, path)?.is_some())
    }

    /// Unpins a place.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn remove_favourite(&self, location: LocationId, path: &str) -> OpsResult<bool> {
        Ok(self.inner.db.remove_favourite(location, path)?)
    }

    /// Puts the favourites in a new order, by their IDs.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn reorder_favourites(&self, order: &[i64]) -> OpsResult<()> {
        Ok(self.inner.db.reorder_favourites(order)?)
    }

    // ------------------------------------------------------------ internals

    /// The folder's entries if this process or the database has them.
    fn held(&self, key: &(LocationId, String), dir: &RelPath) -> Result<Option<Held>> {
        if let Some(held) = self.memo().get(key) {
            return Ok(Some(held));
        }
        let Some(cached) = self
            .inner
            .db
            .listing(key.0, &key.1, self.now())
            .store_err()?
        else {
            return Ok(None);
        };
        let Some(entries) = decode_listing(dir, &cached.entries) else {
            return Ok(None);
        };
        let held = Held {
            entries: Arc::new(entries),
            listed_at: cached.listed_at,
            fetched: None,
            sorted: None,
        };
        self.memo().put(key.clone(), held.clone());
        Ok(Some(held))
    }

    /// Asks the store, and remembers the answer. The flag says whether the
    /// answer differs from what was held before.
    async fn fetch(&self, location: LocationId, dir: &RelPath) -> Result<(Held, bool)> {
        let asked = self.inner.listings.dropped.load(Atomic::Acquire);
        let store = self.store(location).await?;
        let (mut entries, stranded, unfinished) = list_folder(&*store, dir).await?;
        // A replace that was cut off between moving the old file aside and
        // putting the new one in leaves the old file under a hidden name
        // and nothing under its own. Whenever a folder is looked at and no
        // job is at work, such a file gets its name back: an interrupted
        // replace is then simply a replace that did not happen.
        //
        // A backup beside a file that has its name is what a finished
        // replace failed to clear away: the content the user asked to
        // replace. It is removed.
        if !stranded.is_empty() && !self.is_working() {
            let mut restored = false;
            for (backup, original) in stranded {
                match original {
                    Some(original) => restored |= store.rename(&backup, &original).await.is_ok(),
                    None => {
                        let _ = store.delete(&backup).await;
                    }
                }
            }
            if restored {
                entries = list_folder(&*store, dir).await?.0;
            }
        }
        // A temporary file a job was writing when it was cut off for
        // good (the app killed, the store gone, the job never resumed)
        // has nobody left to remove it, and no list shows it. Once it is
        // a day old it is removed here: the age SPEC §6.6 gives a sync's.
        // A day, because the job may be another device's, still at work
        // on a large file: a file being written is not a day old.
        if !unfinished.is_empty() && !self.is_working() {
            let now = self.now();
            for (path, modified) in unfinished {
                if modified.is_some_and(|at| now.saturating_sub(at.as_millis()) > TEMP_MAX_AGE_MS) {
                    let _ = store.delete(&path).await;
                }
            }
        }
        self.remember(location, dir, entries, Some(asked)).await
    }

    /// Keeps a folder's entries. `asked`: the count of dropped listings
    /// when the store was asked. If a listing was dropped since, a job
    /// changed some folder while this one was being read, and what was
    /// read may be from before the change: it is returned and not kept,
    /// so the next list asks the store again.
    async fn remember(
        &self,
        location: LocationId,
        dir: &RelPath,
        entries: Vec<Entry>,
        asked: Option<u64>,
    ) -> Result<(Held, bool)> {
        let key = (location, dir.as_str().to_owned());
        let raced = |ops: &Self| {
            asked.is_some_and(|asked| ops.inner.listings.dropped.load(Atomic::Acquire) != asked)
        };
        if raced(self) {
            let held = Held {
                entries: Arc::new(entries),
                listed_at: self.now(),
                fetched: None,
                sorted: None,
            };
            return Ok((held, true));
        }
        let before = self.memo().folders.get(&key).cloned();
        let changed = match &before {
            Some(held) => !same_contents(&held.entries, &entries),
            None => match self.inner.db.listing(location, dir.as_str(), self.now()) {
                Ok(Some(cached)) => decode_listing(dir, &cached.entries)
                    .is_none_or(|old| !same_contents(&old, &entries)),
                _ => true,
            },
        };
        let now = self.now();
        let entries = Arc::new(entries);
        // Proportional to the folder: off the async threads
        // (ARCHITECTURE §8, "Sharing it between threads").
        let db = self.inner.db.clone();
        let to_store = Arc::clone(&entries);
        let path = key.1.clone();
        let written = tokio::task::spawn_blocking(move || {
            let bytes = encode_listing(&to_store);
            let count = u32::try_from(to_store.len()).unwrap_or(u32::MAX);
            db.put_listing(location, &path, &bytes, count, now)
        })
        .await;
        // A cache that cannot be written is not a failed listing.
        drop(written);
        let held = Held {
            entries,
            listed_at: now,
            fetched: Some(Instant::now()),
            sorted: None,
        };
        if raced(self) {
            // Dropped while the cache was being written: the row just
            // written may be the stale one.
            let _ = self.inner.db.drop_listing(location, &key.1);
            return Ok((
                Held {
                    fetched: None,
                    ..held
                },
                true,
            ));
        }
        self.memo().put(key, held.clone());
        Ok((held, changed))
    }

    /// Starts a background check of a cached folder unless one is running.
    /// Returns whether a check is now under way.
    fn refresh_in_background(&self, location: LocationId, dir: RelPath) -> bool {
        let key = (location, dir.as_str().to_owned());
        {
            let mut refreshing = self
                .inner
                .listings
                .refreshing
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !refreshing.insert(key.clone()) {
                return true;
            }
        }
        let ops = self.clone();
        tokio::spawn(async move {
            let outcome = ops.fetch(location, &dir).await;
            ops.inner
                .listings
                .refreshing
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&key);
            match outcome {
                Ok((_, changed)) => ops.emit(OpsEvent::ListingRefreshed {
                    location,
                    path: key.1,
                    changed,
                }),
                Err(error) => {
                    if error.kind() == ErrorKind::NotFound {
                        // The folder is gone: the cached list is now a lie.
                        ops.forget_listing(location, &key.1);
                    }
                    ops.emit(OpsEvent::ListingRefreshFailed {
                        location,
                        path: key.1,
                        error: OpsError::from(error).in_location(location),
                    });
                }
            }
        });
        true
    }

    fn sorted(
        &self,
        key: &(LocationId, String),
        held: &Held,
        dir: &RelPath,
        view: ResolvedView,
        overlay: Option<&Overlay>,
    ) -> Arc<Sorted> {
        if overlay.is_none()
            && let Some((sort, hidden, sorted)) = &held.sorted
            && *sort == view.sort
            && *hidden == view.show_hidden
        {
            return Arc::clone(sorted);
        }
        let mut items: Vec<Item> = held
            .entries
            .iter()
            .map(|entry| Item::from_entry(key.0, entry))
            .collect();
        if let Some(overlay) = overlay {
            items = merge_overlay(key.0, dir, items, overlay);
        }
        let before = items.len();
        let mut hidden_reserved = 0_u32;
        if !view.show_hidden {
            items.retain(|item| {
                if item.hidden && ferry_store::own::is_sync_reserved_name(&item.name) {
                    hidden_reserved += 1;
                }
                !item.hidden
            });
        }
        let hidden_count = u32::try_from(before - items.len()).unwrap_or(u32::MAX);
        let sorted = Arc::new(Sorted {
            items: sort_items(items, view.sort),
            hidden_count,
            hidden_reserved,
        });
        if overlay.is_none() {
            let mut memo = self.memo();
            if let Some(slot) = memo.folders.get_mut(key)
                && Arc::ptr_eq(&slot.entries, &held.entries)
            {
                slot.sorted = Some((view.sort, view.show_hidden, Arc::clone(&sorted)));
            }
        }
        sorted
    }

    fn memo(&self) -> std::sync::MutexGuard<'_, Memo> {
        self.inner
            .listings
            .memo
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn forget_sorted(&self, location: LocationId, path: &str) {
        if let Some(held) = self.memo().folders.get_mut(&(location, path.to_owned())) {
            held.sorted = None;
        }
    }

    /// Drops what is cached for a folder and everything below it, in
    /// memory and in the database. Called when an operation changed it.
    pub(crate) fn forget_listing(&self, location: LocationId, path: &str) {
        self.inner.listings.dropped.fetch_add(1, Atomic::AcqRel);
        self.memo().forget(location, path);
        let _ = self.inner.db.drop_listings(location, path);
    }

    /// Drops what is cached for one folder, and for the folders below it
    /// when `below` is set, without announcing anything. For whoever
    /// changed the folder by another road than this crate (a sync run):
    /// the next [`Ops::list`] of it asks the store.
    pub fn forget_folder(&self, location: LocationId, path: &str, below: bool) {
        if below {
            self.forget_listing(location, path);
        } else {
            self.inner.listings.dropped.fetch_add(1, Atomic::AcqRel);
            self.memo().forget_one(location, path);
            let _ = self.inner.db.drop_listing(location, path);
        }
        self.inner.stores.folder_changed(location, path, below);
    }

    /// The cached entries of every cached folder at or below `dir`, for
    /// search (SPEC §9.4: "folders already in the listing cache answer
    /// first").
    pub(crate) fn cached_below(
        &self,
        location: LocationId,
        dir: &RelPath,
    ) -> Result<Vec<(RelPath, Vec<Entry>)>> {
        let now = self.now();
        let mut found = Vec::new();
        for (path, _) in self
            .inner
            .db
            .cached_folders(location, dir.as_str())
            .store_err()?
        {
            let Ok(folder) = RelPath::new(&path) else {
                continue;
            };
            let Ok(Some(cached)) = self.inner.db.listing(location, &path, now) else {
                continue;
            };
            if let Some(entries) = decode_listing(&folder, &cached.entries) {
                found.push((folder, entries));
            }
        }
        Ok(found)
    }
}

/// How old a job's temporary file must be before a listing removes it
/// (SPEC §9.7): a day, as for a sync's (SPEC §6.6).
const TEMP_MAX_AGE_MS: i64 = 24 * 60 * 60 * 1000;

/// What [`list_folder`] finds: the entries to show; the backups a cut-off
/// replace left behind, each with its own name when that name is free and
/// `None` when it is taken; and the temporary files of jobs, each with
/// its modified time.
type Listed = (
    Vec<Entry>,
    Vec<(RelPath, Option<RelPath>)>,
    Vec<(RelPath, Option<Timestamp>)>,
);

/// Lists one folder, leaving out Ferry's own temporary files.
pub(crate) async fn list_folder(store: &dyn Store, dir: &RelPath) -> Result<Listed> {
    let mut stream = store.list(dir).await?;
    let mut entries = Vec::new();
    let mut backups = Vec::new();
    let mut unfinished = Vec::new();
    while let Some(entry) = stream.next().await {
        let entry = entry?;
        if is_listable(&entry) {
            entries.push(entry);
        } else if entry.is_file() && crate::names::backed_up_name(entry.name()).is_some() {
            backups.push(entry.path);
        } else if entry.is_file() && crate::names::is_job_temp(entry.name()) {
            unfinished.push((entry.path, entry.modified));
        }
    }
    let mut stranded = Vec::new();
    for backup in backups {
        let Some(original) = crate::names::backed_up_name(backup.name()) else {
            continue;
        };
        let taken = entries.iter().any(|entry| entry.name() == original)
            || stranded.iter().any(|(_, to): &(_, Option<RelPath>)| {
                to.as_ref().is_some_and(|to| to.name() == original)
            });
        let original = if taken { None } else { dir.join(original).ok() };
        stranded.push((backup, original));
    }
    Ok((entries, stranded, unfinished))
}

/// A folder arriving in batches ([`Ops::open_listing`]).
#[derive(Debug)]
pub struct ListingStream {
    receiver: mpsc::Receiver<OpsResult<Vec<Item>>>,
    token: CancelToken,
}

impl ListingStream {
    /// The next rows, in the order the store produced them. `None` when
    /// the folder is complete.
    ///
    /// # Errors
    ///
    /// The store's error, after which the stream has ended.
    pub async fn next_batch(&mut self) -> OpsResult<Option<Vec<Item>>> {
        self.receiver.recv().await.transpose()
    }

    /// Stops listing. Dropping the stream does the same.
    pub fn cancel(&self) {
        self.token.cancel();
    }
}

impl Drop for ListingStream {
    fn drop(&mut self) {
        self.token.cancel();
    }
}
