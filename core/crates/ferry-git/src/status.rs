//! What differs from the last commit; staging; committing.

use std::fs;
use std::path::Path;

use git2::{AttrCheckFlags, Commit, Oid, Status as Bits, StatusOptions};

use crate::error::{Error, Kind, Result};
use crate::repo::{Changing, Identity, Repo};

/// What a working copy is in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situation {
    /// On a branch, as usual.
    Normal,
    /// No commit yet.
    NoCommits,
    /// On a commit and not on a branch.
    Detached,
    /// An unfinished merge.
    Merge,
    /// An unfinished rebase.
    Rebase,
    /// Something else unfinished.
    Other,
}

impl Situation {
    /// Why Sync refuses it, as a code. `None`: it does not.
    #[must_use]
    pub const fn blocked(self) -> Option<&'static str> {
        match self {
            Self::Normal | Self::NoCommits => None,
            Self::Detached => Some("git.state.detached"),
            Self::Merge => Some("git.state.merge"),
            Self::Rebase => Some("git.state.rebase"),
            Self::Other => Some("git.state.other"),
        }
    }
}

/// How a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// It is new.
    Added,
    /// Its content or mode changed.
    Modified,
    /// It is gone.
    Deleted,
    /// It moved.
    Renamed,
    /// It became another kind of thing.
    TypeChanged,
    /// In conflict.
    Conflicted,
}

/// A file that differs from the last commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Its path.
    pub path: String,
    /// Where it was, for a staged rename.
    pub old_path: Option<String>,
    /// Between the last commit and the index.
    pub staged: Option<ChangeKind>,
    /// Between the index and the file.
    pub unstaged: Option<ChangeKind>,
    /// Git does not know it yet.
    pub untracked: bool,
}

/// Where a repository stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// What it is in the middle of.
    pub situation: Situation,
    /// The branch.
    pub branch: Option<String>,
    /// The commit checked out.
    pub head: Option<String>,
    /// The remote's branch it follows, once that is there.
    pub upstream: Option<String>,
    /// Commits the remote does not have.
    pub ahead: u32,
    /// Commits of the remote it does not have.
    pub behind: u32,
    /// The files that differ, by path.
    pub changes: Vec<Change>,
    /// Older history was left out of the clone.
    pub shallow: bool,
    /// Why Sync would refuse.
    pub blocked: Option<&'static str>,
}

pub(crate) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Whether `path` is `folder` or below it. The empty folder holds all.
pub(crate) fn within(path: &str, folder: &str) -> bool {
    let folder = folder.trim_matches('/');
    folder.is_empty()
        || path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn chosen(path: &str, paths: &[String]) -> bool {
    paths.is_empty() || paths.iter().any(|folder| within(path, folder))
}

fn options() -> StatusOptions {
    let mut options = StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false)
        // Another repository inside this one is that repository's.
        .exclude_submodules(true)
        .include_unreadable(true);
    options
}

impl Repo {
    /// Every path that differs, with git's bits for it.
    pub(crate) fn raw_status(&self) -> Result<Vec<(String, Bits)>> {
        let mut options = options();
        Ok(self
            .git
            .statuses(Some(&mut options))?
            .iter()
            // A folder, not a file: another repository, which git lists
            // whole. It is left alone.
            .filter(|entry| !entry.path_bytes().ends_with(b"/"))
            .map(|entry| {
                (
                    String::from_utf8_lossy(entry.path_bytes()).into_owned(),
                    entry.status(),
                )
            })
            .collect())
    }

