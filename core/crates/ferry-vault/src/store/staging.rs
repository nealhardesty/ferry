//! Writing an encrypted file so that it is under its name only when it is
//! whole (SPEC §10.4, "Write a file").
//!
//! A store without `AtomicWrites` (a device folder, an SMB share) shows a
//! file while it is being written and keeps what arrived when the write
//! is cut short. For an ordinary file that is a short file. For a vault's
//! it is worse: an encrypted file shorter than its header is not a file
//! at all, and a listing that meets one cannot say what is in the folder.
//! So on such a store the encrypted bytes go to a name beside the real
//! one, which is not a vault name, and are renamed into place when they
//! are all there:
//!
//! ```text
//! <stored name>.~tmp-<hex seconds>-<random>    being written
//! <stored name>.~old-<random>                  the file being replaced, for two renames
//! ```
//!
//! Neither ends in `.c9r` or `.c9s`, so neither is an entry of the vault:
//! Ferry does not list them, and the vault format gives every other
//! reader the same rule (SPEC §10.4, "What is not the vault's").
//!
//! What can be left behind, and who removes it:
//!
//! * a write that fails, or is dropped (a lock, a cancelled job), removes
//!   its own temporary file, from [`Scratch`]'s `Drop` when it must;
//! * a process killed in mid-write leaves the temporary file. A listing
//!   of the folder removes one more than a day old, by the time in its
//!   name, and deleting the folder removes any;
//! * a process killed between the two renames of a replacement leaves the
//!   old file under its `ferry-old` name and nothing under the real one.
//!   The next listing of the folder renames it back.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ferry_store::{Error, RelPath, Result, Store, StoreExt as _};

use super::errors::is_already_exists;

/// In the name of an encrypted file that is still being written.
const TEMP_INFIX: &str = ferry_store::own::TEMP_INFIX;

/// In the name of an encrypted file moved aside while its replacement is
/// renamed into place.
const BACKUP_INFIX: &str = ferry_store::own::BACKUP_INFIX;

/// How old a temporary file must be before a listing removes it. Nothing
/// writes one file for a day; SPEC §6.6 has the same age for a sync's.
const TEMP_MAX_AGE_SECS: u64 = 24 * 60 * 60;

/// What a name beside a vault's entries is, when it is one of these.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Own<'a> {
    /// A file being written, and when its write began (Unix seconds).
    Temp { started: Option<u64> },
    /// A replaced file waiting to be removed, and the stored name it had.
    Backup { original: &'a str },
}

impl<'a> Own<'a> {
    /// Classifies a name in a vault folder that is not a vault name.
    pub(super) fn classify(stored: &'a str) -> Option<Self> {
        if let Some((original, _)) = stored.rsplit_once(BACKUP_INFIX) {
            return (!original.is_empty()).then_some(Self::Backup { original });
        }
        let (original, tail) = stored.rsplit_once(TEMP_INFIX)?;
        if original.is_empty() {
            return None;
        }
        let started = tail
            .split_once('-')
            .and_then(|(secs, _)| u64::from_str_radix(secs, 16).ok());
        Some(Self::Temp { started })
    }

