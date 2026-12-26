//! A folder of a store, as a store of its own (SPEC §6.21).

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::StreamExt;

use crate::ability::Abilities;
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp};
use crate::error::{Error, Result};
use crate::path::RelPath;
use crate::store::{
    Change, ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, Thumbnail, Usage,
    WriteOptions,
};

/// One folder of a store, presented as a whole store: every path given to
/// it is a path inside that folder, and every path it returns is too.
///
/// This is how a folder inside a vault is one side of a sync without the
/// sync learning where in the vault it is: the vault is unlocked once and
/// each of its folders that a sync uses is a `Subtree` of the one handle.
/// It is not a layer of [`stack`](super::stack): it goes outside whatever
/// the inner store already is, layers and all.
///
/// The folder need not exist yet. Reading it then answers `NotFound`, as
/// any missing folder does, and writing into it makes it where the store
/// makes folders as needed.
///
/// What it changes:
///
/// * `changes` keeps only what happened inside the folder.
/// * `probe` tests nothing: it would write its scratch folder at the top
///   of the *inner* store, which is not this store's to write in. It
///   reports the inner store's abilities as they stand.
/// * `usage` is the inner store's: space is not counted by folder.
#[derive(Debug)]
pub struct Subtree {
    inner: Arc<dyn Store>,
    root: RelPath,
}

impl Subtree {
    /// The folder `root` of `inner`. With the root of the store this is
    /// the store itself, less its probe.
    #[must_use]
    pub fn new(inner: Arc<dyn Store>, root: RelPath) -> Self {
        Self { inner, root }
    }

    /// The folder this store is, as a path in the store around it.
    #[must_use]
    pub fn root(&self) -> &RelPath {
        &self.root
    }

    fn outer(&self, path: &RelPath) -> RelPath {
        self.root.join_path(path)
    }

    /// An entry of the inner store as an entry of this one. `None` for
    /// one that is not inside the folder.
    fn inward(root: &RelPath, entry: Entry) -> Option<Entry> {
        let path = entry.path.strip_prefix(root)?;
        Some(entry.at(path))
    }

    /// An error of the inner store, naming the path as this store knows
    /// it.
    fn error(root: &RelPath, error: Error) -> Error {
        match error.path().and_then(|path| path.strip_prefix(root)) {
            Some(path) => error.with_path(&path),
            None => error,
        }
    }

    fn entries(&self, stream: EntryStream) -> EntryStream {
        let root = self.root.clone();
        Box::pin(stream.filter_map(move |entry| {
            let root = root.clone();
            async move {
                match entry {
                    Ok(entry) => Self::inward(&root, entry).map(Ok),
                    Err(error) => Some(Err(Self::error(&root, error))),
                }
            }
        }))
    }

    fn entry(&self, entry: Result<Entry>) -> Result<Entry> {
        match entry {
            Ok(entry) => Self::inward(&self.root, entry).ok_or_else(|| {
                Error::internal("the store answered with a path outside the folder asked for")
            }),
            Err(error) => Err(Self::error(&self.root, error)),
        }
    }

    fn done<T>(&self, result: Result<T>) -> Result<T> {
        result.map_err(|error| Self::error(&self.root, error))
    }
}

#[async_trait]
impl Store for Subtree {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let stream = self.done(self.inner.list(&self.outer(dir)).await)?;
        Ok(self.entries(stream))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        let stream = self.done(self.inner.walk(&self.outer(dir)).await)?;
        Ok(self.entries(stream))
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.entry(self.inner.stat(&self.outer(path)).await)
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let stream = self.done(self.inner.read(&self.outer(path), range).await)?;
        let root = self.root.clone();
        Ok(Box::pin(stream.map(move |chunk| {
            chunk.map_err(|error| Self::error(&root, error))
        })))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.entry(self.inner.write(&self.outer(path), body, options).await)
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.done(self.inner.create_dir(&self.outer(path)).await)
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        if path.is_root() && !self.root.is_root() {
            // The folder itself is the other store's to remove.
            return Err(
                Error::unsupported("a location's own folder is not deleted through it")
                    .with_path(path),
            );
        }
        self.done(self.inner.delete(&self.outer(path)).await)
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.entry(self.inner.rename(&self.outer(from), &self.outer(to)).await)
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.entry(self.inner.copy(&self.outer(from), &self.outer(to)).await)
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.entry(self.inner.set_modified(&self.outer(path), time).await)
    }

    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        let mut page = self.done(self.inner.changes(cursor).await)?;
        page.changes = std::mem::take(&mut page.changes)
            .into_iter()
            .filter_map(|change| match change {
                Change::Upserted(entry) => {
                    // Now outside the root. If it was inside before, the
                    // inner store may not know that (it reports where an
                    // item is, not always where it was), so the identity
                    // is passed on: whoever keeps a listing can tell.
                    let id = entry.store_id.clone();
                    Self::inward(&self.root, entry)
                        .map(Change::Upserted)
                        .or_else(|| id.map(|store_id| Change::Gone { store_id }))
                }
                Change::Removed { path, store_id } => {
                    let path = path.strip_prefix(&self.root)?;
                    Some(Change::Removed { path, store_id })
                }
                gone @ Change::Gone { .. } => Some(gone),
            })
            .collect();
        Ok(page)
    }

    async fn usage(&self) -> Result<Usage> {
        self.done(self.inner.usage().await)
    }

    async fn probe(&self) -> Result<ProbeReport> {
        Ok(ProbeReport::declared(self.inner.abilities()))
    }

    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        self.done(self.inner.thumbnail(&self.outer(path), pixels).await)
    }

    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        self.done(self.inner.direct_request(&self.outer(path), what).await)
    }
}
