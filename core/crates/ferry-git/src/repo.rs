//! A working copy: opened, looked at, and held while it is changed.
//!
//! # Being killed at any moment
//!
//! Whoever changes a repository holds [`Changing`]: a lock on a file in
//! `.git/ferry`, which the system releases when the process ends however
//! it ends, and a mark that says a change is under way. Finding the mark
//! while holding the lock means the last holder was cut off. Then git's
//! own lock files that it left are removed, and a move of the working
//! copy it had begun is finished (`place.rs`). Git's own objects and
//! references need nothing: each is written whole or not at all.
//!
//! # Whose lock file
//!
//! A lock file of git's does not say who made it, and another git may be at
//! work by now: `git commit -a` holds `index.lock` for as long as its editor is
//! open. So Ferry marks the moments in which it writes the index itself. An
//! `index.lock` from such a moment is Ferry's; any other is only taken for
//! a dead one after an hour. The same with `shallow.lock`. The locks of references are held for
//! milliseconds, so one that stands still for two seconds is dead.
//!
//! Whoever only looks ([`Repo::finish_cut_off`]) removes no lock at all, and
//! does nothing while one is there.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{ErrorKind as Io, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use git2::{
    Branch, BranchType, Commit, Index, IndexEntry, Oid, Repository, RepositoryOpenFlags,
    RepositoryState, Signature,
};

use crate::address::{Address, ParsedAddress};
use crate::error::{Error, Kind, Result};
use crate::net::ORIGIN;
use crate::place::Taken;
use crate::setup;
use crate::status::Situation;

/// Ferry's own folder inside `.git`.
pub(crate) const OWN: &str = "ferry";
const LOCK: &str = "lock";
const RUNNING: &str = "running";
/// Is there while Ferry writes the index, and so while `index.lock` is its.
const WRITING: &str = "writing-index";
const INDEX_LOCK: &str = "index.lock";
/// The index while Ferry works on it, in Ferry's own folder.
const COPY: &str = "refreshed-index";
/// How the text of `git.busy` begins when Ferry was cut off, and cannot tell
/// whether the `index.lock` that is there is its own. No name is in that text.
pub const UNMARKED: &str = "a lock without a mark";
/// The same while the index learns what a look has read, and the lock of
/// whoever does that: nobody holds the repository meanwhile.
const LOOKED: &str = "looked-index";
const LOOKING: &str = "looking";
/// What every look reads again, in bytes, before that is worth writing the
/// index: a hundred small files, or a few large ones.
const MUCH: u64 = 6 * 1024 * 1024;
/// What opening one more file costs, in bytes that are read meanwhile.
const ONE_FILE: u64 = 64 * 1024;
/// How often the index is changed anew when another git was in the way, and
/// how much longer is waited each time.
const TRIES: u32 = 5;
const BETWEEN: Duration = Duration::from_millis(20);
const SHALLOW_LOCK: &str = "shallow.lock";
/// Is there while a fetch of Ferry's may write `.git/shallow`, and is renewed
/// until it does.
const WRITING_SHALLOW: &str = "writing-shallow";
const RENEWED: Duration = Duration::from_secs(1);
/// A `shallow.lock` made so soon after that mark is Ferry's.
const SOON: Duration = Duration::from_secs(10);
/// What libgit2 locks for Ferry at the top of `.git`: by a change, and for
/// the last two by a fetch.
const OWN_LOCKS: [&str; 6] = [
    INDEX_LOCK,
    "HEAD.lock",
    "packed-refs.lock",
    "config.lock",
    "FETCH_HEAD.lock",
    SHALLOW_LOCK,
];
/// After so long nobody is still writing a commit message.
const LEFT: Duration = Duration::from_secs(60 * 60);
/// How long the last call of a process that was ended may still take.
const DYING: Duration = Duration::from_millis(50);
/// How long a change waits for whoever holds the repository: another process
/// of Ferry's may only be putting an index in place that knows the files.
const PATIENCE: Duration = Duration::from_millis(200);
/// No git holds the lock of a reference for so long.
const STILL: Duration = Duration::from_secs(2);

/// Who commits are made as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The name.
    pub name: String,
    /// The address.
    pub email: String,
}

impl Identity {
    pub(crate) fn signature(&self) -> Result<Signature<'static>> {
        Signature::now(self.name.trim(), self.email.trim())
            .map_err(|_| Error::new(Kind::Unsupported, "git.identity.missing"))
    }
}

/// A working copy.
pub struct Repo {
    pub(crate) git: Repository,
    pub(crate) root: PathBuf,
    /// Files that were replaced or removed, and wait for the last look.
    pub(crate) taken: Mutex<Vec<Taken>>,
    /// How many files were given back since this was opened.
    pub(crate) gave_back: AtomicUsize,
    /// Whoever held this before was cut off.
    pub(crate) after_a_cut: AtomicBool,
    /// Why the index does not say yet what a discard did.
    pub(crate) index_left: Mutex<Option<Error>>,
    /// A move is finished or undone that changes how lines end.
    pub(crate) line_ends_change: AtomicBool,
    /// The file system cannot make two files change places.
    pub(crate) no_exchange: AtomicBool,
}

impl std::fmt::Debug for Repo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Repo({})", self.root.display())
    }
}

