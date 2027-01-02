//! Changes whose answer may be lost (SPEC §6.6).
//!
//! A call that fails may have done its work: the answer went missing on the
//! way back, or the store asked again by itself and its second request met
//! what the first had done, and said "not found" or "already there". Nothing
//! is undone, and nothing is done again, on the strength of an error alone.
//! After one, the store is asked what is there.

use std::sync::Arc;

use ferry_store::{Entry, EntryKind, ErrorKind, RelPath, Store, StoreExt};

/// Renames. An error stands unless the old name is gone and the new one is
/// there. The caller has seen that the new name was free, or asks for no
/// more than that the old one is gone.
pub(super) async fn rename(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
) -> ferry_store::Result<Entry> {
    let error = match store.rename(from, to).await {
        Ok(entry) => return Ok(entry),
        Err(error) => error,
    };
    if did_nothing(&error) || !matches!(store.try_stat(from).await, Ok(None)) {
        return Err(error);
    }
    match store.try_stat(to).await {
        Ok(Some(there)) => Ok(there),
        _ => Err(error),
    }
}

/// Deletes something the caller has just seen. What is gone afterwards is
/// deleted, whatever was answered: "not found" is what a store says that
/// asked twice.
pub(super) async fn delete(store: &Arc<dyn Store>, path: &RelPath) -> ferry_store::Result<()> {
    match store.delete(path).await {
        Err(error) if error.is_not_found() => Ok(()),
        Err(error) if !did_nothing(&error) => match store.try_stat(path).await {
            Ok(None) => Ok(()),
            _ => Err(error),
        },
        answer => answer,
    }
}

/// Makes a folder. One that is there afterwards is made.
pub(super) async fn create_dir(store: &Arc<dyn Store>, path: &RelPath) -> ferry_store::Result<()> {
    match store.create_dir(path).await {
        Err(error) if !did_nothing(&error) => match store.try_stat(path).await {
            Ok(Some(there)) if there.kind == EntryKind::Folder => Ok(()),
            _ => Err(error),
        },
        answer => answer,
    }
}

/// Errors that say why nothing was even tried.
fn did_nothing(error: &ferry_store::Error) -> bool {
    error.is_another_disk()
        || matches!(
            error.kind(),
            ErrorKind::Unsupported | ErrorKind::Permission | ErrorKind::Auth
        )
}
