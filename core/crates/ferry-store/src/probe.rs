//! A probe that works on any store, by using it (ARCHITECTURE §6.3).
//!
//! Some abilities vary by server or volume: whether names are
//! case-sensitive, how fine modified times are, whether an empty folder can
//! exist. A backend cannot know them from its type, so when a location is
//! added Ferry *tests* them and stores the answer. This module is that test,
//! written once against the [`Store`] interface so that every backend gets
//! it by writing
//!
//! ```ignore
//! async fn probe(&self) -> Result<ProbeReport> {
//!     ferry_store::probe::run(self).await
//! }
//! ```
//!
//! The probe works inside one scratch folder at the location's root, named
//! `.ferry-probe-<id>`, and removes it when done. It never touches anything
//! else. If the probe is interrupted the folder stays behind; it is hidden,
//! tiny, and safe to delete.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures_util::stream;
use tokio::sync::oneshot;

use crate::ability::{Ability, NameRules};
use crate::body::{Body, ByteRange};
use crate::entry::{EntryKind, Timestamp, Version};
use crate::error::{Error, ErrorKind, Result};
use crate::path::RelPath;
use crate::store::{ProbeCheck, ProbeOutcome, ProbeReport, Store, StoreExt, WriteOptions};
use crate::walk::remove_tree;

/// The prefix of every probe's scratch folder.
pub const SCRATCH_PREFIX: &str = ".ferry-probe-";

/// How long the atomic-write test waits for a `stat` made while a write is
/// held open. Only reached when the store serialises its calls.
const ATOMIC_WAIT: Duration = Duration::from_secs(5);

/// Tests what `store` can actually do. See the [module documentation](self).
///
/// # Errors
///
/// Only when the store cannot be reached at all (`Unreachable`, `Auth`,
/// `Locked`). A location that refuses writes is not an error: the report
/// says so and leaves the rest as declared.
pub async fn run(store: &dyn Store) -> Result<ProbeReport> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let unique = (nanos as u64)
        ^ (u64::from(std::process::id()) << 32)
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    run_in(store, &format!("{SCRATCH_PREFIX}{unique:016x}")).await
}

/// As [`run`], in a scratch folder with a name the caller chose (for tests
/// that must be reproducible to the byte).
///
/// # Errors
///
/// As [`run`].
pub async fn run_in(store: &dyn Store, scratch_name: &str) -> Result<ProbeReport> {
    let scratch = RelPath::root().join(scratch_name)?;
    let mut probe = Probe {
        store,
        report: ProbeReport::declared(store.abilities()),
        scratch,
    };
    // Reachable at all?
    store.stat(&RelPath::root()).await?;
    let outcome = probe.all().await;
    // Clean up whatever happened, and do not let a cleanup failure hide the
    // result.
    let _ = remove_tree(store, &probe.scratch).await;
    outcome?;
    Ok(probe.report)
}

struct Probe<'a> {
    store: &'a dyn Store,
    report: ProbeReport,
    scratch: RelPath,
}

/// A failure that says the location is out of reach, as opposed to one that
/// says something about what it can do.
fn fatal(error: &Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Unreachable | ErrorKind::Auth | ErrorKind::Locked | ErrorKind::Cancelled
    )
}

/// Turns a result into "did it work", passing on only failures that end
/// the probe.
fn worked<T>(result: Result<T>) -> Result<std::result::Result<T, Error>> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(error) if fatal(&error) => Err(error),
        Err(error) => Ok(Err(error)),
    }
}