impl Repo {
    /// Opens the working copy whose top is `root`. Changes nothing.
    ///
    /// # Errors
    ///
    /// `NotFound`: `git.repo.missing` when the folder is gone, and
    /// `git.open.not-a-repository`. `Unsupported`, `git.open.unsupported`,
    /// for a bare repository, for one whose files or history are kept
    /// somewhere else, and for a feature of git this build does not know.
    pub fn open(root: &Path) -> Result<Self> {
        setup::ready()?;
        let not_one =
            || Error::new(Kind::NotFound, "git.open.not-a-repository").at(root.to_string_lossy());
        // A folder may be handed over by a link to it. It is followed once,
        // here, and never again.
        let resolved = fs::symlink_metadata(root)
            .is_ok_and(|found| found.is_symlink())
            .then(|| fs::canonicalize(root).ok())
            .flatten();
        let root = resolved.as_deref().unwrap_or(root);
        match fs::symlink_metadata(root) {
            Ok(found) if found.is_dir() => {}
            Ok(_) => return Err(not_one()),
            Err(error) if error.kind() == Io::NotFound => {
                return Err(
                    Error::new(Kind::NotFound, "git.repo.missing").at(root.to_string_lossy())
                );
            }
            Err(error) => return Err(Error::io(root, &error)),
        }
        let unsupported =
            |why: &str| Error::new(Kind::Unsupported, "git.open.unsupported").saying(why);
        let dot_git = root.join(".git");
        match fs::symlink_metadata(&dot_git) {
            Ok(found) if found.is_dir() => {}
            // A submodule or a linked worktree: its history is elsewhere.
            Ok(_) => return Err(unsupported("its .git is not a folder")),
            Err(error) if error.kind() == Io::NotFound => {
                return Err(not_one().saying(what_is_missing(root)));
            }
            Err(error) => return Err(Error::io(&dot_git, &error)),
        }
        let git = Repository::open_ext(
            root,
            RepositoryOpenFlags::NO_SEARCH,
            std::iter::empty::<&std::ffi::OsStr>(),
        )
        .map_err(|error| match error.code() {
            git2::ErrorCode::NotFound => not_one().saying(what_is_missing(root)),
            _ => unsupported(error.message()),
        })?;
        if git.is_bare() {
            return Err(unsupported("it has no working copy"));
        }
        // A repository's configuration can say its files are in another
        // folder. Ferry writes in this one and nowhere else.
        let same = |a: Option<&Path>, b: &Path| {
            a.and_then(|a| fs::canonicalize(a).ok()) == fs::canonicalize(b).ok()
        };
        if !same(git.workdir(), root) || !same(Some(git.commondir()), &dot_git) {
            return Err(unsupported(
                "its files or its history are in another folder",
            ));
        }
        // What an ordinary sync keeps in a synced folder is no part of the
        // work (SPEC §6.8, §17.5).
        git.add_ignore_rule(&format!("{}/\n", ferry_store::own::TRASH_DIR))?;
        Ok(Self {
            git,
            root: root.to_owned(),
            taken: Mutex::default(),
            gave_back: AtomicUsize::new(0),
            after_a_cut: AtomicBool::new(false),
            index_left: Mutex::new(None),
            line_ends_change: AtomicBool::new(false),
            no_exchange: AtomicBool::new(false),
        })
    }

    /// Opens a working copy to change it, and first finishes what a
    /// holder that was cut off had begun.
    ///
    /// # Errors
    ///
    /// As [`open`](Self::open); `Conflict`, code `git.busy`, while another
    /// program holds it.
    pub fn change(root: &Path) -> Result<Changing> {
        let mut changing = Self::hold(root)?;
        changing.finish_move()?;
        changing.keeps_mark = false;
        Ok(changing)
    }

    /// Holds a working copy and leaves what was cut off as it is: for what
    /// touches none of its files, such as
    /// [`given_back_seen`](Changing::given_back_seen). It works also when
    /// nothing can finish that move.
    ///
    /// # Errors
    ///
    /// As [`change`](Self::change), but for those of finishing a move.
    pub fn hold(root: &Path) -> Result<Changing> {
        let mut held = Self::hold_as(root, false)?;
        // What was cut off is not finished, and the next one is to know. A
        // move has its note for that.
        held.keeps_mark = held.left.is_some() && !held.is_moving();
        Ok(held)
    }

    /// Finishes a move that was cut off, for somebody who only looks at the
    /// repository. It is left as it is, and `None` returned, while anybody
    /// else is at work in it, and when another tool has begun something or
    /// has checked out another branch since: that is for the next
    /// [`change`](Self::change), or for a person. Otherwise returns how many
    /// files were given back.
    ///
    /// # Errors
    ///
    /// As [`change`](Self::change), but for `git.busy`.
    pub fn finish_cut_off(root: &Path) -> Result<Option<usize>> {
        let repo = Self::open(root)?;
        if !repo.is_moving() || repo.is_locked() {
            return Ok(None);
        }
        let mut held = match Self::hold_as(root, true) {
            Err(error) if error.code() == Some("git.busy") => return Ok(None),
            held => held?,
        };
        if !held.may_be_finished_by_a_look()? {
            return Ok(None);
        }
        match held.finish_move() {
            // Another git began something meanwhile.
            Err(error)
                if error
                    .code()
                    .is_some_and(|code| code == "git.busy" || code.starts_with("git.state.")) =>
            {
                return Ok(None);
            }
            done => done?,
        }
        // The files that were put in place are new to the index.
        held.refresh();
        if let Some(since) = held.left {
            // The mark tells the next change whose the locks are.
            held.keeps_mark = !held.locks_since(since).is_empty();
        }
        Ok(Some(held.gave_back()))
    }

    /// Whether another program holds the index or HEAD, or did when it ended.
    fn is_locked(&self) -> bool {
        [INDEX_LOCK, "HEAD.lock"]
            .iter()
            .any(|name| fs::symlink_metadata(self.git.path().join(name)).is_ok())
    }

