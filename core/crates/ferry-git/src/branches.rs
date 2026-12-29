//! Branches: list, make, switch.

use git2::{BranchType, Commit, Reference};

use crate::error::{Error, Kind, Result};
use crate::place::Files;
use crate::repo::{Changing, Repo};
use crate::status::count;

/// A branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Its name, without the remote's in front.
    pub name: String,
    /// Only the remote has it.
    pub is_remote: bool,
    /// It is checked out.
    pub is_current: bool,
    /// The remote's branch it follows, once that is there.
    pub upstream: Option<String>,
    /// Commits the remote does not have.
    pub ahead: u32,
    /// Commits of the remote it does not have.
    pub behind: u32,
    /// Its last commit.
    pub commit: String,
    /// That commit's first line.
    pub summary: String,
    /// When that was committed, in Unix milliseconds.
    pub committed_ms: i64,
}

fn describe(name: &str, commit: &Commit<'_>) -> Branch {
    Branch {
        name: name.to_owned(),
        is_remote: false,
        is_current: false,
        upstream: None,
        ahead: 0,
        behind: 0,
        commit: commit.id().to_string(),
        summary: crate::history::summary(commit),
        committed_ms: commit.time().seconds().saturating_mul(1000),
    }
}

impl Repo {
    /// The branches from `skip` on, `limit` at most, and how many there
    /// are: the one checked out, local ones, then those only the remote
    /// has, each kind by last commit, newest first.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn branches(&self, skip: usize, limit: usize) -> Result<(Vec<Branch>, u32)> {
        let current = self.branch_name();
        let mut all = Vec::new();
        for found in self.git.branches(Some(BranchType::Local))? {
            let (branch, _) = found?;
            let Ok(name) = branch.name().map(str::to_owned) else {
                continue;
            };
            let Ok(commit) = branch.get().peel_to_commit() else {
                continue;
            };
            let mut described = describe(&name, &commit);
            described.is_current = current.as_deref() == Some(name.as_str());
            all.push(described);
        }
        let prefix = format!("refs/remotes/{}/", self.remote_name());
        for found in self.git.references_glob(&format!("{prefix}*"))? {
            let found: Reference<'_> = found?;
            let Some(name) = found
                .name()
                .ok()
                .and_then(|name| name.strip_prefix(&prefix))
                .map(str::to_owned)
            else {
                continue;
            };
            if name == "HEAD"
                || all
                    .iter()
                    .any(|local| !local.is_remote && local.name == name)
            {
                continue;
            }
            let Ok(commit) = found.peel_to_commit() else {
                continue;
            };
            let mut described = describe(&name, &commit);
            described.is_remote = true;
            all.push(described);
        }
        all.sort_by(|a, b| {
            (!a.is_current, a.is_remote, -a.committed_ms, &a.name).cmp(&(
                !b.is_current,
                b.is_remote,
                -b.committed_ms,
                &b.name,
            ))
        });
        let total = count(all.len());
        let mut page: Vec<Branch> = all.into_iter().skip(skip).take(limit).collect();
        // Counting commits costs a walk, so only for what is shown.
        for branch in page.iter_mut().filter(|branch| !branch.is_remote) {
            if let Some(tip) = self.remote_tip(&branch.name)
                && let Ok(id) = git2::Oid::from_str(&branch.commit)
            {
                let (ahead, behind) = self.git.graph_ahead_behind(id, tip)?;
                branch.ahead = count(ahead);
                branch.behind = count(behind);
                branch.upstream = Some(format!("{}/{}", self.remote_name(), branch.name));
            }
        }
        Ok((page, total))
    }

    /// Checks a name for a new branch.
    pub(crate) fn new_name(&self, name: &str) -> Result<()> {
        if !git2::Branch::name_is_valid(name).unwrap_or(false) || name == "HEAD" {
            return Err(Error::new(Kind::Unsupported, "git.branch.invalid").at(name));
        }
        // Git keeps a branch as a file, so on a device that does not tell
        // case apart `Notes` and `notes` are one.
        let taken = self
            .git
            .branches(Some(BranchType::Local))?
            .flatten()
            .any(|(branch, _)| {
                branch
                    .name()
                    .is_ok_and(|other| other.to_lowercase() == name.to_lowercase())
            });
        if taken {
            return Err(Error::new(Kind::Conflict, "git.branch.exists").at(name));
        }
        Ok(())
    }

    /// The commit a branch, a remote's branch or an ID names.
    pub(crate) fn commit_named(&self, name: &str) -> Result<Commit<'_>> {
        let missing = || Error::new(Kind::NotFound, "git.branch.missing").at(name);
        let of_remote = format!("refs/remotes/{}/{name}", self.remote_name());
        for reference in [format!("refs/heads/{name}"), of_remote] {
            if let Ok(found) = self.git.find_reference(&reference) {
                return found.peel_to_commit().map_err(|_| missing());
            }
        }
        if name.len() < 7 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(missing());
        }
        self.git
            .revparse_single(name)
            .and_then(|found| found.peel_to_commit())
            .map_err(|_| missing())
    }
}

