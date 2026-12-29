//! Files the system transfers by itself (ARCHITECTURE §9.4).
//!
//! On iOS a file can be handed to the system, which moves it while the
//! app is suspended. The engine's part is small and is all of the part
//! that could cost a file:
//!
//! * [`Engine::handoffs`] says which files could go that way: the copies
//!   of **new** files in a plan that no guard holds. A copy that would
//!   replace something is never one of them, because the system's request
//!   checks nothing before it writes.
//! * [`Engine::settle_handoff`] is what makes a file that arrived count.
//!   With the sync's locations held, as a run holds them, it looks at
//!   both files as they are now, and only when the source is still the
//!   file that was planned and the destination holds a file of its size
//!   does it make the snapshot row a copy makes. Anything else is "not
//!   verified": nothing is recorded, and the next run plans the file like
//!   any other.
//!
//! Nothing here knows what a request is. The caller gets requests from
//! the stores and gives them to the platform.

use std::sync::Arc;

use ferry_db::{PairId, Side, SnapshotChange, SnapshotEntry, SyncId};
use ferry_store::{
    Ability, Body, ByteStream, Entry, EntryKind, Precondition, RelPath, Store, StoreExt, Timestamp,
    WriteOptions,
};
use futures_util::{TryStreamExt, stream};

use super::Engine;
use super::apply::still;
use crate::error::Result;
use crate::plan::{Action, db_hash, side_state};
use crate::trigger::Environment;

/// A file a system transfer could carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    /// The pair it belongs to.
    pub pair: PairId,
    /// The path as the snapshot keys it.
    pub key: String,
    /// The side written to.
    pub to: Side,
    /// The file, on the other side, as the plan saw it.
    pub source: Entry,
    /// Where it goes. Nothing is there.
    pub dest: RelPath,
}

/// A file the system says it has transferred.
#[derive(Clone, Debug)]
pub struct HandoffClaim {
    /// The pair.
    pub pair: PairId,
    /// The path as the snapshot keys it.
    pub key: String,
    /// The side written to.
    pub to: Side,
    /// Where the file was read from, on the other side.
    pub source: RelPath,
    /// Where it was to go.
    pub dest: RelPath,
    /// The source's size as planned.
    pub size: u64,
    /// The source's modified time as planned.
    pub modified: Option<i64>,
    /// The source's version tag as planned.
    pub version: Option<String>,
    /// For a download: where the system left the bytes, as a store and a
    /// path in it. The engine puts them in place itself, as it would the
    /// bytes of a copy: to a path that must hold nothing, checked for
    /// size, with the source's time. `None` for an upload, which the
    /// system wrote to the destination directly.
    pub arrived: Option<(Arc<dyn Store>, RelPath)>,
}

/// How settling a claim ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// Both files are as they should be; `commit` was called with the
    /// snapshot row and this is what it answered.
    Recorded(bool),
    /// Not verified, and nothing recorded. The word says what was wrong:
    /// `source_changed`, `not_arrived`, `size_mismatch`,
    /// `content_mismatch`, `destination_taken`.
    Not(&'static str),
}

impl Engine {
    /// The files a system transfer could carry for this sync now: what a
    /// run would copy to a path that holds nothing, pair by pair, in the
    /// plan's order. Empty when a condition is unmet, a side cannot be
    /// reached, or a guard holds the plan: a plan that waits for a
    /// person's answer is not carried out behind their back (SPEC §6.9).
    /// Empty for a pair's first run too, which a run must make.
    ///
    /// Changes nothing.
    ///
    /// # Errors
    ///
    /// As [`Engine::preview`].
    pub async fn handoffs(&self, sync: SyncId, environment: &Environment) -> Result<Vec<Handoff>> {
        let mut out = Vec::new();
        for preview in self.preview(sync, environment).await? {
            let Ok(plan) = preview.plan else {
                continue;
            };
            // A first run is never carried this way, asked about or not
            // (SPEC §6.20, 29): its snapshot is not yet trusted and its
            // markers not yet written, and only a run can do either.
            if !plan.guards.is_empty() || plan.first_run {
                continue;
            }
            for item in plan.items {
                let Action::Copy {
                    to,
                    source,
                    dest,
                    replaces: None,
                } = item.action
                else {
                    continue;
                };
                if source.kind != EntryKind::File || source.size.is_none() {
                    continue;
                }
                out.push(Handoff {
                    pair: preview.pair,
                    key: item.key,
                    to,
                    source,
                    dest,
                });
            }
        }
        Ok(out)
    }

