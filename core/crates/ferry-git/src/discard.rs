//! Discarding changes, and getting them back (SPEC §7, P1).
//!
//! Git has no place for work that was never committed, so Ferry makes one:
//! before a file is put back, its present version goes into the
//! repository's own store, under a reference of Ferry's
//! (`refs/ferry/discarded/<time>`). Git keeps what a reference holds, and
//! no push sends it.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::PoisonError;

use ferry_store::remove::{remove_dir_all, remove_file};
use git2::{
    Commit, Index, ObjectType, Oid, Signature, Status as Bits, TreeWalkMode, TreeWalkResult,
};

use crate::error::{Error, Kind, Result};
use crate::place::entry;
use crate::repo::{Changing, Repo};
use crate::spot::{self, Content};
use crate::status::within;

pub(crate) const KEPT: &str = "refs/ferry/discarded/";

/// What discarding would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscardPreview {
    /// Go back to the last commit, losing edits.
    pub changed: Vec<String>,
    /// Are removed.
    pub new_files: Vec<String>,
    /// Come back.
    pub restored: Vec<String>,
}

/// Versions of files that were discarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discarded {
    /// Its name: the time, and a number when there were two at once.
    pub id: String,
    /// When, in Unix milliseconds.
    pub at_ms: i64,
    /// The files.
    pub files: Vec<String>,
}

fn time_of(id: &str) -> Option<i64> {
    id.split('-').next()?.parse().ok()
}

impl Repo {
    /// What discarding these files, or what is below these folders, would
    /// do.
    ///
    /// # Errors
    ///
    /// `Unsupported`, `git.discard.nothing`, for an empty list.
    pub fn discard_preview(&self, paths: &[String]) -> Result<DiscardPreview> {
        if paths.is_empty() {
            return Err(Error::new(Kind::Unsupported, "git.discard.nothing"));
        }
        let tree = self.head_commit()?.map(|head| head.tree()).transpose()?;
        let mut preview = DiscardPreview::default();
        for (path, bits) in self.raw_status()? {
            if !paths.iter().any(|folder| within(&path, folder)) || bits.is_conflicted() {
                continue;
            }
            let committed = tree
                .as_ref()
                .is_some_and(|tree| tree.get_path(Path::new(&path)).is_ok());
            let there = self.stamp_at(&path)?.is_some();
            match (committed, there) {
                (true, true) => preview.changed.push(path),
                (true, false) => preview.restored.push(path),
                (false, true) => preview.new_files.push(path),
                // Staged, and gone from the folder: only the index has it.
                (false, false) if bits.contains(Bits::INDEX_NEW) => preview.changed.push(path),
                (false, false) => {}
            }
        }
        Ok(preview)
    }

    /// What was discarded and is still kept, newest first.
    ///
    /// # Errors
    ///
    /// When the repository cannot be read.
    pub fn discarded(&self) -> Result<Vec<Discarded>> {
        let mut kept = Vec::new();
        for found in self.git.references_glob(&format!("{KEPT}*"))? {
            let found = found?;
            let Some(id) = found
                .name()
                .ok()
                .and_then(|name| name.strip_prefix(KEPT))
                .map(str::to_owned)
            else {
                continue;
            };
            let (Some(at_ms), Ok(commit)) = (time_of(&id), found.peel_to_commit()) else {
                continue;
            };
            kept.push(Discarded {
                files: files_of(&commit)?
                    .into_iter()
                    .map(|(path, _, _)| path)
                    .collect(),
                id,
                at_ms,
            });
        }
        kept.sort_by(|a, b| (b.at_ms, &b.id).cmp(&(a.at_ms, &a.id)));
        Ok(kept)
    }
}

fn files_of(commit: &Commit<'_>) -> Result<Vec<(String, Oid, u32)>> {
    let mut files = Vec::new();
    commit
        .tree()?
        .walk(TreeWalkMode::PreOrder, |folder, item| {
            if item.kind() == Some(ObjectType::Blob)
                && let Ok(name) = item.name()
            {
                let mode = u32::try_from(item.filemode()).unwrap_or(0o100_644);
                files.push((format!("{folder}{name}"), item.id(), mode));
            }
            TreeWalkResult::Ok
        })?;
    Ok(files)
}

