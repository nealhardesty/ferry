//! The Sync button (SPEC §11.2), and its steps on their own.
//!
//! Local commits are put on top of the remote's in git's store alone. Only
//! when all of them fit does the working copy move, in one go (`place`).
//! So "undo the rebase" needs no undoing: a conflict is found before
//! anything has been touched, and being killed in the middle leaves
//! objects nobody refers to.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::fmt;
use std::sync::Arc;

use git2::{Commit, ObjectType, Oid, Sort};

use crate::error::{Error, Kind, Result};
use crate::net::{Net, Phase};
use crate::repo::{Changing, Identity, Repo};
use crate::status::count;

/// How often a push is tried when others push at the same time.
const TRIES: u32 = 4;

/// "All of it", to git.
const WHOLE_HISTORY: i32 = i32::MAX;

/// The words of a commit, given how many files it changes.
pub type Message = Arc<dyn Fn(u32) -> String + Send + Sync>;

/// What Sync needs to know.
#[derive(Clone)]
pub struct SyncRequest {
    /// Who commits are made as. Needed only when there is something to
    /// commit.
    pub identity: Option<Identity>,
    /// The commit's message.
    pub message: Message,
}

impl fmt::Debug for SyncRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SyncRequest({:?})", self.identity)
    }
}

/// How to bring a branch up to date when both sides have new commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullMode {
    /// Refuse, with `git.pull.diverged`.
    FastForward,
    /// Put the local commits on top of the remote's.
    Rebase,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Something was done.
    Done,
    /// There was nothing to do.
    UpToDate,
    /// Both sides have commits that do not fit together. Nothing was
    /// pushed and nothing was touched.
    Conflict,
}

/// Why two sides do not fit together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// `git.conflict`, `git.conflict.merges` or `git.remote.rewritten`.
    pub reason: &'static str,
    /// The files both sides changed.
    pub files: Vec<String>,
}

/// What a run came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The branch.
    pub branch: String,
    /// The commit made of changed files.
    pub committed: Option<String>,
    /// How many files it changed.
    pub committed_files: u32,
    /// Commits that came.
    pub pulled: u32,
    /// Commits that went.
    pub pushed: u32,
    /// Local commits were put on top of the remote's.
    pub rebased: bool,
    /// Bytes received.
    pub received_bytes: u64,
    /// Why it stopped.
    pub conflict: Option<Conflict>,
}

impl Report {
    /// How it ended.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        if self.conflict.is_some() {
            Outcome::Conflict
        } else if self.committed.is_some() || self.pulled > 0 || self.pushed > 0 {
            Outcome::Done
        } else {
            Outcome::UpToDate
        }
    }
}

/// What local commits on top of the remote's came to.
enum Rebased {
    To(Oid),
    Not(Conflict),
}

impl Changing {
    fn branch(&self) -> Result<String> {
        self.must_be_ordinary()?;
        self.branch_name()
            .ok_or_else(|| Error::new(Kind::Conflict, "git.state.detached"))
    }

    /// Fetches, and commits, pulls and pushes whatever there is.
    ///
    /// # Errors
    ///
    /// `Conflict` with a `git.state.…` code for a state it does not touch;
    /// `git.upstream.gone` when the branch was deleted on the remote, and
    /// `git.remote.emptied` when every branch was;
    /// whatever the network says. Files that both sides changed are not an
    /// error but [`Report::conflict`].
    pub fn sync(&self, net: &Net, request: &SyncRequest) -> Result<Report> {
        let branch = self.branch()?;
        if self.has_twins()? {
            return Err(Error::new(Kind::Unsupported, "git.names.same"));
        }
        let mut report = Report {
            branch: branch.clone(),
            ..Report::default()
        };
        let mut last = Error::new(Kind::Conflict, "git.push.behind");
        for _ in 0..TRIES {
            report.received_bytes += self.fetch_all(net)?;
            self.check_upstream(&branch)?;
            self.commit_everything(net, request, &mut report)?;
            net.check()?;
            let brought = self.bring_up(
                net,
                &branch,
                PullMode::Rebase,
                request.identity.as_ref(),
                &mut report,
            );
            match brought {
                Ok(()) => {}
                // A file was edited since it was committed: commit that
                // too, and go on.
                Err(error)
                    if error.code() == Some("git.pull.changes") && !self.changes()?.is_empty() =>
                {
                    last = error;
                    continue;
                }
                Err(error) => return Err(error),
            }
            if report.conflict.is_some() {
                return Ok(report);
            }
            net.check()?;
            match self.push_branch(net, &branch, &mut report) {
                Ok(()) => {
                    self.refresh();
                    return Ok(report);
                }
                // Somebody was quicker. Theirs first, then again.
                Err(error) if error.code() == Some("git.push.behind") => last = error,
                Err(error) => return Err(error),
            }
        }
        Err(last)
    }

