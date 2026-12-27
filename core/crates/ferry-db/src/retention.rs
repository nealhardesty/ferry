//! Retention: what is kept, and for how long (ARCHITECTURE §8).

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::Result;
use crate::shares::SERVER_LOG_CAP;
use crate::types::{DAY_MS, RunId, UnixMillis};

/// How long history and caches are kept. [`RetentionPolicy::default`] is
/// the policy of the documents; tests shorten it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionPolicy {
    /// The per-file detail of a run is kept for this many of each sync's
    /// newest runs: 50 (SPEC §5.6).
    pub runs_with_items: u32,
    /// The one-line history of a run is kept for this many of each sync's
    /// newest runs: 1,000. A sync that runs every 15 minutes keeps about
    /// ten days of lines; a nightly one keeps years.
    pub runs: u32,
    /// Resolved conflicts are kept this many days: 30 (SPEC §6.7).
    pub resolved_conflict_days: u32,
    /// A cached listing is kept this many days since it was last used: 30.
    pub listing_cache_days: u32,
    /// The request log keeps this many lines: 1,000 (SPEC §12.3).
    pub server_log_rows: u32,
    /// A finished job stays in the Transfers sheet this many days: 7.
    pub finished_transfer_days: u32,
    /// A notice the app took is remembered this many days, so that the
    /// same thing is not said twice: 30.
    pub taken_notice_days: u32,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            runs_with_items: 50,
            runs: 1000,
            resolved_conflict_days: 30,
            listing_cache_days: 30,
            server_log_rows: SERVER_LOG_CAP,
            finished_transfer_days: 7,
            taken_notice_days: 30,
        }
    }
}

/// What a pruning removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneReport {
    /// Runs whose per-file detail was removed.
    pub runs_stripped: u64,
    /// Run items removed.
    pub run_items: u64,
    /// History lines removed.
    pub runs: u64,
    /// Resolved conflicts removed.
    pub conflicts: u64,
    /// Cached listings removed.
    pub listings: u64,
    /// Request-log lines removed.
    pub server_log_rows: u64,
    /// Recents removed, by the Recents settings.
    pub recents: u64,
    /// Finished transfers removed.
    pub transfers: u64,
    /// Notices the app took long ago, removed.
    pub notices: u64,
}

impl PruneReport {
    /// True when nothing was removed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl Db {
    /// Applies the retention policy of the documents. Call it at start-up
    /// and after each run; when there is nothing to remove it costs a few
    /// index probes.
    ///
    /// Never removed here: an open run or its items, an open conflict, a
    /// snapshot row, a trash record (trash expiry needs the files purged
    /// first: [`Db::expired_trash`]), or anything the user defined.
    ///
    /// # Errors
    ///
    /// If the database cannot be written. Nothing is removed then.
    pub fn prune(&self, now: UnixMillis) -> Result<PruneReport> {
        self.prune_with(&RetentionPolicy::default(), now)
    }

