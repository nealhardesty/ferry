//! Removing a file or a folder by its name, on every volume.
//!
//! On a drive formatted as exFAT, macOS lists an accented name spelled
//! apart (`e` and an accent), however it is stored. It then finds, opens and
//! renames the file by either spelling, but removes it only by the one that
//! is stored; for the other it says there is no such file. So a file that a
//! listing named could not be deleted, and `rm -r` fails there too
//! (SPEC §27, 2026-12-30).

use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::Path;

use unicode_normalization::UnicodeNormalization;

/// As [`std::fs::remove_file`].
///
/// # Errors
///
/// As that. `NotFound` only when nothing is there.
pub fn remove_file(path: &Path) -> io::Result<()> {
    by_any_spelling(path, |path| fs::remove_file(path))
}

/// As [`std::fs::remove_dir`].
///
/// # Errors
///
/// As that. `NotFound` only when nothing is there.
pub fn remove_dir(path: &Path) -> io::Result<()> {
    by_any_spelling(path, |path| fs::remove_dir(path))
}

/// As [`std::fs::remove_dir_all`]: links are removed and not followed.
///
/// # Errors
///
/// As that.
pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    let done = fs::remove_dir_all(path);
    // It says so too when a name was not found, so it is looked for.
    match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => {}
        _ => return done,
    }
    // What is left, one by one.
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let removed = if entry.file_type()?.is_dir() {
            remove_dir_all(&entry.path())
        } else {
            remove_file(&entry.path())
        };
        match removed {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    remove_dir(path)
}

fn by_any_spelling(path: &Path, remove: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
    let missing = match remove(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => error,
        done => return done,
    };
    let Ok(there) = fs::symlink_metadata(path) else {
        return Err(missing);
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err(missing);
    };
    for other in [name.nfc().collect::<String>(), name.nfd().collect()] {
        let at = path.with_file_name(&other);
        // Where the two spellings are two files, the other is not this one.
        let same = || fs::symlink_metadata(&at).is_ok_and(|other| is_same(&there, &other));
        if other != name && same() {
            match remove(&at) {
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                done => return done,
            }
        }
    }
    if fs::symlink_metadata(path).is_err() {
        return Err(missing);
    }
    // Not `NotFound`: that would be taken for deleted.
    Err(io::Error::other(
        "the volume lists this name and does not remove it",
    ))
}

#[cfg(unix)]
fn is_same(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

#[cfg(not(unix))]
fn is_same(_: &Metadata, _: &Metadata) -> bool {
    false
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::print_stderr)]
mod tests {
    use super::*;

    const TOGETHER: &str = "caf\u{e9}";
    const APART: &str = "cafe\u{301}";

    /// As exFAT on a Mac: only the stored spelling is removed. The names of
    /// a folder there are always listed apart.
    #[test]
    fn a_file_is_removed_by_the_spelling_that_is_stored() {
        for (stored, asked) in [(TOGETHER, APART), (APART, TOGETHER), (APART, APART)] {
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join(stored), "x").unwrap();
            let asked = dir.path().join(asked);
            if fs::symlink_metadata(&asked).is_err() {
                eprintln!("SKIPPED: two spellings are two files here");
                return;
            }
            let only_stored = |path: &Path| {
                if path.file_name().unwrap() == stored {
                    fs::remove_file(path)
                } else {
                    Err(ErrorKind::NotFound.into())
                }
            };
            by_any_spelling(&asked, only_stored).unwrap();
            assert!(!asked.exists());
            let again = by_any_spelling(&asked, only_stored).unwrap_err();
            assert_eq!(again.kind(), ErrorKind::NotFound);
        }
    }

    #[test]
    fn what_stays_is_not_said_to_be_gone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(TOGETHER);
        fs::write(&file, "x").unwrap();
        let error = by_any_spelling(&file, |_| Err(ErrorKind::NotFound.into())).unwrap_err();
        assert_ne!(error.kind(), ErrorKind::NotFound);
        assert!(file.exists());
    }

    /// Where the two spellings are two files, neither goes for the other.
    #[test]
    fn a_file_of_the_other_spelling_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (one, other) = (dir.path().join(TOGETHER), dir.path().join(APART));
        fs::write(&one, "one").unwrap();
        fs::write(&other, "other").unwrap();
        if fs::read(&one).unwrap() == b"other" {
            eprintln!("SKIPPED: the two spellings are one file here");
            return;
        }
        let refuses = |path: &Path| {
            if path == one {
                Err(ErrorKind::NotFound.into())
            } else {
                fs::remove_file(path)
            }
        };
        by_any_spelling(&one, refuses).unwrap_err();
        assert!(one.exists() && other.exists());
    }

    /// With `TMPDIR` on an exFAT drive this is the real thing.
    #[test]
    fn a_folder_with_accented_names_is_removed_whole() {
        let dir = tempfile::tempdir().unwrap();
        for name in [TOGETHER, APART] {
            let top = dir.path().join(format!("top {name}"));
            fs::create_dir_all(top.join(name).join("deep")).unwrap();
            // Nothing else beside it, so that only its own name can fail.
            fs::create_dir_all(top.join(format!("{name} 2")).join(name)).unwrap();
            fs::write(top.join(name).join(name).with_extension("txt"), "x").unwrap();
            fs::write(top.join(name).join("deep").join(name), "x").unwrap();
            remove_dir_all(&top).unwrap();
            assert!(!top.exists());
        }
    }
}
