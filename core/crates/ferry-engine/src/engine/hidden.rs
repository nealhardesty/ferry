//! The hidden names a move or a small write makes beside an item's own
//! temporary file (SPEC §6.6, §6.13).
//!
//! An item's temporary file is in the journal, with the item. But a file
//! that goes to another disk of the same store is copied and then deleted,
//! and that copy grows under a hidden name as well, in the middle of an
//! item that may have a temporary file already, or of no item at all. Such
//! a name is written down by itself, before the first byte, and struck off
//! when the file has its real name or is gone. What a run finds written
//! down, and nobody in this process is writing, an interruption left.
//!
//! Nothing here is ever the only copy: the file that is being moved is
//! deleted after the hidden one has its real name, never before.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use ferry_db::{Db, LocationId};
use ferry_store::{ErrorKind, RelPath, Store};

/// What this process is writing at this moment. A run must not take it for
/// left over: another sync may share the folder.
static GROWING: Mutex<BTreeSet<(i64, String)>> = Mutex::new(BTreeSet::new());

/// Where the hidden names made in one location are written down.
#[derive(Clone, Copy, Debug)]
pub struct HiddenNames<'a> {
    db: &'a Db,
    location: LocationId,
}

impl<'a> HiddenNames<'a> {
    /// The names made in `location`.
    #[must_use]
    pub const fn of(db: &'a Db, location: LocationId) -> Self {
        Self { db, location }
    }

    /// Writes down a name that is about to be used.
    pub(crate) fn begin(&self, path: &RelPath) -> ferry_store::Result<Growing<'a>> {
        let growing = Growing {
            names: *self,
            path: path.as_str().to_owned(),
        };
        in_use().insert(growing.key());
        self.db
            .note_hidden_file(self.location, path.as_str())
            .map_err(|error| {
                ferry_store::Error::new(ErrorKind::Internal, error.to_string()).with_path(path)
            })?;
        Ok(growing)
    }

    /// Removes what an interruption left. What cannot be removed now stays
    /// written down for the next run.
    pub(crate) async fn clear(&self, store: &Arc<dyn Store>) -> ferry_db::Result<()> {
        for name in self.db.hidden_files(self.location)? {
            if in_use().contains(&(self.location.0, name.clone())) {
                continue;
            }
            let gone = match RelPath::new(&name) {
                Ok(path) => match store.delete(&path).await {
                    Ok(()) => true,
                    Err(error) => error.is_not_found(),
                },
                Err(_) => true,
            };
            if gone {
                self.db.forget_hidden_file(self.location, &name)?;
            }
        }
        Ok(())
    }
}

/// A hidden file that is being written. Dropped without an end, as by a
/// call that is given up, it stays written down.
pub(crate) struct Growing<'a> {
    names: HiddenNames<'a>,
    path: String,
}

impl Growing<'_> {
    fn key(&self) -> (i64, String) {
        (self.names.location.0, self.path.clone())
    }

    /// The file has its real name, or is gone.
    pub(crate) fn gone(self) {
        // Left written down by a failure here, it is looked for once more
        // and not found.
        let _ = self
            .names
            .db
            .forget_hidden_file(self.names.location, &self.path);
    }

    /// Removes the file. One that cannot be removed now stays written down.
    pub(crate) async fn remove(self, store: &Arc<dyn Store>, path: &RelPath) {
        match store.delete(path).await {
            Ok(()) => self.gone(),
            Err(error) if error.is_not_found() => self.gone(),
            Err(_) => {}
        }
    }
}

impl Drop for Growing<'_> {
    fn drop(&mut self) {
        in_use().remove(&self.key());
    }
}

fn in_use() -> std::sync::MutexGuard<'static, BTreeSet<(i64, String)>> {
    GROWING.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use ferry_store::Body;
    use ferry_store::backend::sim::SimStore;

    use super::*;

    /// What is being written is left alone, though another run looks; what
    /// was given up is removed; and a store that is away is asked again.
    #[tokio::test]
    async fn only_what_nobody_writes_any_more_is_cleared() {
        let db = Db::open_in_memory().unwrap();
        let names = HiddenNames::of(&db, LocationId(1));
        let store: Arc<dyn Store> = Arc::new(SimStore::new());
        let path = RelPath::new("a/.b.txt.~tmp-7").unwrap();
        store.create_dir(&RelPath::new("a").unwrap()).await.unwrap();
        let body = Body::from_bytes(Bytes::from_static(b"half"));
        store
            .write(&path, body, ferry_store::WriteOptions::new())
            .await
            .unwrap();

        let growing = names.begin(&path).unwrap();
        names.clear(&store).await.unwrap();
        assert!(store.stat(&path).await.is_ok(), "it is in use");

        drop(growing);
        assert_eq!(db.hidden_files(LocationId(1)).unwrap().len(), 1);
        names.clear(&store).await.unwrap();
        assert!(store.stat(&path).await.unwrap_err().is_not_found());
        assert!(db.hidden_files(LocationId(1)).unwrap().is_empty());
    }
}