    fn hold_as(root: &Path, only_looks: bool) -> Result<Changing> {
        let repo = Self::open(root)?;
        setup::refuse_look_alikes(&repo.git)?;
        let own = repo.own_folder()?;
        let busy = || Error::new(Kind::Conflict, "git.busy");
        let path = own.join(LOCK);
        let patience = if only_looks { Duration::ZERO } else { PATIENCE };
        let lock = Lock::take_within(&path, patience)
            .map_err(|error| Error::io(&path, &error))?
            .ok_or_else(busy)?;
        let running = own.join(RUNNING);
        let left = made(&running);
        if left.is_some() {
            // The system lets go of the lock of a process that is ended a
            // moment before its last call is done: an `index.lock` came
            // 1 ms after the kill.
            std::thread::sleep(DYING);
        }
        if only_looks {
            if repo.is_locked() {
                return Err(busy());
            }
        } else {
            if let Some(since) = left {
                repo.remove_stale_locks(since);
            }
            repo.remove_shallow_lock();
        }
        let locked = repo.git.path().join(INDEX_LOCK);
        if fs::symlink_metadata(&locked).is_ok() {
            let error = busy().at(INDEX_LOCK);
            return Err(match left {
                Some(left) => error.saying(about_a_lock(&locked, &running, left)),
                None => error,
            });
        }
        // No lock is there, so none is Ferry's.
        let _ = fs::remove_file(own.join(WRITING));
        repo.clear_index_copy(COPY);
        if !only_looks && fs::symlink_metadata(own.join(LOOKED)).is_ok() {
            // Unless somebody is at work on it.
            if let Ok(Some(_looking)) = Lock::take(&own.join(LOOKING)) {
                repo.clear_index_copy(LOOKED);
            }
        }
        repo.after_a_cut.store(left.is_some(), Ordering::Relaxed);
        let keeps_mark = only_looks && left.is_some();
        if !keeps_mark {
            let _ = fs::remove_file(&running);
            // Whose it is, for the log of the next one.
            File::create_new(&running)
                .and_then(|mut file| write!(file, "{}", std::process::id()))
                .map_err(|error| Error::io(&running, &error))?;
        }
        Ok(Changing {
            repo,
            running,
            left,
            keeps_mark,
            _lock: lock,
        })
    }

    pub(crate) fn own_folder(&self) -> Result<PathBuf> {
        let own = self.git.path().join(OWN);
        fs::create_dir_all(&own).map_err(|error| Error::io(&own, &error))?;
        // Ferry empties folders in it. Those of another place are not its.
        if fs::symlink_metadata(&own).is_ok_and(|found| found.is_symlink()) {
            return Err(Error::new(Kind::Unsupported, "git.open.unsupported")
                .saying("its .git/ferry is a link"));
        }
        Ok(own)
    }

    /// Changes the index. Another git may change it too while Ferry reads
    /// files for that, and none of its work may be lost. So the new index is
    /// written beside the old one, and takes its place only if that is still
    /// what it was made from. Otherwise all is done again, a few times. What
    /// `change` does besides must bear that.
    ///
    /// # Errors
    ///
    /// Those of `change`; `Conflict`, `git.busy`, when another git holds the
    /// index or goes on changing it.
    pub(crate) fn change_index<T>(
        &self,
        mut change: impl FnMut(&mut Index) -> Result<T>,
    ) -> Result<T> {
        let mut index = self.git.index()?;
        let mut done = Ok(None);
        for tried in 0..TRIES {
            std::thread::sleep(BETWEEN * tried);
            done = self.on_a_copy(
                COPY,
                |copy, before, _| {
                    index.read(true)?;
                    if content(&self.git.path().join("index")).ok().as_ref() != Some(before) {
                        return Ok(None);
                    }
                    let done = change(&mut index)?;
                    write_changes(&index, copy)?;
                    Ok(Some((done, None)))
                },
                |read, new| self.replace_index(read, new),
            );
            if !matches!(done, Ok(None)) {
                break;
            }
        }
        // As it is on the disk now.
        index.read(true)?;
        done?.ok_or_else(|| Error::new(Kind::Conflict, "git.busy").at(INDEX_LOCK))
    }

    /// Lets libgit2 write to the index by itself, on a copy of which it then
    /// holds the lock: once, and for nothing if another git is in the way.
    pub(crate) fn let_write_index(&self, write: impl Fn(&Repository) -> Result<()>) -> Result<()> {
        self.write_a_copy(COPY, write, |read, new| self.replace_index(read, new))
            .map(drop)
    }

    /// The same, on a copy of any name, which `replace` puts in place.
    fn write_a_copy(
        &self,
        name: &str,
        write: impl Fn(&Repository) -> Result<()>,
        replace: impl FnOnce(Option<&[u8]>, &Path) -> Result<bool>,
    ) -> Result<bool> {
        let done = self.on_a_copy(
            name,
            |copy, before, began| {
                if before.is_none() {
                    return Ok(None);
                }
                let git = Repository::open(self.git.path())?;
                git.set_index(&mut Index::open(copy)?)?;
                write(&git)?;
                // A file saved since is read again by whoever looks.
                Ok(Some(((), Some(began))))
            },
            replace,
        )?;
        Ok(done.is_some())
    }

    /// Lets the index remember what the files look like, after somebody has
    /// looked at the repository: files that were written again, by a sync
    /// say, are read at every look until it does. It is done only for much
    /// more than `known`, which is what this returned the last time: about
    /// how many bytes that is. What has really changed is among them.
    ///
    /// Nobody waits for this: the files are read without holding the
    /// repository, and only the last step holds it, for a moment. `turn` is
    /// asked for the caller's own leave to do that; `None` ends it.
    ///
    /// # Errors
    ///
    /// `Conflict`, `git.busy`, and nothing is changed, while anybody else is
    /// at work in it, has begun something, or has changed the index.
    pub fn remember_files<T>(
        root: &Path,
        known: u64,
        turn: impl FnOnce() -> Option<T>,
    ) -> Result<u64> {
        let repo = Self::open(root)?;
        let much = repo.unremembered()?;
        if much < known.saturating_add(MUCH) {
            return Ok(much.min(known));
        }
        let busy = || Error::new(Kind::Conflict, "git.busy");
        let may = |repo: &Self| {
            let situation = repo.situation();
            !repo.is_moving()
                && !repo.is_locked()
                && (situation == Situation::Detached || situation.blocked().is_none())
        };
        // Somebody holds it, or was cut off: the next change sees to that,
        // which takes a while, and nobody is to wait for this.
        let running = repo.own_folder()?.join(RUNNING);
        let is_held = || fs::symlink_metadata(&running).is_ok();
        if !may(&repo) || is_held() {
            return Err(busy());
        }
        let looking = repo.own_folder()?.join(LOOKING);
        let _looking = Lock::take(&looking)
            .map_err(|error| Error::io(&looking, &error))?
            .ok_or_else(busy)?;
        let done = repo.write_a_copy(LOOKED, crate::status::look_and_write, |read, new| {
            let Some(_turn) = turn() else {
                return Ok(false);
            };
            if is_held() {
                return Ok(false);
            }
            let held = Self::hold_as(root, true)?;
            Ok(may(&held) && held.replace_index(read, new)?)
        })?;
        if done {
            repo.unremembered()
        } else {
            Err(busy())
        }
    }

