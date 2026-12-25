//! Verify (SPEC §9.1): compare two folders by content and report the
//! differences. Changes nothing, on either side.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ferry_db::Transfer;
use ferry_store::{Ability, Entry, Error, RelPath, Result, Store};
use futures_util::{StreamExt, stream};

use super::{JobControl, JobPhase, JobReport, JobSink};
use crate::error::{rel, stops_the_job};
use crate::ops::Ops;
use crate::transfer::{ProgressSink, hashes_agree, same_bytes};

/// How two folders differ at one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DifferenceKind {
    /// Only the first folder has it.
    OnlyInFirst,
    /// Only the second folder has it.
    OnlyInSecond,
    /// A file on one side, a folder on the other.
    KindDiffers,
    /// Both are files, of different sizes.
    SizeDiffers,
    /// Both are files of one size, with different bytes.
    ContentDiffers,
    /// One of them could not be read, so nothing can be said.
    Unreadable,
}

/// One difference a verify found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The path, relative to the two folders being compared.
    pub path: String,
    /// How they differ.
    pub kind: DifferenceKind,
}

impl Ops {
    pub(crate) async fn run_verify(&self, row: &Transfer, control: &Arc<JobControl>) -> Result<()> {
        let token = &control.token;
        let (Some(first_location), Some(second_location), Some(first_path), Some(second_path)) = (
            row.source_location,
            row.dest_location,
            row.source_paths.first(),
            row.dest_path.as_deref(),
        ) else {
            return Err(Error::internal("a verify needs two folders"));
        };
        let (first_dir, second_dir) = (rel(first_path)?, rel(second_path)?);
        let first = token.run(self.store(first_location)).await?;
        let second = token.run(self.store(second_location)).await?;
        // Two names that differ only by case are one name wherever either
        // side would treat them as one (SPEC §6.5).
        let case_sensitive = first.abilities().has(Ability::CaseSensitive)
            && second.abilities().has(Ability::CaseSensitive);

        let left = walk_keyed(&*first, &first_dir, case_sensitive, control).await?;
        let right = walk_keyed(&*second, &second_dir, case_sensitive, control).await?;

        let mut pairs = Vec::new();
        let mut differences = Vec::new();
        for (key, a) in &left {
            match right.get(key) {
                None => differences.push((key.clone(), DifferenceKind::OnlyInFirst)),
                Some(b) if a.is_folder() != b.is_folder() => {
                    differences.push((key.clone(), DifferenceKind::KindDiffers));
                }
                Some(b) if a.is_folder() => {
                    let _ = b;
                }
                Some(b) if a.size != b.size => {
                    differences.push((key.clone(), DifferenceKind::SizeDiffers));
                }
                Some(b) => pairs.push((key.clone(), a.clone(), b.clone())),
            }
        }
        for key in right.keys().filter(|key| !left.contains_key(*key)) {
            differences.push((key.clone(), DifferenceKind::OnlyInSecond));
        }
        let bytes: u64 = pairs.iter().map(|(_, a, _)| a.size.unwrap_or(0)).sum();
        control.set_totals(pairs.len() as u64, bytes);
        control.set_phase(JobPhase::Working);
        for (path, kind) in differences {
            note(control, &path, kind);
        }
        self.progress(control, true);

        let compare = |(key, a, b): (RelPath, Entry, Entry)| {
            let (first, second) = (&first, &second);
            let sink = Tally {
                job: JobSink {
                    ops: self.clone(),
                    control: Arc::clone(control),
                },
                mine: AtomicU64::new(0),
            };
            async move {
                control.set_current(&key);
                let size = a.size.unwrap_or(0);
                let same = match hashes_agree(a.hash.as_ref(), b.hash.as_ref()) {
                    Some(same) => Ok(same),
                    None => {
                        let read = async {
                            let left = token.guard_bytes(first.read(&a.path, None).await?);
                            let right = token.guard_bytes(second.read(&b.path, None).await?);
                            same_bytes(left, right, Some(&sink)).await
                        };
                        let result = read.await;
                        // The bytes read are accounted for by the file below.
                        sink.take_back();
                        result
                    }
                };
                match same {
                    Ok(true) => control.with_report(|report| report.same += 1),
                    Ok(false) => note(control, &key, DifferenceKind::ContentDiffers),
                    Err(error) if stops_the_job(&error) => return Err(error.or_path(&key)),
                    Err(_) => note(control, &key, DifferenceKind::Unreadable),
                }
                control.handled();
                control.file_finished(size);
                self.progress(control, false);
                Ok(())
            }
        };
        let mut running = stream::iter(pairs)
            .map(compare)
            .buffer_unordered(self.files_at_once().min(2));
        let mut stopped: Option<Error> = None;
        while let Some(result) = running.next().await {
            if let Err(error) = result
                && stopped.is_none()
            {
                stopped = Some(error);
                token.cancel();
            }
        }
        drop(running);
        match stopped {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// Counts the bytes one comparison has read, so they can be taken back
/// out of the job's in-flight count when the file is finished.
struct Tally {
    job: JobSink,
    mine: AtomicU64,
}

impl Tally {
    fn take_back(&self) {
        let mine = self.mine.swap(0, Ordering::Relaxed);
        self.job.moved(-i64::try_from(mine).unwrap_or(i64::MAX));
    }
}

impl ProgressSink for Tally {
    fn moved(&self, delta: i64) {
        self.mine.fetch_add(delta.unsigned_abs(), Ordering::Relaxed);
        self.job.moved(delta);
    }
}

fn note(control: &JobControl, path: &RelPath, kind: DifferenceKind) {
    control.with_report(|report| {
        report.difference_count += 1;
        if report.differences.len() < JobReport::KEPT {
            report.differences.push(Difference {
                path: path.as_str().to_owned(),
                kind,
            });
        }
    });
}

/// Everything below a folder, by its path relative to that folder in the
/// form names are compared in.
async fn walk_keyed(
    store: &dyn Store,
    dir: &RelPath,
    case_sensitive: bool,
    control: &JobControl,
) -> Result<BTreeMap<RelPath, Entry>> {
    let token = &control.token;
    let mut walk = token.guard_entries(token.run(store.walk(dir)).await?);
    let mut found = BTreeMap::new();
    while let Some(entry) = walk.next().await {
        let entry = entry?;
        if crate::names::is_temporary(entry.name()) {
            continue;
        }
        if let Some(tail) = entry.path.strip_prefix(dir) {
            found.insert(tail.key(case_sensitive), entry);
        }
    }
    Ok(found)
}
