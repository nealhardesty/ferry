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
//! holder of the repository does step 4 again ([`Repo::finish_move`]),
//! leaving alone any file that by then holds neither version: somebody has
//! edited it, and it shows as changed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use git2::build::CheckoutBuilder;
use git2::{Commit, Delta, Diff, IndexEntry, IndexTime, Oid, Status, Tree};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::error::{Error, Kind, Result};
use crate::repo::Repo;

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
type Stamp = Option<(u64, Option<SystemTime>, bool)>;

fn stamp(path: &Path) -> Stamp {
    let found = fs::symlink_metadata(path).ok()?;
    Some((found.len(), found.modified().ok(), found.is_dir()))
}

/// Two names a file system may take for one.
fn folded(path: &str) -> String {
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
        let note = Move {
            from: from
                .as_ref()
                .map(|from| from.id().to_string())
                .unwrap_or_default(),
            to: to.id().to_string(),
            branch: reference,
            at: at.map(|at| at.to_string()).unwrap_or_default(),
        };
        let steps = self.differences(from_tree.as_ref(), &to_tree)?;
        let stamps = self.look(&steps, in_the_way)?;
        self.prepare(&to_tree, &steps)?;
        self.write_note(&note)?;
        #[cfg(test)]
        testing::cut(testing::Cut::AfterNote)?;
        self.apply(
            &steps,
            &note,
            &|path| {
                let now = stamp(&self.root.join(path));
                stamps.get(path).is_none_or(|seen| {
                    // A folder whose files have all just been taken out is
                    // gone, or holds nothing but folders.
                    let folder = |at: &Stamp| at.is_none_or(|(_, _, is_dir)| is_dir);
                    *seen == now || (seen.is_some() && folder(seen) && folder(&now))
                })
            },
            files,
        )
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
        // Another tool has moved the branch since: where this one was
        // going is no longer where it should be.
        let now = self
            .git
            .find_reference(&note.branch)
            .ok()
            .and_then(|found| found.target())
            .map(|at| at.to_string())
            .unwrap_or_default();
        if now != note.at && now != note.to {
            let _ = fs::remove_dir_all(own.join(NEW));
            return fs::remove_file(&path).map_err(|error| Error::io(&path, &error));
        }
        let to = tree(&note.to)?.ok_or_else(|| Error::new(Kind::Corrupt, "git.corrupt"))?;
        let steps = self.differences(tree(&note.from)?.as_ref(), &to)?;
        self.prepare(&to, &steps)?;
        self.apply(
            &steps,
            &note,
            &|path| {
                let step = steps.get(path).copied().unwrap_or_default();
                let there = self.version_of(path);
                there.is_none()
                    || [step.old, step.new]
                        .iter()
                        .flatten()
                        .any(|(id, _)| there == Some(*id))
            },
            &|_, _| {},
        )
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
    /// each looked like then.
    fn look(&self, steps: &Steps, in_the_way: &'static str) -> Result<HashMap<String, Stamp>> {
        let refuse = |path: &str| Error::new(Kind::Conflict, in_the_way).at(path);
        let changed: HashMap<String, Status> = self.raw_status()?.into_iter().collect();
        let going: HashSet<String> = steps
            .iter()
            .filter(|(_, step)| step.old.is_some() && step.new.is_none())
            .map(|(path, _)| folded(path))
            .collect();
        let mut stamps = HashMap::new();
        for (path, step) in steps {
            let file = self.root.join(path);
            if is_link(step.old) || is_link(step.new) {
                // Another repository's folder: only the index has it.
                continue;
            }
            stamps.insert(path.clone(), stamp(&file));
            let there = fs::symlink_metadata(&file).ok();
            let is_new = || {
                step.new
                    .is_some_and(|(id, _)| self.version_of(path) == Some(id))
            };
            if step.old.is_some() {
                match changed.get(path) {
                    None => {}
                    // Deleted by hand, and to be deleted: fine.
                    Some(_) if there.is_none() && step.new.is_none() => {}
                    Some(_) if is_new() => {}
                    Some(_) => return Err(refuse(path)),
                }
            } else if let Some(there) = there {
                if there.is_dir() {
                    // Everything in it must be on its way out.
                    if let Some(stays) = self.first_staying(&file, &going)? {
                        return Err(refuse(&stays));
                    }
                } else if !going.contains(&folded(path)) && !is_new() {
                    return Err(refuse(path));
                }
            } else if changed.contains_key(path) {
                // Staged, and then deleted from the folder.
                return Err(refuse(path));
            }
            if step.new.is_some() {
                self.look_above(path, &going, &refuse)?;
            }
        }
        Ok(stamps)
    }

    /// Whether the folders a new file goes into are folders, or are files
    /// that are on their way out. A link is not a folder: what it points
    /// at is not this repository's.
    fn look_above(
        &self,
        path: &str,
        going: &HashSet<String>,
        refuse: &impl Fn(&str) -> Error,
    ) -> Result<()> {
        let mut above = path;
        while let Some((next, _)) = above.rsplit_once('/') {
            above = next;
            match fs::symlink_metadata(self.root.join(above)) {
                Ok(found) if !found.is_dir() && !going.contains(&folded(above)) => {
                    return Err(refuse(above));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The first file under a folder that is not on its way out.
    fn first_staying(&self, folder: &Path, going: &HashSet<String>) -> Result<Option<String>> {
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
            } else if !going.contains(&folded(&inside)) {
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
        self.write_out(to, &new).map(drop)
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

    /// Step 4. `ours` says whether a file still holds what it did, so that
    /// it may be replaced.
    fn apply(
        &self,
        steps: &Steps,
        note: &Move,
        ours: &dyn Fn(&str) -> bool,
        files: Files<'_>,
    ) -> Result<()> {
        let own = self.own_folder()?;
        let new = own.join(NEW);
        let total = u64::try_from(steps.len()).unwrap_or(u64::MAX);
        let mut done = 0;
        // What goes, first: a new file may need its name or its folder.
        for (path, step) in steps {
            if step.new.is_some() || is_link(step.old) {
                continue;
            }
            if ours(path) {
                self.remove(path)?;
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
            let ready = new.join(path);
            // Anything that has come to be in the way since is somebody's:
            // it stays, and what git has there shows as changed.
            if fs::symlink_metadata(&ready).is_ok() && ours(path) && self.has_room(path) {
                self.put(&ready, path)?;
            }
            done += 1;
            files(done, total);
            #[cfg(test)]
            testing::cut(testing::Cut::Between)?;
        }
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
        let path = own.join(NOTE);
        fs::remove_file(&path).map_err(|error| Error::io(&path, &error))?;
        let _ = fs::remove_dir_all(&new);
        Ok(())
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

    /// Removes a file, and the folders that are empty without it.
    pub(crate) fn remove(&self, path: &str) -> Result<()> {
        let file = self.root.join(path);
        match fs::symlink_metadata(&file) {
            Ok(found) if found.is_dir() => return Ok(()),
            Ok(_) => fs::remove_file(&file).map_err(|error| Error::io(&file, &error))?,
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
        Ok(())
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

    /// Renames a prepared file into place.
    pub(crate) fn put(&self, ready: &Path, path: &str) -> Result<()> {
        let file = self.root.join(path);
        let mut folder = self.root.clone();
        if let Some(above) = Path::new(path).parent() {
            for part in above.components() {
                folder.push(part);
                match fs::symlink_metadata(&folder) {
                    Ok(found) if found.is_dir() => {}
                    Ok(_) => {
                        return Err(Error::new(Kind::Conflict, "git.switch.changes")
                            .at(folder.to_string_lossy()));
                    }
                    Err(_) => {
                        fs::create_dir(&folder).map_err(|error| Error::io(&folder, &error))?;
                    }
                }
            }
        }
        if fs::symlink_metadata(&file).is_ok_and(|found| found.is_dir()) {
            remove_empty_folders(&file);
        }
        fs::rename(ready, &file).map_err(|error| Error::io(&file, &error))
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
        /// Where to stop, and how many times to pass it first.
        pub(crate) static CUT: Cell<Option<(Cut, u32)>> = const { Cell::new(None) };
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