    /// What a look reads of files that are not as the index remembers them.
    pub(crate) fn unremembered(&self) -> Result<u64> {
        let mut index = self.git.index()?;
        index.read(false)?;
        let cost = |entry: IndexEntry| {
            let path = self.root.join(&*String::from_utf8_lossy(&entry.path));
            let found = fs::symlink_metadata(path).ok()?;
            (!found.is_dir() && !is_as(&entry, &found)).then_some(found.len() + ONE_FILE)
        };
        Ok(index.iter().filter_map(cost).sum())
    }

    /// Makes a copy of the index, which `change` may write to and which then
    /// takes the index's place. `change` is told what the index held and
    /// when it was copied, by the clock that files get their times from, and
    /// says how old the new one is to be: as old as the one there was, if
    /// nothing. `None`: another git was in the way.
    ///
    /// Git reads a file again that is as new as the index or newer, since it
    /// may have changed without showing it. An index that is newer than what
    /// was looked at would hide that.
    fn on_a_copy<T>(
        &self,
        name: &str,
        change: impl FnOnce(
            &Path,
            &Option<Vec<u8>>,
            SystemTime,
        ) -> Result<Option<(T, Option<SystemTime>)>>,
        replace: impl FnOnce(Option<&[u8]>, &Path) -> Result<bool>,
    ) -> Result<Option<T>> {
        let copy = self.own_folder()?.join(name);
        let index = self.git.path().join("index");
        let failed = |error: std::io::Error| Error::io(&index, &error);
        self.clear_index_copy(name);
        let written = made(&index);
        let before = content(&index).map_err(failed)?;
        let as_old_as = |then: Option<SystemTime>| {
            let file = File::options().write(true).open(&copy)?;
            if let Some(then) = then {
                file.set_modified(then)?;
            }
            file.sync_all()
        };
        let done = (|| {
            // Android gives files the time of a coarser clock than the
            // system's, which may be some milliseconds behind it.
            fs::write(&copy, before.as_deref().unwrap_or_default()).map_err(failed)?;
            #[cfg(test)]
            crate::place::testing::copied(&copy);
            let began = fs::metadata(&copy)
                .and_then(|copy| copy.modified())
                .map_err(failed)?;
            match before {
                Some(_) => as_old_as(written),
                None => fs::remove_file(&copy),
            }
            .map_err(failed)?;
            let Some((done, as_of)) = change(&copy, &before, began)? else {
                return Ok(None);
            };
            if content(&copy).map_err(failed)? == before {
                return Ok(Some(done));
            }
            as_old_as(as_of.or(written).or(Some(began))).map_err(failed)?;
            #[cfg(test)]
            crate::place::testing::before_the_index(&self.root);
            let replaced = replace(before.as_deref(), &copy)?;
            Ok(replaced.then_some(done))
        })();
        self.clear_index_copy(name);
        done
    }

    /// Also what a run that was cut off has left.
    fn clear_index_copy(&self, name: &str) {
        let copy = self.git.path().join(OWN).join(name);
        let _ = fs::remove_file(copy.with_extension("lock"));
        let _ = fs::remove_file(copy);
    }

    /// Puts a new index, whole and on the disk, in the place of the one that
    /// was `read`. `false`: another git has the index, or has changed it.
    fn replace_index(&self, read: Option<&[u8]>, new: &Path) -> Result<bool> {
        let index = self.git.path().join("index");
        let lock = self.git.path().join(INDEX_LOCK);
        let mark = self.own_folder()?.join(WRITING);
        let _ = fs::remove_file(&mark);
        File::create_new(&mark).map_err(|error| Error::io(&mark, &error))?;
        // As git does: who makes this file has the index. It stays empty.
        // The new index is as old as the look it is of, and a lock of that
        // age would not pass for Ferry's.
        let locked = File::create_new(&lock);
        #[cfg(test)]
        crate::place::testing::cut(crate::place::testing::Cut::Refreshing)?;
        let done = match locked {
            Err(error) if error.kind() == Io::AlreadyExists => Ok(false),
            Err(error) => Err(error),
            Ok(_) => {
                let done = content(&index).and_then(|now| {
                    if now.as_deref() != read {
                        return Ok(false);
                    }
                    fs::rename(new, &index)?;
                    Ok(true)
                });
                let _ = fs::remove_file(&lock);
                done
            }
        };
        let _ = fs::remove_file(&mark);
        done.map_err(|error| Error::io(&index, &error))
    }

