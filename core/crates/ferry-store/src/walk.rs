//! `walk` for stores that have no flat listing (ARCHITECTURE §6.1).

use std::sync::Arc;

use futures_util::{StreamExt, stream};

use crate::body::EntryStream;
use crate::entry::EntryKind;
use crate::error::Result;
use crate::path::RelPath;
use crate::store::Store;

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