    /// Whether a temporary file is old enough that nothing is writing it.
    pub(super) fn is_stale(&self) -> bool {
        match self {
            Self::Temp {
                started: Some(started),
            } => now_secs().saturating_sub(*started) > TEMP_MAX_AGE_SECS,
            // A name of this shape with no time in it is not one this
            // code made; it is left for a person.
            _ => false,
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn random_tag() -> Result<String> {
    let mut bytes = [0_u8; 6];
    getrandom::fill(&mut bytes)
        .map_err(|_| Error::internal("the system's random source failed"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn beside(content: &RelPath, name: &str) -> Result<RelPath> {
    content.parent().unwrap_or_default().join(name)
}

/// The name a file at `content` is written under until it is whole.
pub(super) fn temp_path(content: &RelPath) -> Result<RelPath> {
    let name = format!(
        "{}{TEMP_INFIX}{:x}-{}",
        content.name(),
        now_secs(),
        random_tag()?
    );
    beside(content, &name)
}

fn backup_path(content: &RelPath) -> Result<RelPath> {
    let name = format!("{}{BACKUP_INFIX}{}", content.name(), random_tag()?);
    beside(content, &name)
}

/// The hidden files of one write, removed or put back whatever becomes
/// of it.
///
/// A write is a future, and a future can be dropped at any `await`: the
/// vault locks, a job is cancelled, a screen goes away. `Drop` then does
/// on the runtime what the write would have done itself.
pub(super) struct Scratch {
    inner: Arc<dyn Store>,
    /// The temporary file, while it exists and is not yet the file.
    temp: Option<RelPath>,
    /// The old file under its backup name, and the name it came from.
    backup: Option<(RelPath, RelPath)>,
}

impl Scratch {
    pub(super) fn new(inner: Arc<dyn Store>, temp: RelPath) -> Self {
        Self {
            inner,
            temp: Some(temp),
            backup: None,
        }
    }

    /// Renames the finished temporary file to `content`, replacing a file
    /// that is there. `Ok(None)` when something is there and `replace` is
    /// off, or when what is there is not a file.
    ///
    /// The store's `rename` refuses a taken name, so a replacement is
    /// three steps: the old file aside, the new one in, the old one gone.
    /// If the second fails the old file is put back.
    pub(super) async fn place(
        &mut self,
        content: &RelPath,
        replace: bool,
    ) -> Result<Option<ferry_store::Entry>> {
        let Some(temp) = self.temp.clone() else {
            return Err(Error::internal("a vault write was placed twice"));
        };
        // A listing that finds the old file aside puts it back (it cannot
        // tell this moment from a killed process), and then the new one
        // has nowhere to go: so the exchange is tried a few times.
        let mut last = None;
        for _ in 0..4 {
            match self.inner.rename(&temp, content).await {
                Ok(entry) => {
                    self.temp = None;
                    return Ok(Some(entry));
                }
                Err(error) if is_already_exists(&error) => {
                    if !replace {
                        return Ok(None);
                    }
                    last = Some(error);
                }
                Err(error) => return Err(error),
            }
            match self.inner.try_stat(content).await? {
                None => continue,
                Some(there) if !there.is_file() => return Ok(None),
                Some(_) => {}
            }
            let backup = backup_path(content)?;
            match self.inner.rename(content, &backup).await {
                Ok(_) => self.backup = Some((backup.clone(), content.clone())),
                Err(error) if error.is_not_found() => continue,
                Err(error) => return Err(error),
            }
            match self.inner.rename(&temp, content).await {
                Ok(entry) => {
                    self.temp = None;
                    self.backup = None;
                    // The file is whole under its name. If this fails the
                    // next listing removes the old one.
                    let _ = self.inner.delete(&backup).await;
                    return Ok(Some(entry));
                }
                Err(error) => {
                    self.put_back().await;
                    if !is_already_exists(&error) {
                        return Err(error);
                    }
                    last = Some(error);
                }
            }
        }
        Err(last.unwrap_or_else(|| Error::internal("a vault write could not be placed")))
    }

    /// Puts the old file back under its name, if it is aside.
    async fn put_back(&mut self) {
        if let Some((backup, content)) = self.backup.take() {
            restore(self.inner.as_ref(), &backup, &content).await;
        }
    }

    /// Removes what the write left, after it failed.
    pub(super) async fn clean(&mut self) {
        self.put_back().await;
        if let Some(temp) = self.temp.take() {
            let _ = self.inner.delete(&temp).await;
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.temp.is_none() && self.backup.is_none() {
            return;
        }
        let (inner, temp, backup) = (
            Arc::clone(&self.inner),
            self.temp.take(),
            self.backup.take(),
        );
        // Without a runtime nothing can be done here; the listing's
        // repair and the day-old rule do it later.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Some((backup, content)) = backup {
                    restore(inner.as_ref(), &backup, &content).await;
                }
                if let Some(temp) = temp {
                    let _ = inner.delete(&temp).await;
                }
            });
        }
    }
}

/// Renames a replaced file back to its name. When the name is taken (the
/// replacement did arrive) the old file is what was to be removed.
pub(super) async fn restore(inner: &dyn Store, backup: &RelPath, content: &RelPath) -> bool {
    match inner.rename(backup, content).await {
        Ok(_) => true,
        Err(error) if is_already_exists(&error) => {
            let _ = inner.delete(backup).await;
            false
        }
        Err(_) => false,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn names_are_told_apart_and_none_is_a_vault_name() {
        let content = RelPath::new("d/AB/CDEF/abc.c9r").unwrap();
        let temp = temp_path(&content).unwrap();
        assert_eq!(temp.parent().unwrap().as_str(), "d/AB/CDEF");
        assert!(temp.name().starts_with("abc.c9r.~tmp-"));
        assert!(!temp.name().ends_with(".c9r") && !temp.name().ends_with(".c9s"));
        let Some(Own::Temp { started: Some(at) }) = Own::classify(temp.name()) else {
            panic!("{temp:?}");
        };
        assert!(now_secs() - at < 60);
        assert!(!Own::classify(temp.name()).unwrap().is_stale());

        let old = format!("abc.c9r{TEMP_INFIX}{:x}-00", now_secs() - 2 * 86_400);
        assert!(Own::classify(&old).unwrap().is_stale());
        // No time in it: not ours to judge.
        let odd = Own::classify("abc.c9r.~tmp-job7").unwrap();
        assert_eq!(odd, Own::Temp { started: None });
        assert!(!odd.is_stale());

        let backup = backup_path(&content).unwrap();
        assert_eq!(
            Own::classify(backup.name()),
            Some(Own::Backup {
                original: "abc.c9r"
            })
        );
        assert!(!backup.name().ends_with(".c9r"));
        assert_eq!(Own::classify("abc.c9r"), None);
        assert_eq!(Own::classify(".DS_Store"), None);
        assert_eq!(Own::classify(".~old-1"), None);
    }

    #[test]
    fn the_longest_stored_name_still_fits_with_either_suffix() {
        // SPEC §10.4: a stored name is at most 220 characters, or it is
        // shortened to a 32-character hash; no common file system holds
        // more than 255.
        let longest = format!("d/AB/CD/{}.c9r", "a".repeat(216));
        let content = RelPath::new(&longest).unwrap();
        assert!(temp_path(&content).unwrap().name().len() <= 255);
        assert!(backup_path(&content).unwrap().name().len() <= 255);
    }
}
