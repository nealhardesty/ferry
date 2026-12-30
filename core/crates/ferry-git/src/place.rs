//! Taking the working copy from one commit to another.
//!
//! Every change of branch, fast-forward and rebase ends here, and nowhere
//! else does Ferry write over a file of a working copy because of git. The
//! promise is SPEC §7's first: nothing is lost.
//!
//! 1. **Look.** What differs between the two commits is listed. Each file
//!    that is to be replaced or removed must hold what the first commit
//!    holds, and where a new one goes there must be nothing. An ignored
//!    file counts as something. One file that does not: refused, and
//!    nothing has been touched.
//! 2. **Prepare.** The new files are written into `.git/ferry/making`,
//!    which becomes `.git/ferry/ready` when all of them are whole.
//! 3. **Write down** where it is going, in `.git/ferry/move.json`.
//! 4. **Go.** Old files are removed, new ones renamed into place. A rename
//!    is whole or not at all, so a file is never half one thing. Then the
//!    index, a last look at the files that left, the branch, and the note
//!    is removed.
//!
//! A file that leaves goes to `.git/ferry/moved-out` and is looked at there,
//! for between a look and a rename another program could save it. It stays
//! until the last look: a program that had it open may still write to it.
//! `ready` holds only what Ferry itself has prepared, whole, and is never
//! searched for edits. 0.8.0 and 0.8.1 prepared files in `new`, and could
//! leave an edit there ([`Repo::bring_back_from_new`]).
//! `moved-out` holds only whole files, and one found there later is wiped
//! only if a commit has it: anything else is somebody's edit, and goes back
//! to its place, or beside it when that is taken ([`Repo::bring_back`]).
//!
//! Cut off before the note, nothing happened. Cut off after it, the next
//! holder of the repository does step 4 again ([`Repo::finish_move`]).
//!
//! **Somebody edits a file meanwhile**: it then holds neither version, and
//! everything goes back. Leaving that one file and going on would show the
//! edit as a change to the *new* commit, so the next one would take out
//! what others had changed in the file. On the old commit it is an edit
//! like any other, and merges.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind as Io;
use std::path::{Component, Path, PathBuf};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use ferry_store::remove::{remove_dir, remove_dir_all, remove_file};
use git2::build::CheckoutBuilder;
use git2::{
    Commit, Delta, Diff, Index, IndexEntry, IndexTime, ObjectType, Oid, Repository, Status, Tree,
    TreeWalkMode, TreeWalkResult,
};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::discard::KEPT;
use crate::error::{Error, Kind, Result};
use crate::given_back::NAMELESS;
use crate::repo::{OWN, Repo};
use crate::spot::{
    self, At, Content, Renamed, Spot, Stamp, exchange, folder_at, holds_files, join, plain,
    remove_empty_folders, rename_new, rename_over, stamp,
};
use crate::status::{Situation, is_twin};

const NOTE: &str = "move.json";
/// The files of the commit it goes to, all of them and whole.
const READY: &str = "ready";
/// Where 0.8.0 and 0.8.1 had them. Nothing else has made this folder.
const NEW: &str = "new";
/// Those that are being written. It becomes `ready` in one step.
const MAKING: &str = "making";
/// Where a file that is replaced or removed waits for the last look, under
/// its own path. Only whole files get here, by a rename.
const OUT: &str = "moved-out";
/// What a discarded file is written to before it goes back, with a number.
pub(crate) const AGAIN: &str = "again-";

/// Which files of `moved-out` were copied beside their places, when the note
/// is damaged.
const WAITED: &str = "waited.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Waited {
    path: String,
    /// Of its content: the same path may get another edit.
    id: String,
}

/// A file that was taken out of the working copy.
#[derive(Debug)]
pub(crate) struct Taken {
    path: String,
    /// What it was then.
    seen: Stamp,
    /// The new version that went in its place, if one did.
    placed: Option<Stamp>,
}

/// A folder of another repository, as git's index has it.
const GITLINK: u32 = 0o160_000;

/// Told how many files are done, of how many.
pub(crate) type Files<'a> = &'a dyn Fn(u64, u64);

/// Where a working copy is going.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    /// The commit whose files are there. Empty: none.
    from: String,
    /// The commit whose files will be.
    to: String,
    /// The branch that is checked out then, as `refs/heads/…`.
    branch: String,
    /// What that branch is at now. Empty: it does not exist.
    at: String,
    /// Files that held the new version before the move began. They are
    /// somebody's, and stay if it is undone.
    #[serde(default)]
    already: Vec<String>,
    /// The branch that was checked out when it began, without `refs/heads/`.
    /// Empty: none was. `None`: a Ferry that did not write it down.
    #[serde(default)]
    on: Option<String>,
}

/// How a repository stands to a move that was cut off.
struct Standing {
    /// All of it was done but for removing the note.
    arrived: bool,
    /// Another tool has moved the branch, or HEAD, to another commit.
    moved: bool,
    /// What was checked out when it began still is.
    started_here: bool,
    /// The same, and somebody has committed there since, or has moved the
    /// branch this was going to.
    went_on: bool,
    /// What another tool has begun since and not ended, as a code.
    blocked: Option<&'static str>,
}

/// One version of a file: its content and its mode.
type Version = Option<(Oid, u32)>;

#[derive(Debug, Clone, Copy, Default)]
struct Step {
    old: Version,
    new: Version,
}

impl Step {
    /// Both commits have the file, so it is never missing between them.
    fn is_replaced(self) -> bool {
        let is_file = |version: Version| version.is_some() && !is_link(version);
        is_file(self.old) && is_file(self.new)
    }
}

type Steps = BTreeMap<String, Step>;

/// What is where a file is to be replaced or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Here {
    /// What git had there, or nothing.
    Ours,
    /// The new version, already.
    Done,
    /// Something else: it stays.
    Somebodys,
}

/// Two names a file system may take for one.
pub(crate) fn folded(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// Whether a tree's path may be written: no way out of the working copy
/// and none into `.git`. libgit2 checks as well; this is Ferry's own.
fn proper(path: &str) -> bool {
    !path.is_empty()
        && Path::new(path).components().all(|part| match part {
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                // Characters that some file systems drop from a name.
                let bare: String = name
                    .chars()
                    .filter(|c| {
                        !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
                    })
                    .collect();
                !bare.eq_ignore_ascii_case(".git")
            }
            _ => false,
        })
}

fn steps(diff: &Diff<'_>) -> Result<Steps> {
    let mut steps = Steps::new();
    for delta in diff.deltas() {
        let file = if delta.status() == Delta::Deleted {
            delta.old_file()
        } else {
            delta.new_file()
        };
        let path = file
            .path_bytes()
            .and_then(|path| std::str::from_utf8(path).ok())
            .ok_or_else(|| {
                Error::new(Kind::Unsupported, "git.open.unsupported")
                    .saying("a file's name is not UTF-8")
            })?;
        if !proper(path) {
            return Err(Error::new(Kind::Corrupt, "git.corrupt").at(path));
        }
        // A file that became a link is two entries: one goes, one comes.
        let step = steps.entry(path.to_owned()).or_default();
        let version = |file: git2::DiffFile<'_>| Some((file.id(), u32::from(file.mode())));
        if delta.status() != Delta::Added {
            step.old = version(delta.old_file());
        }
        if delta.status() != Delta::Deleted {
            step.new = version(delta.new_file());
        }
    }
    Ok(steps)
}

/// What the index has at a path. It may answer with another spelling's
/// entry, which is not that.
pub(crate) fn staged_at(index: &Index, path: &str) -> Option<IndexEntry> {
    index
        .get_path(Path::new(path), 0)
        .filter(|entry| entry.path == path.as_bytes())
}

/// Whether the index has a third version of a file, which is nowhere else.
/// Another repository's folder has none: the index only names its commit.
fn is_only_staged(index: &Index, path: &str, step: Step) -> bool {
    let known = [step.old, step.new];
    !known.into_iter().any(is_link)
        && staged_at(index, path)
            .is_some_and(|staged| !known.iter().flatten().any(|(id, _)| *id == staged.id))
}

