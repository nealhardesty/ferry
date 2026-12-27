//! Layer 1: name rules (ARCHITECTURE §6.4, SPEC §6.5).

use std::sync::Arc;

use async_trait::async_trait;

use crate::ability::{Abilities, NameRules};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp};
use crate::error::{Error, Reason, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, Thumbnail, Usage,
    WriteOptions,
};

/// Refuses to create a name the store cannot hold.
///
/// **Ferry never rewrites a name to make it fit** (SPEC §6.5). A write,
/// `create_dir`, or the destination of a `rename` or `copy` whose path
/// breaks the store's [`NameRules`] fails as `Unsupported` with
/// [`Reason::Name`], carrying the exact [`NameViolation`](crate::NameViolation)
/// and the path, before anything is sent. The
/// engine skips the file and reports it once.
///
/// Looking is never refused: a file that already has such a name can be
/// listed, read, renamed *away* and deleted.
#[derive(Debug)]
pub struct Names {
    inner: Arc<dyn Store>,
    rules: Option<NameRules>,
}

impl Names {
    /// Wraps `inner`. With `rules` `None`, the rules are the ones the store
    /// declares in its abilities.
    #[must_use]
    pub fn new(inner: Arc<dyn Store>, rules: Option<NameRules>) -> Self {
        Self { inner, rules }
    }

    fn rules(&self) -> NameRules {
        self.rules.unwrap_or_else(|| self.inner.abilities().names)
    }

    fn check(&self, path: &RelPath) -> Result<()> {
        self.rules().check_path(path).map_err(|violation| {
            Error::unsupported("the store cannot hold this name")
                .with_reason(Reason::Name(violation))
                .with_path(path)
        })
    }
}

#[async_trait]
impl Store for Names {
    fn abilities(&self) -> Abilities {
        self.inner.abilities().with_names(self.rules())
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.list(dir).await
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.walk(dir).await
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.inner.stat(path).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        self.inner.read(path, range).await
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.check(path)?;
        self.inner.write(path, body, options).await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.check(path)?;
        self.inner.create_dir(path).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.inner.delete(path).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.check(to)?;
        self.inner.rename(from, to).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.check(to)?;
        self.inner.copy(from, to).await
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.inner.set_modified(path, time).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.inner.changes(cursor).await
    }
    async fn usage(&self) -> Result<Usage> {
        self.inner.usage().await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        // The probe writes odd names on purpose, to learn the rules. It
        // must reach the store unfiltered.
        let mut report = self.inner.probe().await?;
        if let Some(rules) = self.rules {
            report.abilities.names = report.abilities.names.intersect(&rules);
        }
        Ok(report)
    }
    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        self.inner.thumbnail(path, pixels).await
    }

    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        if matches!(what, Direct::Upload { .. }) {
            self.check(path)?;
        }
        self.inner.direct_request(path, what).await
    }
}
