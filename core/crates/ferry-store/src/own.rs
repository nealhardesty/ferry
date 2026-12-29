//! The names of the files Ferry writes for itself (SPEC §6.6, §6.8,
//! §17.5), in one place: the queue that writes them,
//! the listings that hide them, the search that never reports them and
//! the engine that never carries them all go by these.
//!
//! **No name says which app wrote it** (SPEC §17.5): a folder on a
//! server is not marked as one this app is used with. Every name is
//! defined here and nowhere else, so that stays checkable.
//!
//! Two kinds, both hidden, both beside the file they are for:
//!
//! * **A temporary file**, `.<name>.~tmp-<id>`: what is being written
//!   until it is whole. Worthless once abandoned; an old one may be removed.
//! * **A backup**, `.<name>.~old-<id>`: the file that was there,
//!   moved aside while its replacement is moved into place. If the
//!   replacement was cut off between its two renames this is **the only
//!   copy of the user's file**. It is put back, never cleaned away, and
//!   never carried to another side as if it were a file of the user's.

/// The folder each side of a sync keeps its trash in (SPEC §6.8).
pub const TRASH_DIR: &str = ".sync-trash";

/// Whether a name is the one a sync keeps at the root of each of its
/// sides: the trash folder. The name alone does not make a folder
/// Ferry's: a folder no sync uses may hold one of this name, and it is
/// the user's (SPEC §17.5). Whoever knows the syncs decides.
#[must_use]
pub fn is_sync_reserved_name(name: &str) -> bool {
    name == TRASH_DIR
}

/// The file at a hub's top that adds patterns to a sync (SPEC §6.14).
pub const IGNORE_FILE: &str = ".syncignore";
/// What the name of a store probe's scratch folder begins with.
pub const PROBE_PREFIX: &str = ".~probe-";

/// The text every temporary file's name contains.
pub const TEMP_INFIX: &str = ".~tmp-";
/// The text every backup's name contains.
pub const BACKUP_INFIX: &str = ".~old-";

/// Whether a name is a temporary file's, by its whole shape: hidden, and
/// either `.<name>.~tmp-<id>` with an ID of lower-case letters, digits
/// and hyphens, or a store's own `.~tmp-<id>-<name>`.
///
/// An old file of this shape is removed by a run (SPEC §6.6), so the
/// shape is strict: a name that merely contains the text is not one.
#[must_use]
pub fn is_temp_name(name: &str) -> bool {
    if !name.starts_with('.') {
        return false;
    }
    if name.len() > TEMP_INFIX.len() && name.starts_with(TEMP_INFIX) {
        return true;
    }
    name.rsplit_once(TEMP_INFIX).is_some_and(|(_, id)| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

/// Whether a name is a backup's: hidden, and carrying [`BACKUP_INFIX`].
#[must_use]
pub fn is_backup_name(name: &str) -> bool {
    name.starts_with('.') && name.contains(BACKUP_INFIX)
}

/// Whether a name is one Ferry writes while it changes a folder: a
/// temporary file's or a backup's. Not shown, not found by a search, not
/// copied, not synced.
#[must_use]
pub fn is_transient_name(name: &str) -> bool {
    is_temp_name(name) || is_backup_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_kinds_are_told_apart_and_a_users_file_is_neither() {
        assert!(is_temp_name(".a.txt.~tmp-7"));
        assert!(!is_backup_name(".a.txt.~tmp-7"));
        assert!(is_backup_name(".a.txt.~old-job12"));
        assert!(!is_temp_name(".a.txt.~old-job12"));
        // A store's own temporary name (WebDAV's) has the infix first.
        assert!(is_temp_name(".~tmp-9f-a.txt"));
        for name in [".a.txt.~tmp-7", ".a.txt.~old-7"] {
            assert!(is_transient_name(name), "{name}");
        }
        // Close to the shape is not the shape: nothing is cleaned away on
        // a likeness.
        for name in [".a.~tmp-", ".a.~tmp-My Notes", ".a.~tmp-7.txt", ".~tmp-"] {
            assert!(!is_temp_name(name), "{name}");
        }
        for name in ["a.~tmp-7", "a.~old-7", ".hidden", "a.txt", ""] {
            assert!(!is_transient_name(name), "{name}");
        }
    }
}