impl Repo {
    /// Takes the working copy to `to`, which becomes the tip of `branch`,
    /// which is then checked out. Changes that are not in the way stay as
    /// they are, staged or not.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `in_the_way`, naming the first file that would be
    /// lost. Nothing has been touched then.
    pub(crate) fn go(
        &self,
        to: &Commit<'_>,
        branch: &str,
        in_the_way: &'static str,
        files: Files<'_>,
    ) -> Result<()> {
        let from = self.head_commit()?;
        let from_tree = from.as_ref().map(Commit::tree).transpose()?;
        let to_tree = to.tree()?;
        let reference = format!("refs/heads/{branch}");
        let at = self.tip(&reference)?;
        let mut note = Move {
            from: from
                .as_ref()
                .map(|from| from.id().to_string())
                .unwrap_or_default(),
            to: to.id().to_string(),
            branch: reference,
            at: at.map(|at| at.to_string()).unwrap_or_default(),
            already: Vec::new(),
            on: Some(self.branch_name().unwrap_or_default()),
        };
        let steps = self.differences(from_tree.as_ref(), &to_tree)?;
        let twins = self.twins(&to_tree)?;
        if let Some((twin, _)) = steps
            .iter()
            .find(|(path, step)| step.new.is_some() && is_twin(&twins, path))
        {
            return Err(Error::new(Kind::Unsupported, "git.names.same").at(twin));
        }
        let (stamps, already) = self.look(&steps, in_the_way)?;
        note.already = already;
        self.prepare(&to_tree, &steps)?;
        self.write_note(&note)?;
        #[cfg(test)]
        testing::cut(testing::Cut::AfterNote)?;
        let ours = |path: &str, _: Step| {
            let Ok(now) = self.stamp_at(path) else {
                return (Here::Somebodys, None);
            };
            // Where nothing is, nothing can be lost. What was there may
            // have gone just now under its other spelling: `readme` and
            // `README` are one file to some file systems.
            let same = now.is_none()
                || stamps.get(path).is_some_and(|seen| {
                    // A folder whose files have all just been taken out
                    // may still hold empty folders.
                    let folder = |at: &Stamp| at.is_some_and(|(_, _, is_dir, _)| is_dir);
                    *seen == now || (folder(seen) && folder(&now))
                });
            (if same { Here::Ours } else { Here::Somebodys }, now)
        };
        let mut blocked = self.apply(&steps, &ours, true, files)?;
        if blocked.is_none() {
            blocked = self.arrive(&steps, &note)?;
        }
        if let Some(path) = blocked {
            self.expect_line_ends(&steps);
            let back = self.go_back(&steps, &note, from_tree.as_ref(), false);
            self.line_ends_change.store(false, Ordering::Relaxed);
            back?;
            return Err(Error::new(Kind::Conflict, in_the_way).at(path));
        }
        Ok(())
    }

    /// Whether a move is under way, or was cut off and waits for the next
    /// [`change`](Self::change) to finish it.
    #[must_use]
    pub fn is_moving(&self) -> bool {
        let own = self.git.path().join(OWN);
        // Through a link it would be another repository's note.
        fs::symlink_metadata(&own).is_ok_and(|found| found.is_dir()) && own.join(NOTE).exists()
    }

    /// Whether somebody who only looks may finish a move that was cut off:
    /// not when HEAD is somewhere else by now, nor in the middle of what
    /// another tool has begun.
    pub(crate) fn may_be_finished_by_a_look(&self) -> Result<bool> {
        match self.read_note() {
            Ok(None) => Ok(false),
            Ok(Some(note)) => {
                let stands = self.standing(&note)?;
                Ok(stands.blocked.is_none() && (stands.arrived || stands.started_here))
            }
            // Edits that wait are put beside their places.
            Err(damaged) if damaged.code() == Some("git.corrupt") => {
                Ok(self.begun_by_another()?.is_none())
            }
            Err(error) => Err(error),
        }
    }

