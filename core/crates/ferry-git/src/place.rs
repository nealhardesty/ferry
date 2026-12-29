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
//! 2. **Prepare.** The new files are written into `.git/ferry/new`.
//! 3. **Write down** where it is going, in `.git/ferry/move.json`.
//! 4. **Go.** Old files are removed, new ones renamed into place. A rename
//!    is whole or not at all, so a file is never half one thing. Then the
//!    index, then the branch, then the note is removed.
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
use std::time::SystemTime;

use git2::build::CheckoutBuilder;
use git2::{Commit, Delta, Diff, IndexEntry, IndexTime, ObjectType, Oid, Status, Tree};
use rustix::fs::RenameFlags;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::error::{Error, Kind, Result};
use crate::repo::Repo;
use crate::status::is_twin;

const NOTE: &str = "move.json";
const NEW: &str = "new";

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
}

/// One version of a file: its content and its mode.
type Version = Option<(Oid, u32)>;

#[derive(Debug, Clone, Copy, Default)]
struct Step {
    old: Version,
    new: Version,
}

type Steps = BTreeMap<String, Step>;

/// What tells one state of a file from another without reading it.
pub(crate) type Stamp = Option<(u64, Option<SystemTime>, bool, (u64, u64))>;

pub(crate) fn stamp(path: &Path) -> Stamp {
    let found = fs::symlink_metadata(path).ok()?;
    // exFAT numbers an empty file anew when it is renamed.
    let number = if found.len() == 0 {
        (0, 0)
    } else {
        number(&found)
    };
    Some((found.len(), found.modified().ok(), found.is_dir(), number))
}

/// What the file system knows a file by, whatever its name.
#[cfg(unix)]
fn number(found: &fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (found.dev(), found.ino())
}