    /// [`Db::prune`] with a policy of the caller's.
    ///
    /// # Errors
    ///
    /// As [`Db::prune`].
    pub fn prune_with(&self, policy: &RetentionPolicy, now: UnixMillis) -> Result<PruneReport> {
        self.write(|tx| {
            let mut report = PruneReport::default();
            let days = |n: u32| now.saturating_sub(i64::from(n).saturating_mul(DAY_MS));

            // Per-file detail: the newest N ended runs of each sync keep
            // theirs. An open run is never stripped, whatever its age.
            let strip: Vec<RunId> = tx
                .prepare_cached(
                    "SELECT id FROM (SELECT id, items_pruned, ended_at, \
                     row_number() OVER (PARTITION BY sync_id ORDER BY id DESC) AS n FROM run) \
                     WHERE n > ?1 AND items_pruned = 0 AND ended_at IS NOT NULL",
                )?
                .query_map([policy.runs_with_items], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for run in strip {
                report.run_items +=
                    tx.prepare_cached("DELETE FROM run_item WHERE run_id = ?1")?.execute([run])? as u64;
                tx.prepare_cached("UPDATE run SET items_pruned = 1 WHERE id = ?1")?.execute([run])?;
                report.runs_stripped += 1;
            }

            // History lines beyond the cap. Conflicts, trash records and
            // issues that named the run keep their rows and lose the link.
            report.runs = tx.execute(
                "DELETE FROM run WHERE ended_at IS NOT NULL AND id IN (SELECT id FROM (SELECT id, \
                 row_number() OVER (PARTITION BY sync_id ORDER BY id DESC) AS n FROM run) WHERE n > ?1)",
                [policy.runs],
            )? as u64;

            report.conflicts = tx.execute(
                "DELETE FROM conflict WHERE state = 'resolved' AND resolved_at < ?1",
                [days(policy.resolved_conflict_days)],
            )? as u64;

            report.listings =
                tx.execute("DELETE FROM listing_cache WHERE used_at < ?1", [days(policy.listing_cache_days)])? as u64;

            report.server_log_rows = crate::shares::trim_server_log(tx, policy.server_log_rows)?;
            report.recents = crate::browse::enforce_recents_settings(tx)?;
            report.transfers =
                crate::transfers::clear_finished(tx, Some(days(policy.finished_transfer_days)))?
                    + crate::system_transfers::prune(tx, days(policy.finished_transfer_days))?;
            report.notices = crate::notices::prune(tx, days(policy.taken_notice_days))?;
            Ok(report)
        })
    }

    /// Removes every history line of a sync that ended before a time,
    /// with its per-file detail: "clear history". Open runs stay. Returns
    /// how many went.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_history(&self, sync: crate::SyncId, ended_before: UnixMillis) -> Result<u64> {
        self.write(|tx| {
            Ok(tx.execute(
                "DELETE FROM run WHERE sync_id = ?1 AND ended_at IS NOT NULL AND ended_at < ?2",
                params![sync, ended_before],
            )? as u64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browse::NewThumb;
    use crate::conflicts::{ConflictKind, ConflictResolution, NewConflict};
    use crate::runs::{ItemAction, ItemFilter, NewRunItem, RunResult, RunTrigger};
    use crate::settings::keys;
    use crate::shares::NewServerLogEntry;
    use crate::syncs::tests::fixture;
    use crate::transfers::{NewTransfer, TransferKind, TransferState};
    use crate::types::{EntryKind, PageRequest, SideState};

    #[test]
    fn an_empty_database_has_nothing_to_prune() {
        let db = Db::open_in_memory().unwrap();
        assert!(db.prune(1_000_000_000_000).unwrap().is_empty());
    }

    #[test]
    fn run_items_are_kept_for_the_last_fifty_runs_of_each_sync() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let other = {
            let hub = db
                .create_location(&crate::LocationSpec::device("h", "/h"), 1)
                .unwrap();
            db.create_sync(
                &crate::SyncSpec::new("o", hub.id, crate::SyncMode::Mirror),
                &[pair.target_location_id],
                1,
            )
            .unwrap()
        };
        let mut runs = Vec::new();
        for i in 0..60 {
            let run = db
                .start_run(sync.id, RunTrigger::Scheduled, i * 10)
                .unwrap();
            db.plan_items(
                run.id,
                &[
                    NewRunItem::new(pair.id, "a", ItemAction::Skip, None),
                    NewRunItem::new(pair.id, "b", ItemAction::Skip, None),
                ],
            )
            .unwrap();
            if i != 3 {
                db.finish_run(run.id, RunResult::Done, None, None, i * 10 + 1)
                    .unwrap();
            }
            runs.push(run.id);
        }
        // Another sync's few runs are not counted against this one's fifty.
        let other_run = db.start_run(other.0.id, RunTrigger::Manual, 1).unwrap();
        db.plan_items(
            other_run.id,
            &[NewRunItem::new(other.1[0].id, "x", ItemAction::Skip, None)],
        )
        .unwrap();
        db.finish_run(other_run.id, RunResult::Done, None, None, 2)
            .unwrap();

        let report = db.prune(1000).unwrap();
        assert_eq!(
            (report.runs_stripped, report.run_items, report.runs),
            (9, 18, 0)
        );
        let items = |run| {
            db.run_items(run, ItemFilter::default(), PageRequest::default())
                .unwrap()
                .items
                .len()
        };
        assert_eq!(
            (
                items(runs[0]),
                items(runs[9]),
                items(runs[10]),
                items(runs[59])
            ),
            (0, 0, 2, 2)
        );
        assert!(db.run(runs[0]).unwrap().items_pruned);
        assert!(!db.run(runs[10]).unwrap().items_pruned);
        assert_eq!(
            items(runs[3]),
            2,
            "an open run keeps its journal whatever its age"
        );
        assert_eq!(items(other_run.id), 1);
        assert_eq!(
            db.runs(sync.id, PageRequest::first(100))
                .unwrap()
                .items
                .len(),
            60,
            "the history lines stay"
        );

        assert!(
            db.prune(1000).unwrap().is_empty(),
            "pruning twice removes nothing more"
        );
        assert!(
            matches!(db.reopen_run(runs[0]), Err(crate::Error::Invalid(_))),
            "a stripped run cannot be resumed"
        );

        // The history cap, shortened for the test.
        let policy = RetentionPolicy {
            runs: 20,
            ..RetentionPolicy::default()
        };
        let report = db.prune_with(&policy, 1000).unwrap();
        assert_eq!(
            report.runs, 39,
            "sixty, less the twenty kept, less the open one"
        );
        assert!(db.run(runs[3]).is_ok());
        assert_eq!(
            db.runs(sync.id, PageRequest::first(100))
                .unwrap()
                .items
                .len(),
            21
        );

        assert_eq!(db.clear_history(sync.id, 571).unwrap(), 17);
        assert_eq!(
            db.runs(sync.id, PageRequest::first(100))
                .unwrap()
                .items
                .len(),
            4
        );
    }

    #[test]
    fn resolved_conflicts_go_after_thirty_days_and_open_ones_never() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        let raise = |path: &str| {
            let new = NewConflict::new(
                path,
                ConflictKind::BothChanged,
                SideState::default(),
                SideState::default(),
            );
            db.raise_conflict(pair.id, &new, None, 0).unwrap()
        };
        let (old, recent, open) = (raise("old"), raise("recent"), raise("open"));
        db.resolve_conflict(old, ConflictResolution::KeepBoth, DAY_MS)
            .unwrap();
        db.resolve_conflict(recent, ConflictResolution::KeepBoth, 10 * DAY_MS)
            .unwrap();

        assert_eq!(
            db.prune(31 * DAY_MS).unwrap().conflicts,
            0,
            "thirty days exactly is kept"
        );
        assert_eq!(db.prune(31 * DAY_MS + 1).unwrap().conflicts, 1);
        assert!(db.conflict(old).unwrap_err().is_not_found());
        assert!(db.conflict(recent).is_ok());
        assert_eq!(db.prune(10_000 * DAY_MS).unwrap().conflicts, 1);
        assert!(
            db.conflict(open).is_ok(),
            "an open conflict is never pruned"
        );
    }

    #[test]
    fn listings_go_thirty_days_after_last_use() {
        let db = Db::open_in_memory().unwrap();
        let (sync, _) = fixture(&db);
        let loc = sync.hub_location_id;
        db.put_listing(loc, "stale", b"x", 1, 0).unwrap();
        db.put_listing(loc, "used", b"x", 1, 0).unwrap();
        db.listing(loc, "used", 20 * DAY_MS).unwrap();
        let report = db.prune(40 * DAY_MS).unwrap();
        assert_eq!(report.listings, 1);
        assert!(db.listing(loc, "stale", 40 * DAY_MS).unwrap().is_none());
        assert!(db.listing(loc, "used", 40 * DAY_MS).unwrap().is_some());
    }

    #[test]
    fn the_log_recents_and_transfers_follow_their_caps() {
        let db = Db::open_in_memory().unwrap();
        let (sync, _) = fixture(&db);
        let loc = sync.hub_location_id;
        for i in 0..30 {
            db.log_request(&NewServerLogEntry {
                at: i,
                remote_addr: "::1".into(),
                share_id: None,
                share_name: None,
                method: "GET".into(),
                path: "/".into(),
                status: 200,
                bytes: 0,
            })
            .unwrap();
            db.record_recent(loc, &format!("f{i}"), EntryKind::File, i)
                .unwrap();
        }
        let done = db
            .enqueue_transfer(&NewTransfer::new(TransferKind::Copy, loc, vec![]), 0)
            .unwrap();
        let waiting = db
            .enqueue_transfer(&NewTransfer::new(TransferKind::Copy, loc, vec![]), 0)
            .unwrap();
        db.set_transfer_state(done.id, TransferState::Done, DAY_MS)
            .unwrap();
        db.put_thumb(
            &NewThumb {
                location_id: loc,
                path: "a".into(),
                version: "v".into(),
                size_class: 256,
                file_name: "t".into(),
                bytes: 1,
            },
            0,
        )
        .unwrap();

        // The user lowers the number of recents; pruning applies it.
        db.set_setting(&keys::RECENTS_FILES, &5, 0).unwrap();
        let policy = RetentionPolicy {
            server_log_rows: 10,
            ..RetentionPolicy::default()
        };
        let report = db.prune_with(&policy, 9 * DAY_MS).unwrap();
        assert_eq!(
            (report.server_log_rows, report.recents, report.transfers),
            (20, 15, 1)
        );
        assert_eq!(db.recents(None, 100).unwrap().len(), 5);
        assert!(
            db.transfer(waiting.id).is_ok(),
            "an unfinished job is never pruned"
        );
        assert_eq!(
            db.thumb_file_names().unwrap().len(),
            1,
            "thumbnails are evicted by size, not here"
        );

        // Switching recents off clears them.
        db.set_setting(&keys::RECENTS_ENABLED, &false, 0).unwrap();
        assert_eq!(db.prune(9 * DAY_MS).unwrap().recents, 5);
    }
}