impl Changing {
    /// What is at a path now, to the byte. `None`: no file and no link.
    fn present(&self, path: &str) -> Result<Option<(Oid, u32)>> {
        let failed = |error: std::io::Error| self.failed(path, &error);
        let Some(spot) = self.spot(path)? else {
            return Ok(None);
        };
        Ok(match spot::content(spot.at()).map_err(failed)? {
            Some(Content::Link(to)) => Some((self.git.blob(&to)?, 0o120_000)),
            Some(Content::File(mut file, _)) => {
                let mode = mode_of(&file.metadata().map_err(failed)?);
                // Its own bytes, whatever git would make of its line
                // endings: what comes back is what went.
                Some((self.blob_of(&mut file, None).map_err(failed)?, mode))
            }
            None => None,
        })
    }

    /// Keeps versions of files. `None`: there are none.
    fn keep(&self, versions: &[(&str, Oid, u32)], now_ms: i64) -> Result<Option<Discarded>> {
        if versions.is_empty() {
            return Ok(None);
        }
        let mut index = Index::new()?;
        for (path, id, mode) in versions {
            index.add(&entry(path, *id, *mode))?;
        }
        let files = versions
            .iter()
            .map(|(path, _, _)| (*path).to_owned())
            .collect();
        let tree = index.write_tree_to(&self.git)?;
        let tree = self.git.find_tree(tree)?;
        let who = Signature::now("Ferry", "ferry@localhost")?;
        let commit = self
            .git
            .commit(None, &who, &who, "Discarded in Ferry\n", &tree, &[])?;
        let mut id = now_ms.to_string();
        let mut n = 1;
        while self.git.find_reference(&format!("{KEPT}{id}")).is_ok() {
            n += 1;
            id = format!("{now_ms}-{n}");
        }
        self.git
            .reference(&format!("{KEPT}{id}"), commit, false, "ferry: discarded")?;
        Ok(Some(Discarded {
            id,
            at_ms: now_ms,
            files,
        }))
    }

    /// Puts files back as the last commit has them and removes new ones.
    /// Their present versions are kept first.
    ///
    /// # Errors
    ///
    /// `Unsupported`, `git.discard.nothing`, for an empty list. When
    /// something cannot be kept, nothing is discarded.
    pub fn discard(&self, paths: &[String], now_ms: i64) -> Result<Option<Discarded>> {
        self.knowing_the_files(|| self.discard_all(paths, now_ms))
    }

    fn discard_all(&self, paths: &[String], now_ms: i64) -> Result<Option<Discarded>> {
        // What is staged after this is not kept below, and so stays staged.
        let at_first = Index::open(&self.git.path().join("index"))?;
        let preview = self.discard_preview(paths)?;
        let head = self.head_commit()?.map(|head| head.tree()).transpose()?;
        let index = self.git.index()?;
        // The version staged is lost too, and may be neither the one in
        // the folder nor the last commit's. A second list, for both are
        // versions of one path.
        let (mut present, mut staged) = (Vec::new(), Vec::new());
        let mut seen = HashMap::new();
        for path in preview
            .changed
            .iter()
            .chain(&preview.new_files)
            .chain(&preview.restored)
        {
            seen.insert(path.as_str(), self.stamp_at(path)?);
            let here = self.present(path)?;
            let only_there = index.get_path(Path::new(path), 0).filter(|entry| {
                let committed = head
                    .as_ref()
                    .and_then(|tree| tree.get_path(Path::new(path)).ok())
                    .is_some_and(|was| was.id() == entry.id);
                !committed && (here.is_none() || !self.holds(path, entry.id))
            });
            match (here, only_there) {
                (Some((id, mode)), other) => {
                    present.push((path.as_str(), id, mode));
                    staged.extend(other.map(|entry| (path.as_str(), entry.id, entry.mode)));
                }
                (None, Some(entry)) => present.push((path.as_str(), entry.id, entry.mode)),
                (None, None) => {}
            }
        }
        let kept = self.keep(&present, now_ms)?;
        self.keep(&staged, now_ms)?;
        #[cfg(test)]
        crate::place::testing::meanwhile(&self.root);
        // New files first: one may be in a folder where a file was.
        // A file that was saved again since it was kept stays as it is, and
        // shows as changed.
        for path in &preview.new_files {
            self.remove(path, seen.get(path.as_str()).unwrap_or(&None))?;
        }
        if let Some(tree) = &head {
            let back: Vec<&str> = preview
                .changed
                .iter()
                .chain(&preview.restored)
                .map(String::as_str)
                .filter(|path| tree.get_path(Path::new(path)).is_ok())
                .collect();
            let then = self.with_attributes_after(tree, &back, &preview.new_files)?;
            self.write_out(tree, &back, &then)?;
            let ready = self.is_whole()?;
            for path in &back {
                let now = self.stamp_at(path)?;
                // Where nothing is, or a folder, nothing can be lost.
                let loose = now.is_none_or(|(_, _, is_dir, _)| is_dir);
                let seen = if loose {
                    &now
                } else {
                    seen.get(*path).unwrap_or(&None)
                };
                self.put(&ready.join(path), path, seen)?;
            }
            let _ = remove_dir_all(&ready);
        }
        self.last_look()?;
        // The files are done, and what was in them is kept: that is what the
        // person is told, whatever becomes of the index.
        let left = self.unstage_what_was(paths, &at_first).err();
        *self
            .index_left
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = left;
        Ok(kept)
    }

