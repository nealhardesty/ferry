//! Bringing files in from outside every location (SPEC §9.1: Import).
//!
//! A file picked in the system's picker, dropped onto the app or shared
//! into it is a path on the device that belongs to no location. An import
//! is a copy whose source is such paths: the same job, with the same
//! safe write, the same name-clash rule, progress, pause, resume and
//! cancel ([`super::copy`]). A folder comes in with everything below it.
//!
//! How: each path's parent folder is opened as a device store for the
//! length of the job, and the path is the one item selected in it. Nothing
//! about the source is kept beyond the job's row.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_db::{ClashPolicy, LocationId, Transfer, TransferKind};
use ferry_store::backend::device::DeviceStore;
use ferry_store::{Ability, Error, ErrorKind, RelPath, Result, Store};
use futures_util::StreamExt;

use super::copy::Carrier;
use super::{DEVICE_FILES, Job, JobControl, Tree, uncarriable};
use crate::error::{OpsError, OpsResult, rel};
use crate::names::is_temporary;
use crate::ops::Ops;
use crate::transfer::Litter;

/// A path on the device as the folder it is in and its name there.
fn split(path: &str) -> Result<(PathBuf, RelPath)> {
    let whole = Path::new(path);
    let refused = || Error::unsupported(format!("\"{path}\" is not the full path of a file"));
    if !whole.is_absolute() {
        return Err(refused());
    }
    let name = whole
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(refused)?;
    let parent = whole.parent().ok_or_else(refused)?;
    Ok((parent.to_owned(), RelPath::root().join(name)?))
}

impl Ops {
    /// Queues an import: copies files and folders that are on the device
    /// but in no location into the folder `dest_dir` (SPEC §9.1). Each of
    /// `local_paths` is a full path the app can read for as long as the
    /// job may run: its own copy of what a picker or a drop handed over.
    /// The sources are never changed or removed.
    ///
    /// The job is [`TransferKind::Upload`], has no source location, and
    /// lists the paths as its selection. Into a vault, the paths are kept
    /// in memory only, like any job that touches one (SPEC §10.5).
    ///
    /// # Errors
    ///
    /// `Unsupported` for an empty selection, a path that is not absolute
    /// or a malformed destination; `NotFound` for a location that does not
    /// exist. A source that is missing fails as an item when the job runs.
    pub fn import(
        &self,
        local_paths: Vec<String>,
        dest: LocationId,
        dest_dir: &str,
        clash: ClashPolicy,
    ) -> OpsResult<Job> {
        for path in &local_paths {
            split(path).map_err(|error| OpsError::from(error).at(path.clone()))?;
        }
        rel(dest_dir)?;
        self.enqueue_from(
            TransferKind::Upload,
            None,
            local_paths,
            Some((dest, dest_dir)),
            clash,
        )
    }

    pub(crate) async fn run_import(
        &self,
        row: &Transfer,
        control: &Arc<JobControl>,
        resumed: bool,
    ) -> Result<()> {
        let token = &control.token;
        let (Some(dst_location), Some(dest_path)) = (row.dest_location, row.dest_path.as_deref())
        else {
            return Err(Error::internal("an import needs a destination"));
        };
        let dest_dir = rel(dest_path)?;
        let dst = token.run(self.store(dst_location)).await?;
        if !dst.abilities().has(Ability::Write) {
            return Err(Error::missing_ability("be written to").with_path(&dest_dir));
        }
        let started_at = row.started_at.unwrap_or_else(|| self.now());

        // Look at what there is to bring in, and count it. One store for
        // each folder the selection came out of.
        let mut loads: Vec<(Carrier<'_>, Vec<Tree>)> = Vec::new();
        let mut folders: Vec<PathBuf> = Vec::new();
        for path in &row.source_paths {
            let (parent, name) = split(path)?;
            control.set_current(&name);
            let index = match folders.iter().position(|folder| *folder == parent) {
                Some(index) => index,
                None => {
                    let src = Arc::new(DeviceStore::new(&parent)) as Arc<dyn Store>;
                    loads.push((
                        Carrier {
                            ops: self,
                            control,
                            src,
                            dst: Arc::clone(&dst),
                            src_location: DEVICE_FILES,
                            dst_location,
                            moving: false,
                            resumed,
                            started_at,
                            litter: Litter::default(),
                            other_disk: std::sync::atomic::AtomicBool::new(false),
                        },
                        Vec::new(),
                    ));
                    folders.push(parent);
                    folders.len() - 1
                }
            };
            let (carrier, trees) = &mut loads[index];
            let root = match token.run(carrier.src.stat(&name)).await {
                Ok(root) => root,
                Err(error) if error.kind() == ErrorKind::Cancelled => return Err(error),
                Err(error) => {
                    // The app's copy is gone, or was never readable. The
                    // other files still come in.
                    self.item_failed(control, &name, error)?;
                    continue;
                }
            };
            if let Some(error) = uncarriable(&root) {
                self.item_failed(control, &root.path, error)?;
                continue;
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
        let all = || loads.iter().flat_map(|(_, trees)| trees.iter());
        let files = all().map(|tree| tree.files().count() as u64).sum();
        let bytes = all()
            .flat_map(Tree::files)
            .map(|entry| entry.size.unwrap_or(0))
            .sum();
        control.set_totals(files, bytes);
        let crossings = self.crossings(DEVICE_FILES, dst_location, false);
        self.begin_carrying(control, all().flat_map(Tree::files), crossings, resumed)
            .await?;

        // What an earlier run of this job left at the top of the
        // destination, when it was cut off and could not clear away.
        if let Some((carrier, _)) = loads.first() {
            carrier.sweep(&dest_dir).await;
        }
        let mut outcome = Ok(());
        'loads: for (carrier, trees) in &loads {
            for tree in trees {
                outcome = carrier.carry_tree(tree, &dest_dir).await;
                if outcome.is_err() {
                    break 'loads;
                }
            }
        }
        // Nothing of the job's own stays under a hidden name (SPEC §9.7).
        for (carrier, _) in &loads {
            carrier.litter.clear(&*carrier.dst).await;
        }
        // Whatever happened, a list showing the folder is out of date.
        self.folder_changed(dst_location, dest_dir.as_str());
        outcome
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_source_is_a_full_path_with_a_name() {
        let (parent, name) = split("/var/inbox/Holiday photo.jpg").unwrap();
        assert_eq!(parent, Path::new("/var/inbox"));
        assert_eq!(name.as_str(), "Holiday photo.jpg");
        for bad in ["relative/file.txt", "/", "", "file.txt"] {
            assert!(split(bad).is_err(), "{bad:?}");
        }
    }
}