    /// What another tool has begun and not ended. Ferry moves nothing then.
    fn begun_by_another(&self) -> Result<Option<&'static str>> {
        let situation = self.situation();
        if situation != Situation::Detached
            && let Some(code) = situation.blocked()
        {
            return Ok(Some(code));
        }
        let mut index = self.git.index()?;
        index.read(false)?;
        Ok(index.has_conflicts().then_some("git.state.conflicts"))
    }

    fn standing(&self, note: &Move) -> Result<Standing> {
        let head = self.head_commit()?;
        let head = head.map(|head| head.id().to_string()).unwrap_or_default();
        let now = self.tip(&note.branch)?;
        let now = now.map(|at| at.to_string()).unwrap_or_default();
        let on = self.branch_name().unwrap_or_default();
        let is_there = format!("refs/heads/{on}") == note.branch;
        let moved = (now != note.at && now != note.to) || head != note.from;
        // Without the name, only a branch that itself moves on is known
        // to be the one it began on.
        let started_here = note.on.as_ref().map_or(is_there, |was| *was == on);
        let holds = |old: &str| {
            Oid::from_str(&head)
                .and_then(|head| Ok(self.contains(head, Oid::from_str(old)?)))
                .unwrap_or(false)
        };
        Ok(Standing {
            arrived: now == note.to && is_there,
            moved,
            started_here,
            went_on: moved
                && started_here
                && (note.from.is_empty() || holds(&note.from))
                // It had arrived, and the commit came after that.
                && !(is_there && holds(&note.to)),
            blocked: self.begun_by_another()?,
        })
    }

    /// Finishes a move that was cut off.
    pub(crate) fn finish_move(&self) -> Result<()> {
        let note = match self.read_note() {
            // Damaged, not only unreadable for now: nothing will finish that
            // move, so what waits for it is put where a person finds it.
            Err(damaged) if damaged.code() == Some("git.corrupt") => {
                self.keep_what_waits()?;
                return Err(damaged);
            }
            note => note?,
        };
        if let Some(note) = &note
            && let Ok(Some(to)) = self.tree_of(&note.to)
        {
            let from = self.tree_of(&note.from).ok().flatten();
            self.expect_line_ends(&self.differences(from.as_ref(), &to)?);
        }
        let done = self.finish(note);
        self.line_ends_change.store(false, Ordering::Relaxed);
        done
    }

    /// The note of a move that was cut off. One that is there and cannot be
    /// read stops everything: the folder may be half of one commit and half
    /// of another, and what is done to it next could be committed.
    fn read_note(&self) -> Result<Option<Move>> {
        let path = self.own_folder()?.join(NOTE);
        match fs::read(&path) {
            Ok(text) => serde_json::from_slice::<Move>(&text)
                .ok()
                // Ferry moves branches, and nothing else that has a name.
                .filter(|note| {
                    note.branch.starts_with("refs/heads/")
                        && git2::Reference::is_valid_name(&note.branch)
                })
                .map(Some)
                .ok_or_else(|| {
                    Error::new(Kind::Corrupt, "git.corrupt")
                        .at(path.to_string_lossy())
                        .saying("the note of a move that was cut off is damaged")
                }),
            Err(error) if error.kind() == Io::NotFound => Ok(None),
            Err(error) => Err(Error::io(&path, &error)),
        }
    }

    /// What a reference is at. `None`: there is no such reference. One that
    /// cannot be read is an error, not a missing one.
    fn tip(&self, reference: &str) -> Result<Option<Oid>> {
        match self.git.find_reference(reference) {
            Ok(found) => Ok(found.target()),
            Err(error) if error.code() == git2::ErrorCode::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn expect_line_ends(&self, steps: &Steps) {
        let change = steps.keys().any(|path| path.ends_with(".gitattributes"));
        self.line_ends_change.store(change, Ordering::Relaxed);
    }

    /// The files of a commit, by its ID. An empty one: none.
    fn tree_of(&self, id: &str) -> Result<Option<Tree<'_>>> {
        if id.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.git.find_commit(Oid::from_str(id)?)?.tree()?))
    }

    fn finish(&self, note: Option<Move>) -> Result<()> {
        let own = self.own_folder()?;
        let tree = |id: &str| self.tree_of(id);
        // Where things stand, before anything is touched. Without a note a
        // branch that cannot be read only makes less known, which keeps a
        // file too many.
        let head = match self.head_commit() {
            Err(error) if note.is_some() => return Err(error),
            head => head.ok().flatten(),
        };
        let stands = note.as_ref().map(|note| self.standing(note)).transpose()?;
        if let Some(stands) = &stands
            && let Some(code) = stands.blocked
            && !stands.arrived
            && (!stands.moved || stands.went_on)
        {
            // A merge, say. Its files and Ferry's cannot be told apart, so
            // nothing is touched until it has ended or was given up.
            return Err(Error::new(Kind::Conflict, code));
        }
        // 0.8.0 and 0.8.1 took a file out under no name: one that is gone
        // may be their doing.
        let by_name = fs::symlink_metadata(own.join(NEW)).is_err();
        let mut known: Vec<Tree<'_>> = head.iter().flat_map(Commit::tree).collect();
        if let Some(note) = &note {
            for id in [&note.from, &note.to] {
                known.extend(tree(id).ok().flatten());
            }
        }
        if let Some(note) = &note
            && by_name
        {
            self.forget_deleted(note, &known)?;
        }
        if note.is_none() && fs::symlink_metadata(own.join(OUT)).is_ok() {
            // An older Ferry ended that move and left this folder. What is
            // in it may be of a branch that is not checked out any more.
            self.forget_other_branches(&known)?;
            known.extend(self.every_tip()?);
        }
        self.bring_back(&own.join(OUT), "", &known)?;
        if fs::symlink_metadata(own.join(NEW)).is_ok() {
            let mut known = known.clone();
            known.extend(self.every_tip()?);
            self.bring_back_from_new(&own.join(NEW), "", &known)?;
        }
        self.bring_back_nameless(&own, &known)?;
        self.settle_given_back();
        let Some(note) = note else {
            // Files that were prepared for a move that never began.
            let _ = remove_dir_all(&own.join(READY));
            let _ = remove_dir_all(&own.join(MAKING));
            return Ok(());
        };
        if stands.as_ref().is_some_and(|s| s.went_on)
            && let Some(head) = &head
        {
            // Somebody committed where it began. What the folder has of the
            // other commit is Ferry's doing, and would look like changes.
            let now = head.tree()?;
            let to = tree(&note.to)?.ok_or_else(|| Error::new(Kind::Corrupt, "git.corrupt"))?;
            let moved = self.differences(tree(&note.from)?.as_ref(), &to)?;
            let mut steps = self.differences(Some(&now), &to)?;
            steps.retain(|path, _| moved.contains_key(path));
            for (path, step) in moved {
                // `git commit -a` took this one from the other commit.
                steps.entry(path).or_insert(Step {
                    old: step.new,
                    new: step.old,
                });
            }
            return self.go_back(&steps, &note, Some(&now), by_name);
        }
        if stands.as_ref().is_none_or(|s| s.arrived || s.moved) {
            // It had arrived: what differs by now is an edit. Or another
            // tool has moved the branch or HEAD since: where this move was
            // going is no longer where it should be.
            return self.end_move();
        }
        let to = tree(&note.to)?.ok_or_else(|| Error::new(Kind::Corrupt, "git.corrupt"))?;
        let from = tree(&note.from)?;
        let steps = self.differences(from.as_ref(), &to)?;
        // Another branch is checked out by now, at the same commit: HEAD is
        // somebody's, and so is what only the index has.
        if stands.is_some_and(|stands| !stands.started_here) || self.is_staged(&steps)? {
            return self.go_back(&steps, &note, from.as_ref(), by_name);
        }
        self.prepare(&to, &steps)?;
        let ours = |path: &str, step: Step| self.here_after_a_cut(path, step, by_name);
        if self.apply(&steps, &ours, true, &|_, _| {})?.is_some()
            || self.arrive(&steps, &note)?.is_some()
        {
            return self.go_back(&steps, &note, from.as_ref(), by_name);
        }
        Ok(())
    }

    /// A replaced file waits in `moved-out` while its new version is in its
    /// place already. If that is gone, somebody deleted it, and the old one
    /// must not come back for it. What is still in `ready` was not put in
    /// place yet: that one is missing because of Ferry.
    fn forget_deleted(&self, note: &Move, known: &[Tree<'_>]) -> Result<()> {
        let own = self.own_folder()?;
        let ready = own.join(READY);
        let Ok(Some(to)) = self.tree_of(&note.to) else {
            return Ok(());
        };
        if fs::symlink_metadata(&ready).is_err() {
            return Ok(());
        }
        let from = self.tree_of(&note.from).ok().flatten();
        for (path, step) in self.differences(from.as_ref(), &to)? {
            let out = own.join(OUT).join(&path);
            let read = stamp(&out);
            if step.is_replaced()
                && read.is_some_and(|(_, _, is_dir, _)| !is_dir)
                && fs::symlink_metadata(ready.join(&path)).is_err()
                && self
                    .stamp_at(&path)?
                    .is_none_or(|(_, _, is_dir, _)| is_dir)
                // An edit goes back, as always.
                && self.is_known(plain(&out), &path, known)
                && stamp(&out) == read
            {
                self.let_go(&out)?;
            }
        }
        Ok(())
    }

    /// Wipes the files in `moved-out` that belong to another branch only, and
    /// are nowhere in the folder: back in it they would be new files, or
    /// changes nobody made to one that somebody deleted.
    fn forget_other_branches(&self, here: &[Tree<'_>]) -> Result<()> {
        let out = self.own_folder()?.join(OUT);
        // A discard keeps a file before it takes it out, and has no note.
        // If it was cut off, nobody deleted that file. Only the last one can
        // have been, and only if what was done last was cut off.
        let last = if self.after_a_cut.load(Ordering::Relaxed) {
            self.discarded()?
        } else {
            Vec::new()
        };
        let last: HashSet<String> = last
            .iter()
            .filter(|one| one.at_ms == last[0].at_ms)
            .map(|one| format!("{KEPT}{}", one.id))
            .collect();
        let discarded = self.tips(|name| last.contains(name))?;
        let others = self.tips(|name| !name.starts_with(KEPT))?;
        let mut waiting = Vec::new();
        files_below(&out, "", &mut waiting)?;
        for path in waiting {
            let from = out.join(&path);
            let read = stamp(&from);
            if self.stamp_at(&path)?.is_none()
                && self.is_known(plain(&from), &path, &others)
                && !self.is_known(plain(&from), &path, here)
                && !self.is_known(plain(&from), &path, &discarded)
                && stamp(&from) == read
            {
                self.let_go(&from)?;
            }
        }
        Ok(())
    }

    /// Whether the index has a third version of one of the files.
    fn is_staged(&self, steps: &Steps) -> Result<bool> {
        let mut index = self.git.index()?;
        index.read(false)?;
        Ok(steps
            .iter()
            .any(|(path, step)| is_only_staged(&index, path, *step)))
    }

    /// As [`here`](Self::here). What was out when Ferry ended is back in its
    /// place by now, so a file that is in both commits and not there was
    /// deleted by somebody. `by_name`: that is so.
    fn here_after_a_cut(&self, path: &str, step: Step, by_name: bool) -> (Here, Stamp) {
        let (what, seen) = self.here(path, step);
        if by_name && step.is_replaced() && seen.is_none_or(|(_, _, is_dir, _)| is_dir) {
            return (Here::Somebodys, seen);
        }
        (what, seen)
    }

    /// Undoes what a move had done so far, but for the files that somebody
    /// has edited, or had as they are before: those stay. `after_a_cut`: a
    /// file that is gone is one that somebody deleted.
    fn go_back(
        &self,
        steps: &Steps,
        note: &Move,
        from: Option<&Tree<'_>>,
        after_a_cut: bool,
    ) -> Result<()> {
        self.last_look()?;
        let back: Steps = steps
            .iter()
            .map(|(path, step)| {
                let step = Step {
                    old: step.new,
                    new: step.old,
                };
                (path.clone(), step)
            })
            .collect();
        if let Some(from) = from {
            self.prepare(from, &back)?;
        }
        let already: HashSet<&str> = note.already.iter().map(String::as_str).collect();
        let ours = |path: &str, step: Step| {
            if already.contains(path) {
                (Here::Somebodys, None)
            } else {
                self.here_after_a_cut(path, step, after_a_cut)
            }
        };
        self.apply(&back, &ours, false, &|_, _| {})?;
        self.record(&back, false)?;
        self.last_look()?;
        self.end_move()
    }

    fn end_move(&self) -> Result<()> {
        let own = self.own_folder()?;
        let path = own.join(NOTE);
        remove_file(&path).map_err(|error| Error::io(&path, &error))?;
        let _ = remove_dir_all(&own.join(READY));
        let _ = remove_dir_all(&own.join(MAKING));
        Ok(())
    }

    /// What a file holds, told by its content, and its stamp from before it
    /// was read.
    fn here(&self, path: &str, step: Step) -> (Here, Stamp) {
        match self.stamp_at(path) {
            Ok(seen) => (self.content(path, step), seen),
            Err(_) => (Here::Somebodys, None),
        }
    }

    /// Where a path of the working copy is. `None`: nothing is there, and
    /// nothing can be.
    pub(crate) fn spot(&self, path: &str) -> Result<Option<Spot>> {
        Spot::find(&self.root, path).map_err(|error| self.failed(path, &error))
    }

    pub(crate) fn failed(&self, path: &str, error: &std::io::Error) -> Error {
        Error::io(&self.root.join(path), error)
    }

    /// What is at a path of the working copy. `None`: nothing, for certain.
    /// What cannot be asked, such as a folder that is shut, is an error, and
    /// never a file that is gone.
    pub(crate) fn stamp_at(&self, path: &str) -> Result<Stamp> {
        self.spot(path)?.map_or(Ok(None), |spot| {
            spot.stamp().map_err(|error| self.failed(path, &error))
        })
    }

    fn content(&self, path: &str, step: Step) -> Here {
        let there = match self.spot(path) {
            Err(_) => return Here::Somebodys,
            Ok(None) => return Here::Ours,
            Ok(Some(spot)) => spot.stamp(),
        };
        match there {
            Err(_) => Here::Somebodys,
            // Whether there is room is asked when a file is to go there.
            Ok(None | Some((_, _, true, _))) => Here::Ours,
            Ok(Some(_)) => {
                let holds = |version: Version| version.is_some_and(|(id, _)| self.holds(path, id));
                let only_mode = step.old.map(|(id, _)| id) == step.new.map(|(id, _)| id);
                if holds(step.new) && !only_mode {
                    Here::Done
                } else if holds(step.old) {
                    Here::Ours
                } else {
                    // One that cannot be read included.
                    Here::Somebodys
                }
            }
        }
    }

    /// Whether a file's content is `id`: as git would keep it, or byte for
    /// byte, which differ where line endings were kept as they are.
    pub(crate) fn holds(&self, path: &str, id: Oid) -> bool {
        let Ok(Some(spot)) = self.spot(path) else {
            return false;
        };
        self.is_to_the_byte(spot.at(), id)
            || self.version_of(path) == Some(id)
            || (self.line_ends_change.load(Ordering::Relaxed)
                && spot::read(spot.at())
                    .is_ok_and(|(text, is_file)| is_file && self.is_but_for_line_ends(&text, id)))
    }

    fn is_to_the_byte(&self, at: At<'_>, id: Oid) -> bool {
        // Of another length: no need to read it.
        let long = self
            .git
            .odb()
            .and_then(|odb| odb.read_header(id))
            .ok()
            .and_then(|(long, _)| u64::try_from(long).ok());
        match spot::content(at) {
            Ok(Some(Content::File(mut file, is))) => {
                long.is_none_or(|long| long == is)
                    && self.blob_of(&mut file, None).is_ok_and(|raw| raw == id)
            }
            Ok(Some(Content::Link(to))) => {
                Oid::hash_object(ObjectType::Blob, &to).is_ok_and(|raw| raw == id)
            }
            _ => false,
        }
    }

    /// Puts a content in the store: as git keeps the file at `path`, or
    /// byte for byte.
    pub(crate) fn blob_of(
        &self,
        from: &mut dyn std::io::Read,
        path: Option<&str>,
    ) -> std::io::Result<Oid> {
        let failed = |error: git2::Error| std::io::Error::other(error.message().to_owned());
        let mut into = self.git.blob_writer(path.map(Path::new)).map_err(failed)?;
        std::io::copy(from, &mut into)?;
        into.commit().map_err(failed)
    }

    /// While a move is finished that changes a `.gitattributes`, the files
    /// may be from before that or after it, and git would only know one of
    /// the two for its own. Never true at another time.
    fn is_but_for_line_ends(&self, text: &[u8], id: Oid) -> bool {
        self.line_ends_change.load(Ordering::Relaxed)
            && self.git.find_blob(id).is_ok_and(|blob| {
                with_gits_line_ends(text).is_some_and(|kept| kept == blob.content())
            })
    }

    fn differences(&self, from: Option<&Tree<'_>>, to: &Tree<'_>) -> Result<Steps> {
        steps(&self.git.diff_tree_to_tree(from, Some(to), None)?)
    }

    /// The content of a file as git would keep it. `None`: nothing is
    /// there, or a folder, or it cannot be read.
    pub(crate) fn version_of(&self, path: &str) -> Option<Oid> {
        match spot::content(self.spot(path).ok()??.at()).ok()?? {
            Content::File(mut file, _) => self.blob_of(&mut file, Some(path)).ok(),
            Content::Link(to) => Oid::hash_object(ObjectType::Blob, &to).ok(),
        }
    }

    /// Step 1: whether every file may be replaced or removed, and what
    /// each looked like then. Also which hold the new version already.
    fn look(
        &self,
        steps: &Steps,
        in_the_way: &'static str,
    ) -> Result<(HashMap<String, Stamp>, Vec<String>)> {
        let refuse = |path: &str| Error::new(Kind::Conflict, in_the_way).at(path);
        // First the stamps, then what is changed: a file saved in between
        // has another stamp when its turn comes. The other way round, its
        // edit would be taken for what git had there.
        let mut already = Vec::new();
        let stamps: HashMap<String, Stamp> = steps
            .keys()
            .map(|path| Ok((path.clone(), self.stamp_at(path)?)))
            .collect::<Result<_>>()?;
        let changed: HashMap<String, Status> = self.every_status()?.into_iter().collect();
        #[cfg(test)]
        testing::meanwhile(&self.root);
        let mut index = self.git.index()?;
        index.read(false)?;
        let mut going = Going {
            root: &self.root,
            names: HashMap::new(),
        };
        for (path, step) in steps {
            if step.old.is_some() && step.new.is_none() && !is_link(step.old) {
                going.names.entry(folded(path)).or_default().push(path);
            }
        }
        for (path, step) in steps {
            // Another repository's folder: only the index has it.
            if is_link(step.new) || (is_link(step.old) && step.new.is_none()) {
                continue;
            }
            let staged = staged_at(&index, path);
            if is_only_staged(&index, path, *step) {
                return Err(refuse(path));
            }
            // Below a link nothing is there, or `go_back` would take what is
            // behind it for somebody's.
            let there = self.stamp_at(path)?;
            let is_dir = there.is_some_and(|(_, _, is_dir, _)| is_dir);
            let holds = |version: Version| version.is_some_and(|(id, _)| self.holds(path, id));
            if step.old.is_some() && !is_link(step.old) {
                match changed.get(path) {
                    // Git was told not to look at the file, so its word is
                    // worth nothing.
                    None if staged.is_some_and(|entry| is_unwatched(&entry))
                        && there.is_some()
                        && !holds(step.old)
                        && !holds(step.new) =>
                    {
                        return Err(refuse(path));
                    }
                    None => {}
                    // Deleted by hand, and to be deleted: fine.
                    Some(_) if step.new.is_none() && (there.is_none() || is_dir) => {}
                    Some(_) if holds(step.new) => already.push(path.clone()),
                    Some(_) => return Err(refuse(path)),
                }
            } else if there.is_some() {
                if is_dir {
                    // Everything in it must be on its way out.
                    if let Some(stays) = self.first_staying(path, &going)? {
                        return Err(refuse(&stays));
                    }
                } else if !going.has(path) {
                    if !holds(step.new) {
                        return Err(refuse(path));
                    }
                    already.push(path.clone());
                }
            } else if changed.contains_key(path) && !is_link(step.old) {
                // Staged, and then deleted from the folder.
                return Err(refuse(path));
            }
            if step.new.is_some() {
                self.look_above(path, &going, &refuse)?;
            }
        }
        Ok((stamps, already))
    }

    /// Whether the folders a new file goes into are folders, or are files
    /// that are on their way out. A link is not a folder: what it points
    /// at is not this repository's.
    fn look_above(
        &self,
        path: &str,
        going: &Going<'_>,
        refuse: &impl Fn(&str) -> Error,
    ) -> Result<()> {
        let mut above = path;
        while let Some((next, _)) = above.rsplit_once('/') {
            above = next;
            if self.is_no_folder(above)? && !going.has(above) {
                return Err(refuse(above));
            }
        }
        Ok(())
    }

    /// Whether something is there that is not a folder.
    fn is_no_folder(&self, path: &str) -> Result<bool> {
        Ok(self
            .stamp_at(path)?
            .is_some_and(|(_, _, is_dir, _)| !is_dir))
    }

    /// The first file under a folder that is not on its way out.
    fn first_staying(&self, folder: &str, going: &Going<'_>) -> Result<Option<String>> {
        let names =
            spot::names_in(&self.root, folder).map_err(|error| self.failed(folder, &error))?;
        for (name, is_dir) in names {
            let inside = join(folder, &name);
            if is_dir {
                if let Some(stays) = self.first_staying(&inside, going)? {
                    return Ok(Some(stays));
                }
            } else if !going.has(&inside) {
                return Ok(Some(inside));
            }
        }
        Ok(None)
    }

    /// Step 2: the new files, in Ferry's own folder.
    fn prepare(&self, to: &Tree<'_>, steps: &Steps) -> Result<()> {
        let new: Vec<&str> = steps
            .iter()
            .filter(|(_, step)| step.new.is_some() && !is_link(step.new))
            .map(|(path, _)| path.as_str())
            .collect();
        let ready = self.write_out(to, &new, &self.with_files_of(to)?)?;
        #[cfg(test)]
        testing::cut_while_preparing(&ready, &new)?;
        // On the disk before anything says they are there: after a power
        // cut a file could be empty, and would look like an edit.
        for path in &new {
            let file = ready.join(path);
            if fs::symlink_metadata(&file).is_ok_and(|found| found.is_file()) {
                fs::File::open(&file)
                    .and_then(|file| file.sync_all())
                    .map_err(|error| Error::io(&file, &error))?;
            }
        }
        self.is_whole().map(drop)
    }

    /// Everything is written: `making` becomes `ready`, which is returned.
    pub(crate) fn is_whole(&self) -> Result<PathBuf> {
        let own = self.own_folder()?;
        let whole = own.join(READY);
        remove_folder(&whole)?;
        fs::rename(own.join(MAKING), &whole).map_err(|error| Error::io(&whole, &error))?;
        Ok(whole)
    }

    /// The repository as it will be with a tree checked out. What git does
    /// to a file on its way out, such as how its lines end, is said by the
    /// `.gitattributes` beside it: the new ones, which are not there yet.
    fn with_files_of(&self, tree: &Tree<'_>) -> Result<Repository> {
        let mut index = Index::new()?;
        index.read_tree(tree)?;
        self.with_index(index)
    }

    /// The same once these files of a tree have been put back and those new
    /// ones removed: a `.gitattributes` that is neither counts as it is in
    /// the folder, or as it is staged when it is not there, as it does for
    /// git.
    pub(crate) fn with_attributes_after(
        &self,
        tree: &Tree<'_>,
        back: &[&str],
        removed: &[String],
    ) -> Result<Repository> {
        const NAME: &str = ".gitattributes";
        let mut index = Index::new()?;
        index.read_tree(tree)?;
        let staged = self.git.index()?;
        let folders: HashSet<&str> = back
            .iter()
            .flat_map(|path| {
                path.match_indices('/')
                    .map(|(at, _)| &path[..=at])
                    .chain([""])
            })
            .collect();
        for folder in folders {
            let path = format!("{folder}{NAME}");
            if back.contains(&path.as_str()) {
                continue;
            }
            let _ = index.remove(Path::new(&path), 0);
            if !removed.contains(&path)
                && let Some(spot) = self.spot(&path)?
                && let Some(Content::File(mut file, _)) =
                    spot::content(spot.at()).map_err(|error| self.failed(&path, &error))?
            {
                let id = self
                    .blob_of(&mut file, None)
                    .map_err(|error| self.failed(&path, &error))?;
                index.add(&entry(&path, id, 0o100_644))?;
            } else if !removed.contains(&path)
                && let Some(kept) = staged.get_path(Path::new(&path), 0)
            {
                // Git takes the staged one while the file is not there.
                index.add(&entry(&path, kept.id, 0o100_644))?;
            }
        }
        self.with_index(index)
    }

    fn with_index(&self, mut index: Index) -> Result<Repository> {
        let making = self.own_folder()?.join(MAKING);
        fs::create_dir_all(&making).map_err(|error| Error::io(&making, &error))?;
        let mut then = Repository::open(self.git.path())?;
        then.set_workdir(&making, false)?;
        then.set_index(&mut index)?;
        Ok(then)
    }

    /// Writes files of a tree, as `git` would check them out, into `making`,
    /// and returns that. [`Repo::is_whole`] comes next.
    pub(crate) fn write_out(
        &self,
        tree: &Tree<'_>,
        paths: &[&str],
        git: &Repository,
    ) -> Result<PathBuf> {
        let into = self.own_folder()?.join(MAKING);
        remove_folder(&into)?;
        fs::create_dir_all(&into).map_err(|error| Error::io(&into, &error))?;
        if paths.is_empty() {
            return Ok(into);
        }
        check_out_into(git, &into, tree, paths)?;
        // Where the commit checked out has a folder and this tree a file,
        // libgit2 takes a folder that is not there for one the user
        // removed, and leaves the file out. When a file of that folder is
        // there it removes that, then the folder, and writes the file.
        let left_out: Vec<&str> = paths
            .iter()
            .copied()
            .filter(|path| fs::symlink_metadata(into.join(path)).is_err())
            .collect();
        if left_out.is_empty() {
            return Ok(into);
        }
        let head = self.head_commit()?.map(|head| head.tree()).transpose()?;
        for path in &left_out {
            let old = head
                .as_ref()
                .and_then(|head| head.get_path(Path::new(path)).ok())
                .and_then(|entry| entry.to_object(&self.git).ok()?.into_tree().ok())
                .and_then(|folder| first_file(&self.git, &folder));
            if let Some(old) = old {
                let file = into.join(path).join(old);
                file.parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|()| fs::write(&file, b""))
                    .map_err(|error| Error::io(&file, &error))?;
            }
        }
        check_out_into(git, &into, tree, &left_out)?;
        for path in &left_out {
            // Never go on without one: it would look deleted.
            if !fs::symlink_metadata(into.join(path)).is_ok_and(|found| !found.is_dir()) {
                return Err(Error::internal("a file could not be prepared").at(*path));
            }
        }
        Ok(into)
    }

    /// Step 3.
    fn write_note(&self, note: &Move) -> Result<()> {
        let path = self.own_folder()?.join(NOTE);
        let making = path.with_extension("new");
        let text = serde_json::to_vec(note).map_err(Error::internal)?;
        fs::write(&making, text)
            .and_then(|()| fs::File::open(&making)?.sync_all())
            .and_then(|()| fs::rename(&making, &path))
            .map_err(|error| Error::io(&path, &error))
    }

    /// Step 4, the files. `here` says what is where each is to go.
    /// Returns the first one that somebody else's work is in the way of,
    /// and stops there if `stop`.
    fn apply(
        &self,
        steps: &Steps,
        here: &dyn Fn(&str, Step) -> (Here, Stamp),
        stop: bool,
        files: Files<'_>,
    ) -> Result<Option<String>> {
        let new = self.own_folder()?.join(READY);
        let total = u64::try_from(steps.len()).unwrap_or(u64::MAX);
        let mut done = 0;
        let mut blocked = None;
        // What goes, first: a new file may need its name or its folder.
        for (path, step) in steps {
            if step.new.is_some() || is_link(step.old) {
                continue;
            }
            let (what, seen) = here(path, *step);
            if what == Here::Somebodys || !self.remove(path, &seen)? {
                blocked.get_or_insert_with(|| path.clone());
                if stop {
                    return Ok(blocked);
                }
            }
            done += 1;
            files(done, total);
            #[cfg(test)]
            testing::cut(testing::Cut::Between)?;
        }
        for (path, step) in steps {
            if step.new.is_none() || is_link(step.new) {
                continue;
            }
            let (what, seen) = here(path, *step);
            let settled = match what {
                Here::Done => true,
                Here::Ours => self.has_room(path)? && self.put(&new.join(path), path, &seen)?,
                Here::Somebodys => false,
            };
            if !settled {
                blocked.get_or_insert_with(|| path.clone());
                if stop {
                    return Ok(blocked);
                }
            }
            done += 1;
            files(done, total);
            #[cfg(test)]
            testing::cut(testing::Cut::Between)?;
        }
        Ok(blocked)
    }

    /// Step 4, the rest: the index, the branch, HEAD. Returns a file that
    /// was written to after all, and then goes no further than the index.
    fn arrive(&self, steps: &Steps, note: &Move) -> Result<Option<String>> {
        if let Some(staged) = self.record(steps, true)? {
            return Ok(Some(staged));
        }
        #[cfg(test)]
        testing::cut(testing::Cut::BeforeLast)?;
        #[cfg(test)]
        testing::write_late();
        // As late as it can be: once the branch has moved there is no way
        // back.
        if let Some(edited) = self.last_look()? {
            return Ok(Some(edited));
        }
        #[cfg(test)]
        testing::cut(testing::Cut::AfterIndex)?;
        // Another git may have begun something while the files moved.
        let stands = self.standing(note)?;
        if stands.blocked.is_some() || stands.moved {
            let code = stands.blocked.unwrap_or("git.busy");
            return Err(Error::new(Kind::Conflict, code));
        }
        if !stands.started_here {
            return Ok(Some(".git/HEAD".to_owned()));
        }
        let to = Oid::from_str(&note.to)?;
        let why = "ferry: move";
        if note.at.is_empty() {
            self.git.reference(&note.branch, to, true, why)?;
        } else if note.at != note.to {
            let at = Oid::from_str(&note.at)?;
            if self.git.find_reference(&note.branch)?.target() != Some(to) {
                self.git
                    .reference_matching(&note.branch, to, true, at, why)?;
            }
        }
        #[cfg(test)]
        testing::cut(testing::Cut::AfterBranch)?;
        let head = format!("refs/heads/{}", self.branch_name().unwrap_or_default());
        if head != note.branch {
            self.git.set_head(&note.branch)?;
        }
        self.end_move()?;
        Ok(None)
    }

    /// The index says what the new commit says, for the files that moved. A
    /// version that only the index has stays: its path is returned, and
    /// nothing is written if `stop`.
    fn record(&self, steps: &Steps, stop: bool) -> Result<Option<String>> {
        self.change_index(|index| record_in(index, steps, stop))
    }

    /// Removes a file, and the folders that are empty without it. `seen` is
    /// what was found there. `false`: it is something else by now, and
    /// stays.
    pub(crate) fn remove(&self, path: &str, seen: &Stamp) -> Result<bool> {
        if let Some(spot) = self.spot(path)? {
            match spot.stamp().map_err(|error| self.failed(path, &error))? {
                Some((_, _, true, _)) => return Ok(true),
                Some(_) => {
                    if !self.take_out(&spot, path, seen)? {
                        return Ok(false);
                    }
                    self.wait_for_the_last_look(path, seen, None);
                }
                None => {}
            }
        }
        let mut above = path;
        while let Some((next, _)) = above.rsplit_once('/') {
            above = next;
            // Fails when something is in it, which is the point.
            let folder = self.spot(above).ok().flatten();
            if folder.is_none_or(|folder| folder.remove_folder().is_err()) {
                break;
            }
        }
        Ok(true)
    }

    /// Moves a file out of the working copy and then looks at it: between
    /// a look and what follows it another program could save the file.
    /// `false`: it is not what was `seen`, and is back where it was, or a
    /// newer one is.
    fn take_out(&self, spot: &Spot, path: &str, seen: &Stamp) -> Result<bool> {
        let Some(out) = self.move_out(spot.at(), path)? else {
            return Ok(false);
        };
        #[cfg(test)]
        testing::cut(testing::Cut::Out)?;
        if stamp(&out) == *seen {
            return Ok(true);
        }
        if rename_new(plain(&out), spot.at()).map_err(|error| self.failed(path, &error))? {
            self.tidy_out(&out)?;
        } else {
            // Whoever saved the newer one replaced this one.
            self.let_go(&out)?;
        }
        Ok(false)
    }

    /// Moves a file to `moved-out`, under a path. `None`: there is none.
    fn move_out(&self, from: At<'_>, path: &str) -> Result<Option<PathBuf>> {
        let own = self.own_folder()?.join(OUT);
        let out = own.join(path);
        let failed = |error: std::io::Error| self.failed(path, &error);
        // Never over something that waits there, and never through it.
        let in_the_way = || Error::internal("a file is in the way in Ferry's own folder").at(path);
        fs::create_dir_all(&own).map_err(failed)?;
        if Spot::make(&own, path).map_err(failed)?.is_none() {
            return Err(in_the_way());
        }
        if spot::stamp_of(from).map_err(failed)?.is_some() {
            if rename_new(from, plain(&out)).map_err(failed)? {
                return Ok(Some(out));
            }
            if fs::symlink_metadata(&out).is_ok() {
                return Err(in_the_way());
            }
        }
        self.tidy_out(&out)?;
        Ok(None)
    }

    fn wait_for_the_last_look(&self, path: &str, seen: &Stamp, placed: Option<Stamp>) {
        self.taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Taken {
                path: path.to_owned(),
                seen: *seen,
                placed,
            });
    }

    /// Looks once more at every file that was taken out, and deletes it. A
    /// program that had one open may have written to it since: then it goes
    /// back, over the new version too, as if it had been saved a moment
    /// after that came. Returns the first of those.
    pub(crate) fn last_look(&self) -> Result<Option<String>> {
        let taken = std::mem::take(&mut *self.taken.lock().unwrap_or_else(PoisonError::into_inner));
        let own = self.own_folder()?;
        let mut edited = None;
        for Taken { path, seen, placed } in taken {
            let out = own.join(OUT).join(&path);
            let now = stamp(&out);
            if now.is_none() {
                continue;
            }
            if now != seen {
                let over = |there: &Stamp| placed.as_ref() == Some(there);
                self.give_back(&out, &path, &over)?;
                edited.get_or_insert(path);
            } else {
                remove_file(&out).map_err(|error| Error::io(&out, &error))?;
            }
            self.tidy_out(&out)?;
        }
        Ok(edited)
    }

    /// Puts somebody's edit back where it was: also over what is there, if
    /// `over` says that can go. Where anything else is, beside it.
    fn give_back(&self, out: &Path, path: &str, over: &dyn Fn(&Stamp) -> bool) -> Result<()> {
        let failed = |error: std::io::Error| self.failed(path, &error);
        self.gives_back(path, path);
        if let Some(spot) = Spot::make(&self.root, path).map_err(failed)?
            && give_back_there(out, &spot, over).map_err(failed)?
        {
            self.gave_it_back(path);
            self.gave_back.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        self.keep_beside(out, path)
    }

    /// Puts an edit where nothing is, near its path. An empty path: its name
    /// is not known.
    fn keep_beside(&self, out: &Path, path: &str) -> Result<()> {
        // A folder can be so deep that the longer name does not fit.
        let mut near = path;
        for n in 1.. {
            let at = beside(&self.root, near, n);
            if matches!(self.stamp_at(&at), Ok(Some(_))) {
                continue;
            }
            self.gives_back(path, &at);
            #[cfg(test)]
            testing::cut(testing::Cut::GivingBack)?;
            let Some(spot) = self.spot(&at)? else {
                continue;
            };
            match rename_new(plain(out), spot.at()) {
                Ok(true) => {
                    spot.keep_name();
                    self.gave_it_back(&at);
                    break;
                }
                Ok(false) => {}
                Err(error) if error.kind() == Io::InvalidFilename && near.contains('/') => {
                    near = near.rsplit('/').next().unwrap_or_default();
                }
                Err(error) => return Err(self.failed(&at, &error)),
            }
        }
        self.gave_back.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// How many files were given back since this was opened.
    pub fn gave_back(&self) -> usize {
        self.gave_back.load(Ordering::Relaxed)
    }

    /// Deletes a file that was taken out.
    fn let_go(&self, out: &Path) -> Result<()> {
        remove_file(out).map_err(|error| Error::io(out, &error))?;
        self.tidy_out(out)
    }

    /// Removes the folders made for a file that was taken out: the next one
    /// out may have the name of one of them.
    fn tidy_out(&self, out: &Path) -> Result<()> {
        let own = self.own_folder()?;
        let mut above = out.parent();
        while let Some(folder) = above.filter(|folder| *folder != own) {
            if remove_dir(folder).is_err() {
                break;
            }
            above = folder.parent();
        }
        Ok(())
    }

    /// Ferry ended while files were out. What a commit or the index has goes
    /// back where nothing is, and is wiped where something is. Anything else
    /// is somebody's edit ([`Repo::give_back`]), and may go over what a
    /// commit has.
    fn bring_back(&self, out: &Path, path: &str, known: &[Tree<'_>]) -> Result<()> {
        let here = if path.is_empty() {
            out.to_owned()
        } else {
            out.join(path)
        };
        let entries = match fs::read_dir(&here) {
            Ok(entries) => entries,
            Err(error) if error.kind() == Io::NotFound => return Ok(()),
            Err(error) => return Err(Error::io(&here, &error)),
        };
        for entry in entries {
            let entry = entry.map_err(|error| Error::io(&here, &error))?;
            let from = entry.path();
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| Error::internal("a name Ferry did not give"))?;
            let inside = join(path, &name);
            if fs::symlink_metadata(&from).is_ok_and(|found| found.is_dir()) {
                self.bring_back(out, &inside, known)?;
                continue;
            }
            let failed = |error: std::io::Error| self.failed(&inside, &error);
            // One that was written to while it was read is an edit.
            let read = stamp(&from);
            if self.is_known(plain(&from), &inside, known) && stamp(&from) == read {
                let back = match Spot::make(&self.root, &inside).map_err(failed)? {
                    Some(spot) => rename_new(plain(&from), spot.at()).map_err(failed)?,
                    None => false,
                };
                if !back {
                    remove_file(&from).map_err(|error| Error::io(&from, &error))?;
                }
            } else {
                // The stamp first: a save after it is not what was read.
                let there = self.stamp_at(&inside)?;
                let may_go = there.is_some()
                    && self
                        .spot(&inside)?
                        .is_some_and(|spot| self.is_known(spot.at(), &inside, known));
                self.give_back(&from, &inside, &|now| may_go && *now == there)?;
            }
        }
        remove_dir(&here).map_err(|error| Error::io(&here, &error))
    }

    /// Copies the edits in `moved-out` beside their places, each once, and
    /// tells of them. This happens again at every try, for the repository
    /// stays as it is: the originals stay too, and a list says which were
    /// done. Nothing is replaced or removed.
    fn keep_what_waits(&self) -> Result<()> {
        let own = self.own_folder()?;
        let out = own.join(OUT);
        let mut waiting = Vec::new();
        files_below(&out, "", &mut waiting)?;
        // What was about to be told when Ferry ended.
        self.settle_given_back();
        if waiting.is_empty() {
            return Ok(());
        }
        let mut known = self.every_tip()?;
        known.extend(self.head_commit()?.iter().flat_map(Commit::tree));
        let list = own.join(WAITED);
        let mut done: Vec<Waited> = fs::read(&list)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        // One that cannot be read keeps none of the others from its place.
        let mut unread = None;
        for path in waiting {
            let from = out.join(&path);
            let read = stamp(&from);
            if self.is_known(plain(&from), &path, &known) && stamp(&from) == read {
                continue;
            }
            let content = match spot::read(plain(&from)) {
                Ok((content, _)) => content,
                Err(error) => {
                    unread.get_or_insert_with(|| Error::io(&from, &error));
                    continue;
                }
            };
            let id = Oid::hash_object(ObjectType::Blob, &content)?;
            let one = Waited {
                path,
                id: id.to_string(),
            };
            if done.contains(&one) {
                continue;
            }
            // Ferry may have ended between putting it there and saying so.
            if !self.is_beside(&one.path, id) {
                let copy = own.join(format!("{AGAIN}{WAITED}"));
                copy_whole(&from, &copy).map_err(|error| {
                    let _ = remove_file(&copy);
                    Error::io(&from, &error)
                })?;
                self.keep_beside(&copy, &one.path)?;
                #[cfg(test)]
                testing::cut(testing::Cut::Beside)?;
            }
            done.push(one);
            let making = list.with_extension("new");
            serde_json::to_vec(&done)
                .map_err(std::io::Error::from)
                .and_then(|text| fs::write(&making, text))
                .and_then(|()| fs::File::open(&making)?.sync_all())
                .and_then(|()| fs::rename(&making, &list))
                .map_err(|error| Error::io(&list, &error))?;
        }
        unread.map_or(Ok(()), Err)
    }

    /// Whether a content is beside a path already.
    fn is_beside(&self, path: &str, id: Oid) -> bool {
        (1..)
            .map(|n| beside(&self.root, path, n))
            .take_while(|at| matches!(self.stamp_at(at), Ok(Some(_))))
            .any(|at| {
                self.spot(&at).ok().flatten().is_some_and(|spot| {
                    spot::read(spot.at()).is_ok_and(|(content, _)| {
                        Oid::hash_object(ObjectType::Blob, &content).ok() == Some(id)
                    })
                })
            })
    }

    /// 0.8.0 and 0.8.1 moved a file to `out`, and exchanged one with `back-N`,
    /// before they looked at it. Whose it was is not written anywhere.
    fn bring_back_nameless(&self, own: &Path, known: &[Tree<'_>]) -> Result<()> {
        for entry in fs::read_dir(own).map_err(|error| Error::io(own, &error))? {
            let entry = entry.map_err(|error| Error::io(own, &error))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file = entry.path();
            if name.starts_with(AGAIN) {
                let _ = remove_file(&file);
            } else if name == "out" || name.starts_with("back-") {
                let read = stamp(&file);
                if self.is_known_somewhere(&file, known)? && stamp(&file) == read {
                    remove_file(&file).map_err(|error| Error::io(&file, &error))?;
                } else {
                    self.keep_beside(&file, "")?;
                }
            }
        }
        Ok(())
    }

    /// Whether one of the trees has a file's content, under any name.
    fn is_known_somewhere(&self, file: &Path, trees: &[Tree<'_>]) -> Result<bool> {
        let Ok((content, _)) = spot::read(plain(file)) else {
            return Ok(false);
        };
        let ids = [with_gits_line_ends(&content), Some(content)]
            .map(|content| Oid::hash_object(ObjectType::Blob, &content?).ok());
        let mut found = false;
        for tree in trees {
            tree.walk(TreeWalkMode::PreOrder, |_, entry| {
                found |= ids.iter().flatten().any(|id| *id == entry.id());
                if found {
                    TreeWalkResult::Abort
                } else {
                    TreeWalkResult::Ok
                }
            })
            .or_else(|error| if found { Ok(()) } else { Err(error) })?;
        }
        Ok(found)
    }

    /// The files of every branch, here and as last fetched, and of what
    /// else has a name, such as what was discarded.
    fn every_tip(&self) -> Result<Vec<Tree<'_>>> {
        self.tips(|_| true)
    }

    /// The files of what has a name that `wanted` agrees to.
    fn tips(&self, wanted: impl Fn(&str) -> bool) -> Result<Vec<Tree<'_>>> {
        let mut trees = Vec::new();
        for found in self.git.references()? {
            if let Ok(found) = &found
                && !wanted(found.name().unwrap_or_default())
            {
                continue;
            }
            // One that cannot be read makes something less known, which
            // keeps a file too many and never one too few.
            trees.extend(found.and_then(|found| found.peel_to_tree()));
        }
        Ok(trees)
    }

    /// Gives back the edits that 0.8.0 or 0.8.1 left among the files it had
    /// prepared. It may have been cut off while it prepared them, too, and a
    /// half-written file looks just like one whose end somebody deleted. So
    /// what no commit has never takes the place of another file: it goes
    /// beside it, and is told of.
    fn bring_back_from_new(&self, new: &Path, path: &str, known: &[Tree<'_>]) -> Result<()> {
        let here = new.join(path);
        for entry in fs::read_dir(&here).map_err(|error| Error::io(&here, &error))? {
            let entry = entry.map_err(|error| Error::io(&here, &error))?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| Error::internal("a name Ferry did not give"))?;
            let inside = join(path, &name);
            let from = entry.path();
            if fs::symlink_metadata(&from).is_ok_and(|found| found.is_dir()) {
                self.bring_back_from_new(new, &inside, known)?;
                continue;
            }
            let read = stamp(&from);
            if self.is_known(plain(&from), &inside, known) && stamp(&from) == read {
                remove_file(&from).map_err(|error| Error::io(&from, &error))?;
            } else {
                self.keep_beside(&from, &inside)?;
            }
        }
        remove_dir(&here).map_err(|error| Error::io(&here, &error))
    }

    /// Whether what a file holds is at this path in one of the trees or in
    /// the index, so that nothing is lost with the file.
    fn is_known(&self, file: At<'_>, path: &str, trees: &[Tree<'_>]) -> bool {
        let Ok((content, is_file)) = spot::read(file) else {
            return false;
        };
        let mut found: Vec<Oid> = Oid::hash_object(ObjectType::Blob, &content)
            .into_iter()
            .collect();
        if is_file {
            // As git would keep it, whose line endings may differ.
            found.extend(self.blob_of(&mut &content[..], Some(path)));
        }
        let paths = spellings(path);
        let in_trees = trees
            .iter()
            .flat_map(|tree| paths.iter().map(move |path| tree.get_path(Path::new(path))))
            .filter_map(|entry| Some(entry.ok()?.id()));
        let index = self.git.index().ok();
        let staged = index
            .iter()
            .flat_map(|index| paths.iter().map(|path| index.get_path(Path::new(path), 0)))
            .filter_map(|entry| Some(entry?.id));
        in_trees
            .chain(staged)
            .any(|id| found.contains(&id) || (is_file && self.is_but_for_line_ends(&content, id)))
    }

    /// Whether a file can go here: every folder above it is one or does
    /// not exist, and it would not replace a folder with files in it.
    fn has_room(&self, path: &str) -> Result<bool> {
        let mut above = path;
        while let Some((next, _)) = above.rsplit_once('/') {
            above = next;
            if self.is_no_folder(above)? {
                return Ok(false);
            }
        }
        let is_dir = self.stamp_at(path)?.is_some_and(|(_, _, is_dir, _)| is_dir);
        Ok(!is_dir || !holds_files(&self.root, path))
    }

    /// Renames a prepared file into place. `seen` is what was found there.
    /// `false`: something else is there by now, and stays.
    pub(crate) fn put(&self, ready: &Path, path: &str, seen: &Stamp) -> Result<bool> {
        let failed = |error: std::io::Error| self.failed(path, &error);
        let Some(spot) = Spot::make(&self.root, path).map_err(failed)? else {
            return Ok(false);
        };
        if seen.is_some_and(|(_, _, is_dir, _)| is_dir) {
            remove_empty_folders(&self.root, path);
        }
        if seen.is_none_or(|(_, _, is_dir, _)| is_dir) {
            return rename_new(plain(ready), spot.at()).map_err(failed);
        }
        if !self.no_exchange.load(Ordering::Relaxed)
            && let Some(put) = self.exchange(ready, &spot, path, seen)?
        {
            return Ok(put);
        }
        // The old one leaves first, and for a moment there is none. Whatever
        // is saved in that moment is newer.
        if !self.take_out(&spot, path, seen)? {
            return Ok(false);
        }
        #[cfg(test)]
        testing::cut(testing::Cut::Looked)?;
        let new = stamp(ready);
        let placed = rename_new(plain(ready), spot.at()).map_err(failed)?;
        self.wait_for_the_last_look(path, seen, placed.then_some(new));
        Ok(placed)
    }

    /// The new file and the old one change places in one step, and only then
    /// is what came out looked at. `None`: the file system cannot do it, and
    /// nothing was done.
    fn exchange(
        &self,
        ready: &Path,
        spot: &Spot,
        path: &str,
        seen: &Stamp,
    ) -> Result<Option<bool>> {
        let failed = |error: std::io::Error| self.failed(path, &error);
        let Some(out) = self.move_out(plain(ready), path)? else {
            return Err(Error::internal("a prepared file is gone").at(path));
        };
        let new = stamp(&out);
        #[cfg(test)]
        testing::cut(testing::Cut::Staged)?;
        let swap = || exchange(plain(&out), spot.at()).map_err(failed);
        match swap()? {
            Renamed::Yes => {}
            // It was removed just now.
            Renamed::No => return self.let_go(&out).map(|()| Some(false)),
            Renamed::Unknown => {
                self.no_exchange.store(true, Ordering::Relaxed);
                fs::rename(&out, ready).map_err(failed)?;
                self.tidy_out(&out)?;
                return Ok(None);
            }
        }
        #[cfg(test)]
        testing::cut(testing::Cut::Out)?;
        if stamp(&out) == *seen {
            self.wait_for_the_last_look(path, seen, Some(new));
            return Ok(Some(true));
        }
        // Somebody's save, and it goes back.
        if swap()? == Renamed::No {
            // The new one was deleted meanwhile.
            self.give_back(&out, path, &|_| false)?;
            self.tidy_out(&out)?;
            return Ok(Some(false));
        }
        if stamp(&out) != new {
            // Saved again between the two: the later one is the one to keep.
            swap()?;
        }
        self.let_go(&out).map(|()| Some(false))
    }
}

