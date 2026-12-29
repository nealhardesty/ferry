//! The calls about repositories that are more than one line.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_git::{Address, Repo};

use super::run::Place;
use super::state::{refused, set_auto_sync};
use super::types::{
    FoundRepo, RepoGivenBack, RepoRecord, RepoSettings, RepoSignIn, RepoSituation, RepoStatus,
};
use crate::convert::{joined, now_ms, rel_path};
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};

/// How far down working copies are looked for.
const DEPTH: u32 = 4;

pub(super) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub(super) fn page_of<T: From<U>, U>(all: Vec<U>, offset: u32, limit: u32) -> Vec<T> {
    let at = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
    all.into_iter()
        .skip(at(offset))
        .take(at(limit.min(1000)))
        .map(T::from)
        .collect()
}

fn own_words(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

impl Shared {
    /// The location of a folder of another, made when there is none. The
    /// same as for a sync's folder: hidden, and it follows its parent.
    pub(super) async fn add_folder_of(
        &self,
        location_id: i64,
        path: &str,
    ) -> Result<i64, FerryError> {
        Ok(self.add_sync_folder(location_id, path, false).await?.id)
    }

    pub(super) async fn find_repos(
        self: &Arc<Self>,
        location_id: i64,
        path: String,
    ) -> Result<Vec<FoundRepo>, FerryError> {
        let folder = self.device_folder(location_id, &path)?;
        let looking = folder.clone();
        let found = joined(
            tokio::task::spawn_blocking(move || Ok(ferry_git::find(&looking, DEPTH))).await,
        )?;
        let top = rel_path(&path)?;
        found
            .into_iter()
            .filter_map(|found| {
                let inside = found.root.strip_prefix(&folder).ok()?.to_str()?.to_owned();
                let path = rel_path(&inside).ok()?;
                Some((found, top.join_path(&path).as_str().to_owned()))
            })
            .map(|(found, path)| {
                Ok(FoundRepo {
                    location_id,
                    repo_id: self
                        .repo_holding(location_id, &path)?
                        .filter(|place| place.path.is_empty())
                        .map(|place| place.repo_id),
                    path,
                    branch: found.branch,
                    remote_url: found.remote.map(|remote| remote.as_str().to_owned()),
                    blocked: found.blocked.map(str::to_owned),
                })
            })
            .collect()
    }

    pub(super) async fn add_repo(
        self: &Arc<Self>,
        location_id: i64,
        path: &str,
        sign_in: &RepoSignIn,
    ) -> Result<RepoRecord, FerryError> {
        let folder = self.device_folder(location_id, path)?;
        if self
            .repo_holding(location_id, path)?
            .is_some_and(|place| place.path.is_empty())
        {
            return Err(
                FerryError::new(ErrorKind::Conflict, "git.repo.exists").with_retryable(false)
            );
        }
        let looking = folder.clone();
        let (remote, branch) = joined(
            tokio::task::spawn_blocking(move || {
                let repo = Repo::open(&looking)?;
                Ok((repo.remote_address()?, repo.branch_or_commit()))
            })
            .await,
        )?;
        let (address, hidden) = match remote {
            Some(remote) => (Some(remote.address), remote.secret),
            None => (None, None),
        };
        // A token somebody left in .git/config is used, and is then kept
        // where tokens belong.
        let moved = matches!(sign_in, RepoSignIn::None);
        let sign_in = match hidden.clone() {
            Some((user_name, token)) if moved && !token.is_empty() => {
                RepoSignIn::Token { user_name, token }
            }
            _ => sign_in.clone(),
        };
        if let Some(address) = &address {
            // Whether this sign-in can be used with this server at all.
            self.credentials_for(address, &sign_in).await?;
        }
        let name = folder.file_name().map_or_else(
            || "Repository".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let path = rel_path(path)?;
        let record = self
            .record_repo(
                Place::In(location_id, path.as_str().to_owned()),
                &folder,
                &name,
                address.as_ref(),
                &branch,
                &sign_in,
                |_| {},
            )
            .await?;
        let clean = address.filter(|_| hidden.is_some());
        let made = joined(
            tokio::task::spawn_blocking(move || {
                Repo::adopt(&folder)?;
                // Last, for it takes the token out of there.
                if let Some(address) = clean {
                    Repo::open(&folder)?.set_remote(&address)?;
                }
                Ok(())
            })
            .await,
        );
        if let Err(error) = made {
            // Not half added.
            self.remove_repo(record.id).await?;
            return Err(error);
        }
        Ok(record)
    }

    pub(crate) async fn forget_repo_token(&self, repo: &ferry_db::Repo) -> Result<(), FerryError> {
        if let Some(name) = &repo.secret_ref {
            self.services.secrets.delete(name.clone()).await?;
        }
        Ok(())
    }

    pub(super) async fn remove_repo(&self, id: i64) -> Result<(), FerryError> {
        let repo = self.repo_row(id)?;
        if self.git.is_running(id) {
            return Err(FerryError::new(ErrorKind::Conflict, "git.busy"));
        }
        self.forget_repo_token(&repo).await?;
        self.db.delete_repo(repo.id)?;
        // The location made for it goes too, unless something else has
        // come to use it. Its files stay where they are.
        let location = self.db.location(repo.location_id)?;
        let uses = self.db.location_use(location.id)?;
        let ours = location.hidden
            || Path::new(&location.root_path)
                .parent()
                .is_some_and(|parent| parent == self.own_repositories());
        if ours && uses.deletable() && uses.shares == 0 && uses.favourites == 0 {
            self.db.delete_location(location.id)?;
            self.registry.forget_location(location.id.0);
            self.listings.forget_location(location.id.0);
            self.bus.emit(Event::DefinitionsChanged {
                what: Definition::Locations,
            });
        }
        self.repos_changed();
        Ok(())
    }

    /// The folder clones go into, in the app's visible storage (SPEC §11.1).
    pub(super) fn own_repositories(&self) -> PathBuf {
        PathBuf::from(&self.config.documents_dir).join("Repositories")
    }

    pub(super) fn edit_repo(
        &self,
        id: i64,
        edit: impl FnOnce(&mut ferry_db::RepoSpec) -> Result<(), FerryError>,
    ) -> Result<RepoRecord, FerryError> {
        let repo = self.repo_row(id)?;
        let mut spec = repo.spec.clone();
        edit(&mut spec)?;
        let repo = self.db.update_repo(repo.id, &spec, now_ms())?;
        self.repos_changed();
        self.repo_record(&repo)
    }

    pub(super) fn update_repo(
        &self,
        id: i64,
        settings: RepoSettings,
    ) -> Result<RepoRecord, FerryError> {
        let repo = self.repo_row(id)?;
        let name = settings.name.trim().to_owned();
        if name.is_empty() {
            return Err(refused("location.name.empty"));
        }
        let mut spec = repo.spec.clone();
        set_auto_sync(&mut spec, &settings.auto_sync)?;
        spec.author_name = own_words(settings.author_name);
        spec.author_email = own_words(settings.author_email);
        spec.commit_message = own_words(settings.commit_message);
        let location = self.db.location(repo.location_id)?;
        if location.name != name {
            let mut renamed = location.spec.clone();
            renamed.name = name;
            self.db.update_location(location.id, &renamed, now_ms())?;
            self.bus.emit(Event::DefinitionsChanged {
                what: Definition::Locations,
            });
        }
        self.edit_repo(id, |row| {
            *row = spec;
            Ok(())
        })
    }

    pub(super) async fn set_repo_sign_in(
        &self,
        id: i64,
        sign_in: &RepoSignIn,
    ) -> Result<RepoRecord, FerryError> {
        let repo = self.repo_row(id)?;
        match sign_in {
            RepoSignIn::Account { account_id } if repo.remote_url.is_empty() => {
                self.github_token(*account_id).await?;
            }
            _ if repo.remote_url.is_empty() => {}
            _ => {
                let address = Address::parse(&repo.remote_url)?.address;
                self.credentials_for(&address, sign_in).await?;
            }
        }
        let mut spec = repo.spec.clone();
        self.store_sign_in(id, &mut spec, sign_in).await?;
        self.edit_repo(id, |row| {
            row.secret_ref = spec.secret_ref;
            row.user_name = spec.user_name;
            row.account_id = spec.account_id;
            Ok(())
        })
    }

    pub(super) async fn set_repo_remote(
        &self,
        id: i64,
        url: &str,
    ) -> Result<RepoRecord, FerryError> {
        let parsed = Address::parse(url)?;
        let repo = self.repo_row(id)?;
        let old = Address::parse(&repo.remote_url).ok();
        let address = parsed.address.clone();
        self.change_repo(id, move |repo| Ok(repo.set_remote(&address)?))
            .await?;
        // A token is for one server. Another server does not get it.
        let same_host = old.is_some_and(|old| old.address.host() == parsed.address.host());
        let mut spec = repo.spec.clone();
        match parsed.secret {
            Some((user_name, token)) if !token.is_empty() => {
                self.store_sign_in(id, &mut spec, &RepoSignIn::Token { user_name, token })
                    .await?;
            }
            _ if same_host => {}
            _ => {
                self.store_sign_in(id, &mut spec, &RepoSignIn::None).await?;
                spec.pinned_certificate = None;
            }
        }
        self.edit_repo(id, |row| {
            row.remote_url = parsed.address.as_str().to_owned();
            row.secret_ref = spec.secret_ref;
            row.user_name = spec.user_name;
            row.account_id = spec.account_id;
            row.pinned_certificate = spec.pinned_certificate;
            Ok(())
        })
    }

    pub(super) async fn repo_status(&self, id: i64) -> Result<RepoStatus, FerryError> {
        let (status, given_back) = self
            .look_at_repo(id, |repo| Ok((repo.status()?, repo.given_back())))
            .await?;
        let of = |test: &dyn Fn(&ferry_git::Change) -> bool| {
            count(status.changes.iter().filter(|change| test(change)).count())
        };
        let conflicted = Some(ferry_git::ChangeKind::Conflicted);
        Ok(RepoStatus {
            repo_id: id,
            situation: RepoSituation::from(status.situation),
            changed: count(status.changes.len()),
            staged: of(&|change| change.staged.is_some()),
            new_files: of(&|change| change.untracked),
            conflicted: of(&|change| change.unstaged == conflicted),
            branch: status.branch,
            head: status.head,
            upstream: status.upstream,
            ahead: status.ahead,
            behind: status.behind,
            shallow: status.shallow,
            blocked: status.blocked.map(str::to_owned),
            running: self.git.is_running(id),
            given_back: given_back
                .into_iter()
                .map(|one| RepoGivenBack {
                    path: one.path,
                    now_at: one.now_at,
                    at_ms: one.at_ms,
                })
                .collect(),
        })
    }

    /// Another branch is checked out: other files, and another name in the
    /// list.
    pub(super) async fn repo_moved(&self, id: i64) {
        self.repo_wrote(id);
        let branch = self
            .look_at_repo(id, |repo| Ok(repo.branch_or_commit()))
            .await;
        if let Ok(branch) = branch {
            let _ = self.edit_repo(id, |row| {
                row.branch = branch;
                Ok(())
            });
        }
    }
}