impl Changing {
    /// Makes a branch where `from` is, or where the one checked out is.
    ///
    /// # Errors
    ///
    /// `git.branch.invalid`, `git.branch.exists`, `git.branch.missing`;
    /// when it is switched to, as [`switch`](Self::switch).
    pub fn create_branch(
        &self,
        name: &str,
        from: Option<&str>,
        switch: bool,
        files: Files<'_>,
    ) -> Result<()> {
        self.new_name(name)?;
        let remote = self.remote_name();
        let at = match from {
            Some(from) => self.commit_named(from)?,
            None => match self.head_commit()? {
                Some(head) => head,
                None if switch => {
                    // Nothing is committed yet: the branch is only a name.
                    self.git.set_head(&format!("refs/heads/{name}"))?;
                    return self.belongs_to(name, &remote);
                }
                None => return Err(Error::new(Kind::NotFound, "git.branch.missing")),
            },
        };
        if switch {
            self.may_leave(Some(at.id()))?;
            self.go(&at, name, "git.switch.changes", files)?;
            self.refresh();
        } else {
            self.git.branch(name, &at, false)?;
        }
        self.belongs_to(name, &remote)
    }

    /// Switches to a branch. One that only the remote has is made here
    /// first, and follows it. Changes come along.
    ///
    /// # Errors
    ///
    /// `Conflict`, `git.switch.changes`, with the first file that would be
    /// lost; `NotFound`, `git.branch.missing`.
    pub fn switch(&self, name: &str, files: Files<'_>) -> Result<()> {
        if self.branch_name().as_deref() == Some(name) {
            return Ok(());
        }
        self.may_leave(None)?;
        let local = self.local(name).is_some();
        let remote = self.remote_name();
        let theirs = format!("refs/remotes/{remote}/{name}");
        if !local && self.git.find_reference(&theirs).is_err() {
            return Err(Error::new(Kind::NotFound, "git.branch.missing").at(name));
        }
        let to = self.commit_named(name)?;
        self.go(&to, name, "git.switch.changes", files)?;
        if !local {
            self.follow(name, &remote)?;
            self.saw(name, to.id())?;
        }
        self.refresh();
        Ok(())
    }

    /// Whether the working copy may go somewhere else at all: not in the
    /// middle of something. Being on no branch is no obstacle, but commits
    /// made there would be on none, unless `kept_by`, which a new branch is
    /// about to be at, holds them.
    fn may_leave(&self, kept_by: Option<git2::Oid>) -> Result<()> {
        use crate::status::Situation as S;
        match self.situation() {
            S::Normal | S::NoCommits => self.must_be_ordinary(),
            S::Detached => {
                let head = self.head_id();
                let held = head.is_some_and(|head| {
                    if kept_by.is_some_and(|by| self.contains(by, head)) {
                        return true;
                    }
                    self.git
                        .references()
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter_map(|reference| {
                            reference
                                .peel_to_commit()
                                .ok()
                                .filter(|_| reference.name().is_ok_and(|name| name != "HEAD"))
                        })
                        .any(|commit| self.contains(commit.id(), head))
                });
                if held {
                    Ok(())
                } else {
                    Err(Error::new(Kind::Conflict, "git.state.detached")
                        .saying("the commit checked out is on no branch"))
                }
            }
            other => Err(Error::new(
                Kind::Conflict,
                other.blocked().unwrap_or("git.state.other"),
            )),
        }
    }
}
