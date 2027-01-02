//! Copy and move (SPEC §9.1, §9.2).
//!
//! The order of steps for one file is the whole design:
//!
//! 1. look at the destination; settle a name clash by the job's rule;
//! 2. write the file so that it appears only when complete
//!    ([`write_safely`]);
//! 3. check what arrived: size, and hash where the destination has one;
//! 4. look at the source again: if it changed while it was read, do it
//!    once more;
//! 5. for a move, and only now, look at the destination once more and
//!    delete the source.
//!
//! A move interrupted after any step leaves the file in at least one
//! place, whole.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferry_db::{LocationId, Transfer};
use ferry_store::{
    Ability, Entry, Error, Reason, RelPath, Result, Store, StoreExt, Timestamp, WriteOptions,
};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;

use super::{ClashChoice, JobControl, JobSink, Settled, Tree, next_done, uncarriable};
use crate::error::{rel, stops_the_job};
use crate::names::is_temporary;
use crate::ops::Ops;
use crate::transfer::{
    Litter, Meter, check_written, delete_quietly, hashes_agree, is_late_clash, move_into_place,
    rename_to_free, restore_backup, same_bytes, sha256_of, sibling, source_body, sweep_folder,
    write_safely_noting,
};
use crate::types::FileStamp;

/// What became of one file.
enum Outcome {
    Carried,
    Skipped,
    AlreadyThere,
}

pub(super) struct Carrier<'a> {
    pub(super) ops: &'a Ops,
    pub(super) control: &'a Arc<JobControl>,
    pub(super) src: Arc<dyn Store>,
    pub(super) dst: Arc<dyn Store>,
    /// [`super::DEVICE_FILES`] for an import: the source is files on the
    /// device that belong to no location.
    pub(super) src_location: LocationId,
    pub(super) dst_location: LocationId,
    pub(super) moving: bool,
    pub(super) resumed: bool,
    pub(super) started_at: i64,
    /// Hidden files this run could not clear away as it went.
    pub(super) litter: Litter,
    /// Set once the store has said that the way leads to another disk: what
    /// is moved from then on is copied and then deleted, as between two
    /// locations.
    pub(super) other_disk: AtomicBool,
}