    /// Removes the lock files of git's that Ferry left when it was cut off.
    /// See the top of this file.
    fn remove_stale_locks(&self, since: SystemTime) {
        let index = self.git.path().join(INDEX_LOCK);
        let writing = made(&self.git.path().join(OWN).join(WRITING));
        if let Some(locked) = made(&index).filter(|locked| *locked >= since)
            && (writing.is_some_and(|writing| locked >= writing) || age(locked) > LEFT)
        {
            let _ = fs::remove_file(&index);
        }
        let others = self.locks_since(since);
        // Git may hold this one through a whole fetch: `remove_shallow_lock`.
        let shallow = self.git.path().join(SHALLOW_LOCK);
        let others = || {
            others
                .iter()
                .filter(|(path, _)| *path != index && *path != shallow)
        };
        if others().any(|(_, locked)| age(*locked) < STILL) {
            std::thread::sleep(STILL);
        }
        for (path, locked) in others() {
            if made(path) == Some(*locked) {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// Removes the `shallow.lock` of a fetch of Ferry's that was cut off, and
    /// one of anybody's that is older than any fetch. Until it is gone no
    /// fetch that receives something succeeds, and nobody else removes it:
    /// git leaves that to a person, who on a phone cannot.
    fn remove_shallow_lock(&self) {
        let lock = self.git.path().join(SHALLOW_LOCK);
        let mark = self.git.path().join(OWN).join(WRITING_SHALLOW);
        if let Some(locked) = made(&lock) {
            let is_ours = made(&mark).is_some_and(|marked| {
                locked
                    .duration_since(marked)
                    .is_ok_and(|after| after <= SOON)
            });
            if is_ours || age(locked) > LEFT {
                let _ = fs::remove_file(&lock);
            }
        }
        let _ = fs::remove_file(&mark);
    }

    /// For one fetch, by whoever holds the repository.
    pub(crate) fn shallow_mark(&self) -> Result<ShallowMark> {
        Ok(ShallowMark {
            mark: self.own_folder()?.join(WRITING_SHALLOW),
            lock: self.git.path().join(SHALLOW_LOCK),
            renewed: Cell::new(None),
        })
    }

    /// The lock files Ferry can have left, made since a time, and when. An
    /// older one is somebody else's for certain, and so is one of another
    /// name.
    fn locks_since(&self, since: SystemTime) -> Vec<(PathBuf, SystemTime)> {
        fn walk(
            folder: &Path,
            since: SystemTime,
            depth: u32,
            found: &mut Vec<(PathBuf, SystemTime)>,
        ) {
            let Ok(entries) = fs::read_dir(folder) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    if depth > 0 {
                        walk(&path, since, depth - 1, found);
                    }
                } else if path.extension().is_some_and(|ext| ext == "lock")
                    && let Some(locked) = made(&path).filter(|locked| *locked >= since)
                {
                    found.push((path, locked));
                }
            }
        }
        let mut found = Vec::new();
        for name in OWN_LOCKS {
            let path = self.git.path().join(name);
            if let Some(locked) = made(&path).filter(|locked| *locked >= since) {
                found.push((path, locked));
            }
        }
        // The rest are beside the reference they lock.
        walk(&self.git.path().join("refs"), since, 16, &mut found);
        found
    }

    /// What every new repository of Ferry's needs, after a clone and when
    /// an existing one is added.
    pub fn adopt(root: &Path) -> Result<()> {
        let repo = Self::open(root)?;
        if cfg!(any(target_os = "ios", target_os = "android")) {
            // The executable bit cannot be set here and is taken from the
            // index (SPEC §11.1). A repository made elsewhere may say it
            // can, and then every script in it would look changed.
            repo.git.config()?.set_bool("core.filemode", false)?;
        }
        if let (Some(branch), Some(head)) = (repo.branch_name(), repo.head_id())
            && let Some(tip) = repo.remote_tip(&branch)
            && repo.contains(head, tip)
        {
            repo.saw(&branch, tip)?;
        }
        repo.note_server()
    }

    /// The working copy's top folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    // ------------------------------------------------------------ where

    /// What it is in the middle of.
    #[must_use]
    pub fn situation(&self) -> Situation {
        match self.git.state() {
            RepositoryState::Clean => {}
            RepositoryState::Merge => return Situation::Merge,
            RepositoryState::Rebase
            | RepositoryState::RebaseInteractive
            | RepositoryState::RebaseMerge => return Situation::Rebase,
            _ => return Situation::Other,
        }
        match self.git.head() {
            Ok(_) if self.git.head_detached().unwrap_or(false) => Situation::Detached,
            Ok(_) => Situation::Normal,
            Err(error) if error.code() == git2::ErrorCode::UnbornBranch => Situation::NoCommits,
            // The branch's file is damaged. That is not "no commit yet".
            Err(_) => Situation::Other,
        }
    }

    /// Refuses what Sync cannot work with (SPEC §11.2).
    ///
    /// # Errors
    ///
    /// `Conflict`, with a `git.state.…` code.
    pub(crate) fn must_be_ordinary(&self) -> Result<()> {
        if let Some(code) = self.situation().blocked() {
            return Err(Error::new(Kind::Conflict, code));
        }
        if self.git.index()?.has_conflicts() {
            return Err(Error::new(Kind::Conflict, "git.state.conflicts"));
        }
        Ok(())
    }

    /// The branch checked out, one without a commit yet included.
    #[must_use]
    pub fn branch_name(&self) -> Option<String> {
        let head = self.git.find_reference("HEAD").ok()?;
        let target = head.symbolic_target().ok().flatten()?;
        target.strip_prefix("refs/heads/").map(str::to_owned)
    }

    /// The branch, or the short ID of the commit when there is none.
    #[must_use]
    pub fn branch_or_commit(&self) -> String {
        self.branch_name().unwrap_or_else(|| {
            self.head_id()
                .map(|id| id.to_string().chars().take(7).collect())
                .unwrap_or_default()
        })
    }

    pub(crate) fn head_id(&self) -> Option<Oid> {
        self.git.head().ok()?.target()
    }

    pub(crate) fn head_commit(&self) -> Result<Option<Commit<'_>>> {
        use git2::ErrorCode;
        match self.git.head() {
            Ok(head) => Ok(Some(head.peel_to_commit()?)),
            Err(error) if matches!(error.code(), ErrorCode::UnbornBranch | ErrorCode::NotFound) => {
                Ok(None)
            }
            // One that cannot be read is not one without a commit.
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn local(&self, name: &str) -> Option<Branch<'_>> {
        self.git.find_branch(name, BranchType::Local).ok()
    }

    /// Whether everything in `old` is in `new` too.
    pub(crate) fn contains(&self, new: Oid, old: Oid) -> bool {
        new == old || self.git.graph_descendant_of(new, old).unwrap_or(false)
    }

    // ------------------------------------------------------- the remote

    /// The name git knows the remote by: the one the branch follows, or
    /// `origin`, or the only one there is.
    pub(crate) fn remote_name(&self) -> String {
        let names: Vec<String> = self
            .git
            .remotes()
            .map(|names| names.iter().flatten().map(str::to_owned).collect())
            .unwrap_or_default();
        let followed = self.branch_name().and_then(|branch| {
            let config = self.git.config().ok()?;
            config.get_string(&format!("branch.{branch}.remote")).ok()
        });
        followed
            .filter(|name| names.contains(name))
            .or_else(|| names.iter().find(|name| *name == ORIGIN).cloned())
            .or_else(|| names.first().cloned())
            .unwrap_or_else(|| ORIGIN.to_owned())
    }

    /// The remote's address, with what was hidden in it apart. `None`: it
    /// has no remote.
    ///
    /// # Errors
    ///
    /// As [`Address::parse`].
    pub fn remote_address(&self) -> Result<Option<ParsedAddress>> {
        let Ok(remote) = self.git.find_remote(&self.remote_name()) else {
            return Ok(None);
        };
        let url = remote
            .url()
            .map_err(|_| Error::new(Kind::Unsupported, "git.remote.invalid"))?;
        if url.is_empty() {
            return Ok(None);
        }
        Address::parse(url).map(Some)
    }

    /// Gives the repository a remote, or the one it has a new address.
    ///
    /// # Errors
    ///
    /// When `.git/config` cannot be written.
    pub fn set_remote(&self, address: &Address) -> Result<()> {
        let name = self.remote_name();
        let same = self
            .remote_address()
            .is_ok_and(|now| now.is_some_and(|now| now.address == *address));
        if !same && let Ok(mut had) = self.git.find_reference(SERVER_HAD) {
            // Another server, of which nothing is known yet.
            had.delete()?;
        }
        if self.git.find_remote(&name).is_ok() {
            self.git.remote_set_url(&name, address.as_str())?;
        } else {
            self.git.remote(&name, address.as_str())?;
        }
        Ok(())
    }

    /// The reference that holds what is known of the remote's side of a
    /// branch: always the branch of the same name there. A branch made
    /// with `git checkout -b feature origin/main` says in its
    /// configuration that it follows `main`; what is made on it is not to
    /// land there (SPEC §11.2).
    pub(crate) fn tracking(&self, branch: &str) -> String {
        format!("refs/remotes/{}/{branch}", self.remote_name())
    }

    /// The remote's last known commit of the branch a local one follows.
    pub(crate) fn remote_tip(&self, branch: &str) -> Option<Oid> {
        self.git
            .find_reference(&self.tracking(branch))
            .ok()?
            .target()
    }

    /// The last known commit of some branch of the remote. `None`: it has
    /// no branch.
    pub(crate) fn any_remote_tip(&self) -> Result<Option<Oid>> {
        let of_remote = format!("refs/remotes/{}/*", self.remote_name());
        Ok(self
            .git
            .references_glob(&of_remote)?
            .flatten()
            .find_map(|found| found.target()))
    }

    /// Writes down that the server has branches, if it has.
    pub(crate) fn note_server(&self) -> Result<()> {
        if let Some(tip) = self.any_remote_tip()? {
            self.git
                .reference(SERVER_HAD, tip, true, "ferry: the server has branches")?;
        }
        Ok(())
    }

    /// Refuses to give a server its history back that had some, at this
    /// address, and now has none: somebody may have taken it away for a
    /// reason, such as a password in it. A new, empty server is told by
    /// never having had any.
    ///
    /// # Errors
    ///
    /// `Conflict`, `git.remote.emptied`.
    pub(crate) fn must_not_be_emptied(&self) -> Result<()> {
        if self.any_remote_tip()?.is_none() && self.git.find_reference(SERVER_HAD).is_ok() {
            return Err(Error::new(Kind::Conflict, "git.remote.emptied"));
        }
        Ok(())
    }

    /// The remote's default branch, as last fetched.
    #[must_use]
    pub fn default_branch(&self) -> Option<String> {
        let name = self.remote_name();
        let head = self
            .git
            .find_reference(&format!("refs/remotes/{name}/HEAD"))
            .ok()?;
        let target = head.symbolic_target().ok().flatten()?;
        target
            .strip_prefix(&format!("refs/remotes/{name}/"))
            .map(str::to_owned)
    }

    /// Makes a branch follow the branch of the same name of a remote.
    pub(crate) fn follow(&self, branch: &str, remote: &str) -> Result<()> {
        self.belongs_to(branch, remote)?;
        self.git.config()?.set_str(
            &format!("branch.{branch}.merge"),
            &format!("refs/heads/{branch}"),
        )?;
        Ok(())
    }

    /// Says which remote a new branch is for: the one of the branch it was
    /// made from.
    pub(crate) fn belongs_to(&self, branch: &str, remote: &str) -> Result<()> {
        self.git
            .config()?
            .set_str(&format!("branch.{branch}.remote"), remote)?;
        Ok(())
    }

    /// Refuses to talk to a server about a branch that is another
    /// remote's.
    ///
    /// # Errors
    ///
    /// `Conflict`, `git.remote.other`; `Unsupported`,
    /// `git.remote.missing`.
    pub(crate) fn must_be_at(&self, address: &Address) -> Result<()> {
        match self.remote_address()? {
            Some(remote) if remote.address == *address => Ok(()),
            Some(_) => Err(Error::new(Kind::Conflict, "git.remote.other").at(self.remote_name())),
            None => Err(Error::new(Kind::Unsupported, "git.remote.missing")),
        }
    }

    /// The last commit of the remote's side of a branch that was seen and
    /// is in it. When the remote's new one does not hold it, somebody has
    /// replaced the history there.
    pub(crate) fn seen(&self, branch: &str) -> Option<Oid> {
        self.git.find_reference(&seen_name(branch)).ok()?.target()
    }

    pub(crate) fn saw(&self, branch: &str, tip: Oid) -> Result<()> {
        self.git
            .reference(&seen_name(branch), tip, true, "ferry: seen")?;
        Ok(())
    }
}

/// Is there once the server at the repository's address had a branch.
const SERVER_HAD: &str = "refs/ferry/server-had";

fn seen_name(branch: &str) -> String {
    format!("refs/ferry/seen/{branch}")
}

/// Writes what is in `index` to the one in a file, of which it was made.
fn write_changes(index: &Index, file: &Path) -> Result<()> {
    type All = BTreeMap<(Vec<u8>, i32), IndexEntry>;
    let all = |index: &Index| -> All {
        let stage = |entry: &IndexEntry| i32::from((entry.flags >> 12) & 3);
        index
            .iter()
            .map(|entry| ((entry.path.clone(), stage(&entry)), entry))
            .collect()
    };
    let parts = |entry: &IndexEntry| {
        let times = [entry.ctime, entry.mtime].map(|at| (at.seconds(), at.nanoseconds()));
        let numbers = [entry.dev, entry.ino, entry.mode, entry.uid, entry.gid];
        let flags = (entry.flags, entry.flags_extended);
        (times, numbers, entry.file_size, entry.id, flags)
    };
    let mut there = Index::open(file)?;
    let (old, new) = (all(&there), all(index));
    let gone: Vec<_> = old.keys().filter(|key| !new.contains_key(*key)).collect();
    let come: Vec<_> = new
        .iter()
        .filter(|(key, entry)| old.get(*key).map(parts) != Some(parts(entry)))
        .map(|(_, entry)| entry)
        .collect();
    if gone.is_empty() && come.is_empty() {
        return Ok(());
    }
    for (path, stage) in gone {
        there.remove(Path::new(&*String::from_utf8_lossy(path)), *stage)?;
    }
    for entry in come {
        there.add(entry)?;
    }
    Ok(there.write()?)
}

/// Says that the next `shallow.lock` is Ferry's. Gone when it is dropped.
pub(crate) struct ShallowMark {
    mark: PathBuf,
    lock: PathBuf,
    renewed: Cell<Option<Instant>>,
}

impl ShallowMark {
    /// Best effort: without it the lock is only taken for a dead one later.
    pub(crate) fn set(&self) {
        if fs::symlink_metadata(&self.lock).is_ok() {
            // Another git's: libgit2 makes its own only after this.
            let _ = fs::remove_file(&self.mark);
            self.renewed.set(None);
        } else if self.renewed.get().is_none_or(|at| at.elapsed() > RENEWED) {
            let _ = fs::write(&self.mark, "here");
            self.renewed.set(Some(Instant::now()));
        }
    }
}

impl Drop for ShallowMark {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.mark);
    }
}