    /// Learns what the remote has.
    ///
    /// # Errors
    ///
    /// Whatever the network says.
    pub fn fetch(&self, net: &Net) -> Result<Report> {
        let received_bytes = self.fetch_all(net)?;
        Ok(Report {
            branch: self.branch_or_commit(),
            received_bytes,
            ..Report::default()
        })
    }

    /// Fetches and brings the branch up to date. Commits nothing.
    ///
    /// # Errors
    ///
    /// `Conflict`: `git.pull.changes` when a changed file is in the way,
    /// `git.pull.diverged` when it may only move forward and cannot.
    pub fn pull(&self, net: &Net, mode: PullMode, identity: Option<&Identity>) -> Result<Report> {
        let branch = self.branch()?;
        let mut report = Report {
            branch: branch.clone(),
            received_bytes: self.fetch_all(net)?,
            ..Report::default()
        };
        self.check_upstream(&branch)?;
        self.bring_up(net, &branch, mode, identity, &mut report)?;
        self.refresh();
        Ok(report)
    }

    /// Sends the branch's commits. The first push of a branch makes it on
    /// the remote and follows it.
    ///
    /// # Errors
    ///
    /// `Conflict`, `git.push.behind`, when the remote has commits the
    /// branch does not.
    pub fn push(&self, net: &Net) -> Result<Report> {
        let branch = self.branch()?;
        let mut report = Report {
            branch: branch.clone(),
            ..Report::default()
        };
        self.push_branch(net, &branch, &mut report)?;
        Ok(report)
    }

    /// Gets `more` commits of older history, or all of it.
    ///
    /// # Errors
    ///
    /// Whatever the network says.
    pub fn deepen(&self, net: &Net, more: Option<u32>) -> Result<Report> {
        let mut report = Report {
            branch: self.branch_or_commit(),
            ..Report::default()
        };
        if self.git.is_shallow() {
            let depth = match more {
                Some(more) => {
                    i32::try_from(self.depth()?.saturating_add(more)).unwrap_or(WHOLE_HISTORY)
                }
                None => WHOLE_HISTORY,
            };
            report.received_bytes = net.fetch(self, Some(depth))?.bytes;
        }
        Ok(report)
    }

    /// The exit from a conflict: the work goes to a new branch, here and
    /// on the remote, and the old branch is again what the remote has.
    ///
    /// # Errors
    ///
    /// `git.branch.invalid`, `git.branch.exists`, and whatever the push
    /// says; then the old branch is checked out as before.
    pub fn push_to_new_branch(
        &self,
        net: &Net,
        name: &str,
        request: &SyncRequest,
    ) -> Result<Report> {
        let old = self.branch()?;
        self.new_name(name)?;
        self.must_be_at(net.address())?;
        // Pushed onto a branch that is there, the work would move it.
        let taken = |head: &String| head.to_lowercase() == name.to_lowercase();
        let heads = net.heads()?;
        if heads.iter().any(taken) {
            return Err(Error::new(Kind::Conflict, "git.branch.exists").at(name));
        }
        if heads.is_empty() {
            return Err(Error::new(Kind::Conflict, "git.remote.emptied"));
        }
        let remote = self.remote_name();
        let mut report = Report {
            branch: name.to_owned(),
            ..Report::default()
        };
        self.commit_everything(net, request, &mut report)?;
        let head = self
            .head_commit()?
            .ok_or_else(|| Error::new(Kind::Unsupported, "git.commit.nothing"))?;
        // Both branches are at the same commit, so no file changes.
        self.git.branch(name, &head, false)?;
        self.belongs_to(name, &remote)?;
        self.git.set_head(&format!("refs/heads/{name}"))?;
        if let Err(error) = self.push_branch(net, name, &mut report) {
            self.git.set_head(&format!("refs/heads/{old}"))?;
            if let Some(mut branch) = self.local(name) {
                branch.delete()?;
            }
            return Err(if error.code() == Some("git.push.behind") {
                Error::new(Kind::Conflict, "git.branch.exists").at(name)
            } else {
                error
            });
        }
        if let Some(tip) = self.remote_tip(&old) {
            // Everything it held is on the new branch, here and there.
            self.git.reference_matching(
                &format!("refs/heads/{old}"),
                tip,
                true,
                head.id(),
                "ferry: its work went to a new branch",
            )?;
            self.saw(&old, tip)?;
        }
        Ok(report)
    }

    // --------------------------------------------------------- the steps

    fn fetch_all(&self, net: &Net) -> Result<u64> {
        // Remember what was there before Ferry's first fetch of a branch
        // it did not clone.
        if let Some(branch) = self.branch_name()
            && self.seen(&branch).is_none()
            && let (Some(tip), Some(head)) = (self.remote_tip(&branch), self.head_id())
            && self.contains(head, tip)
        {
            self.saw(&branch, tip)?;
        }
        let bytes = net.fetch(self, None)?.bytes;
        self.note_server()?;
        Ok(bytes)
    }