    /// The files that differ from the last commit, by path.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn changes(&self) -> Result<Vec<Change>> {
        let mut options = options();
        options.renames_head_to_index(true);
        let statuses = self.git.statuses(Some(&mut options))?;
        let mut changes: Vec<Change> = statuses
            .iter()
            .filter(|entry| !entry.path_bytes().ends_with(b"/"))
            .map(|entry| {
                let bits = entry.status();
                let (mut path, mut old_path) = (
                    String::from_utf8_lossy(entry.path_bytes()).into_owned(),
                    None,
                );
                if bits.is_index_renamed()
                    && let Some(delta) = entry.head_to_index()
                {
                    let of = |file: git2::DiffFile<'_>| {
                        file.path().map(|p| p.to_string_lossy().into_owned())
                    };
                    old_path = of(delta.old_file());
                    path = of(delta.new_file()).unwrap_or(path);
                }
                let staged = if bits.is_index_new() {
                    Some(ChangeKind::Added)
                } else if bits.is_index_modified() {
                    Some(ChangeKind::Modified)
                } else if bits.is_index_deleted() {
                    Some(ChangeKind::Deleted)
                } else if bits.is_index_renamed() {
                    Some(ChangeKind::Renamed)
                } else if bits.is_index_typechange() {
                    Some(ChangeKind::TypeChanged)
                } else {
                    None
                };
                let unstaged = if bits.is_conflicted() {
                    Some(ChangeKind::Conflicted)
                } else if bits.is_wt_new() {
                    Some(ChangeKind::Added)
                } else if bits.is_wt_deleted() {
                    Some(ChangeKind::Deleted)
                } else if bits.is_wt_typechange() {
                    Some(ChangeKind::TypeChanged)
                } else if bits.is_wt_modified() || bits.contains(Bits::WT_UNREADABLE) {
                    Some(ChangeKind::Modified)
                } else {
                    None
                };
                Change {
                    path,
                    old_path,
                    staged,
                    unstaged,
                    untracked: bits.is_wt_new(),
                }
            })
            .collect();
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    }

    /// Where the repository stands. Asks nobody but the device.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn status(&self) -> Result<Status> {
        let situation = self.situation();
        let branch = self.branch_name();
        let head = self.head_id();
        let tip = branch.as_deref().and_then(|branch| self.remote_tip(branch));
        let (ahead, behind) = match (head, tip) {
            (Some(head), Some(tip)) => self.git.graph_ahead_behind(head, tip)?,
            (Some(head), None) => (self.count_unpushed(head)?, 0),
            _ => (0, 0),
        };
        let changes = self.changes()?;
        let conflicts = self.git.index()?.has_conflicts();
        let blocked = situation
            .blocked()
            .or(conflicts.then_some("git.state.conflicts"))
            .or_else(|| match self.remote_address() {
                Ok(Some(_)) => None,
                Ok(None) => Some("git.remote.missing"),
                Err(error) => error.code(),
            });
        Ok(Status {
            situation,
            upstream: tip
                .and(branch.as_deref())
                .map(|branch| format!("{}/{}", self.remote_name(), self.followed(branch))),
            branch,
            head: head.map(|head| head.to_string()),
            ahead: count(ahead),
            behind: count(behind),
            changes,
            shallow: self.git.is_shallow(),
            blocked,
        })
    }

    /// Commits of a branch that no branch of the remote has.
    fn count_unpushed(&self, head: Oid) -> Result<usize> {
        let mut walk = self.git.revwalk()?;
        walk.push(head)?;
        walk.hide_glob("refs/remotes/*")?;
        Ok(walk.take(100_000).count())
    }

    /// The identity of a commit's files, for "is anything staged".
    pub(crate) fn head_tree_id(&self) -> Result<Option<Oid>> {
        Ok(self.head_commit()?.map(|head| head.tree_id()))
    }
}

/// The most GitHub takes in one file. A commit with a larger one could
/// never be pushed, and nor could any after it.
const GITHUB_LIMIT: u64 = 100 * 1024 * 1024;