/// What a file holds. `None`: it is not there.
fn content(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Err(error) if error.kind() == Io::NotFound => Ok(None),
        read => read.map(Some),
    }
}

/// When a file was written last. `None`: it is not there.
fn made(path: &Path) -> Option<SystemTime> {
    fs::symlink_metadata(path).ok()?.modified().ok()
}

/// Nothing, for a time that is still to come.
fn age(since: SystemTime) -> Duration {
    SystemTime::now().duration_since(since).unwrap_or_default()
}

/// A repository held to be changed. See the top of this file.
#[derive(Debug)]
pub struct Changing {
    repo: Repo,
    running: PathBuf,
    /// Since when the mark was there, of a holder that was cut off.
    left: Option<SystemTime>,
    /// The mark stays: it still says something about what that one left.
    keeps_mark: bool,
    /// Let go after the mark is gone.
    _lock: Lock,
}

/// A lock that is taken. Closing the file is not enough to let go of it
/// while a process that is being started at this moment still has a copy.
///
/// Not the standard library's own locks: those are not there on every
/// system Ferry runs on.
#[derive(Debug)]
pub struct Lock(File);

impl Lock {
    /// Takes the lock on the file at `path`, which is made if it is
    /// missing. `None`: somebody else has it, here or in another process.
    ///
    /// # Errors
    ///
    /// When there can be no such file.
    pub fn take(path: &Path) -> std::io::Result<Option<Self>> {
        Self::with(path, rustix::fs::FlockOperation::NonBlockingLockExclusive)
    }