    /// Why something that [`discard`](Self::discard) discarded is still
    /// staged: another git kept the index busy, say. Discarding it again
    /// unstages it. `None`: nothing is.
    #[must_use]
    pub fn still_staged(&self) -> Option<Error> {
        self.index_left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Puts discarded versions back, keeping what is there now first.
    /// Returns the files written.
    ///
    /// # Errors
    ///
    /// `NotFound`, `git.discard.missing`, when it is no longer kept.
    pub fn restore_discarded(&self, id: &str, now_ms: i64) -> Result<Vec<String>> {
        let missing = || Error::new(Kind::NotFound, "git.discard.missing");
        if time_of(id).is_none() {
            return Err(missing());
        }
        let commit = self
            .git
            .find_reference(&format!("{KEPT}{id}"))
            .and_then(|found| found.peel_to_commit())
            .map_err(|_| missing())?;
        let files = files_of(&commit)?;
        let head = self.head_commit()?.map(|head| head.tree()).transpose()?;
        let mut losing = Vec::new();
        let mut seen = HashMap::new();
        for (path, id, _) in &files {
            seen.insert(path.clone(), self.stamp_at(path)?);
            // What is committed is kept already.
            let committed = head
                .as_ref()
                .and_then(|tree| tree.get_path(Path::new(path)).ok())
                .map(|entry| entry.id());
            if committed.is_some() && self.version_of(path) == committed {
                continue;
            }
            if let Some((now, mode)) = self.present(path)?.filter(|(now, _)| now != id) {
                losing.push((path.as_str(), now, mode));
            }
        }
        self.keep(&losing, now_ms)?;
        #[cfg(test)]
        crate::place::testing::meanwhile(&self.root);
        let own = self.own_folder()?;
        let mut written = Vec::new();
        for (n, (path, id, mode)) in files.iter().enumerate() {
            let ready = own.join(format!("{}{n}", crate::place::AGAIN));
            let _ = remove_file(&ready);
            let blob = self.git.find_blob(*id)?;
            write_version(&ready, blob.content(), *mode)
                .map_err(|error| Error::io(&ready, &error))?;
            // One that was saved again since it was kept stays.
            if self.put(&ready, path, seen.get(path).unwrap_or(&None))? {
                written.push(path.clone());
            }
            let _ = remove_file(&ready);
        }
        self.last_look()?;
        Ok(written)
    }

    /// Forgets what was discarded before a time. The space comes back when
    /// git next tidies the repository.
    ///
    /// # Errors
    ///
    /// When a reference cannot be removed.
    pub fn forget_discarded(&self, before_ms: i64) -> Result<()> {
        for old in self.discarded()? {
            if old.at_ms < before_ms {
                self.git
                    .find_reference(&format!("{KEPT}{}", old.id))?
                    .delete()?;
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
fn mode_of(found: &fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    if found.permissions().mode() & 0o100 == 0 {
        0o100_644
    } else {
        0o100_755
    }
}

#[cfg(not(unix))]
fn mode_of(_: &fs::Metadata) -> u32 {
    0o100_644
}

fn write_version(to: &Path, content: &[u8], mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;
        if mode == 0o120_000 {
            return std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(content), to);
        }
        fs::write(to, content)?;
        if mode == 0o100_755 {
            // Not every device can; the file is what matters.
            let _ = fs::set_permissions(to, fs::Permissions::from_mode(0o755));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        fs::write(to, content)
    }
}
