//! Git working copies: `repo`.
//!
//! A repository is a location like any other (SPEC §11): the working copy
//! is a device location, and this row adds what git needs to know about
//! it. Used from phase 5; the table exists from schema 1.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::accounts::changed_one;
use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{AccountId, AsJson, Cols, LocationId, RepoId, UnixMillis, text_enum};

text_enum!(
    /// When a repository syncs by itself (SPEC §11.3). Off by default.
    AutoSync {
        /// Only when the Sync button is pressed.
        Off => "off",
        /// A short time after a file is saved in Ferry.
        OnChange => "on_change",
        /// On a schedule.
        Scheduled => "scheduled",
    }
);

text_enum!(
    /// Whether a repository needs a person (SPEC §11.2).
    RepoState {
        /// Nothing to do.
        Ok => "ok",
        /// An unattended sync met a conflict, or the working copy is in a
        /// state the Sync button cannot handle.
        NeedsAttention => "needs_attention",
    }
);

/// The part of a repository that is chosen when it is cloned or edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoSpec {
    /// The working copy.
    pub location_id: LocationId,
    /// The remote's address. HTTPS only in version 1.0, and **without a
    /// user name or token in it**: those are secrets.
    pub remote_url: String,
    /// The signed-in account used for the remote, when it is GitHub.
    pub account_id: Option<AccountId>,
    /// The name of the Keychain or Keystore item holding a token, for a
    /// host that is not a signed-in account.
    pub secret_ref: Option<String>,
    /// Whose token that is: a name, sent beside the token.
    pub user_name: Option<String>,
    /// The fingerprint of the one certificate to trust, for a server with
    /// one of its own (SPEC §8.7).
    pub pinned_certificate: Option<String>,
    /// The branch checked out.
    pub branch: String,
    /// When it syncs by itself.
    pub auto_sync: AutoSync,
    /// The schedule, in the sync trigger form, when `auto_sync` is
    /// scheduled.
    pub schedule: Option<serde_json::Value>,
    /// The author name for this repository. `None`: the setting.
    pub author_name: Option<String>,
    /// The author email for this repository. `None`: the setting.
    pub author_email: Option<String>,
    /// The commit message template for this repository. `None`: the
    /// setting.
    pub commit_message: Option<String>,
}

impl RepoSpec {
    /// A repository with auto-sync off and the identity from Settings.
    #[must_use]
    pub fn new(
        location: LocationId,
        remote_url: impl Into<String>,
        branch: impl Into<String>,
    ) -> Self {
        Self {
            location_id: location,
            remote_url: remote_url.into(),
            account_id: None,
            secret_ref: None,
            user_name: None,
            pinned_certificate: None,
            branch: branch.into(),
            auto_sync: AutoSync::Off,
            schedule: None,
            author_name: None,
            author_email: None,
            commit_message: None,
        }
    }
}

/// A git working copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repo {
    /// The row.
    pub id: RepoId,
    /// What was chosen.
    #[serde(flatten)]
    pub spec: RepoSpec,
    /// Whether it needs a person.
    pub state: RepoState,
    /// When it last synced.
    pub last_sync_at: Option<UnixMillis>,
    /// How that went, as a code.
    pub last_result: Option<String>,
    /// When it was added.
    pub created_at: UnixMillis,
    /// When its definition last changed.
    pub updated_at: UnixMillis,
}

impl std::ops::Deref for Repo {
    type Target = RepoSpec;
    fn deref(&self) -> &RepoSpec {
        &self.spec
    }
}

const COLS: &str = "id, location_id, remote_url, account_id, secret_ref, branch, auto_sync, schedule, author_name, \
     author_email, commit_message, state, last_sync_at, last_result, created_at, updated_at, \
     user_name, pinned_certificate";