/// `false`: something is there that stays.
fn give_back_there(
    out: &Path,
    spot: &Spot,
    over: &dyn Fn(&Stamp) -> bool,
) -> std::io::Result<bool> {
    let from = plain(out);
    if rename_new(from, spot.at())? {
        return Ok(true);
    }
    let there = spot.stamp()?;
    if there.is_none_or(|(_, _, is_dir, _)| is_dir) || !over(&there) {
        return Ok(false);
    }
    match exchange(from, spot.at())? {
        Renamed::Yes if stamp(out) == there => remove_file(out).map(|()| true),
        Renamed::Yes => {
            // Saved again just now: that one stays.
            exchange(from, spot.at())?;
            Ok(false)
        }
        Renamed::No => rename_new(from, spot.at()),
        Renamed::Unknown => rename_over(from, spot.at()).map(|()| true),
    }
}

/// `notes.md` as `notes (kept by Ferry).md`, in the same folder, or in the
/// nearest one above it that there can be.
fn beside(root: &Path, path: &str, n: u32) -> String {
    /// Every file system takes a name of 255; some count bytes.
    const LONGEST: usize = 240;
    let (mut folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    // The top of the working copy is the last there can be, also when it
    // cannot be opened.
    while !folder.is_empty() && !matches!(folder_at(root, folder, false), Ok(Some(_))) {
        folder = folder.rsplit_once('/').map_or("", |(above, _)| above);
    }
    let nth = if n > 1 {
        format!(" {n}")
    } else {
        String::new()
    };
    let into = if folder.is_empty() { "" } else { "/" };
    if name.is_empty() {
        return format!("{folder}{into}{NAMELESS}{nth}");
    }
    // What follows the last dot of a very long name may be no ending.
    let (stem, end) = match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 40 => name.split_at(dot),
        _ => (name, ""),
    };
    let room = LONGEST - end.len() - " (kept by Ferry)".len() - nth.len();
    let stem = &stem[..stem.floor_char_boundary(room)];
    format!("{folder}{into}{stem} (kept by Ferry){nth}{end}")
}