impl Changing {
    /// Stages files, or what is below folders; an empty list is all.
    ///
    /// # Errors
    ///
    /// `Unsupported`: `git.commit.lfs` and `git.commit.too-large`, and
    /// `Permission`, `git.commit.unreadable`, with the file.
    pub fn stage(&self, paths: &[String]) -> Result<()> {
        let mut index = self.git.index()?;
        index.read(false)?;
        let on_github = self
            .remote_address()
            .ok()
            .flatten()
            .is_some_and(|remote| remote.address.github_name().is_some());
        for (path, bits) in self.raw_status()? {
            if !chosen(&path, paths) || bits.is_conflicted() {
                continue;
            }
            if bits.contains(Bits::WT_UNREADABLE) {
                return Err(Error::new(Kind::Permission, "git.commit.unreadable").at(path));
            }
            if bits.is_wt_deleted() {
                index.remove_path(Path::new(&path))?;
                continue;
            }
            if !bits.intersects(Bits::WT_NEW | Bits::WT_MODIFIED | Bits::WT_TYPECHANGE) {
                continue;
            }
            let file = self.root.join(&path);
            let size = fs::symlink_metadata(&file).map_or(0, |found| found.len());
            if on_github && size > GITHUB_LIMIT {
                return Err(Error::new(Kind::Unsupported, "git.commit.too-large").at(path));
            }
            let filter = self
                .git
                .get_attr(Path::new(&path), "filter", AttrCheckFlags::FILE_THEN_INDEX)
                .ok()
                .flatten();
            if filter == Some("lfs") {
                // Committing it would put the whole file where the others
                // expect a pointer to it.
                return Err(Error::new(Kind::Unsupported, "git.commit.lfs").at(path));
            }
            if let Err(error) = index.add_path(Path::new(&path)) {
                // Deleted since the list was made: the next look sees it.
                if fs::symlink_metadata(&file).is_err() {
                    continue;
                }
                return Err(match error.class() {
                    git2::ErrorClass::Os | git2::ErrorClass::Filesystem => {
                        Error::new(Kind::Permission, "git.commit.unreadable")
                            .at(path)
                            .saying(error.message())
                    }
                    _ => error.into(),
                });
            }
        }
        index.write()?;
        Ok(())
    }

    /// Unstages files, or what is below folders; an empty list is all. The
    /// files are not touched.
    ///
    /// # Errors
    ///
    /// When the index cannot be written.
    pub fn unstage(&self, paths: &[String]) -> Result<()> {
        let staged: Vec<String> = self
            .raw_status()?
            .into_iter()
            .filter(|(path, bits)| {
                chosen(path, paths)
                    && bits.intersects(
                        Bits::INDEX_NEW
                            | Bits::INDEX_MODIFIED
                            | Bits::INDEX_DELETED
                            | Bits::INDEX_RENAMED
                            | Bits::INDEX_TYPECHANGE,
                    )
            })
            .map(|(path, _)| path)
            .collect();
        if staged.is_empty() {
            return Ok(());
        }
        let tree = self.head_commit()?.map(|head| head.tree()).transpose()?;
        let mut index = self.git.index()?;
        for path in &staged {
            let was = tree
                .as_ref()
                .and_then(|tree| tree.get_path(Path::new(path)).ok());
            match was {
                Some(was) => {
                    let mode = u32::try_from(was.filemode()).unwrap_or(0o100_644);
                    index.add(&crate::place::entry(path, was.id(), mode))?;
                }
                None => index.remove_path(Path::new(path))?,
            }
        }
        index.write()?;
        Ok(())
    }

    /// Commits what is staged.
    ///
    /// # Errors
    ///
    /// `Unsupported`: `git.commit.nothing`, `git.commit.message`,
    /// `git.identity.missing`; `Conflict` with a `git.state.…` code.
    pub fn commit(&self, message: &str, identity: Option<&Identity>) -> Result<Oid> {
        self.must_be_ordinary()?;
        let message = message.trim();
        if message.is_empty() {
            return Err(Error::new(Kind::Unsupported, "git.commit.message"));
        }
        let mut index = self.git.index()?;
        index.read(false)?;
        let tree = index.write_tree()?;
        let nothing = match self.head_tree_id()? {
            Some(head) => head == tree,
            None => index.is_empty(),
        };
        if nothing {
            return Err(Error::new(Kind::Unsupported, "git.commit.nothing"));
        }
        let who = identity
            .ok_or_else(|| Error::new(Kind::Unsupported, "git.identity.missing"))?
            .signature()?;
        let tree = self.git.find_tree(tree)?;
        let parent = self.head_commit()?;
        let parents: Vec<&Commit<'_>> = parent.iter().collect();
        Ok(self.git.commit(
            Some("HEAD"),
            &who,
            &who,
            &format!("{message}\n"),
            &tree,
            &parents,
        )?)
    }

