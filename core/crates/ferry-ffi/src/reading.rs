//! Where a document was left, and its bookmarks (SPEC §22.10).
//!
//! The app asks for the place when it opens a document and says the place
//! whenever it changes; it needs no other memory. A document is known by
//! its location and path. The rules (what follows a move, what is
//! forgotten, what is never written down) are the core's, so that they are
//! the same on every platform.
//!
//! Inside a vault nothing is written to the device (SPEC §10.5): the place
//! is held in memory until a vault locks, and there are no bookmarks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ferry_db::{LocationId, keys};
use serde::Serialize;

use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::FerryError;
use crate::ops::{mirror, not_in_a_vault};
use crate::runtime;

mirror!(
    /// How a document's pages stand on the screen (SPEC §22.10).
    ReadingLayout = ferry_db::ReadingLayout {
        /// One page under the other, scrolled.
        Continuous,
        /// One page at a time, turned.
        Single,
        /// Two side by side, turned: 1 and 2, then 3 and 4.
        Double,
        /// Two side by side with the title page alone: 1, then 2 and 3.
        DoubleTitle,
    }
);

/// How and where a document is being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReadingPlace {
    /// How its pages stand.
    pub layout: ReadingLayout,
    /// The page, counted from 0. The document may have become shorter
    /// since: the app shows its last page then.
    pub page: u32,
    /// The pages run from right to left.
    pub right_to_left: bool,
    /// The empty margins are cut off on the screen.
    pub trim_margins: bool,
}

impl From<ferry_db::ReadingPlace> for ReadingPlace {
    fn from(place: ferry_db::ReadingPlace) -> Self {
        Self {
            layout: place.layout.into(),
            page: place.page,
            right_to_left: place.right_to_left,
            trim_margins: place.trim_margins,
        }
    }
}

/// The places of documents inside vaults: in memory, and only while the
/// vault is unlocked.
#[derive(Default)]
pub(crate) struct VaultReading(Mutex<HashMap<(i64, String), ReadingPlace>>);

// By hand: the paths in it are names from inside a vault.
impl std::fmt::Debug for VaultReading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VaultReading(..)")
    }
}

impl VaultReading {
    pub(crate) fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Follows a rename or move inside its vault. Out of it nothing is
    /// carried: what is remembered there is remembered nowhere else.
    pub(crate) fn follow(&self, from: (i64, &str), to: (i64, &str)) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for (key, place) in Self::take(&mut kept, from.0, from.1) {
            if from.0 == to.0 {
                let tail = key.get(from.1.len()..).unwrap_or_default();
                kept.insert((to.0, format!("{}{tail}", to.1)), place);
            }
        }
    }

    pub(crate) fn forget(&self, location: i64, path: &str) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        drop(Self::take(&mut kept, location, path));
    }

    /// Takes out an item and everything below it.
    fn take(
        kept: &mut HashMap<(i64, String), ReadingPlace>,
        location: i64,
        path: &str,
    ) -> Vec<(String, ReadingPlace)> {
        kept.extract_if(|(at, key), _| {
            *at == location
                && key
                    .strip_prefix(path)
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
        })
        .map(|((_, key), place)| (key, place))
        .collect()
    }

    fn get(&self, location: i64, path: &str) -> Option<ReadingPlace> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(location, path.to_owned()))
            .copied()
    }

    /// Keeps a place while `unlocked` says so. It is asked with the map
    /// held: a vault locks first and is cleared from here after, so a page
    /// turned at that moment cannot stay behind.
    fn put(&self, location: i64, path: &str, place: ReadingPlace, unlocked: impl Fn() -> bool) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if unlocked() {
            kept.insert((location, path.to_owned()), place);
        }
    }
}

impl Shared {
    fn vault_is_open(&self, location: i64) -> bool {
        self.db
            .location(LocationId(location))
            .ok()
            .and_then(|location| location.vault_id)
            .and_then(|vault| self.registry.vault(vault.0))
            .is_some_and(|handle| !handle.is_locked())
    }
}

#[uniffi::export]
impl Core {
    /// Where a document was left. One that was never read, or was
    /// forgotten, is at its first page in the layout last chosen for any.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there.
    pub async fn reading_place(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<ReadingPlace, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let kept = if shared.is_inside_vault(location_id)? {
                shared.vault_reading.get(location_id, &path)
            } else {
                shared
                    .db
                    .reading_place(LocationId(location_id), &path)?
                    .map(Into::into)
            };
            Ok(match kept {
                Some(place) => place,
                None => ReadingPlace {
                    layout: shared.db.default_reading_layout()?.into(),
                    page: 0,
                    right_to_left: false,
                    trim_margins: false,
                },
            })
        })
        .await
    }

    /// Remembers where a document is being read. `chosen`: the person just
    /// chose this layout, so that documents opened for the first time
    /// follow it; not from inside a vault, which leaves nothing behind.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there.
    pub async fn set_reading_place(
        &self,
        location_id: i64,
        path: String,
        place: ReadingPlace,
        chosen: bool,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if shared.is_inside_vault(location_id)? {
                shared.vault_reading.put(location_id, &path, place, || {
                    shared.vault_is_open(location_id)
                });
                return Ok(());
            }
            let layout: ferry_db::ReadingLayout = place.layout.into();
            shared.db.set_reading_place(
                LocationId(location_id),
                &path,
                &ferry_db::ReadingPlace {
                    layout,
                    page: place.page,
                    right_to_left: place.right_to_left,
                    trim_margins: place.trim_margins,
                },
                now_ms(),
            )?;
            if chosen {
                shared.db.set_setting(
                    &keys::READING_LAYOUT,
                    &layout.as_str().to_owned(),
                    now_ms(),
                )?;
            }
            Ok(())
        })
        .await
    }

    /// The bookmarked pages of a document, counted from 0, in page order.
    /// Always empty inside a vault.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn reading_bookmarks(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<Vec<u32>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            Ok(shared
                .db
                .reading_bookmarks(LocationId(location_id), &path)?)
        })
        .await
    }

    /// Bookmarks a page, or takes its bookmark away. Returns the bookmarks
    /// there are now.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `browse.vault.not-kept`, inside a vault.
    pub async fn set_reading_bookmark(
        &self,
        location_id: i64,
        path: String,
        page: u32,
        on: bool,
    ) -> Result<Vec<u32>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if shared.is_inside_vault(location_id)? {
                return Err(not_in_a_vault("A bookmark"));
            }
            let location = LocationId(location_id);
            shared
                .db
                .set_reading_bookmark(location, &path, page, on, now_ms())?;
            Ok(shared.db.reading_bookmarks(location, &path)?)
        })
        .await
    }
}

#[cfg(test)]
mod tests;