fn record_in(index: &mut Index, steps: &Steps, stop: bool) -> Result<Option<String>> {
    let staged: HashSet<&String> = steps
        .iter()
        .filter(|(path, step)| is_only_staged(index, path, **step))
        .map(|(path, _)| path)
        .collect();
    let first = staged.iter().min().map(|&path| path.clone());
    if stop && first.is_some() {
        return Ok(first);
    }
    let steps = || steps.iter().filter(|(path, _)| !staged.contains(path));
    for (path, step) in steps() {
        if step.new.is_none() {
            let _ = index.remove(Path::new(path), 0);
        }
    }
    for (path, step) in steps() {
        if let Some((id, mode)) = step.new {
            index.add(&entry(path, id, mode))?;
        }
    }
    Ok(first)
}

fn remove_folder(folder: &Path) -> Result<()> {
    match remove_dir_all(folder) {
        Err(error) if error.kind() != Io::NotFound => Err(Error::io(folder, &error)),
        _ => Ok(()),
    }
}

fn check_out_into(git: &Repository, into: &Path, tree: &Tree<'_>, paths: &[&str]) -> Result<()> {
    let mut checkout = CheckoutBuilder::new();
    checkout
        .force()
        .refresh(false)
        .update_index(false)
        .disable_pathspec_match(true)
        .target_dir(into);
    for path in paths {
        checkout.path(*path)?;
    }
    let tree = git.find_object(tree.id(), None)?;
    git.checkout_tree(&tree, Some(&mut checkout))?;
    Ok(())
}