    /// A branch that was on the remote and is not any more was deleted
    /// there: pushing it would bring it back.
    fn check_upstream(&self, branch: &str) -> Result<()> {
        self.must_not_be_emptied()?;
        // Of a server that has no branch at all, and never had, none can
        // have been deleted: the repository was given another address.
        let is_empty = self.any_remote_tip()?.is_none();
        if !is_empty && self.seen(branch).is_some() && self.remote_tip(branch).is_none() {
            return Err(Error::new(Kind::Conflict, "git.upstream.gone").at(branch));
        }
        Ok(())
    }

    fn commit_everything(
        &self,
        net: &Net,
        request: &SyncRequest,
        report: &mut Report,
    ) -> Result<()> {
        if self.raw_status()?.is_empty() {
            return Ok(());
        }
        net.tell(Phase::Committing, 0, 0, 0);
        // Before staging, so that a refusal leaves the index as it was.
        if request.identity.is_none() {
            return Err(Error::new(Kind::Unsupported, "git.identity.missing"));
        }
        self.stage(&[])?;
        let files = self.staged_files()?;
        if files == 0 {
            // Only times had changed.
            return Ok(());
        }
        let commit = self.commit(&(request.message)(files), request.identity.as_ref())?;
        report.committed = Some(commit.to_string());
        report.committed_files += files;
        Ok(())
    }

    /// Makes the branch hold everything the remote's side does.
    fn bring_up(
        &self,
        net: &Net,
        branch: &str,
        mode: PullMode,
        identity: Option<&Identity>,
        report: &mut Report,
    ) -> Result<()> {
        let Some(mut tip) = self.remote_tip(branch) else {
            return Ok(());
        };
        if let Some(seen) = self.seen(branch)
            && !self.contains(tip, seen)
        {
            report.conflict = Some(Conflict {
                reason: "git.remote.rewritten",
                files: Vec::new(),
            });
            return Ok(());
        }
        let files = |done, total| net.tell(Phase::WritingFiles, done, total, 0);
        let Some(head) = self.head_id() else {
            let to = self.git.find_commit(tip)?;
            let pulled = self.commits_between(tip, None)?;
            self.go(&to, branch, "git.pull.changes", &files)?;
            report.pulled += pulled;
            self.follow(branch, &self.remote_name())?;
            return self.saw(branch, tip);
        };
        if self.contains(head, tip) {
            return self.saw(branch, tip);
        }
        if self.git.is_shallow() && self.git.merge_base(head, tip).is_err() {
            // Where the two part is older than what was cloned.
            report.received_bytes += net.fetch(self, Some(WHOLE_HISTORY))?.bytes;
            tip = self.remote_tip(branch).unwrap_or(tip);
        }
        let to = if self.contains(tip, head) {
            tip
        } else {
            if mode == PullMode::FastForward {
                return Err(Error::new(Kind::Conflict, "git.pull.diverged"));
            }
            match self.rebase(net, head, tip, identity)? {
                Rebased::To(to) => {
                    report.rebased = true;
                    to
                }
                Rebased::Not(conflict) => {
                    report.conflict = Some(conflict);
                    return Ok(());
                }
            }
        };
        net.check()?;
        let pulled = self.commits_between(tip, Some(head))?;
        let to = self.git.find_commit(to)?;
        self.go(&to, branch, "git.pull.changes", &files)?;
        report.pulled += pulled;
        self.saw(branch, tip)
    }

    /// Copies the commits of `head` that `onto` does not have on top of
    /// it, in git's store alone.
    fn rebase(
        &self,
        net: &Net,
        head: Oid,
        onto: Oid,
        identity: Option<&Identity>,
    ) -> Result<Rebased> {
        let mut walk = self.git.revwalk()?;
        walk.set_sorting(Sort::TOPOLOGICAL | Sort::REVERSE)?;
        walk.push(head)?;
        walk.hide(onto)?;
        let commits = walk.collect::<std::result::Result<Vec<_>, _>>()?;
        let total = u64::try_from(commits.len()).unwrap_or(0);
        let mut top = self.git.find_commit(onto)?;
        for (n, id) in (0u64..).zip(commits) {
            net.check()?;
            net.tell(Phase::Rebasing, n, total, 0);
            let commit = self.git.find_commit(id)?;
            if commit.parent_count() > 1 {
                return Ok(Rebased::Not(Conflict {
                    reason: "git.conflict.merges",
                    files: Vec::new(),
                }));
            }
            let before = match commit.parent(0) {
                Ok(parent) => parent.tree()?,
                Err(_) => {
                    let empty = self.git.treebuilder(None)?.write()?;
                    self.git.find_tree(empty)?
                }
            };
            let (ours, theirs) = (top.tree()?, commit.tree()?);
            let mut merged = self.git.merge_trees(&before, &ours, &theirs, None)?;
            if merged.has_conflicts() {
                let mut files = BTreeSet::new();
                for conflict in merged.conflicts()? {
                    let conflict = conflict?;
                    let entry = conflict.our.or(conflict.their).or(conflict.ancestor);
                    if let Some(entry) = entry {
                        files.insert(String::from_utf8_lossy(&entry.path).into_owned());
                    }
                }
                return Ok(Rebased::Not(Conflict {
                    reason: "git.conflict",
                    files: files.into_iter().collect(),
                }));
            }
            let tree = merged.write_tree_to(&self.git)?;
            if tree == ours.id() && theirs.id() != before.id() {
                // The remote has this change already.
                continue;
            }
            let copy = self.copy_commit(&commit, tree, top.id(), identity)?;
            top = self.git.find_commit(copy)?;
        }
        Ok(Rebased::To(top.id()))
    }