    /// Verifies a file the system says it transferred and, when it is all
    /// it should be, calls `commit` with the snapshot row a copy would
    /// have written. `commit` runs while the pair's locations are held,
    /// so no run of the sync is planning or applying at that moment.
    ///
    /// # Errors
    ///
    /// When the pair or its locations are gone, a store cannot be opened
    /// or read, or the database fails. Not being verified is not an
    /// error: it is [`Settled::Not`].
    pub async fn settle_handoff(
        &self,
        claim: &HandoffClaim,
        commit: impl FnOnce(SnapshotChange) -> Result<bool> + Send,
    ) -> Result<Settled> {
        let inner = &*self.inner;
        let pair = inner.db.pair(claim.pair)?;
        let sync = inner.db.sync(pair.sync_id)?;
        let hub_location = inner.db.location(sync.hub_location_id)?;
        let target_location = inner.db.location(pair.target_location_id)?;
        let _held = self.hold(&hub_location, std::slice::from_ref(&pair)).await;
        let hub = inner.stores.open(&hub_location).await?;
        let target = inner.stores.open(&target_location).await?;
        let (from, into) = match claim.to {
            Side::Target => (&hub, &target),
            Side::Hub => (&target, &hub),
        };

        // The source: still the file that was planned?
        let mut planned = Entry::new(claim.source.clone(), EntryKind::File);
        planned.size = Some(claim.size);
        planned.modified = claim.modified.map(Timestamp::from_millis);
        planned.version = claim.version.as_deref().map(ferry_store::Version::new);
        let Some(source) = from.try_stat(&claim.source).await? else {
            return Ok(Settled::Not("source_changed"));
        };
        if !still(&planned, &source) {
            return Ok(Settled::Not("source_changed"));
        }

        // A download: the bytes are beside the destination, not in it.
        if let Some((holding, at)) = &claim.arrived {
            let Some(arrived) = holding.try_stat(at).await? else {
                return Ok(Settled::Not("not_arrived"));
            };
            if arrived.kind != EntryKind::File || arrived.size != Some(claim.size) {
                return Ok(Settled::Not("size_mismatch"));
            }
            if into.try_stat(&claim.dest).await?.is_some() {
                // Something appeared there since the plan. It is not
                // replaced; the next run sees both and decides.
                return Ok(Settled::Not("destination_taken"));
            }
            let can = into.abilities();
            let body = {
                let holding = Arc::clone(holding);
                let at = at.clone();
                Body::restartable(move || {
                    let holding = Arc::clone(&holding);
                    let at = at.clone();
                    let opened: ByteStream = Box::pin(
                        stream::once(async move { holding.read(&at, None).await }).try_flatten(),
                    );
                    opened
                })
                .with_size(claim.size)
            };
            let mut options = WriteOptions::new().expect_size(claim.size);
            if can.has(Ability::WriteIfAbsent) {
                options = options.precondition(Precondition::Absent);
            }
            if let (true, Some(modified)) = (can.has(Ability::SetModified), source.modified) {
                options = options.modified(modified);
            }
            match into.write(&claim.dest, body, options).await {
                Ok(_) => {}
                Err(error) if error.kind() == ferry_store::ErrorKind::Conflict => {
                    return Ok(Settled::Not("destination_taken"));
                }
                Err(error) => return Err(error.into()),
            }
        }

        // The destination: a file of the source's size, and of its
        // content where both stores can say.
        let Some(written) = into.try_stat(&claim.dest).await? else {
            return Ok(Settled::Not("not_arrived"));
        };
        if written.kind != EntryKind::File || written.size != Some(claim.size) {
            return Ok(Settled::Not("size_mismatch"));
        }
        if let (Some(ours), Some(theirs)) = (&source.hash, &written.hash)
            && ours.algorithm == theirs.algorithm
            && ours.digest != theirs.digest
        {
            return Ok(Settled::Not("content_mismatch"));
        }

        let (hub_entry, target_entry) = match claim.to {
            Side::Target => (&source, &written),
            Side::Hub => (&written, &source),
        };
        let mut row = SnapshotEntry::file(
            claim.key.clone(),
            side_state(hub_entry),
            side_state(target_entry),
            inner.clock.now(),
        );
        if let Some(hash) = source.hash.as_ref().or(written.hash.as_ref()) {
            row = row.with_hash(db_hash(hash));
        }
        // What is kept of either listing no longer has this file.
        self.distrust(&hub_location);
        self.distrust(&target_location);
        Ok(Settled::Recorded(commit(SnapshotChange::Put(row))?))
    }
}