/// The files below a folder, by their paths in it. A link is a file.
/// A disk may list a name in another spelling than the commit has.
fn spellings(path: &str) -> [String; 3] {
    [path.to_owned(), path.nfc().collect(), path.nfd().collect()]
}

fn files_below(top: &Path, path: &str, found: &mut Vec<String>) -> Result<()> {
    let here = if path.is_empty() {
        top.to_owned()
    } else {
        top.join(path)
    };
    let entries = match fs::read_dir(&here) {
        Err(error) if error.kind() == Io::NotFound => return Ok(()),
        entries => entries.map_err(|error| Error::io(&here, &error))?,
    };
    for entry in entries {
        let entry = entry.map_err(|error| Error::io(&here, &error))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Error::internal("a name Ferry did not give"))?;
        let inside = join(path, &name);
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            files_below(top, &inside, found)?;
        } else {
            found.push(inside);
        }
    }
    found.sort();
    Ok(())
}

/// Copies a file, or a link as a link, and has it on the disk.
fn copy_whole(from: &Path, to: &Path) -> std::io::Result<()> {
    match remove_file(to) {
        Err(error) if error.kind() != Io::NotFound => return Err(error),
        _ => {}
    }
    #[cfg(unix)]
    if fs::symlink_metadata(from)?.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    fs::copy(from, to)?;
    // To read: the copy of a file that is read-only is read-only too.
    fs::File::open(to)?.sync_all()
}

