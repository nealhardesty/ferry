//! What differs from the last commit; staging; committing.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ferry_store::own;
use git2::{
    AttrCheckFlags, Commit, Index, ObjectType, Oid, Repository, Status as Bits, StatusOptions,
    Tree, TreeWalkMode, TreeWalkResult,
};

use crate::error::{Error, Kind, Result};
use crate::place::{folded, staged_at};
use crate::repo::{Changing, Identity, Repo};
use crate::spot::{Candidate, Content};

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
        .include_unreadable(true)
        // Unless told so, libgit2 writes the index after a look, and holds
        // its lock without Ferry's mark. Only `refresh` writes it.
        .update_index(false);
    options
}

/// How often the files are looked at again when one changed under the look,
/// and how much longer is waited each time.
const LOOKS: u32 = 6;
const BETWEEN_LOOKS: Duration = Duration::from_millis(20);

/// Looks at the files. Another app may save or delete one between the moment
/// its size is asked and the moment it is read. libgit2 then gives up the
/// whole look, so it is done again. `Conflict`, `git.busy`, if that goes on.
pub(crate) fn look_at_files<T>(mut look: impl FnMut() -> Result<T>) -> Result<T> {
    for tried in 1..LOOKS {
        match look() {
            Err(error) if matches!(error.code(), Some("git.busy" | "store.not_found")) => {
                std::thread::sleep(BETWEEN_LOOKS * tried);
            }
            done => return done,
        }
    }
    look()
}

/// A look after which libgit2 writes to the index what it saw.
pub(crate) fn look_and_write(git: &Repository) -> Result<()> {
    let mut options = options();
    options.update_index(true);
    look_at_files(|| {
        git.statuses(Some(&mut options))?;
        Ok(())
    })
}

/// Whether a path, or a folder it is in, is one of `twins`.
pub(crate) fn is_twin(twins: &HashSet<String>, path: &str) -> bool {
    !twins.is_empty()
        && path
            .match_indices('/')
            .map(|(at, _)| at)
            .chain([path.len()])
            .any(|end| {
                path.get(..end)
                    .is_some_and(|part| twins.contains(&folded(part)))
            })
}

/// What Ferry itself is doing to the files right now: the queue and the
/// ordinary syncs write beside a file and then change places (SPEC §6.6).
struct Passing<'a> {
    root: &'a Path,
    /// The backups in each folder looked at.
    backups: HashMap<PathBuf, Vec<String>>,
    /// See [`Repo::twins`].
    twins: Arc<HashSet<String>>,
}

impl<'a> Passing<'a> {
    fn new(repo: &'a Repo) -> Result<Self> {
        Ok(Self {
            root: &repo.root,
            backups: HashMap::new(),
            twins: match repo.head_commit()? {
                Some(head) => repo.twins(&head.tree()?)?,
                None => Arc::default(),
            },
        })
    }

    /// Whether what git says of a path is no change of the user's: a file
    /// of Ferry's own, one that is gone while its backup is there, or one
    /// that this file system cannot tell from another.
    fn is(&mut self, path: &str, bits: Bits) -> bool {
        path.split('/').any(own::is_transient_name)
            || is_twin(&self.twins, path)
            || (bits.is_wt_deleted() && self.is_being_replaced(path))
    }

    fn is_being_replaced(&mut self, path: &str) -> bool {
        let mut folder = self.root.to_owned();
        for part in path.split('/') {
            let here = folder.join(part);
            let there = fs::symlink_metadata(&here);
            if there.as_ref().is_ok_and(fs::Metadata::is_symlink) {
                // What is behind a link is not this repository's.
                return false;
            }
            if there.is_err() {
                let backup = format!(".{part}{}", own::BACKUP_INFIX);
                return self
                    .backups
                    .entry(folder)
                    .or_insert_with_key(|folder| {
                        fs::read_dir(folder)
                            .into_iter()
                            .flatten()
                            .flatten()
                            .filter_map(|entry| entry.file_name().into_string().ok())
                            .filter(|name| own::is_backup_name(name))
                            .collect()
                    })
                    .iter()
                    .any(|name| name.starts_with(&backup));
            }
            folder = here;
        }
        false
    }
}