    /// The same commit, by the same author and in the same words to the
    /// byte, with other files and after another one. A signature is left
    /// out: it was over the old one.
    fn copy_commit(
        &self,
        commit: &Commit<'_>,
        tree: Oid,
        parent: Oid,
        identity: Option<&Identity>,
    ) -> Result<Oid> {
        let header = |name: &str| {
            commit
                .raw_header_bytes()
                .split(|byte| *byte == b'\n')
                .find(|line| line.starts_with(name.as_bytes()))
                .map(<[u8]>::to_vec)
        };
        let damaged = || Error::new(Kind::Corrupt, "git.corrupt");
        let author = header("author ").ok_or_else(damaged)?;
        let committer = match identity {
            Some(identity) => {
                let who = identity.signature()?;
                format!(
                    "committer {} <{}> {} {}",
                    String::from_utf8_lossy(who.name_bytes()),
                    String::from_utf8_lossy(who.email_bytes()),
                    who.when().seconds(),
                    zone(who.when().offset_minutes())
                )
                .into_bytes()
            }
            None => header("committer ").ok_or_else(damaged)?,
        };
        let mut raw = format!("tree {tree}\nparent {parent}\n").into_bytes();
        for line in [Some(author), Some(committer), header("encoding ")]
            .into_iter()
            .flatten()
        {
            raw.extend(line);
            raw.push(b'\n');
        }
        raw.push(b'\n');
        raw.extend(commit.message_raw_bytes());
        Ok(self.git.odb()?.write(ObjectType::Commit, &raw)?)
    }

    fn push_branch(&self, net: &Net, branch: &str, report: &mut Report) -> Result<()> {
        let Some(head) = self.head_id() else {
            return Ok(());
        };
        let tip = self.remote_tip(branch);
        if tip == Some(head) {
            return Ok(());
        }
        let new = match tip {
            Some(tip) => self.commits_between(head, Some(tip))?,
            None => self.unpushed(head)?.max(1),
        };
        net.push(self, branch)?;
        self.git
            .reference(&self.tracking(branch), head, true, "ferry: push")?;
        self.follow(branch, &self.remote_name())?;
        self.saw(branch, head)?;
        self.note_server()?;
        report.pushed += new;
        Ok(())
    }

    fn commits_between(&self, new: Oid, old: Option<Oid>) -> Result<u32> {
        let mut walk = self.git.revwalk()?;
        walk.push(new)?;
        if let Some(old) = old {
            walk.hide(old)?;
        }
        Ok(count(walk.count()))
    }

    fn unpushed(&self, head: Oid) -> Result<u32> {
        let mut walk = self.git.revwalk()?;
        walk.push(head)?;
        walk.hide_glob("refs/remotes/*")?;
        Ok(count(walk.count()))
    }

    /// How many commits deep the history on the device is.
    fn depth(&self) -> Result<u32> {
        let mut depth = 0;
        let mut seen: HashSet<Oid> = HashSet::new();
        let mut level: VecDeque<Oid> = self.head_id().into_iter().collect();
        while !level.is_empty() {
            depth += 1;
            for _ in 0..level.len() {
                let Some(id) = level.pop_front() else {
                    break;
                };
                if let Ok(commit) = self.git.find_commit(id) {
                    level.extend(commit.parent_ids().filter(|id| seen.insert(*id)));
                }
            }
        }
        Ok(depth)
    }
}

fn zone(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    let minutes = minutes.unsigned_abs();
    format!("{sign}{:02}{:02}", minutes / 60, minutes % 60)
}

impl Repo {
    /// Whether the exit from a conflict can also open a pull request.
    #[must_use]
    pub fn is_on_github(&self) -> bool {
        self.remote_address()
            .ok()
            .flatten()
            .is_some_and(|remote| remote.address.github_name().is_some())
    }
}