/// A text whose every line ends as on Windows, with the line ends git keeps:
/// what git may have made of a file it has the other way. `None`: it is no
/// such text, so whatever it differs in is somebody's.
fn with_gits_line_ends(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.contains(&0) || !bytes.contains(&b'\n') {
        return None;
    }
    let mut kept = Vec::with_capacity(bytes.len());
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'\n' if at == 0 || bytes[at - 1] != b'\r' => return None,
            b'\r' if bytes.get(at + 1) == Some(&b'\n') => {}
            byte => kept.push(*byte),
        }
    }
    Some(kept)
}

/// The path of some file in a tree, from the tree on.
fn first_file(git: &git2::Repository, tree: &Tree<'_>) -> Option<PathBuf> {
    tree.iter().find_map(|entry| {
        let name = PathBuf::from(entry.name().ok()?);
        match entry.kind()? {
            git2::ObjectType::Blob => Some(name),
            git2::ObjectType::Tree => {
                let inside = entry.to_object(git).ok()?.into_tree().ok()?;
                Some(name.join(first_file(git, &inside)?))
            }
            _ => None,
        }
    })
}

/// The files that are on their way out.
struct Going<'a> {
    root: &'a Path,
    /// By a spelling that some file systems take for the same.
    names: HashMap<String, Vec<&'a str>>,
}