impl Repo {
    /// The names in a commit that are one name to this file system though
    /// git keeps them apart, such as `README` and `readme`; folded. Only
    /// one of the two can be there, so what git says of either is about
    /// the other, and a commit made here would take one out.
    pub(crate) fn twins(&self, tree: &Tree<'_>) -> Result<Arc<HashSet<String>>> {
        /// The last answer: most questions are about the same commit.
        static LAST: Mutex<Option<(Oid, Arc<HashSet<String>>)>> = Mutex::new(None);
        let folds = self
            .git
            .config()
            .and_then(|config| config.get_bool("core.ignorecase"))
            .unwrap_or(false);
        if !folds {
            return Ok(Arc::default());
        }
        let last = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, twins)) = &*last()
            && *of == tree.id()
        {
            return Ok(Arc::clone(twins));
        }
        let (mut files, mut folders, mut twins) = (HashSet::new(), HashSet::new(), HashSet::new());
        tree.walk(TreeWalkMode::PreOrder, |folder, item| {
            let name = folded(&format!(
                "{folder}{}",
                String::from_utf8_lossy(item.name_bytes())
            ));
            // Two folders of one name are no trouble: both sets of files
            // are in the one folder there is.
            if item.kind() == Some(ObjectType::Tree) {
                folders.insert(name);
            } else if !files.insert(name.clone()) {
                twins.insert(name);
            }
            TreeWalkResult::Ok
        })?;
        twins.extend(files.intersection(&folders).cloned());
        let twins = Arc::new(twins);
        *last() = Some((tree.id(), Arc::clone(&twins)));
        Ok(twins)
    }

    /// Whether the commit checked out has names this device cannot keep
    /// apart. Edits of such files cannot be told, so Sync says so instead
    /// of saying that all is done.
    pub(crate) fn has_twins(&self) -> Result<bool> {
        Ok(match self.head_commit()? {
            Some(head) => !self.twins(&head.tree()?)?.is_empty(),
            None => false,
        })
    }

    /// Every path that differs, with git's bits for it, but for what Ferry
    /// is in the middle of writing.
    pub(crate) fn raw_status(&self) -> Result<Vec<(String, Bits)>> {
        let mut passing = Passing::new(self)?;
        let mut all = self.every_status()?;
        all.retain(|(path, bits)| !passing.is(path, *bits));
        Ok(all)
    }

    /// Every path that differs, with git's bits for it.
    pub(crate) fn every_status(&self) -> Result<Vec<(String, Bits)>> {
        let mut options = options();
        Ok(
            look_at_files(|| Ok(self.git.statuses(Some(&mut options))?))?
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
                .collect(),
        )
    }

    /// The files that differ from the last commit, by path.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn changes(&self) -> Result<Vec<Change>> {
        let mut options = options();
        options.renames_head_to_index(true);
        let statuses = look_at_files(|| Ok(self.git.statuses(Some(&mut options))?))?;
        let mut passing = Passing::new(self)?;
        let mut changes: Vec<Change> = statuses
            .iter()
            .filter(|entry| !entry.path_bytes().ends_with(b"/"))
            .filter(|entry| {
                !passing.is(&String::from_utf8_lossy(entry.path_bytes()), entry.status())
            })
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
            .or(self.has_twins()?.then_some("git.names.same"))
            .or_else(|| match self.remote_address() {
                Ok(Some(_)) => None,
                Ok(None) => Some("git.remote.missing"),
                Err(error) => error.code(),
            });
        Ok(Status {
            situation,
            upstream: tip
                .and(branch.as_deref())
                .map(|branch| format!("{}/{branch}", self.remote_name())),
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

/// A file, or a folder above it, that cannot be read. It is not committed,
/// and least of all as deleted.
fn shut(path: &str, error: &Error) -> Error {
    match error {
        Error::Git {
            kind: Kind::Quota, ..
        } => Error::new(Kind::Quota, "store.quota").at(path),
        Error::Git { message, .. } => Error::new(Kind::Permission, "git.commit.unreadable")
            .at(path)
            .saying(message.as_deref().unwrap_or_default()),
        Error::Net(_) => Error::new(Kind::Permission, "git.commit.unreadable").at(path),
    }
}

/// How the index spells the folders it knows, for a file system that takes
/// `Notes` and `notes` for one: a new file in either goes in the one that is
/// there, or the repository would have two.
struct Spelling {
    exact: HashSet<String>,
    folded: HashMap<String, String>,
}

impl Spelling {
    fn of(index: &Index, folds: bool) -> Self {
        let mut all = Self {
            exact: HashSet::new(),
            folded: HashMap::new(),
        };
        if folds {
            for entry in index.iter() {
                let path = String::from_utf8_lossy(&entry.path).into_owned();
                for (at, _) in path.rmatch_indices('/') {
                    let folder = &path[..at];
                    if !all.exact.insert(folder.to_owned()) {
                        break;
                    }
                    all.folded
                        .entry(folder.to_ascii_lowercase())
                        .or_insert_with(|| folder.to_owned());
                }
            }
        }
        all
    }

    fn spell(&self, path: &str) -> String {
        for (at, _) in path.rmatch_indices('/') {
            let (folder, rest) = path.split_at(at);
            if self.exact.contains(folder) {
                break;
            }
            if let Some(known) = self.folded.get(&folder.to_ascii_lowercase()) {
                return format!("{known}{rest}");
            }
        }
        path.to_owned()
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
        self.knowing_the_files(|| self.change_index(|index| self.stage_in(index, paths)))
    }

    fn stage_in(&self, index: &mut Index, paths: &[String]) -> Result<()> {
        let on_github = self
            .remote_address()
            .ok()
            .flatten()
            .is_some_and(|remote| remote.address.github_name().is_some());
        let spelling = Spelling::of(index, self.setting("core.ignorecase", false));
        for (path, bits) in self.raw_status()? {
            if !chosen(&path, paths) || bits.is_conflicted() {
                continue;
            }
            if bits.contains(Bits::WT_UNREADABLE) {
                return Err(Error::new(Kind::Permission, "git.commit.unreadable").at(path));
            }
            if bits.is_wt_deleted() {
                // Back since the list was made: the next look sees it. A
                // folder of that name is not the file. Git also says this
                // of a file in a folder it may not look into.
                let there = self.stamp_at(&path).map_err(|error| shut(&path, &error))?;
                if there.is_none_or(|(_, _, is_dir, _)| is_dir) {
                    index.remove_path(Path::new(&path))?;
                }
                continue;
            }
            if !bits.intersects(Bits::WT_NEW | Bits::WT_MODIFIED | Bits::WT_TYPECHANGE) {
                continue;
            }
            let there = self.stamp_at(&path).map_err(|error| shut(&path, &error))?;
            let Some((size, _, is_dir, _)) = there else {
                // Deleted since the list was made: the next look sees it.
                continue;
            };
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
            if is_dir {
                // Another repository, of which git keeps the commit.
                index.add_path(Path::new(&path))?;
            } else {
                #[cfg(test)]
                crate::place::testing::meanwhile(&self.root);
                self.stage_one(index, &spelling, &path)?;
            }
        }
        Ok(())
    }

    fn setting(&self, name: &str, otherwise: bool) -> bool {
        self.git
            .config()
            .and_then(|config| config.get_bool(name))
            .unwrap_or(otherwise)
    }

    /// Stages one file or link as `git add` does. libgit2's own way goes by
    /// the whole path, and would follow a link that took the place of a
    /// folder above it.
    fn stage_one(&self, index: &mut Index, spelling: &Spelling, path: &str) -> Result<()> {
        const FILE: u32 = 0o100_644;
        const PROGRAM: u32 = 0o100_755;
        const LINK: u32 = 0o120_000;
        let failed = |error: std::io::Error| shut(path, &self.failed(path, &error));
        let Some(spot) = self.spot(path).map_err(|error| shut(path, &error))? else {
            return Ok(());
        };
        let Some(mut there) = Candidate::at(spot.at()).map_err(failed)? else {
            if spot.stamp().map_err(failed)?.is_none() {
                return Ok(());
            }
            // A pipe, or a folder by now.
            return Err(Error::new(Kind::Permission, "git.commit.unreadable").at(path));
        };
        // The index may know it by another spelling, and that one stays.
        let known = index.get_path(Path::new(path), 0);
        let name = known.as_ref().map_or_else(
            || spelling.spell(path),
            |known| String::from_utf8_lossy(&known.path).into_owned(),
        );
        let known = known.map(|known| known.mode);
        let is_program = there.is_executable;
        let (id, mode) = match &mut there.content {
            Content::Link(to) => (self.git.blob(to)?, LINK),
            Content::File(file, _) => {
                let mode = match known {
                    // Where there are no links, git keeps one as a file.
                    Some(LINK) if !self.setting("core.symlinks", true) => LINK,
                    Some(known @ (FILE | PROGRAM)) if !self.setting("core.filemode", true) => known,
                    _ if is_program && self.setting("core.filemode", true) => PROGRAM,
                    _ => FILE,
                };
                (self.blob_of(file, Some(path)).map_err(failed)?, mode)
            }
        };
        let mut entry = crate::place::entry(&name, id, mode);
        there.remember(&mut entry);
        index.add(&entry)?;
        Ok(())
    }

    /// Unstages files, or what is below folders; an empty list is all. The
    /// files are not touched.
    ///
    /// # Errors
    ///
    /// When the index cannot be written.
    pub fn unstage(&self, paths: &[String]) -> Result<()> {
        self.knowing_the_files(|| self.change_index(|index| self.unstage_in(index, paths, None)))
    }

    /// The same, but for what was staged since the index was as it `was`.
    pub(crate) fn unstage_what_was(&self, paths: &[String], was: &Index) -> Result<()> {
        self.change_index(|index| self.unstage_in(index, paths, Some(was)))
    }

    fn unstage_in(&self, index: &mut Index, paths: &[String], was: Option<&Index>) -> Result<()> {
        let is_newer = |index: &Index, path: &str| {
            was.is_some_and(|was| {
                staged_at(index, path).map(|entry| entry.id)
                    != staged_at(was, path).map(|entry| entry.id)
            })
        };
        let staged: Vec<String> = self
            .raw_status()?
            .into_iter()
            .filter(|(path, bits)| {
                chosen(path, paths)
                    && !is_newer(index, path)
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
        Ok(())
    }

    /// Commits what is staged.
    ///
    /// # Errors
    ///
    /// `Unsupported`: `git.commit.nothing`, `git.commit.message`,
    /// `git.identity.missing`, `git.names.same`; `Conflict` with a `git.state.…` code.
    pub fn commit(&self, message: &str, identity: Option<&Identity>) -> Result<Oid> {
        let done = self.commit_staged(message, identity)?;
        self.refresh_what_is_much();
        Ok(done)
    }

    fn commit_staged(&self, message: &str, identity: Option<&Identity>) -> Result<Oid> {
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
        if let Some(parent) = &parent
            && let Some(twin) = self.twins(&parent.tree()?)?.iter().min()
        {
            return Err(Error::new(Kind::Unsupported, "git.names.same").at(twin));
        }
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
    ///
    /// Reading every file takes long, and libgit2 then writes the index by
    /// itself: there would be nothing to say whose its lock is.
    pub(crate) fn refresh(&self) {
        let _ = self.let_write_index(|git| {
            #[cfg(test)]
            crate::place::testing::meanwhile(&self.root);
            look_and_write(git)?;
            #[cfg(test)]
            crate::place::testing::meanwhile(&self.root);
            Ok(())
        });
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
        let mut passing = Passing::new(self)?;
        for entry in look_at_files(|| Ok(self.git.statuses(Some(&mut options))?))?.iter() {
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
            if passing.is(&path, bits) {
                continue;
            }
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
