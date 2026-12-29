//! What the app should tell the user about: `notice`.
//!
//! The core decides what deserves a notification (SPEC §21.4) when it
//! happens, which is often while the app has no screen. A row is written
//! once for each thing worth saying, and handed to the app once
//! ([`Db::take_notices`]), so a notification is shown at most once however
//! often the core is restarted in between.
//!
//! "The same thing" is the pair of `kind` and `subject`. The caller spells
//! the subject so that saying it twice is the same row: a run by its ID, an
//! overdue sync by the firing it missed, a locked vault by the day.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::Result;
use crate::types::{
    Cols, ConnectionId, NoticeId, RepoId, RunId, SyncId, UnixMillis, VaultId, text_enum,
};

text_enum!(
    /// What a notice says (SPEC §21.4).
    NoticeKind {
        /// A scheduled sync is overdue.
        Overdue => "overdue",
        /// A run stopped at a guard and waits for approval.
        NeedsApproval => "needs_approval",
        /// A run raised conflicts.
        Conflict => "conflict",
        /// A run failed.
        RunFailed => "run_failed",
        /// A connection needs sign-in.
        NeedsSignIn => "needs_sign_in",
        /// A sync is waiting for a locked vault.
        LockedVault => "locked_vault",
        /// A run finished normally.
        RunFinished => "run_finished",
        /// A repository's sync by itself needs a person (SPEC §11.2).
        RepoAttention => "repo_attention",
    }
);

/// A notice to raise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewNotice {
    /// What it says.
    pub kind: NoticeKind,
    /// What it is about, spelt so that the same thing is the same text.
    pub subject: String,
    /// The sync, when it is about one.
    pub sync_id: Option<SyncId>,
    /// The run, when it is about one.
    pub run_id: Option<RunId>,
    /// The connection, when it is about one.
    pub connection_id: Option<ConnectionId>,
    /// The vault, when it is about one.
    pub vault_id: Option<VaultId>,
    /// The repository, when it is about one.
    pub repo_id: Option<RepoId>,
    /// A code: the waiting reason, the guard, the error. Never a file
    /// name (SPEC §14.4).
    pub detail: Option<String>,
    /// How many: conflicts raised, files moved.
    pub count: u64,
}

impl NewNotice {
    /// A notice of a kind about a subject, with nothing else said.
    #[must_use]
    pub fn new(kind: NoticeKind, subject: impl Into<String>) -> Self {
        Self {
            kind,
            subject: subject.into(),
            sync_id: None,
            run_id: None,
            connection_id: None,
            vault_id: None,
            repo_id: None,
            detail: None,
            count: 0,
        }
    }

    /// About this sync.
    #[must_use]
    pub fn of_sync(mut self, sync: SyncId) -> Self {
        self.sync_id = Some(sync);
        self
    }

    /// About this run.
    #[must_use]
    pub fn of_run(mut self, run: RunId) -> Self {
        self.run_id = Some(run);
        self
    }

    /// With a code.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// With a count.
    #[must_use]
    pub fn with_count(mut self, count: u64) -> Self {
        self.count = count;
        self
    }
}

/// A notice as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// The row.
    pub id: NoticeId,
    /// What it says.
    pub kind: NoticeKind,
    /// What it is about.
    pub subject: String,
    /// The sync, when it is about one.
    pub sync_id: Option<SyncId>,
    /// The run, when it is about one.
    pub run_id: Option<RunId>,
    /// The connection, when it is about one.
    pub connection_id: Option<ConnectionId>,
    /// The vault, when it is about one.
    pub vault_id: Option<VaultId>,
    /// The repository, when it is about one.
    pub repo_id: Option<RepoId>,
    /// A code.
    pub detail: Option<String>,
    /// How many.
    pub count: u64,
    /// When it was raised.
    pub raised_at: UnixMillis,
    /// When the app took it. `None` while it waits.
    pub taken_at: Option<UnixMillis>,
}

const COLUMNS: &str = "id, kind, subject, sync_id, run_id, connection_id, vault_id, detail, count, \
                       raised_at, taken_at, repo_id";

fn notice_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Notice> {
    let mut c = Cols::new(row);
    Ok(Notice {
        id: c.get()?,
        kind: c.get()?,
        subject: c.get()?,
        sync_id: c.get()?,
        run_id: c.get()?,
        connection_id: c.get()?,
        vault_id: c.get()?,
        detail: c.get()?,
        count: c.get()?,
        raised_at: c.get()?,
        taken_at: c.get()?,
        repo_id: c.get()?,
    })
}

/// Notices.
impl Db {
    /// Raises a notice, unless one of the same kind about the same
    /// subject was raised before, taken or not. Returns the new row, or
    /// `None` when it had been said already.
    ///
    /// # Errors
    ///
    /// If the database cannot be written, or the notice names a sync
    /// that does not exist.
    pub fn raise_notice(&self, notice: &NewNotice, now: UnixMillis) -> Result<Option<Notice>> {
        self.write(|tx| {
            let added = tx
                .prepare_cached(
                    "INSERT INTO notice (kind, subject, sync_id, run_id, connection_id, vault_id, \
                     detail, count, raised_at, repo_id) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
                     ON CONFLICT (kind, subject) DO NOTHING",
                )?
                .execute(params![
                    notice.kind,
                    notice.subject,
                    notice.sync_id,
                    notice.run_id,
                    notice.connection_id,
                    notice.vault_id,
                    notice.detail,
                    notice.count,
                    now,
                    notice.repo_id
                ])?;
            if added == 0 {
                return Ok(None);
            }
            let id = tx.last_insert_rowid();
            Ok(Some(tx.query_row(
                &format!("SELECT {COLUMNS} FROM notice WHERE id = ?1"),
                [id],
                notice_row,
            )?))
        })
    }

