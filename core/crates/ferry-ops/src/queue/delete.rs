//! Delete (SPEC §9.1).
//!
//! Permanent, and built on the store's small `delete`: one file or one
//! empty folder at a time, so that a delete cut short has removed exactly
//! the files it reports and can be resumed for the rest
//! (ARCHITECTURE §6.1). Sync deletions never come this way; they go to the
//! sync's trash and belong to the engine.

use std::sync::Arc;

use ferry_db::Transfer;
use ferry_store::{Entry, Error, Reason, RelPath, Result, StoreExt};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;

use super::{JobControl, JobPhase, Tree, next_done};
use crate::error::{rel, stops_the_job};
use crate::ops::Ops;

impl Ops {
    pub(crate) async fn run_delete(&self, row: &Transfer, control: &Arc<JobControl>) -> Result<()> {
        let token = &control.token;
        let Some(location) = row.source_location else {
            return Err(Error::internal("a delete needs a location"));
        };
        let store = token.run(self.store(location)).await?;

        let mut trees = Vec::new();
        for path in &row.source_paths {
            let path = rel(path)?;
            control.set_current(&path);
            let root = match token.run(store.stat(&path)).await {
                Ok(root) => root,
                // Already gone: an earlier run of this job, or someone else.
                Err(error) if error.is_not_found() => continue,
                Err(error) => {
                    self.item_failed(control, &path, error)?;
                    continue;
                }
            };
            let below = if root.is_folder() {
                let mut walk = token.guard_entries(token.run(store.walk(&root.path)).await?);
                let mut below = Vec::new();
                while let Some(entry) = walk.next().await {
                    below.push(entry?);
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
        control.set_totals(files, bytes);
        control.set_phase(JobPhase::Working);
        self.progress(control, true);

        let mut outcome = Ok(());
        for tree in &trees {
            outcome = self.delete_tree(control, &*store, tree).await;
            if outcome.is_err() {
                break;
            }
        }

        for path in &row.source_paths {
            if let Ok(path) = rel(path) {
                self.forget_listing(location, path.as_str());
                self.forget_thumbnails(location, path.as_str());
                let _ = self.inner.db.remove_favourite(location, path.as_str());
                let _ = self.inner.db.remove_recent(location, path.as_str());
                // Bookmarks are a person's own work: they go only when the
                // file is seen to be gone (SPEC §22.10).
                if self
                    .inner
                    .db
                    .has_reading(location, path.as_str())
                    .unwrap_or(false)
                    && matches!(store.try_stat(&path).await, Ok(None))
                {
                    let _ = self.inner.db.forget_reading(location, path.as_str());
                }
                let parent = path.parent().unwrap_or_default();
                self.folder_changed(location, parent.as_str());
            }
        }
        outcome
    }

    async fn delete_tree(
        &self,
        control: &Arc<JobControl>,
        store: &dyn ferry_store::Store,
        tree: &Tree,
    ) -> Result<()> {
        let token = &control.token;
        // Files first, several at once.
        let one = |entry: Entry| {
            let path = entry.path.clone();
            let size = entry.size.unwrap_or(0);
            async move {
                control.set_current(&path);
                let result = match token.run(store.delete(&path)).await {
                    Err(error) if !error.is_not_found() => Err(error),
                    _ => Ok(()),
                };
                match result {
                    Ok(()) => control.handled(),
                    Err(error) if stops_the_job(&error) => return Err(error.or_path(&path)),
                    Err(error) => self.item_failed(control, &path, error)?,
                }
                control.file_finished(size);
                self.progress(control, false);
                Ok(())
            }
        };
        let files: Vec<Entry> = tree.files().cloned().collect();
        let mut waiting = files.into_iter().map(one);
        let mut running = FuturesUnordered::new();
        let mut stopped: Option<Error> = None;
        while let Some(result) = next_done(&mut running, &mut waiting, self.files_at_once()).await {
            if let Err(error) = result
                && stopped.is_none()
            {
                stopped = Some(error);
                token.cancel();
            }
        }
        drop(running);
        if let Some(error) = stopped {
            return Err(error);
        }

        // Then the folders, deepest first. A folder that still holds a file
        // that could not be deleted stays, and that file has already been
        // reported; a folder that holds something new is reported itself.
        let failed: Vec<RelPath> = control.with_report(|report| {
            report
                .failures
                .iter()
                .filter_map(|failure| RelPath::new(&failure.path).ok())
                .collect()
        });
        let folders = tree.below.iter().rev().chain(std::iter::once(&tree.root));
        for folder in folders.filter(|entry| entry.is_folder()) {
            match token.run(store.delete(&folder.path)).await {
                Ok(()) => {}
                Err(error) if error.is_not_found() => {}
                Err(error)
                    if error.reason() == Some(Reason::FolderNotEmpty)
                        && failed.iter().any(|path| path.starts_with(&folder.path)) => {}
                Err(error) => self.item_failed(control, &folder.path, error)?,
            }
        }
        Ok(())
    }
}