fn repo_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Repo> {
    let mut c = Cols::new(row);
    let mut repo = Repo {
        id: c.get()?,
        spec: RepoSpec {
            location_id: c.get()?,
            remote_url: c.get()?,
            account_id: c.get()?,
            secret_ref: c.get()?,
            user_name: None,
            pinned_certificate: None,
            branch: c.get()?,
            auto_sync: c.get()?,
            schedule: c.opt_json()?,
            author_name: c.get()?,
            author_email: c.get()?,
            commit_message: c.get()?,
        },
        state: c.get()?,
        last_sync_at: c.get()?,
        last_result: c.get()?,
        created_at: c.get()?,
        updated_at: c.get()?,
    };
    // Added by migration 9, so last in the list of columns.
    repo.spec.user_name = c.get()?;
    repo.spec.pinned_certificate = c.get()?;
    Ok(repo)
}

fn get_repo(c: &Sqlite, id: RepoId) -> Result<Repo> {
    c.prepare_cached(&format!("SELECT {COLS} FROM repo WHERE id = ?1"))?
        .query_row([id], repo_row)
        .optional()?
        .ok_or_else(|| Error::not_found("repo", id))
}

/// Repositories.
impl Db {
    /// Records a working copy.
    ///
    /// # Errors
    ///
    /// [`Error::Duplicate`] if the location already is a repository;
    /// [`Error::InUse`] if the location or account does not exist.
    pub fn create_repo(&self, spec: &RepoSpec, now: UnixMillis) -> Result<Repo> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO repo (location_id, remote_url, account_id, secret_ref, branch, auto_sync, schedule, \
                 author_name, author_email, commit_message, created_at, updated_at, \
                 user_name, pinned_certificate) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12, ?13)",
                params![
                    spec.location_id,
                    spec.remote_url,
                    spec.account_id,
                    spec.secret_ref,
                    spec.branch,
                    spec.auto_sync,
                    spec.schedule.as_ref().map(AsJson),
                    spec.author_name,
                    spec.author_email,
                    spec.commit_message,
                    now,
                    spec.user_name,
                    spec.pinned_certificate
                ],
            )
            .map_err(|e| Error::from(e).on("repo"))?;
            get_repo(tx, RepoId(tx.last_insert_rowid()))
        })
    }

    /// One repository.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn repo(&self, id: RepoId) -> Result<Repo> {
        self.read(|c| get_repo(c, id))
    }

    /// The repository whose working copy is this location, if it is one.
    /// Browse asks this to decide whether to show a branch and git marks.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn repo_at(&self, location: LocationId) -> Result<Option<Repo>> {
        self.read(|c| {
            Ok(
                c.prepare_cached(&format!("SELECT {COLS} FROM repo WHERE location_id = ?1"))?
                    .query_row([location], repo_row)
                    .optional()?,
            )
        })
    }

    /// Every repository, oldest first.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn repos(&self) -> Result<Vec<Repo>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!("SELECT {COLS} FROM repo ORDER BY id"))?
                .query_map([], repo_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Replaces a repository's definition: a switched branch, a changed
    /// remote, a new auto-sync policy.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn update_repo(&self, id: RepoId, spec: &RepoSpec, now: UnixMillis) -> Result<Repo> {
        self.write(|tx| {
            let n = tx
                .execute(
                    "UPDATE repo SET location_id = ?2, remote_url = ?3, account_id = ?4, secret_ref = ?5, branch = ?6, \
                     auto_sync = ?7, schedule = ?8, author_name = ?9, author_email = ?10, commit_message = ?11, \
                     updated_at = ?12, user_name = ?13, pinned_certificate = ?14 WHERE id = ?1",
                    params![
                        id,
                        spec.location_id,
                        spec.remote_url,
                        spec.account_id,
                        spec.secret_ref,
                        spec.branch,
                        spec.auto_sync,
                        spec.schedule.as_ref().map(AsJson),
                        spec.author_name,
                        spec.author_email,
                        spec.commit_message,
                        now,
                        spec.user_name,
                        spec.pinned_certificate
                    ],
                )
                .map_err(|e| Error::from(e).on("repo"))?;
            changed_one(n, "repo", id)?;
            get_repo(tx, id)
        })
    }

    /// Whether a sync carries `.git` folders: it was asked to, and none of
    /// its sides is, holds or is in a repository Ferry looks after. Two
    /// programs writing one `.git` file by file would ruin it (SPEC §6.12,
    /// §11.3).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn carries_git(&self, sync: &crate::syncs::Sync) -> Result<bool> {
        if !sync.include_git {
            return Ok(false);
        }
        let mut sides = vec![sync.hub_location_id];
        sides.extend(
            self.pairs(sync.id)?
                .into_iter()
                .map(|pair| pair.target_location_id),
        );
        // One folder can have two names: `/var` is `/private/var` on Apple
        // systems.
        let real = |path: &str| {
            std::fs::canonicalize(path).unwrap_or_else(|_| std::path::PathBuf::from(path))
        };
        let mut roots = Vec::new();
        for repo in self.repos()? {
            if sides.contains(&repo.location_id) {
                return Ok(false);
            }
            roots.push(real(&self.location(repo.location_id)?.root_path));
        }
        for side in sides {
            let side = self.location(side)?;
            if side.kind != crate::locations::LocationKind::Device {
                continue;
            }
            let side = real(&side.root_path);
            if roots
                .iter()
                .any(|root| side.starts_with(root) || root.starts_with(&side))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Records the outcome of a sync of the repository.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn record_repo_sync(
        &self,
        id: RepoId,
        state: RepoState,
        result: Option<&str>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE repo SET state = ?2, last_result = ?3, last_sync_at = ?4 WHERE id = ?1",
                params![id, state, result, now],
            )?;
            changed_one(n, "repo", id)
        })
    }

    /// Dates a repository back. For tests, which cannot wait for a
    /// schedule.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    #[doc(hidden)]
    pub fn set_repo_created(&self, id: RepoId, at: UnixMillis) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE repo SET created_at = ?2 WHERE id = ?1",
                params![id, at],
            )?;
            changed_one(n, "repo", id)
        })
    }

    /// Forgets a repository. **The working copy's files are not touched**,
    /// and its location stays.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn delete_repo(&self, id: RepoId) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute("DELETE FROM repo WHERE id = ?1", [id])?;
            changed_one(n, "repo", id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{AccountKind, AccountSpec};
    use crate::locations::LocationSpec;

    #[test]
    fn a_sync_never_carries_the_git_folder_of_a_repository() {
        use crate::syncs::SyncSpec;
        let db = Db::open_in_memory().unwrap();
        let place = |path: &str| {
            db.create_location(&LocationSpec::device(path, path), 1)
                .unwrap()
                .id
        };
        let (repo, above, inside) = (place("/r/notes"), place("/r"), place("/r/notes/sub"));
        let (other, near) = (place("/other"), place("/r/notes-2"));
        let carries = |hub, target| {
            let mut spec = SyncSpec::new("s", hub, crate::syncs::SyncMode::TwoWay);
            spec.include_git = true;
            let (sync, _) = db.create_sync(&spec, &[target], 1).unwrap();
            db.carries_git(&sync).unwrap()
        };
        assert!(carries(repo, other), "nobody looks after it yet");
        db.create_repo(&RepoSpec::new(repo, "", "main"), 1).unwrap();
        assert!(!carries(repo, other));
        assert!(!carries(other, repo));
        assert!(!carries(above, other));
        assert!(!carries(other, inside));
        assert!(carries(near, other));
    }

    /// `/var` and `/private/var` are one folder on Apple systems.
    #[cfg(unix)]
    #[test]
    fn a_repository_is_known_by_its_folder_and_not_by_the_name_of_it() {
        use crate::syncs::SyncSpec;
        let dir = std::env::temp_dir().join(format!("ferry-db-names-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("real/notes")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("other")).unwrap();
        let db = Db::open_in_memory().unwrap();
        let place = |path: &str| {
            let path = dir.join(path).to_string_lossy().into_owned();
            db.create_location(&LocationSpec::device(&path, &path), 1)
                .unwrap()
                .id
        };
        let (repo, same, far) = (place("real/notes"), place("other/notes"), place("far"));
        db.create_repo(&RepoSpec::new(repo, "", "main"), 1).unwrap();
        let mut spec = SyncSpec::new("s", same, crate::syncs::SyncMode::TwoWay);
        spec.include_git = true;
        let (sync, _) = db.create_sync(&spec, &[far], 1).unwrap();
        let carries = db.carries_git(&sync).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!carries);
    }

    #[test]
    fn repositories_round_trip() {
        let db = Db::open_in_memory().unwrap();
        let loc = db
            .create_location(&LocationSpec::device("notes", "/Repositories/notes"), 1)
            .unwrap()
            .id;
        let account = db
            .create_account(
                &AccountSpec {
                    kind: AccountKind::GitHub,
                    display_name: "ada".into(),
                    login: None,
                    secret_ref: None,
                    scopes: vec![],
                },
                1,
            )
            .unwrap();
        let mut spec = RepoSpec::new(loc, "https://github.com/example/notes.git", "main");
        spec.account_id = Some(account.id);
        let repo = db.create_repo(&spec, 5).unwrap();
        assert_eq!(repo.spec, spec);
        assert_eq!(
            (repo.state, repo.auto_sync, repo.last_sync_at),
            (RepoState::Ok, AutoSync::Off, None)
        );
        assert_eq!(db.repo_at(loc).unwrap(), Some(repo.clone()));
        assert!(matches!(
            db.create_repo(&spec, 6),
            Err(Error::Duplicate("repo"))
        ));

        spec.branch = "drafts".into();
        spec.auto_sync = AutoSync::Scheduled;
        spec.schedule = Some(serde_json::json!({ "every_minutes": 60 }));
        spec.author_name = Some("Ada".into());
        spec.author_email = Some("ada@example.org".into());
        spec.commit_message = Some("Notes from {device}".into());
        spec.secret_ref = Some("ferry.repo.1".into());
        spec.user_name = Some("ada".into());
        spec.pinned_certificate = Some("ab".repeat(32));
        assert_eq!(db.update_repo(repo.id, &spec, 7).unwrap().spec, spec);

        db.record_repo_sync(
            repo.id,
            RepoState::NeedsAttention,
            Some("rebase_conflict"),
            9,
        )
        .unwrap();
        let after = db.repo(repo.id).unwrap();
        assert_eq!(
            (
                after.state,
                after.last_result.as_deref(),
                after.last_sync_at
            ),
            (RepoState::NeedsAttention, Some("rebase_conflict"), Some(9))
        );

        // Signing out keeps the repository; it just has no account.
        db.delete_account(account.id).unwrap();
        assert_eq!(db.repo(repo.id).unwrap().account_id, None);
        assert_eq!(db.repos().unwrap().len(), 1);

        db.delete_repo(repo.id).unwrap();
        assert!(db.repo(repo.id).unwrap_err().is_not_found());
        assert!(
            db.location(loc).is_ok(),
            "the working copy's location stays"
        );
        assert!(db.delete_repo(repo.id).unwrap_err().is_not_found());
        assert!(
            db.update_repo(repo.id, &spec, 1)
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            db.record_repo_sync(repo.id, RepoState::Ok, None, 1)
                .unwrap_err()
                .is_not_found()
        );

        // And a repository goes when its location does.
        db.create_repo(&RepoSpec::new(loc, "https://example.org/r.git", "main"), 1)
            .unwrap();
        db.delete_location(loc).unwrap();
        assert!(db.repos().unwrap().is_empty());
    }
}