    /// Hands over the notices that wait, oldest first, and marks them
    /// taken in the same transaction: a notice is returned by exactly one
    /// call, ever.
    ///
    /// # Errors
    ///
    /// If the database cannot be written. Nothing is taken then.
    pub fn take_notices(&self, limit: u32, now: UnixMillis) -> Result<Vec<Notice>> {
        self.write(|tx| {
            let mut notices: Vec<Notice> = tx
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM notice WHERE taken_at IS NULL ORDER BY id LIMIT ?1"
                ))?
                .query_map([limit.max(1)], notice_row)?
                .collect::<rusqlite::Result<_>>()?;
            for notice in &mut notices {
                tx.prepare_cached("UPDATE notice SET taken_at = ?2 WHERE id = ?1")?
                    .execute(params![notice.id, now])?;
                notice.taken_at = Some(now);
            }
            Ok(notices)
        })
    }

    /// The notices that wait, oldest first, without taking them.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn waiting_notices(&self) -> Result<Vec<Notice>> {
        self.read(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM notice WHERE taken_at IS NULL ORDER BY id"
            ))?
            .query_map([], notice_row)?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Takes back what was not yet shown about a repository: it is in
    /// order again.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn withdraw_repo_notices(&self, repo: RepoId) -> Result<u64> {
        self.write(|tx| {
            let n = tx.execute(
                "DELETE FROM notice WHERE repo_id = ?1 AND taken_at IS NULL",
                [repo],
            )?;
            Ok(u64::try_from(n).unwrap_or(u64::MAX))
        })
    }

    /// Withdraws a sync's waiting notices of one kind: what they said is
    /// no longer so (an overdue sync has run). Taken ones stay, so the
    /// same subject is not raised again. Returns how many went.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn withdraw_notices(&self, kind: NoticeKind, sync: SyncId) -> Result<u64> {
        self.write(|tx| {
            Ok(tx.execute(
                "DELETE FROM notice WHERE kind = ?1 AND sync_id = ?2 AND taken_at IS NULL",
                params![kind, sync],
            )? as u64)
        })
    }
}

/// Removes notices taken before a time. Waiting ones are never removed.
pub(crate) fn prune(tx: &rusqlite::Transaction<'_>, taken_before: UnixMillis) -> Result<u64> {
    Ok(tx.execute(
        "DELETE FROM notice WHERE taken_at IS NOT NULL AND taken_at < ?1",
        [taken_before],
    )? as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syncs::tests::fixture;

    fn sync_with_pair() -> (Db, SyncId, crate::PairId) {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        (db, sync.id, pair.id)
    }

    #[test]
    fn a_notice_is_raised_once_and_taken_once() {
        let (db, sync, _) = sync_with_pair();
        let overdue = NewNotice::new(NoticeKind::Overdue, "sync:1:owed:500")
            .of_sync(sync)
            .with_detail("not_on_wifi");
        let first = db.raise_notice(&overdue, 10).unwrap().unwrap();
        assert_eq!(first.detail.as_deref(), Some("not_on_wifi"));
        assert_eq!(db.raise_notice(&overdue, 11).unwrap(), None, "said already");
        let other = NewNotice::new(NoticeKind::NeedsApproval, "run:7")
            .of_sync(sync)
            .of_run(RunId(7))
            .with_count(3);
        db.raise_notice(&other, 12).unwrap().unwrap();
        assert_eq!(db.waiting_notices().unwrap().len(), 2);

        let one = db.take_notices(1, 20).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].id, one[0].taken_at), (first.id, Some(20)));
        let rest = db.take_notices(10, 21).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(
            (rest[0].kind, rest[0].count),
            (NoticeKind::NeedsApproval, 3)
        );
        assert!(
            db.take_notices(10, 22).unwrap().is_empty(),
            "each only once"
        );
        // Taken, it still stops the same thing being said again.
        assert_eq!(db.raise_notice(&overdue, 23).unwrap(), None);
    }

    #[test]
    fn a_waiting_notice_can_be_withdrawn_and_old_taken_ones_are_pruned() {
        let (db, sync, _) = sync_with_pair();
        let a = NewNotice::new(NoticeKind::Overdue, "a").of_sync(sync);
        let b = NewNotice::new(NoticeKind::Overdue, "b").of_sync(sync);
        db.raise_notice(&a, 1).unwrap();
        db.take_notices(10, 2).unwrap();
        db.raise_notice(&b, 3).unwrap();
        assert_eq!(db.withdraw_notices(NoticeKind::Overdue, sync).unwrap(), 1);
        assert!(db.waiting_notices().unwrap().is_empty());
        assert_eq!(db.raise_notice(&a, 4).unwrap(), None, "the taken one stays");

        let policy = crate::RetentionPolicy::default();
        let later = 2 + i64::from(policy.taken_notice_days) * crate::DAY_MS + 1;
        assert_eq!(db.prune(later).unwrap().notices, 1);
        assert!(db.raise_notice(&a, later).unwrap().is_some());
    }

    #[test]
    fn a_notice_goes_with_its_sync() {
        let (db, sync, _) = sync_with_pair();
        db.raise_notice(
            &NewNotice::new(NoticeKind::RunFailed, "run:1").of_sync(sync),
            1,
        )
        .unwrap();
        db.delete_sync(sync).unwrap();
        assert!(db.waiting_notices().unwrap().is_empty());
    }
}