impl Probe<'_> {
    fn at(&self, name: &str) -> RelPath {
        self.scratch.join_unchecked(name)
    }

    fn record(&mut self, ability: Ability, present: Option<bool>, note: impl Into<String>) {
        let outcome = match present {
            Some(true) => ProbeOutcome::Present,
            Some(false) => ProbeOutcome::Absent,
            None => ProbeOutcome::Untested,
        };
        let declared = self.store.abilities().has(ability);
        self.report
            .record(ProbeCheck::new(ability, declared, outcome, note));
    }

    async fn all(&mut self) -> Result<()> {
        let store = self.store;
        let file = self.at("probe.txt");

        // --- can it be written to at all? -------------------------------
        let first = match worked(store.write_bytes(&file, Bytes::from_static(b"ferry")).await)? {
            Ok(entry) => entry,
            Err(error) => {
                self.record(
                    Ability::Write,
                    Some(false),
                    format!("a write was refused: {error}"),
                );
                for ability in Ability::ALL {
                    if ability != Ability::Write && self.report.check(ability).is_none() {
                        self.record(ability, None, "the location could not be written to");
                    }
                }
                return Ok(());
            }
        };
        self.record(Ability::Write, Some(true), "wrote a small file");

        // --- what an entry carries ---------------------------------------
        let seen = worked(store.stat(&file).await)?.unwrap_or(first);
        self.record(
            Ability::ModifiedTimes,
            Some(seen.modified.is_some()),
            "looked at a new file",
        );
        self.record(
            Ability::VersionTags,
            Some(seen.version.is_some()),
            "looked at a new file",
        );
        self.record(
            Ability::StableIds,
            Some(seen.store_id.is_some()),
            "looked at a new file",
        );
        self.record(
            Ability::ContentHash,
            Some(seen.hash.is_some()),
            "looked at a new file",
        );

        // --- names --------------------------------------------------------
        let shouted = self.at("PROBE.TXT");
        let blind = worked(store.try_stat(&shouted).await)?
            .ok()
            .flatten()
            .is_some();
        self.record(
            Ability::CaseSensitive,
            Some(!blind),
            if blind {
                "probe.txt answered to PROBE.TXT"
            } else {
                "PROBE.TXT is not probe.txt"
            },
        );

        let composed = self.at("caf\u{e9}");
        let decomposed = self.at("cafe\u{301}");
        match worked(store.write_bytes(&composed, Bytes::from_static(b"x")).await)? {
            Ok(_) => {
                let one = worked(store.try_stat(&decomposed).await)?
                    .ok()
                    .flatten()
                    .is_some();
                self.record(
                    Ability::NormalizationSensitive,
                    Some(!one),
                    if one {
                        "a composed name answered to its decomposed form"
                    } else {
                        "composed and decomposed forms are different names"
                    },
                );
            }
            Err(error) => self.record(
                Ability::NormalizationSensitive,
                None,
                format!("could not write an accented name: {error}"),
            ),
        }
        self.names().await?;

        // --- modified times -----------------------------------------------
        self.modified(&file).await?;

        // --- ranges -------------------------------------------------------
        let range = worked(store.read_range(&file, ByteRange::new(1, 3)).await)?;
        self.record(
            Ability::RangeReads,
            Some(matches!(&range, Ok(bytes) if bytes.as_ref() == b"err")),
            "read bytes 1 to 3 of a five-byte file",
        );

        // --- preconditions ------------------------------------------------
        let again = worked(
            store
                .write(&file, Body::from("ferry"), WriteOptions::new().if_absent())
                .await,
        )?;
        self.record(
            Ability::WriteIfAbsent,
            Some(matches!(&again, Err(e) if e.kind() == ErrorKind::Conflict)),
            match &again {
                Ok(_) => "a write that required absence replaced a file".to_owned(),
                Err(error) => format!("a write that required absence over a file: {error}"),
            },
        );
        let stale = worked(
            store
                .write(
                    &file,
                    Body::from("ferry"),
                    WriteOptions::new().if_version(Version::new("ferry-probe-no-such-version")),
                )
                .await,
        )?;
        self.record(
            Ability::WriteIfVersion,
            Some(matches!(&stale, Err(e) if e.kind() == ErrorKind::Conflict)),
            match &stale {
                Ok(_) => "a write that required a wrong version replaced a file".to_owned(),
                Err(error) => format!("a write that required a wrong version: {error}"),
            },
        );

        // --- is a write visible before it is complete? ----------------------
        self.atomic_write().await?;

        // --- rename and copy ------------------------------------------------
        let renamed = self.at("renamed.txt");
        let rename = worked(store.rename(&file, &renamed).await)?;
        let moved = rename.is_ok()
            && worked(store.try_stat(&file).await)?
                .ok()
                .flatten()
                .is_none()
            && worked(store.try_stat(&renamed).await)?
                .ok()
                .flatten()
                .is_some();
        self.record(
            Ability::Rename,
            Some(moved),
            match &rename {
                Ok(_) => "renamed a file".to_owned(),
                Err(error) => format!("rename: {error}"),
            },
        );
        self.record(
            Ability::AtomicRename,
            if moved { None } else { Some(false) },
            "whether a rename is one step cannot be seen from outside",
        );
        let source = if moved { renamed } else { file };
        let copy = worked(store.copy(&source, &self.at("copied.txt")).await)?;
        self.record(
            Ability::Copy,
            Some(copy.is_ok()),
            match &copy {
                Ok(_) => "copied a file inside the store".to_owned(),
                Err(error) => format!("copy: {error}"),
            },
        );

        // --- empty folders ----------------------------------------------------
        let empty = self.at("empty");
        let made = worked(store.create_dir(&empty).await)?;
        let kept = made.is_ok()
            && matches!(
                worked(store.try_stat(&empty).await)?,
                Ok(Some(entry)) if entry.kind == EntryKind::Folder
            );
        self.record(
            Ability::EmptyFolders,
            Some(kept),
            if kept {
                "an empty folder stayed"
            } else {
                "an empty folder did not stay"
            },
        );

        // --- the optional calls ------------------------------------------------
        let usage = worked(store.usage().await)?;
        self.record(
            Ability::Usage,
            Some(matches!(&usage, Ok(u) if u.used.is_some() || u.available.is_some())),
            "asked for usage",
        );
        let feed = worked(store.changes(None).await)?;
        self.record(
            Ability::ChangeFeed,
            Some(feed.is_ok()),
            "asked for a change cursor",
        );
        Ok(())
    }

    /// Sets a time and reads it back, to learn whether times can be set and
    /// how finely they are kept.
    async fn modified(&mut self, file: &RelPath) -> Result<()> {
        // 2001-09-09T01:46:41.123Z: an odd second with milliseconds, so
        // that each coarser precision shows.
        let wanted = Timestamp::from_millis(1_000_000_001_123);
        let set = worked(self.store.set_modified(file, wanted).await)?;
        let got = match set {
            Ok(_) => worked(self.store.stat(file).await)?
                .ok()
                .and_then(|entry| entry.modified),
            Err(error) => {
                self.record(
                    Ability::SetModified,
                    Some(false),
                    format!("set_modified: {error}"),
                );
                return Ok(());
            }
        };
        let Some(got) = got else {
            self.record(
                Ability::SetModified,
                Some(false),
                "the time set did not come back",
            );
            return Ok(());
        };
        let off = got.as_millis().abs_diff(wanted.as_millis());
        let step = match off {
            0 => Some(1),
            1..=999 if got.as_millis() % 1_000 == 0 => Some(1_000),
            1..=2_000 if got.as_millis() % 2_000 == 0 => Some(2_000),
            // Kept, to some step this probe does not recognise.
            1..=2_000 => Some(2_000),
            _ => None,
        };
        match step {
            Some(step) => {
                self.report.abilities.modified_precision_ms = step;
                self.record(
                    Ability::SetModified,
                    Some(true),
                    format!("a time was set and came back to within {step} ms"),
                );
            }
            None => self.record(
                Ability::SetModified,
                Some(false),
                format!("a time was set and came back {off} ms off"),
            ),
        }
        Ok(())
    }

    /// Writes one name of each kind SPEC §6.5 lists, and tightens the name
    /// rules for each kind the store refuses or silently changes. Kinds the
    /// backend already declares forbidden are not tried.
    async fn names(&mut self) -> Result<()> {
        let declared = self.report.abilities.names;
        let mut rules = declared;
        type Tighten = fn(&mut NameRules);
        let trials: [(&str, bool, Tighten); 6] = [
            ("q?m", declared.forbid_reserved_characters, |r| {
                r.forbid_reserved_characters = true
            }),
            ("c:d", declared.forbid_reserved_characters, |r| {
                r.forbid_reserved_characters = true
            }),
            ("dot.", declared.forbid_trailing_dot_or_space, |r| {
                r.forbid_trailing_dot_or_space = true;
            }),
            ("space ", declared.forbid_trailing_dot_or_space, |r| {
                r.forbid_trailing_dot_or_space = true;
            }),
            ("aux", declared.forbid_reserved_names, |r| {
                r.forbid_reserved_names = true
            }),
            ("bell\u{7}", declared.forbid_control_characters, |r| {
                r.forbid_control_characters = true;
            }),
        ];
        let dir = self.at("names");
        let mut wrote = Vec::new();
        for (name, skip, tighten) in trials {
            if skip {
                continue;
            }
            let path = dir.join_unchecked(name);
            match worked(
                self.store
                    .write_bytes(&path, Bytes::from_static(b"n"))
                    .await,
            )? {
                Ok(_) => wrote.push((name, tighten)),
                Err(_) => tighten(&mut rules),
            }
        }
        if !wrote.is_empty() {
            // A store may accept a name and keep a different one (a server
            // that drops a trailing dot). Only the listing tells.
            let listed: Vec<String> = worked(self.store.list_all(&dir).await)?
                .unwrap_or_default()
                .iter()
                .map(|entry| entry.name().to_owned())
                .collect();
            for (name, tighten) in wrote {
                if !listed.iter().any(|kept| kept == name) {
                    tighten(&mut rules);
                }
            }
        }
        if rules != declared {
            self.report.notes.push(format!(
                "names: the store refused or altered names its backend declared it could hold; \
                 rules tightened from {declared:?} to {rules:?}"
            ));
        }
        self.report.abilities.names = rules;
        Ok(())
    }

    /// Holds a write open after its first chunk has been taken and looks
    /// for the file. Seeing it means writes are not atomic here.
    async fn atomic_write(&mut self) -> Result<()> {
        let path = self.at("partial.bin");
        let (reached_tx, reached_rx) = oneshot::channel::<()>();
        let (go_tx, go_rx) = oneshot::channel::<()>();
        // The body yields one chunk; when asked for the next (so the first
        // has been dealt with) it signals, and waits to be released.
        let body = Body::from_stream(stream::unfold(
            (0_u8, Some(reached_tx), Some(go_rx)),
            |(step, mut reached, mut go)| async move {
                match step {
                    0 => Some((Ok(Bytes::from_static(b"first half, ")), (1, reached, go))),
                    1 => {
                        if let Some(reached) = reached.take() {
                            let _ = reached.send(());
                        }
                        if let Some(go) = go.take() {
                            let _ = go.await;
                        }
                        Some((Ok(Bytes::from_static(b"second half")), (2, None, None)))
                    }
                    _ => None,
                }
            },
        ));
        let store = self.store;
        let write = store.write(&path, body, WriteOptions::new());
        let watch = async {
            let looked = if reached_rx.await.is_ok() {
                Some(tokio::time::timeout(ATOMIC_WAIT, store.try_stat(&path)).await)
            } else {
                // The body was dropped unread: the write failed early.
                None
            };
            let _ = go_tx.send(());
            looked
        };
        let (written, looked) = tokio::join!(write, watch);
        let written = worked(written)?;
        let verdict = match (written, looked) {
            (Err(error), _) => (None, format!("the test write failed: {error}")),
            (Ok(_), None) => (
                None,
                "the store never asked for the second chunk".to_owned(),
            ),
            (Ok(_), Some(Err(_))) => (
                None,
                "the store would not answer while a write was open (its calls are serialised)"
                    .to_owned(),
            ),
            (Ok(_), Some(Ok(seen))) => match worked(seen)? {
                Ok(Some(_)) => (Some(false), "a half-written file was visible".to_owned()),
                Ok(None) => (Some(true), "a half-written file was not visible".to_owned()),
                Err(error) => (None, format!("could not look during the write: {error}")),
            },
        };
        self.record(Ability::AtomicWrites, verdict.0, verdict.1);
        Ok(())
    }
}

/// A convenience for backends whose `probe` has nothing to test: the
/// declared abilities, with a note saying why.
#[must_use]
pub fn declared_only(store: &dyn Store, why: &str) -> ProbeReport {
    let mut report = ProbeReport::declared(store.abilities());
    report.notes.push(why.to_owned());
    report
}