impl Ops {
    pub(crate) async fn run_copy(
        &self,
        row: &Transfer,
        control: &Arc<JobControl>,
        moving: bool,
        resumed: bool,
    ) -> Result<()> {
        let token = &control.token;
        let (Some(src_location), Some(dst_location), Some(dest_path)) = (
            row.source_location,
            row.dest_location,
            row.dest_path.as_deref(),
        ) else {
            return Err(Error::internal("a copy needs a source and a destination"));
        };
        let dest_dir = rel(dest_path)?;
        let src = token.run(self.store(src_location)).await?;
        let dst = token.run(self.store(dst_location)).await?;
        if !dst.abilities().has(Ability::Write) {
            return Err(Error::missing_ability("be written to").with_path(&dest_dir));
        }
        let carrier = Carrier {
            ops: self,
            control,
            src,
            dst,
            src_location,
            dst_location,
            moving,
            resumed,
            started_at: row.started_at.unwrap_or_else(|| self.now()),
            litter: Litter::default(),
            other_disk: AtomicBool::new(false),
        };
        // What an earlier run of this job left at the top of the
        // destination, when it was cut off and could not clear away.
        carrier.sweep(&dest_dir).await;

        // Look at what there is to do, and count it.
        let mut trees = Vec::new();
        let mut quick = 0u64;
        for path in &row.source_paths {
            let path = rel(path)?;
            control.set_current(&path);
            let root = match token.run(carrier.src.stat(&path)).await {
                Ok(root) => root,
                // A resumed move already took this one.
                Err(error) if error.is_not_found() && moving && resumed => continue,
                Err(error) => {
                    self.item_failed(control, &path, error)?;
                    continue;
                }
            };
            if carrier.same_store()
                && root.is_folder()
                && (dest_dir == root.path || dest_dir.starts_with(&root.path))
            {
                let error = Error::unsupported("a folder cannot be put inside itself");
                self.item_failed(control, &root.path, error)?;
                continue;
            }
            if let Some(error) = uncarriable(&root) {
                self.item_failed(control, &root.path, error)?;
                continue;
            }
            match carrier.rename_whole(&root, &dest_dir).await {
                Ok(true) => {
                    quick += 1;
                    control.handled();
                    continue;
                }
                Ok(false) => {}
                Err(error) => {
                    self.item_failed(control, &root.path, error)?;
                    continue;
                }
            }
            let below = if root.is_folder() {
                let mut walk = token.guard_entries(token.run(carrier.src.walk(&root.path)).await?);
                let mut below = Vec::new();
                while let Some(entry) = walk.next().await {
                    let entry = entry?;
                    if !is_temporary(entry.name()) {
                        below.push(entry);
                    }
                }
                below
            } else {
                Vec::new()
            };
            trees.push(Tree { root, below });
        }
        let files: u64 = trees.iter().map(|tree| tree.files().count() as u64).sum();
        let bytes: u64 = trees
            .iter()
            .flat_map(Tree::files)
            .map(|entry| entry.size.unwrap_or(0))
            .sum();
        control.set_totals(files + quick, bytes);
        for _ in 0..quick {
            control.file_finished(0);
        }
        // Inside one location a store that can, moves or copies the bytes
        // itself. (Without a rename to swap with it streams a file it
        // replaces; that is not known before the clash is.)
        let abilities = carrier.dst.abilities();
        let within =
            carrier.same_store() && (abilities.has(Ability::Copy) || (moving && carrier.renames()));
        let crossings = self.crossings(src_location, dst_location, within);
        self.begin_carrying(
            control,
            trees.iter().flat_map(Tree::files),
            crossings,
            resumed,
        )
        .await?;

        let mut outcome = Ok(());
        for tree in &trees {
            outcome = carrier.carry_tree(tree, &dest_dir).await;
            if outcome.is_err() {
                break;
            }
        }

        // Nothing of the job's own stays under a hidden name once it has
        // ended, however it ended, if the store will still answer
        // (SPEC §9.7). This is not stopped by a pause or a cancel.
        carrier.litter.clear(&*carrier.dst).await;

        // Whatever happened, lists showing these folders are out of date.
        self.folder_changed(dst_location, dest_dir.as_str());
        if moving {
            for path in &row.source_paths {
                if let Ok(path) = rel(path) {
                    let parent = path.parent().unwrap_or_default();
                    self.folder_changed(src_location, parent.as_str());
                    self.forget_listing(src_location, path.as_str());
                    self.forget_thumbnails(src_location, path.as_str());
                }
            }
        }
        outcome
    }
}

