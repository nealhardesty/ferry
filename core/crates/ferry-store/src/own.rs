//! The names of the files Ferry writes for itself (SPEC §6.6, §6.8, §6.19,
//! §17.5), in one place: the queue that writes them,
//! the listings that hide them, the search that never reports them and
//! the engine that never carries them all go by these.
//!
//! Two kinds, both hidden, both beside the file they are for:
//!
//! * **A temporary file**, `.<name>.ferry-tmp-<id>`: what is being written
//!   until it is whole. Worthless once abandoned; an old one may be removed.
//! * **A backup**, `.<name>.ferry-old-<id>`: the file that was there,
//!   moved aside while its replacement is moved into place. If the
//!   replacement was cut off between its two renames this is **the only
//!   copy of the user's file**. It is put back, never cleaned away, and
//!   never carried to another side as if it were a file of the user's.

/// The folder each side of a sync keeps its trash in (SPEC §6.8).
pub const TRASH_DIR: &str = ".ferry-trash";
/// The identity marker at the root of each side of a sync (SPEC §6.19).
pub const MARKER_FILE: &str = ".ferry-id";

/// Whether a name is one a sync keeps at the root of each of its sides:
/// the marker or the trash folder. The name alone does not make a file
/// Ferry's: a folder no sync uses may hold a file called `.ferry-id`,
/// and it is the user's (SPEC §17.5). Whoever knows the syncs decides.
#[must_use]
pub fn is_sync_reserved_name(name: &str) -> bool {
    name == MARKER_FILE || name == TRASH_DIR
}

/// The text every temporary file's name contains.
pub const TEMP_INFIX: &str = ".ferry-tmp-";
/// The text every backup's name contains.
pub const BACKUP_INFIX: &str = ".ferry-old-";

/// Whether a name is a temporary file's: hidden, and carrying
/// [`TEMP_INFIX`].
#[must_use]
pub fn is_temp_name(name: &str) -> bool {
    name.starts_with('.') && name.contains(TEMP_INFIX)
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
        assert!(is_temp_name(".a.txt.ferry-tmp-7"));
        assert!(!is_backup_name(".a.txt.ferry-tmp-7"));
        assert!(is_backup_name(".a.txt.ferry-old-job12"));
        assert!(!is_temp_name(".a.txt.ferry-old-job12"));
        // A store's own temporary name (WebDAV's) has the infix first.
        assert!(is_temp_name(".ferry-tmp-9f-a.txt"));
        for name in [".a.txt.ferry-tmp-7", ".a.txt.ferry-old-7"] {
            assert!(is_transient_name(name), "{name}");
        }
        for name in ["a.ferry-tmp-7", "a.ferry-old-7", ".hidden", "a.txt", ""] {
            assert!(!is_transient_name(name), "{name}");
        }
    }
}