    /// The same, tried again for a while.
    fn take_within(path: &Path, patience: Duration) -> std::io::Result<Option<Self>> {
        let began = Instant::now();
        loop {
            let taken = Self::take(path)?;
            if taken.is_some() || began.elapsed() >= patience {
                return Ok(taken);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// As [`take`](Self::take), but waits until it is free.
    ///
    /// # Errors
    ///
    /// When there can be no such file.
    pub fn wait(path: &Path) -> std::io::Result<Self> {
        loop {
            if let Some(lock) = Self::with(path, rustix::fs::FlockOperation::LockExclusive)? {
                return Ok(lock);
            }
        }
    }

    fn with(path: &Path, how: rustix::fs::FlockOperation) -> std::io::Result<Option<Self>> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        match rustix::io::retry_on_intr(|| rustix::fs::flock(&file, how)) {
            Err(rustix::io::Errno::WOULDBLOCK) => Ok(None),
            // A file system without locks: Ferry's own turn-taking is
            // what is left, and is enough for one app.
            Ok(()) | Err(_) => Ok(Some(Self(file))),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = rustix::fs::flock(&self.0, rustix::fs::FlockOperation::Unlock);
    }
}

impl Changing {
    /// Makes a change that looks at the files. The index learns before it
    /// what they look like, so that they are read once, and after it what the
    /// change did: the next look is to read only what has changed.
    pub(crate) fn knowing_the_files<T>(&self, change: impl FnOnce() -> Result<T>) -> Result<T> {
        self.refresh_what_is_much();
        let done = change()?;
        self.refresh_what_is_much();
        Ok(done)
    }

    /// By whoever holds the repository. Nothing is read or written unless the
    /// next look would read much.
    pub(crate) fn refresh_what_is_much(&self) {
        if self.unremembered().is_ok_and(|much| much >= MUCH) {
            self.refresh();
        }
    }
}

impl std::ops::Deref for Changing {
    type Target = Repo;
    fn deref(&self) -> &Repo {
        &self.repo
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        if !self.keeps_mark {
            let _ = fs::remove_file(&self.running);
        }
    }
}

/// A working copy somebody made, as found on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its folder.
    pub root: PathBuf,
    /// The branch checked out.
    pub branch: Option<String>,
    /// Its remote, when Ferry can use it.
    pub remote: Option<Address>,
    /// Why it cannot be added, as a code.
    pub blocked: Option<&'static str>,
}

/// Looks at one working copy. `None`: the folder is not one.
#[must_use]
pub fn inspect(root: &Path) -> Option<Found> {
    if fs::symlink_metadata(root.join(".git")).is_err() {
        return None;
    }
    let mut found = Found {
        root: root.to_owned(),
        branch: None,
        remote: None,
        blocked: None,
    };
    match Repo::open(root) {
        Ok(repo) => {
            found.branch = repo.branch_name();
            match repo.remote_address() {
                Ok(remote) => found.remote = remote.map(|remote| remote.address),
                Err(error) => found.blocked = error.code(),
            }
        }
        Err(error) => {
            if error.code() == Some("git.open.not-a-repository") {
                return None;
            }
            found.blocked = error.code().or(Some("git.open.unsupported"));
        }
    }
    Some(found)
}

/// Whether a file looks as the index remembers it, by what git goes by.
fn is_as(entry: &IndexEntry, found: &fs::Metadata) -> bool {
    // Git keeps the last 32 bits of the size.
    let size = u32::try_from(found.len() & u64::from(u32::MAX)).ok();
    #[cfg(unix)]
    let times = {
        use std::os::unix::fs::MetadataExt;
        let same = |then: git2::IndexTime, seconds: i64, nanoseconds: i64| {
            i64::from(then.seconds()) == seconds
                && (then.nanoseconds() == 0
                    || nanoseconds == 0
                    || i64::from(then.nanoseconds()) == nanoseconds)
        };
        same(entry.mtime, found.mtime(), found.mtime_nsec())
            && same(entry.ctime, found.ctime(), found.ctime_nsec())
    };
    #[cfg(not(unix))]
    let times = true;
    times && size == Some(entry.file_size)
}

/// What tells whose an `index.lock` without a mark is, for the log: it was
/// there after Ferry had been cut off, and may be Ferry's all the same. No
/// name is in it. `left`: when the one that was cut off began.
fn about_a_lock(lock: &Path, running: &Path, left: SystemTime) -> String {
    let Ok(found) = fs::symlink_metadata(lock) else {
        return "the lock is gone by now".to_owned();
    };
    let locked = found.modified().unwrap_or(left);
    let (order, apart) = match locked.duration_since(left) {
        Ok(apart) => ("after", apart),
        Err(before) => ("before", before.duration()),
    };
    let process = fs::read_to_string(running)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .filter(|process| *process > 0)
        .and_then(rustix::process::Pid::from_raw);
    let process = match process {
        None => "is not known",
        Some(process) if process == rustix::process::getpid() => "is this one",
        // Another may have its number by now.
        Some(process) => match rustix::process::test_kill_process(process) {
            Err(rustix::io::Errno::SRCH) => "has ended",
            _ => "may still be there",
        },
    };
    format!(
        "{UNMARKED}: {} ms old, {} bytes, made {} ms {order} the change \
         that was cut off began, {} ms ago; the process of that change {process}",
        age(locked).as_millis(),
        found.len(),
        apart.as_millis(),
        age(left).as_millis(),
    )
}

/// Which part of a repository git did not find, for the log: no path in it.
/// Looked up afterwards, so it may say that nothing is missing any more.
fn what_is_missing(root: &Path) -> String {
    let git = root.join(".git");
    let missing: Vec<_> = ["", "HEAD", "refs", "objects", "config"]
        .into_iter()
        .filter_map(|part| {
            let error = fs::metadata(git.join(part)).err()?;
            Some(format!(".git/{part}: {error}"))
        })
        .collect();
    if missing.is_empty() {
        "every part is there now".to_owned()
    } else {
        missing.join(", ")
    }
}

/// Looks for working copies in a folder, `depth` folders down at most.
/// Does not look inside one that it finds, nor in hidden folders.
#[must_use]
pub fn find(root: &Path, depth: u32) -> Vec<Found> {
    fn walk(folder: &Path, depth: u32, left: &mut u32, found: &mut Vec<Found>) {
        if *left == 0 {
            return;
        }
        *left -= 1;
        if let Some(repo) = inspect(folder) {
            found.push(repo);
            return;
        }
        if depth == 0 {
            return;
        }
        let Ok(entries) = fs::read_dir(folder) else {
            return;
        };
        let mut folders: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
            .map(|entry| entry.path())
            .collect();
        folders.sort();
        for next in folders {
            walk(&next, depth - 1, left, found);
        }
    }
    let (mut found, mut left) = (Vec::new(), 20_000);
    walk(root, depth, &mut left, &mut found);
    found
}