#[cfg(not(unix))]
fn number(_: &fs::Metadata) -> (u64, u64) {
    (0, 0)
}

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
        let at = self
            .git
            .find_reference(&reference)
            .ok()
            .and_then(|found| found.target());
        let mut note = Move {
            from: from
                .as_ref()
                .map(|from| from.id().to_string())
                .unwrap_or_default(),
            to: to.id().to_string(),
            branch: reference,
            at: at.map(|at| at.to_string()).unwrap_or_default(),
            already: Vec::new(),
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
            let now = stamp(&self.root.join(path));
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
        if let Some(path) = self.apply(&steps, &ours, true, files)? {
            self.go_back(&steps, &note, from_tree.as_ref())?;
            return Err(Error::new(Kind::Conflict, in_the_way).at(path));
        }
        self.arrive(&steps, &note)
    }

    /// Finishes a move that was cut off.
    pub(crate) fn finish_move(&self) -> Result<()> {
        let own = self.own_folder()?;
        let path = own.join(NOTE);
        let Ok(text) = fs::read(&path) else {
            // Files that were prepared for a move that never began.
            let _ = fs::remove_dir_all(own.join(NEW));
            return Ok(());
        };
        let Ok(note) = serde_json::from_slice::<Move>(&text) else {
            // The note is renamed into place, so half of one is not ours.
            let _ = fs::remove_file(&path);
            return Ok(());
        };
        let tree = |id: &str| -> Result<Option<Tree<'_>>> {
            if id.is_empty() {
                return Ok(None);
            }
            Ok(Some(self.git.find_commit(Oid::from_str(id)?)?.tree()?))
        };
        let now = self
            .git
            .find_reference(&note.branch)
            .ok()
            .and_then(|found| found.target())
            .map(|at| at.to_string())
            .unwrap_or_default();
        let on = format!("refs/heads/{}", self.branch_name().unwrap_or_default());
        let head = self
            .head_id()
            .map(|head| head.to_string())
            .unwrap_or_default();
        if now == note.to && on == note.branch {
            // It had arrived: what differs by now is an edit.
            return self.end_move();
        }
        if (now != note.at && now != note.to) || head != note.from {
            // Another tool has moved the branch or HEAD since: where this
            // move was going is no longer where it should be.
            return self.end_move();
        }
        let to = tree(&note.to)?.ok_or_else(|| Error::new(Kind::Corrupt, "git.corrupt"))?;
        let from = tree(&note.from)?;
        let steps = self.differences(from.as_ref(), &to)?;
        self.prepare(&to, &steps)?;
        let ours = |path: &str, step: Step| self.here(path, step);
        if self.apply(&steps, &ours, true, &|_, _| {})?.is_some() {
            return self.go_back(&steps, &note, from.as_ref());
        }
        self.arrive(&steps, &note)
    }

    /// Undoes what a move had done so far, but for the files that somebody
    /// has edited, or had as they are before: those stay.
    fn go_back(&self, steps: &Steps, note: &Move, from: Option<&Tree<'_>>) -> Result<()> {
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
                self.here(path, step)
            }
        };
        self.apply(&back, &ours, false, &|_, _| {})?;
        self.record(&back)?;
        self.end_move()
    }

    fn end_move(&self) -> Result<()> {
        let own = self.own_folder()?;
        let path = own.join(NOTE);
        fs::remove_file(&path).map_err(|error| Error::io(&path, &error))?;
        let _ = fs::remove_dir_all(own.join(NEW));
        Ok(())
    }

    /// What a file holds, told by its content, and its stamp from before it
    /// was read.
    fn here(&self, path: &str, step: Step) -> (Here, Stamp) {
        let seen = stamp(&self.root.join(path));
        (self.content(path, step), seen)
    }

    fn content(&self, path: &str, step: Step) -> Here {
        match fs::symlink_metadata(self.root.join(path)) {
            Err(error) => match error.kind() {
                Io::NotFound | Io::NotADirectory => Here::Ours,
                _ => Here::Somebodys,
            },
            // Whether there is room is asked when a file is to go there.
            Ok(found) if found.is_dir() => Here::Ours,
            Ok(_) => {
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
        let file = self.root.join(path);
        self.version_of(path) == Some(id)
            || (fs::symlink_metadata(&file).is_ok_and(|found| found.is_file())
                && Oid::hash_file(ObjectType::Blob, &file).is_ok_and(|raw| raw == id))
    }

    fn differences(&self, from: Option<&Tree<'_>>, to: &Tree<'_>) -> Result<Steps> {
        steps(&self.git.diff_tree_to_tree(from, Some(to), None)?)
    }

    /// The content of a file as git would keep it. `None`: nothing is
    /// there, or a folder, or it cannot be read.
    pub(crate) fn version_of(&self, path: &str) -> Option<Oid> {
        let file = self.root.join(path);
        let found = fs::symlink_metadata(&file).ok()?;
        if found.is_dir() {
            return None;
        }
        self.git.blob_path(&file).ok()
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
            .map(|path| (path.clone(), stamp(&self.root.join(path))))
            .collect();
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
            // The index may answer with another spelling's entry.
            let staged = index
                .get_path(Path::new(path), 0)
                .filter(|entry| entry.path == path.as_bytes());
            if let Some(staged) = &staged
                && ![step.old, step.new]
                    .iter()
                    .flatten()
                    .any(|(id, _)| *id == staged.id)
            {
                // A third version, which only the index has.
                return Err(refuse(path));
            }
            let there = fs::symlink_metadata(self.root.join(path)).ok();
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
                    Some(_)
                        if step.new.is_none()
                            && there.as_ref().is_none_or(fs::Metadata::is_dir) => {}
                    Some(_) if holds(step.new) => already.push(path.clone()),
                    Some(_) => return Err(refuse(path)),
                }
            } else if let Some(there) = there {
                if there.is_dir() {
                    // Everything in it must be on its way out.
                    if let Some(stays) = self.first_staying(&self.root.join(path), &going)? {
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
            match fs::symlink_metadata(self.root.join(above)) {
                Ok(found) if !found.is_dir() && !going.has(above) => {
                    return Err(refuse(above));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The first file under a folder that is not on its way out.
    fn first_staying(&self, folder: &Path, going: &Going<'_>) -> Result<Option<String>> {
        for entry in fs::read_dir(folder).map_err(|error| Error::io(folder, &error))? {
            let path = entry.map_err(|error| Error::io(folder, &error))?.path();
            let inside = path
                .strip_prefix(&self.root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let is_dir = fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir());
            if is_dir {
                if let Some(stays) = self.first_staying(&path, going)? {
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
        let ready = self.write_out(to, &new)?;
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
        Ok(())
    }

    /// Writes files of a tree, as they would be checked out, into Ferry's
    /// own folder, and returns that.
    pub(crate) fn write_out(&self, tree: &Tree<'_>, paths: &[&str]) -> Result<PathBuf> {
        let into = self.own_folder()?.join(NEW);
        if into.exists() {
            fs::remove_dir_all(&into).map_err(|error| Error::io(&into, &error))?;
        }
        if paths.is_empty() {
            return Ok(into);
        }
        fs::create_dir_all(&into).map_err(|error| Error::io(&into, &error))?;
        self.check_out_into(&into, tree, paths)?;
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
        self.check_out_into(&into, tree, &left_out)?;
        for path in &left_out {
            // Never go on without one: it would look deleted.
            if !fs::symlink_metadata(into.join(path)).is_ok_and(|found| !found.is_dir()) {
                return Err(Error::internal("a file could not be prepared").at(*path));
            }
        }
        Ok(into)
    }

    fn check_out_into(&self, into: &Path, tree: &Tree<'_>, paths: &[&str]) -> Result<()> {
        let mut checkout = CheckoutBuilder::new();
        checkout
            .force()
            .update_index(false)
            .disable_pathspec_match(true)
            .target_dir(into);
        for path in paths {
            checkout.path(*path)?;
        }
        self.git
            .checkout_tree(tree.as_object(), Some(&mut checkout))?;
        Ok(())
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
        let new = self.own_folder()?.join(NEW);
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
                Here::Ours => self.has_room(path) && self.put(&new.join(path), path, &seen)?,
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

    /// Step 4, the rest: the index, the branch, HEAD.
    fn arrive(&self, steps: &Steps, note: &Move) -> Result<()> {
        self.record(steps)?;
        #[cfg(test)]
        testing::cut(testing::Cut::AfterIndex)?;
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
        self.end_move()
    }

    /// The index says what the new commit says, for the files that moved.
    fn record(&self, steps: &Steps) -> Result<()> {
        let mut index = self.git.index()?;
        index.read(false)?;
        for (path, step) in steps {
            if step.new.is_none() {
                let _ = index.remove(Path::new(path), 0);
            }
        }
        for (path, step) in steps {
            if let Some((id, mode)) = step.new {
                index.add(&entry(path, id, mode))?;
            }
        }
        index.write()?;
        Ok(())
    }

    /// Removes a file, and the folders that are empty without it. `seen` is
    /// what was found there. `false`: it is something else by now, and
    /// stays.
    pub(crate) fn remove(&self, path: &str, seen: &Stamp) -> Result<bool> {
        let file = self.root.join(path);
        match fs::symlink_metadata(&file) {
            Ok(found) if found.is_dir() => return Ok(true),
            Ok(_) => {
                // Moved out first and then looked at: between a look and a
                // removal another program could save the file.
                let out = self.own_folder()?.join("out");
                fs::rename(&file, &out).map_err(|error| Error::io(&file, &error))?;
                if stamp(&out) != *seen {
                    // Unless there is a newer one again.
                    rename_new(&out, &file).map_err(|error| Error::io(&file, &error))?;
                    return Ok(false);
                }
                fs::remove_file(&out).map_err(|error| Error::io(&out, &error))?;
            }
            Err(_) => {}
        }
        let mut above = file.parent();
        while let Some(folder) = above.filter(|folder| *folder != self.root) {
            // Fails when something is in it, which is the point.
            if fs::remove_dir(folder).is_err() {
                break;
            }
            above = folder.parent();
        }
        Ok(true)
    }

    /// Whether a file can go here: every folder above it is one or does
    /// not exist, and it would not replace a folder with files in it.
    fn has_room(&self, path: &str) -> bool {
        let mut above = path;
        while let Some((next, _)) = above.rsplit_once('/') {
            above = next;
            if fs::symlink_metadata(self.root.join(above)).is_ok_and(|found| !found.is_dir()) {
                return false;
            }
        }
        !holds_files(&self.root.join(path))
    }

    /// Renames a prepared file into place. `seen` is what was found there.
    /// `false`: something else is there by now, and stays.
    pub(crate) fn put(&self, ready: &Path, path: &str, seen: &Stamp) -> Result<bool> {
        let file = self.root.join(path);
        let failed = |error: &std::io::Error| Error::io(&file, error);
        let mut folder = self.root.clone();
        if let Some(above) = Path::new(path).parent() {
            for part in above.components() {
                folder.push(part);
                match fs::symlink_metadata(&folder) {
                    Ok(found) if found.is_dir() => {}
                    Ok(_) => return Ok(false),
                    Err(_) => {
                        fs::create_dir(&folder).map_err(|error| Error::io(&folder, &error))?;
                    }
                }
            }
        }
        if seen.is_some_and(|(_, _, is_dir, _)| is_dir) {
            remove_empty_folders(&file);
        }
        if seen.is_none_or(|(_, _, is_dir, _)| is_dir) {
            return rename_new(ready, &file).map_err(|error| failed(&error));
        }
        // The two change places in one step, and only then is what came out
        // looked at: between a look and a rename another program could save
        // the file.
        match rename_with(ready, &file, RenameFlags::EXCHANGE).map_err(|error| failed(&error))? {
            Renamed::Yes => {}
            // It was removed just now.
            Renamed::No => return Ok(false),
            Renamed::Unknown => {
                // Then the look comes first, at the last moment.
                if stamp(&file) != *seen {
                    return Ok(false);
                }
                return fs::rename(ready, &file)
                    .map(|()| true)
                    .map_err(|error| failed(&error));
            }
        }
        if stamp(ready) != *seen {
            rename_with(ready, &file, RenameFlags::EXCHANGE).map_err(|error| failed(&error))?;
            return Ok(false);
        }
        Ok(true)
    }
}

/// What came of a rename that a plain one cannot do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Renamed {
    Yes,
    /// Something is where nothing should be, or nothing where something
    /// should.
    No,
    /// The file system knows no such rename: exFAT, and perhaps Android's
    /// shared storage. Nothing was done.
    Unknown,
}

fn rename_with(from: &Path, to: &Path, how: RenameFlags) -> std::io::Result<Renamed> {
    #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
    {
        use rustix::fs::{CWD, renameat_with};
        use rustix::io::Errno;
        match renameat_with(CWD, from, CWD, to, how) {
            Ok(()) => return Ok(Renamed::Yes),
            Err(Errno::EXIST | Errno::NOENT) => return Ok(Renamed::No),
            // Compared, not matched: Linux has one number for the last two.
            Err(error)
                if [
                    Errno::INVAL,
                    Errno::NOSYS,
                    Errno::NOTSUP,
                    Errno::OPNOTSUPP,
                ]
                .contains(&error) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(Renamed::Unknown)
}

/// Renames to where nothing is. `false`: something is.
fn rename_new(from: &Path, to: &Path) -> std::io::Result<bool> {
    match rename_with(from, to, RenameFlags::NOREPLACE)? {
        Renamed::Yes => Ok(true),
        Renamed::No => Ok(false),
        Renamed::Unknown if fs::symlink_metadata(to).is_ok() => Ok(false),
        Renamed::Unknown => fs::rename(from, to).map(|()| true),
    }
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

/// Whether something other than folders is below a folder. One that cannot
/// be read is taken to hold something.
fn holds_files(folder: &Path) -> bool {
    if !fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir()) {
        return false;
    }
    fs::read_dir(folder).map_or(true, |entries| {
        entries.into_iter().any(|entry| {
            entry.is_ok_and(|entry| {
                !entry.file_type().is_ok_and(|kind| kind.is_dir()) || holds_files(&entry.path())
            })
        })
    })
}

/// Removes a folder that holds nothing but empty folders.
fn remove_empty_folders(folder: &Path) {
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                remove_empty_folders(&entry.path());
            }
        }
    }
    let _ = fs::remove_dir(folder);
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
        let known = |path: &str| {
            fs::symlink_metadata(self.root.join(path))
                .ok()
                .map(|found| number(&found))
        };
        self.names.get(&folded(path)).is_some_and(|names| {
            names
                .iter()
                .any(|name| *name == path || known(name).is_some_and(|it| known(path) == Some(it)))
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

    use std::cell::Cell;
    use std::path::Path;

    use crate::error::{Error, Result};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Cut {
        AfterNote,
        /// Between two files.
        Between,
        AfterIndex,
        AfterBranch,
    }

    thread_local! {
        /// Done once, after a look has asked what changed: somebody saves
        /// a file.
        pub(crate) static MEANWHILE: Cell<Option<fn(&Path)>> = const { Cell::new(None) };
        /// Where to stop, and how many times to pass it first.
        pub(crate) static CUT: Cell<Option<(Cut, u32)>> = const { Cell::new(None) };
    }

    pub(crate) fn meanwhile(root: &Path) {
        if let Some(act) = MEANWHILE.with(Cell::take) {
            act(root);
        }
    }

    pub(crate) fn cut(here: Cut) -> Result<()> {
        CUT.with(|cut| match cut.get() {
            Some((wanted, 0)) if wanted == here => {
                cut.set(None);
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