    /// How many files the index differs from the last commit in.
    pub(crate) fn staged_files(&self) -> Result<u32> {
        let tree = self.head_commit()?.map(|head| head.tree()).transpose()?;
        let diff = self.git.diff_tree_to_index(tree.as_ref(), None, None)?;
        Ok(count(diff.deltas().len()))
    }

    /// Lets the index remember what the files looked like, so that the
    /// next look does not read them all again. Best effort.
    pub(crate) fn refresh(&self) {
        let mut options = options();
        options.update_index(true);
        let _ = self.git.statuses(Some(&mut options));
    }
}

/// The mark of an item in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// Everything in it is new.
    New,
    /// It, or something in it, changed.
    Changed,
    /// It, or something in it, is in conflict.
    Conflicted,
}

impl Repo {
    /// The marks of the items of one folder, by name.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn marks(&self, folder: &str) -> Result<Vec<(String, Mark)>> {
        let folder = folder.trim_matches('/');
        let mut options = options();
        if !folder.is_empty() {
            options.pathspec(folder)?.disable_pathspec_match(true);
        }
        let index = self.git.index()?;
        let mut marks = std::collections::BTreeMap::new();
        for entry in self.git.statuses(Some(&mut options))?.iter() {
            let path = String::from_utf8_lossy(entry.path_bytes()).into_owned();
            let inside = if folder.is_empty() {
                Some(path.as_str())
            } else {
                path.strip_prefix(folder)
                    .and_then(|rest| rest.strip_prefix('/'))
            };
            let Some(inside) = inside.filter(|inside| !inside.is_empty() && !path.ends_with('/'))
            else {
                continue;
            };
            let (name, deeper) = match inside.split_once('/') {
                Some((name, _)) => (name, true),
                None => (inside, false),
            };
            let bits = entry.status();
            let mark = if bits.is_conflicted() {
                Mark::Conflicted
            } else if bits.intersects(Bits::WT_NEW | Bits::INDEX_NEW)
                && !(deeper && self.knows(&index, folder, name))
            {
                Mark::New
            } else {
                Mark::Changed
            };
            let known = marks.entry(name.to_owned()).or_insert(mark);
            *known = (*known).max(mark);
        }
        Ok(marks.into_iter().collect())
    }

    /// Whether git has a file below a folder already.
    fn knows(&self, index: &git2::Index, folder: &str, name: &str) -> bool {
        let below = if folder.is_empty() {
            format!("{name}/")
        } else {
            format!("{folder}/{name}/")
        };
        let known = index.find_prefix(&below).is_ok();
        known
            && self
                .head_commit()
                .ok()
                .flatten()
                .and_then(|head| head.tree().ok())
                .is_some_and(|tree| {
                    tree.get_path(Path::new(below.trim_end_matches('/')))
                        .is_ok()
                })
    }

    /// Whether Sync has something to send: a changed file, or a commit
    /// the remote does not have.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn has_work(&self) -> Result<bool> {
        if !self.raw_status()?.is_empty() {
            return Ok(true);
        }
        let (Some(branch), Some(head)) = (self.branch_name(), self.head_id()) else {
            return Ok(false);
        };
        Ok(match self.remote_tip(&branch) {
            Some(tip) => !self.contains(tip, head),
            None => true,
        })
    }

    /// The words of the last commit: its first line, and the rest.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn last_words(&self) -> Result<Option<(String, String)>> {
        Ok(match self.head_id() {
            Some(head) => {
                let commit = self.commit_details(&head.to_string())?;
                Some((commit.summary, commit.body))
            }
            None => None,
        })
    }
}