impl Carrier<'_> {
    fn same_store(&self) -> bool {
        self.src_location == self.dst_location
    }

    /// Whether a move inside this location is a rename.
    fn renames(&self) -> bool {
        self.dst.abilities().has(Ability::Rename) && !self.other_disk.load(Ordering::Relaxed)
    }

    /// A resumed job looks once into each folder it is about to write
    /// into for what its earlier run left there under a hidden name: a
    /// backup gets its name back or is removed, a temporary file is
    /// removed (SPEC §9.7). One listing a folder, and only when resumed.
    /// A store that will not answer says so at the job's next step.
    pub(super) async fn sweep(&self, folder: &RelPath) {
        if !self.resumed {
            return;
        }
        let token = &self.control.token;
        let _ = token
            .run(sweep_folder(&*self.dst, folder, &self.scratch()))
            .await;
    }

    /// A move inside one location to a free name is one rename, however
    /// much is below it (SPEC §9.1). Returns whether that settled it.
    async fn rename_whole(&self, root: &Entry, dest_dir: &RelPath) -> Result<bool> {
        if !(self.moving && self.same_store() && self.dst.abilities().has(Ability::Rename)) {
            return Ok(false);
        }
        let token = &self.control.token;
        let target = dest_dir.join(root.name())?;
        if target == root.path {
            // Moved to where it is.
            return Ok(true);
        }
        if token.run(self.dst.try_stat(&target)).await?.is_some() {
            return Ok(false);
        }
        match token
            .run(rename_to_free(&*self.dst, &root.path, &target))
            .await
        {
            Ok(_) => {
                self.settled(&root.path, &target);
                Ok(true)
            }
            // Someone took the name in between: settle it the long way.
            Err(error) if is_late_clash(&error) => Ok(false),
            Err(error) if error.is_another_disk() => {
                self.other_disk.store(true, Ordering::Relaxed);
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) async fn carry_tree(&self, tree: &Tree, dest_dir: &RelPath) -> Result<()> {
        let ops = self.ops;
        let control = self.control;
        let token = &control.token;
        let root = &tree.root;
        let wanted = dest_dir.join(root.name())?;
        if !root.is_folder() {
            return self.carry_and_count(root, &wanted).await;
        }

        // The folder itself. Meeting a folder of the same name is not a
        // clash: the two merge, and clashes are settled file by file.
        let skip_all = |why: Option<Error>| -> Result<()> {
            for entry in tree.files() {
                control.file_finished(entry.size.unwrap_or(0));
                if why.is_none() {
                    control.skipped();
                }
            }
            match why {
                Some(error) => ops.item_failed(control, &root.path, error),
                None => Ok(()),
            }
        };
        let mut target_root = wanted.clone();
        if let Some(existing) = token.run(self.dst.try_stat(&wanted)).await? {
            if existing.is_folder() && self.same_store() && existing.path == root.path {
                if self.moving {
                    return skip_all(None);
                }
                // Copied beside itself: a duplicate.
                match ops
                    .free_name(&*self.dst, &wanted, true, token, |_| false)
                    .await?
                {
                    Settled::Renamed(path) => target_root = path,
                    Settled::AlreadyThere(_) => return skip_all(None),
                }
            } else if !existing.is_folder() {
                let choice = ops
                    .settle_clash(
                        control,
                        root,
                        self.src_location,
                        &existing,
                        self.dst_location,
                    )
                    .await?;
                match choice {
                    ClashChoice::Skip => return skip_all(None),
                    ClashChoice::Replace => {
                        return skip_all(Some(
                            Error::conflict("a file is not replaced by a folder")
                                .with_reason(Reason::NotAFolder)
                                .with_path(&wanted),
                        ));
                    }
                    ClashChoice::KeepBoth => {
                        match ops
                            .free_name(&*self.dst, &wanted, true, token, |_| false)
                            .await?
                        {
                            Settled::Renamed(path) => target_root = path,
                            Settled::AlreadyThere(_) => return skip_all(None),
                        }
                    }
                }
            }
        }
        if let Err(error) = token.run(self.dst.create_dir(&target_root)).await {
            return skip_all(Some(error));
        }
        self.sweep(&target_root).await;

        // Folders first, in the order the walk gave them: parents before
        // children. A folder that cannot be made takes what is below it
        // out of the job, and says so once.
        //
        // `moved` says where each source folder lands. It starts with the
        // root and gains a line whenever "keep both" gives a folder a
        // numbered name because a file had its own.
        let mut moved: Vec<(RelPath, RelPath)> = vec![(root.path.clone(), target_root.clone())];
        let place = |moved: &[(RelPath, RelPath)], entry: &Entry| -> Result<RelPath> {
            let outside = || {
                Error::internal("a walk returned a path outside its folder").with_path(&entry.path)
            };
            let (from, to) = moved
                .iter()
                .filter(|(from, _)| entry.path.starts_with(from))
                .max_by_key(|(from, _)| from.depth())
                .ok_or_else(outside)?;
            let tail = entry.path.strip_prefix(from).ok_or_else(outside)?;
            Ok(to.join_path(&tail))
        };
        // Folders left out, and whether that was the user's rule (skip)
        // and so nothing to report.
        let mut blocked: Vec<(RelPath, bool)> = Vec::new();
        for folder in tree.below.iter().filter(|entry| entry.is_folder()) {
            if blocked.iter().any(|(b, _)| folder.path.starts_with(b)) {
                continue;
            }
            let target = place(&moved, folder)?;
            let Err(error) = token.run(self.dst.create_dir(&target)).await else {
                self.sweep(&target).await;
                continue;
            };
            // A file with the folder's name is a clash like any other, and
            // is settled by the same rule as at the top of the tree.
            let in_the_way = match token.run(self.dst.try_stat(&target)).await {
                Ok(Some(existing)) if !existing.is_folder() => Some(existing),
                _ => None,
            };
            let Some(existing) = in_the_way else {
                ops.item_failed(control, &folder.path, error)?;
                blocked.push((folder.path.clone(), false));
                continue;
            };
            let choice = ops
                .settle_clash(
                    control,
                    folder,
                    self.src_location,
                    &existing,
                    self.dst_location,
                )
                .await?;
            let numbered = match choice {
                ClashChoice::Skip => None,
                ClashChoice::Replace => {
                    let refused = Error::conflict("a file is not replaced by a folder")
                        .with_reason(Reason::NotAFolder)
                        .with_path(&target);
                    ops.item_failed(control, &folder.path, refused)?;
                    blocked.push((folder.path.clone(), false));
                    continue;
                }
                ClashChoice::KeepBoth => {
                    match ops
                        .free_name(&*self.dst, &target, true, token, |_| false)
                        .await?
                    {
                        Settled::Renamed(path) => Some(path),
                        Settled::AlreadyThere(_) => None,
                    }
                }
            };
            let Some(numbered) = numbered else {
                blocked.push((folder.path.clone(), true));
                continue;
            };
            match token.run(self.dst.create_dir(&numbered)).await {
                Ok(()) => moved.push((folder.path.clone(), numbered)),
                Err(error) => {
                    ops.item_failed(control, &folder.path, error)?;
                    blocked.push((folder.path.clone(), false));
                }
            }
        }

        // Then the files, several at once.
        let mut work = Vec::new();
        for entry in tree.below.iter().filter(|entry| !entry.is_folder()) {
            if let Some((_, quietly)) = blocked.iter().find(|(b, _)| entry.path.starts_with(b)) {
                control.file_finished(entry.size.unwrap_or(0));
                if *quietly {
                    control.skipped();
                }
                continue;
            }
            work.push((entry.clone(), place(&moved, entry)?));
        }
        let mut waiting = work
            .into_iter()
            .map(|(entry, target)| async move { self.carry_and_count(&entry, &target).await });
        let mut running = FuturesUnordered::new();
        let mut stopped: Option<Error> = None;
        while let Some(result) = next_done(&mut running, &mut waiting, ops.files_at_once()).await {
            if let Err(error) = result
                && stopped.is_none()
            {
                // Stop the files in flight too; each cleans up after itself.
                stopped = Some(error);
                token.cancel();
            }
        }
        drop(running);
        if let Some(error) = stopped {
            return Err(error);
        }

        // A move takes the emptied folders with it, deepest first. One
        // that still holds something (a skipped file, a failed one) stays.
        if self.moving {
            let folders = tree.below.iter().filter(|entry| entry.is_folder()).rev();
            for folder in folders.chain(std::iter::once(root)) {
                match token.run(self.src.delete(&folder.path)).await {
                    Ok(()) => self.settled(&folder.path, &place(&moved, folder)?),
                    Err(error) if error.is_not_found() => {
                        self.settled(&folder.path, &place(&moved, folder)?);
                    }
                    Err(error) if error.reason() == Some(Reason::FolderNotEmpty) => {}
                    Err(error) if stops_the_job(&error) => return Err(error),
                    Err(error) => ops.item_failed(control, &folder.path, error)?,
                }
            }
        }
        Ok(())
    }

    /// Carries one file and accounts for it, whatever became of it.
    async fn carry_and_count(&self, entry: &Entry, target: &RelPath) -> Result<()> {
        let control = self.control;
        let size = entry.size.unwrap_or(0);
        if let Some(error) = uncarriable(entry) {
            control.file_finished(size);
            return self.ops.item_failed(control, &entry.path, error);
        }
        control.set_current(&entry.path);
        let outcome = self.carry_file(entry, target).await;
        match outcome {
            Ok(Outcome::Carried) => control.handled(),
            Ok(Outcome::Skipped | Outcome::AlreadyThere) => control.skipped(),
            Err(error) => {
                if stops_the_job(&error) {
                    return Err(error.or_path(&entry.path));
                }
                control.file_finished(size);
                self.ops.progress(control, false);
                return self.ops.item_failed(control, &entry.path, error);
            }
        }
        control.file_finished(size);
        self.ops.progress(control, false);
        Ok(())
    }

    async fn carry_file(&self, entry: &Entry, wanted: &RelPath) -> Result<Outcome> {
        let ops = self.ops;
        let control = self.control;
        let token = &control.token;
        let mut source = entry.clone();
        let mut target = wanted.clone();
        // Set once this call has written the target itself: writing it
        // again is then no clash.
        let mut ours = false;
        let mut late_clashes = 0;
        let mut rereads = 0;
        let mut mended = !self.resumed;
        loop {
            token.check()?;
            let mut replacing = None;
            let mut found = token.run(self.dst.try_stat(&target)).await?;
            if found.is_none() && !mended {
                // The run before this one may have been cut off half-way
                // through replacing this very file.
                mended = true;
                if token
                    .run(restore_backup(&*self.dst, &target, &self.scratch()))
                    .await?
                {
                    found = token.run(self.dst.try_stat(&target)).await?;
                }
            }
            if let Some(existing) = found {
                if ours {
                    replacing = Some(existing);
                } else if self.same_store() && existing.path == source.path {
                    if self.moving {
                        return Ok(Outcome::Skipped);
                    }
                    // Copied beside itself: a duplicate.
                    match self.numbered(&target, &source).await? {
                        Settled::Renamed(path) => target = path,
                        Settled::AlreadyThere(_) => return Ok(Outcome::AlreadyThere),
                    }
                } else if (self.resumed || late_clashes > 0)
                    // What came between may be this very copy: the store
                    // asked again by itself, and met its first request.
                    && self.already_copied(&source, &existing)
                    && self.is_the_copy(&source, &existing).await?
                {
                    self.finish_move(&source, &existing.path).await?;
                    return Ok(Outcome::AlreadyThere);
                } else {
                    let choice = ops
                        .settle_clash(
                            control,
                            &source,
                            self.src_location,
                            &existing,
                            self.dst_location,
                        )
                        .await?;
                    match choice {
                        ClashChoice::Skip => return Ok(Outcome::Skipped),
                        ClashChoice::Replace if existing.is_folder() => {
                            return Err(Error::conflict("a folder is not replaced by a file")
                                .with_reason(Reason::IsAFolder)
                                .with_path(&target));
                        }
                        ClashChoice::Replace => replacing = Some(existing),
                        ClashChoice::KeepBoth => match self.numbered(&target, &source).await? {
                            Settled::Renamed(path) => target = path,
                            Settled::AlreadyThere(path) => {
                                // The copy landed before the interruption;
                                // a move still owes the delete, once the
                                // file there is shown to be that copy.
                                if self.moving {
                                    let there = token.run(self.dst.stat(&path)).await?;
                                    if !self.is_the_copy(&source, &there).await? {
                                        return Err(Error::conflict(
                                            "a file with the copy's name, size and time is \
                                             there and is not the copy; the original was kept",
                                        )
                                        .with_reason(Reason::AlreadyExists)
                                        .with_path(&path));
                                    }
                                }
                                self.finish_move(&source, &path).await?;
                                return Ok(Outcome::AlreadyThere);
                            }
                        },
                    }
                }
            }

            let slots = ops
                .transfer_slots(self.src_location, self.dst_location, token)
                .await?;
            let put = if self.moving && self.same_store() && self.renames() {
                // Inside one location a move is a rename, even onto a name
                // that had to be cleared first.
                let moved = move_into_place(
                    &self.dst,
                    &source.path,
                    &target,
                    replacing.is_some(),
                    false,
                    &self.scratch(),
                    Some(&self.litter),
                )
                .await;
                match moved {
                    Ok(_) => {
                        self.settled(&source.path, &target);
                        return Ok(Outcome::Carried);
                    }
                    // The folder it goes to is another disk.
                    Err(error) if error.is_another_disk() => {
                        self.other_disk.store(true, Ordering::Relaxed);
                        self.put(&source, &target, replacing.as_ref()).await
                    }
                    Err(error) => Err(error),
                }
            } else {
                self.put(&source, &target, replacing.as_ref()).await
            };
            drop(slots);
            match put {
                Ok(()) => {}
                Err(error) if is_late_clash(&error) && late_clashes < 3 => {
                    // Something appeared under the name after we looked.
                    late_clashes += 1;
                    continue;
                }
                Err(error) => return Err(error),
            }

            // SPEC §6.6 step 4: was the source still what we set out to copy?
            match token.run(self.src.try_stat(&source.path)).await? {
                Some(now) if !FileStamp::of(&source).matches(&now) => {
                    if rereads == 0 {
                        rereads += 1;
                        source = now;
                        ours = true;
                        continue;
                    }
                    return Err(
                        Error::conflict("the file kept changing while it was copied")
                            .with_path(&source.path),
                    );
                }
                _ => {}
            }
            self.finish_move(&source, &target).await?;
            return Ok(Outcome::Carried);
        }
    }

    /// Step 5: a move deletes its source only once the copy is seen, whole,
    /// at the destination (SPEC §9.2).
    async fn finish_move(&self, source: &Entry, target: &RelPath) -> Result<()> {
        if !self.moving {
            return Ok(());
        }
        let token = &self.control.token;
        let arrived = token.run(self.dst.stat(target)).await?;
        let whole = arrived.is_file()
            && match (source.size, arrived.size) {
                (Some(sent), Some(there)) => sent == there,
                _ => true,
            };
        if !whole {
            return Err(
                Error::corrupt("the copy is not what was sent; the original was kept")
                    .with_reason(Reason::SizeMismatch)
                    .with_path(target),
            );
        }
        match self.src.delete(&source.path).await {
            Err(error) if !error.is_not_found() => Err(error),
            _ => {
                self.settled(&source.path, target);
                Ok(())
            }
        }
    }

    /// An item has moved for good: what is kept of it by its path goes
    /// along (SPEC §17.6).
    fn settled(&self, from: &RelPath, to: &RelPath) {
        self.ops.item_moved(
            (self.src_location, from.as_str()),
            (self.dst_location, to.as_str()),
        );
    }

    /// Writes the file at `target` and checks it (steps 2 and 3).
    async fn put(&self, source: &Entry, target: &RelPath, replacing: Option<&Entry>) -> Result<()> {
        let ops = self.ops;
        let token = &self.control.token;
        let abilities = self.dst.abilities();
        let id = self.scratch();

        if self.same_store() && abilities.has(Ability::Copy) {
            // The store copies without the bytes leaving it (SPEC §9.1).
            let written = match replacing {
                None => Some(token.run(self.dst.copy(&source.path, target)).await?),
                Some(_) if abilities.has(Ability::Rename) => {
                    let tmp = sibling(target, &crate::names::temp_name(target.name(), &id))?;
                    if let Err(error) = token.run(self.dst.copy(&source.path, &tmp)).await {
                        if delete_quietly(&*self.dst, &tmp).await.is_err() {
                            self.litter.note(&tmp);
                        }
                        return Err(error);
                    }
                    let litter = Some(&self.litter);
                    Some(move_into_place(&self.dst, &tmp, target, true, true, &id, litter).await?)
                }
                // No rename to swap with: stream it, which replaces whole.
                Some(_) => None,
            };
            if let Some(written) = written {
                return self
                    .checked(source, &written, None, replacing.is_none())
                    .await;
            }
        }

        let hashing = abilities.has(Ability::ContentHash) || ops.inner.config.verify_by_reading;
        let sink = Arc::new(JobSink {
            ops: ops.clone(),
            control: Arc::clone(self.control),
        });
        let meter = Meter::new(Some(sink), hashing);
        let body = source_body(&self.src, &source.path, source.size, &meter, token);
        let mut options = WriteOptions::new();
        if let Some(size) = source.size {
            options = options.expect_size(size);
        }
        if let Some(modified) = source.modified {
            options = options.modified(modified);
        }
        let written = write_safely_noting(
            &self.dst,
            target,
            body,
            options,
            replacing,
            token,
            &id,
            Some(&self.litter),
        )
        .await;
        let digests = meter.digests();
        meter.settle();
        let written = written?;
        self.checked(source, &written, digests.as_ref(), replacing.is_none())
            .await?;
        if ops.inner.config.verify_by_reading
            && let Some(sent) = &digests
        {
            let there = sha256_of(&*self.dst, target, token, None).await?;
            if there != sent.sha256 {
                if replacing.is_none() {
                    let _ = delete_quietly(&*self.dst, target).await;
                }
                return Err(
                    Error::corrupt("read back, the copy differs from what was sent")
                        .with_path(target),
                );
            }
        }
        Ok(())
    }

    /// Step 3. A copy that fails the check is removed when it is ours to
    /// remove, so nothing wrong is left under a real name.
    async fn checked(
        &self,
        source: &Entry,
        written: &Entry,
        sent: Option<&crate::transfer::Digests>,
        remove_on_failure: bool,
    ) -> Result<()> {
        let result = check_written(source, written, sent);
        if result.is_err() && remove_on_failure {
            let _ = delete_quietly(&*self.dst, &written.path).await;
        }
        result
    }

    /// The identifier in this job's temporary and backup names. The same
    /// every time the job runs, so a resumed run writes over what a cut-off
    /// run left, and finds its backups.
    fn scratch(&self) -> String {
        format!("job{}", self.control.id)
    }

    async fn numbered(&self, target: &RelPath, source: &Entry) -> Result<Settled> {
        self.ops
            .free_name(&*self.dst, target, false, &self.control.token, |found| {
                self.resumed && self.already_copied(source, found)
            })
            .await
    }

    /// Whether a file that [`already_copied`](Self::already_copied) takes
    /// for this job's earlier copy really holds the source's content.
    ///
    /// Size and time are a guess: two files made in the same second with
    /// the same length pass it, whatever they hold. For a copy the guess
    /// stands, as SPEC §9.7 says, unless both stores name the content and
    /// the names differ: a wrong guess leaves a file uncopied, and
    /// checking every file would read the whole job twice. A move is
    /// about to delete its source on the strength of it, so a move reads
    /// both files and compares them, byte for byte, where the stores'
    /// hashes cannot settle it. That is rare: only a file that was copied
    /// and not yet deleted when the job was cut off gets this far.
    async fn is_the_copy(&self, source: &Entry, existing: &Entry) -> Result<bool> {
        if let Some(same) = hashes_agree(source.hash.as_ref(), existing.hash.as_ref()) {
            return Ok(same);
        }
        if !self.moving {
            return Ok(true);
        }
        let token = &self.control.token;
        let ours = token.guard_bytes(token.run(self.src.read(&source.path, None)).await?);
        let theirs = token.guard_bytes(token.run(self.dst.read(&existing.path, None)).await?);
        same_bytes(ours, theirs, None).await
    }

    /// SPEC §9.2: "Files already copied in full are skipped by comparing
    /// size and modified time."
    ///
    /// Where the destination keeps the time it is given, the copy carries
    /// the source's time, and the two are compared within the tolerance of
    /// SPEC §6.1. Where it cannot (S3), the destination's time is when the
    /// copy was made, so it must fall inside this job's own lifetime: the
    /// one place this crate reads two clocks against each other, with five
    /// minutes of slack.
    fn already_copied(&self, source: &Entry, existing: &Entry) -> bool {
        if !(source.is_file() && existing.is_file()) {
            return false;
        }
        let (Some(sent), Some(there)) = (source.size, existing.size) else {
            return false;
        };
        if sent != there {
            return false;
        }
        let Some(there_at) = existing.modified else {
            return false;
        };
        if self.dst.abilities().has(Ability::SetModified) {
            source.modified.is_some_and(|at| at.same_as(there_at))
        } else {
            const SLACK_MS: i64 = 5 * 60 * 1000;
            there_at >= Timestamp::from_millis(self.started_at - SLACK_MS)
        }
    }
}
