//! `walk` for stores that have no flat listing (ARCHITECTURE §6.1).

use std::sync::Arc;

use futures_util::{StreamExt, stream};

use crate::body::EntryStream;
use crate::entry::EntryKind;
use crate::error::Result;
use crate::path::RelPath;
use crate::store::{Store, StoreExt};

/// Streams every entry below `dir` by listing folder after folder.
///
/// Each folder is yielded before its contents; links are yielded and not
/// descended into. Folders are listed one at a time, on demand: nothing is
/// fetched until the stream is polled, and dropping the stream stops the
/// walk. A folder that disappears between being listed and being entered is
/// skipped, since something else removed it and the walk is a snapshot of a
/// moving thing anyway. Any other failure is yielded and ends the stream.
///
/// A backend with no better way implements [`Store::walk`] as
/// `walk_by_listing(Arc::new(self.clone()), dir).await`.
///
/// # Errors
///
/// Whatever listing `dir` itself returns.
pub async fn walk_by_listing(store: Arc<dyn Store>, dir: &RelPath) -> Result<EntryStream> {
    let first = store.list(dir).await?;
    let state = WalkState {
        store,
        current: Some(first),
        pending: Vec::new(),
    };
    Ok(Box::pin(stream::unfold(state, |mut state| async move {
        loop {
            let Some(current) = state.current.as_mut() else {
                // Depth first: the most recently found folder is entered
                // next, which keeps the pending list as short as the tree
                // is deep rather than as long as it is wide.
                let next = state.pending.pop()?;
                match state.store.list(&next).await {
                    Ok(listing) => state.current = Some(listing),
                    Err(error) if error.is_not_found() => {}
                    Err(error) => {
                        state.pending.clear();
                        return Some((Err(error), state));
                    }
                }
                continue;
            };
            match current.next().await {
                Some(Ok(entry)) => {
                    if entry.kind == EntryKind::Folder {
                        state.pending.push(entry.path.clone());
                    }
                    return Some((Ok(entry), state));
                }
                Some(Err(error)) => {
                    state.current = None;
                    state.pending.clear();
                    return Some((Err(error), state));
                }
                None => state.current = None,
            }
        }
    })))
}

struct WalkState {
    store: Arc<dyn Store>,
    current: Option<EntryStream>,
    pending: Vec<RelPath>,
}

/// Deletes `path` and everything below it, deepest first, one
/// [`Store::delete`] at a time.
///
/// **Not for the engine or the operations queue.** Their recursive deletes
/// are journalled item by item so that they can be resumed and reported
/// (ARCHITECTURE §6.1). This is for places with nothing to journal: a
/// probe's scratch folder, a test's leftovers.
///
/// Missing things are skipped, so it is safe to repeat. A failure does not
/// stop it: everything that can be deleted is, and the first failure is
/// returned at the end.
///
/// # Errors
///
/// The first failure other than `NotFound`.
pub async fn remove_tree(store: &dyn Store, path: &RelPath) -> Result<()> {
    let ignore_missing = |result: Result<()>| match result {
        Err(error) if !error.is_not_found() => Err(error),
        _ => Ok(()),
    };
    match store.try_stat(path).await? {
        None => return Ok(()),
        Some(entry) if entry.kind != EntryKind::Folder => {
            return ignore_missing(store.delete(path).await);
        }
        Some(_) => {}
    }
    let mut below = match store.walk_all(path).await {
        Ok(below) => below,
        Err(error) if error.is_not_found() => return Ok(()),
        Err(error) => return Err(error),
    };
    // Deepest first, so every folder is empty by the time it is reached.
    below.sort_by_key(|entry| std::cmp::Reverse(entry.path.depth()));
    let mut first_failure = Ok(());
    for entry in below {
        let deleted = ignore_missing(store.delete(&entry.path).await);
        if first_failure.is_ok() {
            first_failure = deleted;
        }
    }
    if !path.is_root() {
        let deleted = ignore_missing(store.delete(path).await);
        if first_failure.is_ok() {
            first_failure = deleted;
        }
    }
    first_failure
}