impl Going<'_> {
    /// Whether the file at `path` is one of them, under this name or, on a
    /// file system that takes both for one, another spelling of it.
    fn has(&self, path: &str) -> bool {
        self.names.get(&folded(path)).is_some_and(|names| {
            names
                .iter()
                .any(|name| *name == path || spot::is_one(self.root, name, path))
        })
    }
}

/// Whether git was told to take a file as unchanged without looking
/// (`git update-index --assume-unchanged`, `--skip-worktree`).
fn is_unwatched(entry: &IndexEntry) -> bool {
    entry.flags & 0x8000 != 0 || entry.flags_extended & 0x4000 != 0
}

fn is_link(version: Version) -> bool {
    version.is_some_and(|(_, mode)| mode == GITLINK)
}

/// An index entry with nothing known of the file on the device, so that it
/// is read when it is next asked about.
pub(crate) fn entry(path: &str, id: Oid, mode: u32) -> IndexEntry {
    IndexEntry {
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode,
        uid: 0,
        gid: 0,
        file_size: 0,
        id,
        flags: 0,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! Stops a move at a chosen point, as if the process had ended there.

    use std::cell::{Cell, RefCell};
    use std::io::Write as _;
    use std::path::Path;

    use crate::error::{Error, Result};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Cut {
        AfterNote,
        /// While the new files are written: one is there in part, and those
        /// after it are not.
        Preparing,
        /// The new file is about to change places with the old one.
        Staged,
        /// A file is out, and has not been looked at.
        Out,
        /// It has, and the new one is not there yet.
        Looked,
        /// Between two files.
        Between,
        /// The index is written, and the last look is next.
        BeforeLast,
        /// An edit is in the list and not beside its place yet.
        GivingBack,
        /// A copy is beside its place, and not in the list of those yet.
        Beside,
        AfterIndex,
        AfterBranch,
        /// The refreshed index is about to take its place.
        Refreshing,
    }

    thread_local! {
        /// Done once, after a look has asked what changed: somebody saves
        /// a file.
        pub(crate) static MEANWHILE: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
        /// Done once, before an index that was made from the one there is
        /// written: another git changes it.
        pub(crate) static INDEX: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
        /// Done once, when the index was copied and before the copy's time
        /// is read.
        pub(crate) static COPIED: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
        /// Where to stop, and how many times to pass it first.
        pub(crate) static CUT: Cell<Option<(Cut, u32)>> = const { Cell::new(None) };
        /// Done at the cut, before the process ends.
        pub(crate) static AT_CUT: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
        /// As on Android's shared storage: two files cannot change places.
        pub(crate) static NO_EXCHANGE: Cell<bool> = const { Cell::new(false) };
        /// A file another program has open, and writes to before the last
        /// look.
        pub(crate) static OPEN: RefCell<Option<std::fs::File>> = const { RefCell::new(None) };
    }

    pub(crate) fn write_late() {
        if let Some(mut file) = OPEN.with(RefCell::take) {
            file.write_all(b"written late\n").unwrap();
        }
    }

    /// As after each file: this one is half written, or made and still empty.
    pub(crate) fn cut_while_preparing(ready: &Path, files: &[&str]) -> Result<()> {
        for (n, path) in files.iter().enumerate() {
            if let Err(error) = cut(Cut::Preparing) {
                let file = ready.join(path);
                let content = std::fs::read(&file).unwrap_or_default();
                let half = if n % 2 == 0 { content.len() / 2 } else { 0 };
                if std::fs::symlink_metadata(&file).unwrap().is_file() {
                    std::fs::write(&file, &content[..half]).unwrap();
                }
                for later in &files[n + 1..] {
                    std::fs::remove_file(ready.join(later)).unwrap();
                }
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn meanwhile(root: &Path) {
        if let Some(act) = MEANWHILE.with(Cell::take) {
            act(root);
        }
    }

    pub(crate) fn copied(copy: &Path) {
        if let Some(act) = COPIED.with(Cell::take) {
            act(copy);
        }
    }

    pub(crate) fn before_the_index(root: &Path) {
        if let Some(act) = INDEX.with(Cell::take) {
            act(root);
        }
    }

    pub(crate) fn cut(here: Cut) -> Result<()> {
        CUT.with(|cut| match cut.get() {
            Some((wanted, 0)) if wanted == here => {
                cut.set(None);
                write_late();
                if let Some(act) = AT_CUT.with(Cell::take) {
                    act();
                }
                Err(Error::internal("cut off by the test"))
            }
            Some((wanted, n)) if wanted == here => {
                cut.set(Some((wanted, n - 1)));
                Ok(())
            }
            _ => Ok(()),
        })
    }
}
