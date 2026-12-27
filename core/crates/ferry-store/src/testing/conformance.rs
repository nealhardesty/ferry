//! The conformance suite: what it means to be a store.
//!
//! A backend is correct when it passes this suite (ARCHITECTURE §7.7). The
//! suite exercises every operation of the interface, checks every declared
//! [`Ability`] against what the store really does, and checks that failures
//! come back as the right [`ErrorKind`] with the right [`Reason`]. It runs
//! against anything that implements [`Store`], through the interface alone,
//! so one line judges a new backend:
//!
//! ```ignore
//! ferry_store::testing::conformance::run(&store).await.assert_passed();
//! ```
//!
//! It works inside one scratch folder at the location root,
//! `ferry-conformance-<id>`, and removes it afterwards; nothing else in the
//! location is touched, apart from the store's own probe, which keeps to its
//! own scratch folder. It is still a test: point it at a location made for
//! the purpose.
//!
//! The suite reads the store's declared abilities and adapts. Where an
//! ability is declared, the behaviour must be there; where it is not, the
//! matching call must fail as `Unsupported` with
//! [`Reason::MissingAbility`], and the entry field must be empty. A store
//! may therefore not *under*-declare either: the engine chooses its method
//! from the flags, and a flag that is wrong in either direction sends it
//! down the wrong path.
//!
//! For abilities that vary by server or volume, declare what the probe
//! found before running the suite: construct the backend, call
//! [`Store::probe`], give the backend the probed abilities, then run.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures_util::future::join_all;
use futures_util::{StreamExt, stream};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use crate::ability::{Abilities, Ability};
use crate::body::{Body, ByteRange, collect_bytes};
use crate::entry::{Entry, EntryKind, HashAlgorithm, Timestamp, Version};
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::path::RelPath;
use crate::store::{Change, ProbeOutcome, Store, StoreExt, WriteOptions};
use crate::walk::remove_tree;

/// The prefix of the suite's scratch folder.
pub const SCRATCH_PREFIX: &str = "ferry-conformance-";

/// How one check ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The store behaved as the contract says.
    Passed,
    /// The check does not apply to this store, and why.
    Skipped(String),
    /// The store broke the contract, and how.
    Failed(String),
}

/// One check and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    /// The check's name.
    pub name: &'static str,
    /// How it ended.
    pub outcome: Outcome,
}

/// The result of running the suite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The abilities the store declared, which the suite held it to.
    pub abilities: Abilities,
    /// Every check, in the order it ran.
    pub results: Vec<CheckResult>,
}

impl Report {
    /// The checks that failed.
    pub fn failures(&self) -> impl Iterator<Item = &CheckResult> {
        self.results
            .iter()
            .filter(|result| matches!(result.outcome, Outcome::Failed(_)))
    }

    /// The checks that did not apply.
    pub fn skipped(&self) -> impl Iterator<Item = &CheckResult> {
        self.results
            .iter()
            .filter(|result| matches!(result.outcome, Outcome::Skipped(_)))
    }

    /// How many checks passed.
    #[must_use]
    pub fn passed(&self) -> usize {
        self.results
            .iter()
            .filter(|result| result.outcome == Outcome::Passed)
            .count()
    }

    /// Whether no check failed.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.failures().next().is_none()
    }

    /// Whether the named check failed. For tests of the suite itself.
    #[must_use]
    pub fn failed(&self, name: &str) -> bool {
        self.failures().any(|result| result.name == name)
    }

    /// Panics, listing every failure, unless every check passed or was
    /// skipped. The one line a backend's test ends with.
    ///
    /// # Panics
    ///
    /// When any check failed.
    #[track_caller]
    pub fn assert_passed(&self) {
        assert!(self.is_ok(), "the store does not conform:\n{self}");
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for result in &self.results {
            match &result.outcome {
                Outcome::Passed => {}
                Outcome::Skipped(why) => writeln!(f, "  skip  {}: {why}", result.name)?,
                Outcome::Failed(why) => writeln!(f, "  FAIL  {}: {why}", result.name)?,
            }
        }
        write!(
            f,
            "{} passed, {} skipped, {} failed",
            self.passed(),
            self.skipped().count(),
            self.failures().count()
        )
    }
}

/// Runs the whole suite against `store`. See the
/// [module documentation](self).
pub async fn run(store: &dyn Store) -> Report {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let unique = (nanos as u64)
        ^ (u64::from(std::process::id()) << 32)
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let base = RelPath::root().join_unchecked(&format!("{SCRATCH_PREFIX}{unique:016x}"));
    run_in(store, &base).await
}

/// As [`run`], inside a folder the caller chose. The folder is removed
/// afterwards.
pub async fn run_in(store: &dyn Store, base: &RelPath) -> Report {
    let mut suite = Suite {
        store,
        base: base.clone(),
        report: Report {
            abilities: store.abilities(),
            results: Vec::new(),
        },
    };
    suite.all().await;
    let _ = remove_tree(store, base).await;
    suite.report
}

struct Suite<'a> {
    store: &'a dyn Store,
    base: RelPath,
    report: Report,
}

/// Why a check stopped early.
enum Stop {
    Skip(String),
    Fail(String),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Self::Fail(format!("unexpected error: {error}"))
    }
}

type Check = std::result::Result<(), Stop>;

macro_rules! ensure {
    ($cond:expr, $($arg:tt)+) => {
        if !$cond {
            return Err(Stop::Fail(format!($($arg)+)));
        }
    };
}

macro_rules! ensure_eq {
    ($got:expr, $want:expr, $($arg:tt)+) => {
        match (&$got, &$want) {
            (got, want) => {
                if got != want {
                    return Err(Stop::Fail(format!(
                        "{}: got {:?}, expected {:?}",
                        format!($($arg)+),
                        got,
                        want
                    )));
                }
            }
        }
    };
}

macro_rules! skip {
    ($($arg:tt)+) => {
        return Err(Stop::Skip(format!($($arg)+)))
    };
}

/// What one check works with: the store, its own folder, and the store's
/// declared abilities.
struct Ctx<'a> {
    store: &'a dyn Store,
    dir: RelPath,
    can: Abilities,
}

impl Ctx<'_> {
    /// A path inside this check's folder.
    fn p(&self, rel: &str) -> RelPath {
        match RelPath::new(rel) {
            Ok(rel) => self.dir.join_path(&rel),
            Err(_) => self.dir.clone(),
        }
    }

    fn has(&self, ability: Ability) -> bool {
        self.can.has(ability)
    }

    fn need_write(&self) -> Check {
        if self.has(Ability::Write) {
            Ok(())
        } else {
            skip!("the location is read-only")
        }
    }

    async fn put(&self, rel: &str, content: &'static str) -> Result<Entry> {
        self.store
            .write_bytes(&self.p(rel), Bytes::from_static(content.as_bytes()))
            .await
    }

    async fn text(&self, rel: &str) -> Result<String> {
        let bytes = self.store.read_all(&self.p(rel)).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn names(&self, rel: &str) -> Result<BTreeSet<String>> {
        Ok(self
            .store
            .list_all(&self.p(rel))
            .await?
            .into_iter()
            .map(|entry| entry.name().to_owned())
            .collect())
    }

    /// The step, in milliseconds, within which a time the store was asked
    /// to keep must come back.
    fn step(&self) -> u64 {
        u64::from(self.can.modified_precision_ms.max(1))
    }
}

/// Requires `result` to be an error of `kind`, with `reason` when one is
/// given.
fn refused<T: fmt::Debug>(
    result: Result<T>,
    kind: ErrorKind,
    reason: Option<Reason>,
    what: &str,
) -> Check {
    match result {
        Ok(value) => Err(Stop::Fail(format!(
            "{what}: expected {kind}{}, but it succeeded with {value:?}",
            reason.map(|r| format!("/{}", r.code())).unwrap_or_default()
        ))),
        Err(error) => {
            ensure!(error.kind() == kind, "{what}: expected {kind}, got {error}");
            if let Some(reason) = reason {
                ensure!(
                    error.reason() == Some(reason),
                    "{what}: expected reason {}, got {error}",
                    reason.code()
                );
            }
            Ok(())
        }
    }
}

fn missing_ability<T: fmt::Debug>(result: Result<T>, what: &str) -> Check {
    refused(
        result,
        ErrorKind::Unsupported,
        Some(Reason::MissingAbility),
        what,
    )
}

/// A body of `chunks` pieces that reports, through `reached`, when the
/// store asks for the piece after the first, and then waits on `go`. With
/// `go` never sent, the body never ends.
fn held_body(
    first: &'static [u8],
    second: &'static [u8],
) -> (Body, oneshot::Receiver<()>, oneshot::Sender<()>) {
    let (reached_tx, reached_rx) = oneshot::channel::<()>();
    let (go_tx, go_rx) = oneshot::channel::<()>();
    let body = Body::from_stream(stream::unfold(
        (0_u8, Some(reached_tx), Some(go_rx)),
        move |(step, mut reached, mut go)| async move {
            match step {
                0 => Some((Ok(Bytes::from_static(first)), (1, reached, go))),
                1 => {
                    if let Some(reached) = reached.take() {
                        let _ = reached.send(());
                    }
                    let released = match go.take() {
                        Some(go) => go.await.is_ok(),
                        None => false,
                    };
                    if !released {
                        // Never released: hold the write open for ever.
                        std::future::pending::<()>().await;
                    }
                    Some((Ok(Bytes::from_static(second)), (2, None, None)))
                }
                _ => None,
            }
        },
    ));
    (body, reached_rx, go_tx)
}

macro_rules! checks {
    ($suite:expr; $($name:ident),+ $(,)?) => {
        $(
            {
                let ctx = Ctx {
                    store: $suite.store,
                    dir: $suite.base.join_unchecked(stringify!($name)),
                    can: $suite.report.abilities,
                };
                let outcome = match $name(&ctx).await {
                    Ok(()) => Outcome::Passed,
                    Err(Stop::Skip(why)) => Outcome::Skipped(why),
                    Err(Stop::Fail(why)) => Outcome::Failed(why),
                };
                $suite.report.results.push(CheckResult { name: stringify!($name), outcome });
                let _ = remove_tree($suite.store, &ctx.dir).await;
            }
        )+
    };
}

impl Suite<'_> {
    async fn all(&mut self) {
        checks!(self;
            abilities_are_coherent,
            root_is_a_folder,
            read_only_location_refuses_changes,
            write_then_read_round_trips,
            write_empty_file,
            write_creates_missing_parents,
            write_replaces_a_file,
            write_streams_many_chunks,
            write_checks_expected_size,
            write_onto_a_folder_is_refused,
            write_below_a_file_is_refused,
            write_sets_the_modified_time,
            write_if_absent,
            write_if_version,
            write_passes_on_a_failing_body,
            write_is_atomic_where_declared,
            dropping_a_write_cancels_it,
            read_ranges,
            read_missing_and_folder,
            stat_missing_is_not_found,
            list_shows_direct_children_only,
            list_missing_and_file,
            list_can_be_dropped_early,
            walk_yields_everything_parents_first,
            walk_missing_is_not_found,
            create_dir_makes_parents_and_repeats,
            create_dir_over_a_file_is_refused,
            folders_exist_only_while_full_where_declared,
            delete_file_and_empty_folder,
            delete_missing_and_non_empty,
            rename_moves_a_file,
            rename_refuses_an_existing_destination,
            rename_moves_a_folder_with_its_contents,
            rename_into_itself_is_refused,
            rename_can_change_only_the_case,
            copy_duplicates_a_file,
            copy_refusals,
            set_modified_sets_the_time,
            modified_times_are_present_where_declared,
            version_tags_follow_content,
            stable_ids_survive_rename,
            content_hashes_are_true,
            case_sensitivity_is_as_declared,
            normalization_is_as_declared,
            names_are_kept_as_written,
            deep_paths_work,
            concurrent_calls_do_not_interfere,
            change_feed_reports_changes,
            usage_reports_numbers,
            errors_name_their_path,
            probe_agrees_with_the_declaration,
        );
    }
}

// ---------------------------------------------------------------------------
// The checks. Each gets a folder of its own, which may not exist yet.
// ---------------------------------------------------------------------------

async fn abilities_are_coherent(ctx: &Ctx<'_>) -> Check {
    ensure!(
        ctx.can.is_coherent(),
        "the declaration has an ability without the one it rests on: {:?} should be {:?}",
        ctx.can,
        ctx.can.coherent()
    );
    ensure_eq!(
        ctx.store.abilities(),
        ctx.can,
        "the declaration, asked twice"
    );
    Ok(())
}

async fn root_is_a_folder(ctx: &Ctx<'_>) -> Check {
    let root = ctx.store.stat(&RelPath::root()).await?;
    ensure_eq!(root.kind, EntryKind::Folder, "the root's kind");
    ensure!(
        root.path.is_root(),
        "the root's path is {:?}, not empty",
        root.path
    );
    // Listing the root works, whatever is in it.
    let mut listing = ctx.store.list(&RelPath::root()).await?;
    if let Some(first) = listing.next().await {
        let first = first?;
        ensure_eq!(
            first.path.depth(),
            1,
            "an entry of the root is one level down"
        );
    }
    Ok(())
}

async fn read_only_location_refuses_changes(ctx: &Ctx<'_>) -> Check {
    if ctx.has(Ability::Write) {
        skip!("the location is writable");
    }
    let path = ctx.p("a.txt");
    refused(
        ctx.put("a.txt", "x").await,
        ErrorKind::Permission,
        None,
        "write",
    )?;
    refused(
        ctx.store.create_dir(&ctx.p("d")).await,
        ErrorKind::Permission,
        None,
        "create_dir",
    )?;
    let gone = ctx.store.delete(&path).await;
    ensure!(
        matches!(&gone, Err(e) if matches!(e.kind(), ErrorKind::Permission | ErrorKind::NotFound)),
        "delete on a read-only location: {gone:?}"
    );
    Ok(())
}

async fn write_then_read_round_trips(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let path = ctx.p("hello.txt");
    let written = ctx.put("hello.txt", "hello, ferry").await?;
    ensure_eq!(written.path, path, "the returned entry's path");
    ensure_eq!(written.kind, EntryKind::File, "the returned entry's kind");
    ensure_eq!(written.size, Some(12), "the returned entry's size");
    ensure_eq!(written.name(), "hello.txt", "the returned entry's name");
    ensure_eq!(
        ctx.text("hello.txt").await?,
        "hello, ferry",
        "the content read back"
    );

    // "The returned entry is what stat would return at that moment."
    let seen = ctx.store.stat(&path).await?;
    ensure_eq!(seen.kind, written.kind, "stat's kind against write's");
    ensure_eq!(seen.size, written.size, "stat's size against write's");
    ensure_eq!(
        seen.modified,
        written.modified,
        "stat's modified against write's"
    );
    ensure_eq!(
        seen.version,
        written.version,
        "stat's version against write's"
    );
    ensure_eq!(
        seen.store_id,
        written.store_id,
        "stat's store_id against write's"
    );
    ensure_eq!(seen.hash, written.hash, "stat's hash against write's");
    Ok(())
}

async fn write_empty_file(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let path = ctx.p("empty");
    let written = ctx
        .store
        .write(&path, Body::empty(), WriteOptions::new().expect_size(0))
        .await?;
    ensure_eq!(written.size, Some(0), "an empty file's size");
    ensure_eq!(
        ctx.store.read_all(&path).await?.len(),
        0,
        "an empty file's content length"
    );
    ensure_eq!(
        ctx.store.stat(&path).await?.kind,
        EntryKind::File,
        "an empty file's kind"
    );
    Ok(())
}

async fn write_creates_missing_parents(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("a/b/c/deep.txt", "x").await?;
    for folder in ["a", "a/b", "a/b/c"] {
        let entry = ctx.store.stat(&ctx.p(folder)).await?;
        ensure_eq!(
            entry.kind,
            EntryKind::Folder,
            "{folder} after a write below it"
        );
        ensure_eq!(entry.size, None, "a folder has no size");
    }
    ensure_eq!(
        ctx.text("a/b/c/deep.txt").await?,
        "x",
        "the file below new folders"
    );
    Ok(())
}

async fn write_replaces_a_file(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let first = ctx.put("f.txt", "the first, longer content").await?;
    let second = ctx.put("f.txt", "second").await?;
    ensure_eq!(second.size, Some(6), "the size after replacing");
    ensure_eq!(
        ctx.text("f.txt").await?,
        "second",
        "the content after replacing"
    );
    ensure_eq!(ctx.names("").await?.len(), 1, "replacing leaves one entry");
    if ctx.has(Ability::VersionTags) {
        ensure!(
            first.version != second.version,
            "the version did not change with the content"
        );
    }
    Ok(())
}

async fn write_streams_many_chunks(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    // 300 KiB in uneven pieces, with an empty piece among them.
    let total: usize = 300 * 1024;
    let pattern = |i: usize| (i % 251) as u8;
    let whole: Vec<u8> = (0..total).map(pattern).collect();
    let mut chunks = Vec::new();
    let mut at = 0;
    let mut size = 1;
    while at < total {
        let end = (at + size).min(total);
        chunks.push(Bytes::copy_from_slice(&whole[at..end]));
        if chunks.len() == 3 {
            chunks.push(Bytes::new());
        }
        at = end;
        size = (size * 3 + 1).min(7 * 1024 + 13);
    }
    let path = ctx.p("big.bin");
    let body = Body::from_stream(stream::iter(chunks.into_iter().map(Ok)));
    let options = WriteOptions::new().expect_size(total as u64);
    let written = ctx.store.write(&path, body, options).await?;
    ensure_eq!(
        written.size,
        Some(total as u64),
        "the size of a streamed file"
    );

    // Read back as a stream, without assuming how it is chunked.
    let mut stream = ctx.store.read(&path, None).await?;
    let mut seen = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        for (i, byte) in chunk.iter().enumerate() {
            ensure!(
                *byte == pattern(seen + i),
                "byte {} came back wrong",
                seen + i
            );
        }
        seen += chunk.len();
    }
    ensure_eq!(seen, total, "the number of bytes read back");
    Ok(())
}

async fn write_checks_expected_size(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let size_mismatch = Some(Reason::SizeMismatch);
    let short = ctx.p("short.txt");
    let result = ctx
        .store
        .write(
            &short,
            Body::from("abc"),
            WriteOptions::new().expect_size(5),
        )
        .await;
    refused(
        result,
        ErrorKind::Corrupt,
        size_mismatch,
        "a body shorter than promised",
    )?;
    let long = ctx.p("long.txt");
    let result = ctx
        .store
        .write(
            &long,
            Body::from("abcdef"),
            WriteOptions::new().expect_size(5),
        )
        .await;
    refused(
        result,
        ErrorKind::Corrupt,
        size_mismatch,
        "a body longer than promised",
    )?;

    ctx.put("kept.txt", "original").await?;
    let kept = ctx.p("kept.txt");
    let result = ctx
        .store
        .write(&kept, Body::from("xy"), WriteOptions::new().expect_size(9))
        .await;
    refused(
        result,
        ErrorKind::Corrupt,
        size_mismatch,
        "a wrong-sized replacement",
    )?;

    if ctx.has(Ability::AtomicWrites) {
        ensure!(
            !ctx.store.exists(&short).await?,
            "a failed atomic write left a file behind"
        );
        ensure!(
            !ctx.store.exists(&long).await?,
            "a failed atomic write left a file behind"
        );
        ensure_eq!(
            ctx.text("kept.txt").await?,
            "original",
            "the file a failed write would replace"
        );
    }
    let exact = ctx
        .store
        .write(
            &short,
            Body::from("abcde"),
            WriteOptions::new().expect_size(5),
        )
        .await?;
    ensure_eq!(exact.size, Some(5), "a body of exactly the promised size");
    Ok(())
}

async fn write_onto_a_folder_is_refused(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("folder/inside.txt", "x").await?;
    refused(
        ctx.put("folder", "y").await,
        ErrorKind::Conflict,
        Some(Reason::IsAFolder),
        "writing a file where a folder is",
    )?;
    ensure_eq!(
        ctx.text("folder/inside.txt").await?,
        "x",
        "the folder's content afterwards"
    );
    Ok(())
}

async fn write_below_a_file_is_refused(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("file", "x").await?;
    refused(
        ctx.put("file/below.txt", "y").await,
        ErrorKind::Conflict,
        Some(Reason::NotAFolder),
        "writing below a file",
    )?;
    refused(
        ctx.put("file/a/b/below.txt", "y").await,
        ErrorKind::Conflict,
        Some(Reason::NotAFolder),
        "writing far below a file",
    )?;
    ensure_eq!(ctx.text("file").await?, "x", "the file afterwards");
    Ok(())
}

async fn write_sets_the_modified_time(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let path = ctx.p("timed.txt");
    // 2020-02-02T02:02:02.468Z.
    let wanted = Timestamp::from_millis(1_580_608_922_468);
    let result = ctx
        .store
        .write(&path, Body::from("x"), WriteOptions::new().modified(wanted))
        .await;
    if !ctx.has(Ability::SetModified) {
        return missing_ability(result, "a write that sets a time, without SetModified");
    }
    let written = result?;
    let Some(got) = written.modified else {
        return Err(Stop::Fail(
            "the written entry has no modified time".to_owned(),
        ));
    };
    let off = got.as_millis().abs_diff(wanted.as_millis());
    ensure!(
        off < ctx.step(),
        "asked for {wanted:?}, got {got:?}: {off} ms off, step {}",
        ctx.step()
    );
    ensure_eq!(
        ctx.store.stat(&path).await?.modified,
        Some(got),
        "stat's time after the write"
    );
    Ok(())
}

async fn write_if_absent(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let path = ctx.p("once.txt");
    let options = || WriteOptions::new().if_absent();
    let first = ctx.store.write(&path, Body::from("first"), options()).await;
    if !ctx.has(Ability::WriteIfAbsent) {
        return missing_ability(
            first,
            "a write that requires absence, without WriteIfAbsent",
        );
    }
    first?;
    refused(
        ctx.store
            .write(&path, Body::from("second"), options())
            .await,
        ErrorKind::Conflict,
        Some(Reason::AlreadyExists),
        "a write that requires absence, over a file",
    )?;
    ensure_eq!(
        ctx.text("once.txt").await?,
        "first",
        "the content after the refused write"
    );
    Ok(())
}

async fn write_if_version(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let path = ctx.p("versioned.txt");
    let first = ctx.put("versioned.txt", "one").await?;
    if !ctx.has(Ability::WriteIfVersion) {
        let options = WriteOptions::new().if_version(Version::new("anything"));
        let result = ctx.store.write(&path, Body::from("two"), options).await;
        return missing_ability(
            result,
            "a write that requires a version, without WriteIfVersion",
        );
    }
    let Some(version) = first.version else {
        return Err(Stop::Fail(
            "WriteIfVersion is declared but entries have no version".into(),
        ));
    };
    let second = ctx
        .store
        .write(
            &path,
            Body::from("two"),
            WriteOptions::new().if_version(version.clone()),
        )
        .await?;
    ensure_eq!(
        ctx.text("versioned.txt").await?,
        "two",
        "the content after a matching write"
    );
    ensure!(
        second.version.as_ref() != Some(&version),
        "the version did not move on"
    );
    let mismatch = Some(Reason::VersionMismatch);
    refused(
        ctx.store
            .write(
                &path,
                Body::from("three"),
                WriteOptions::new().if_version(version.clone()),
            )
            .await,
        ErrorKind::Conflict,
        mismatch,
        "a write that requires a version that has been replaced",
    )?;
    ensure_eq!(
        ctx.text("versioned.txt").await?,
        "two",
        "the content after the refused write"
    );
    refused(
        ctx.store
            .write(
                &ctx.p("never-existed.txt"),
                Body::from("x"),
                WriteOptions::new().if_version(version),
            )
            .await,
        ErrorKind::Conflict,
        mismatch,
        "a write that requires a version of a file that is not there",
    )?;
    Ok(())
}

async fn write_passes_on_a_failing_body(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("target.txt", "before").await?;
    let path = ctx.p("target.txt");
    let body = Body::from_stream(stream::iter([
        Ok(Bytes::from_static(b"partial ")),
        Err(Error::unreachable("the source went away")),
    ]));
    let result = ctx.store.write(&path, body, WriteOptions::new()).await;
    refused(
        result,
        ErrorKind::Unreachable,
        None,
        "a write whose body fails",
    )?;
    if ctx.has(Ability::AtomicWrites) {
        ensure_eq!(
            ctx.text("target.txt").await?,
            "before",
            "the file after a failed atomic write"
        );
    }
    // Either way the store is still usable and the path can be rewritten.
    ctx.put("target.txt", "after").await?;
    ensure_eq!(
        ctx.text("target.txt").await?,
        "after",
        "the file after a later write"
    );
    Ok(())
}

async fn write_is_atomic_where_declared(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    if !ctx.has(Ability::AtomicWrites) {
        skip!("the store does not declare atomic writes");
    }
    ctx.put("swap.txt", "old content").await?;
    let path = ctx.p("swap.txt");
    let fresh = ctx.p("fresh.txt");
    for (target, before) in [(&path, Some("old content")), (&fresh, None)] {
        let (body, reached, go) = held_body(b"new ", b"content");
        let write = ctx.store.write(target, body, WriteOptions::new());
        let look = async {
            let seen = if reached.await.is_ok() {
                let read = async {
                    match ctx.store.read_all(target).await {
                        Ok(bytes) => Ok(Some(bytes)),
                        Err(error) if error.is_not_found() => Ok(None),
                        Err(error) => Err(error),
                    }
                };
                Some(tokio::time::timeout(Duration::from_secs(5), read).await)
            } else {
                None
            };
            let _ = go.send(());
            seen
        };
        let (written, seen) = tokio::join!(write, look);
        written?;
        match seen {
            None => skip!("the store never asked for a second chunk"),
            Some(Err(_)) => skip!("the store serialises its calls, so a write cannot be watched"),
            Some(Ok(during)) => {
                let during = during?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
                ensure_eq!(
                    during.as_deref(),
                    before,
                    "what a reader saw while a write to {target:?} was half done"
                );
            }
        }
        let after = ctx.store.read_all(target).await?;
        ensure_eq!(
            after.as_ref(),
            b"new content",
            "the file once the write finished"
        );
    }
    Ok(())
}

async fn dropping_a_write_cancels_it(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let path = ctx.p("abandoned.txt");
    let (body, reached, go) = held_body(b"never ", b"finished");
    {
        let write = ctx.store.write(&path, body, WriteOptions::new());
        tokio::pin!(write);
        tokio::select! {
            biased;
            result = &mut write => {
                return Err(Stop::Fail(format!("a write with an unfinished body returned {result:?}")));
            }
            _ = reached => {}
        }
        // The write future is dropped here, mid-transfer.
    }
    drop(go);
    if ctx.has(Ability::AtomicWrites) {
        ensure!(
            !ctx.store.exists(&path).await?,
            "a dropped write left a file behind on a store with atomic writes"
        );
    }
    // The store must still work, on this very path.
    ctx.put("abandoned.txt", "written again").await?;
    ensure_eq!(
        ctx.text("abandoned.txt").await?,
        "written again",
        "a write after a dropped one"
    );
    Ok(())
}

async fn read_ranges(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("digits", "0123456789").await?;
    let path = ctx.p("digits");
    if !ctx.has(Ability::RangeReads) {
        return missing_ability(
            ctx.store.read_range(&path, ByteRange::new(2, 3)).await,
            "a ranged read, without RangeReads",
        );
    }
    let cases: [(ByteRange, &str); 8] = [
        (ByteRange::new(0, 10), "0123456789"),
        (ByteRange::new(2, 3), "234"),
        (ByteRange::new(9, 1), "9"),
        (ByteRange::new(7, 100), "789"),
        (ByteRange::from_offset(4), "456789"),
        (ByteRange::from_offset(10), ""),
        (ByteRange::new(50, 5), ""),
        (ByteRange::new(3, 0), ""),
    ];
    for (range, want) in cases {
        let got = ctx.store.read_range(&path, range).await?;
        ensure_eq!(String::from_utf8_lossy(&got), want, "reading {range:?}");
    }
    Ok(())
}

async fn read_missing_and_folder(ctx: &Ctx<'_>) -> Check {
    let missing = ctx
        .store
        .read(&ctx.p("nothing-here"), None)
        .await
        .map(|_| "a stream");
    refused(missing, ErrorKind::NotFound, None, "reading a missing file")?;
    ctx.need_write()?;
    ctx.put("folder/f", "x").await?;
    let folder = ctx
        .store
        .read(&ctx.p("folder"), None)
        .await
        .map(|_| "a stream");
    refused(
        folder,
        ErrorKind::Conflict,
        Some(Reason::IsAFolder),
        "reading a folder",
    )?;
    let below = ctx
        .store
        .read(&ctx.p("folder/f/below"), None)
        .await
        .map(|_| "a stream");
    refused(below, ErrorKind::NotFound, None, "reading below a file")?;
    Ok(())
}

async fn stat_missing_is_not_found(ctx: &Ctx<'_>) -> Check {
    refused(
        ctx.store.stat(&ctx.p("nope")).await,
        ErrorKind::NotFound,
        None,
        "stat of nothing",
    )?;
    refused(
        ctx.store.stat(&ctx.p("no/such/folder/or/file")).await,
        ErrorKind::NotFound,
        None,
        "stat below nothing",
    )?;
    ensure_eq!(
        ctx.store.try_stat(&ctx.p("nope")).await?,
        None,
        "try_stat of nothing"
    );
    ctx.need_write()?;
    ctx.put("file", "x").await?;
    refused(
        ctx.store.stat(&ctx.p("file/below")).await,
        ErrorKind::NotFound,
        None,
        "stat below a file",
    )?;
    Ok(())
}

async fn list_shows_direct_children_only(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("d/one.txt", "1").await?;
    ctx.put("d/two.txt", "22").await?;
    ctx.put("d/sub/three.txt", "333").await?;
    ctx.put("d/sub/deeper/four.txt", "4444").await?;
    ctx.put("sibling.txt", "s").await?;

    let entries = ctx.store.list_all(&ctx.p("d")).await?;
    let names: BTreeSet<&str> = entries.iter().map(Entry::name).collect();
    ensure_eq!(
        names,
        BTreeSet::from(["one.txt", "sub", "two.txt"]),
        "the names listed"
    );
    ensure_eq!(entries.len(), 3, "the number of entries (no duplicates)");
    for entry in &entries {
        ensure_eq!(
            entry.path,
            ctx.p("d").join_unchecked(entry.name()),
            "an entry's full path"
        );
        match entry.name() {
            "one.txt" => {
                ensure_eq!(entry.kind, EntryKind::File, "one.txt's kind");
                ensure_eq!(entry.size, Some(1), "one.txt's size");
            }
            "two.txt" => ensure_eq!(entry.size, Some(2), "two.txt's size"),
            _ => {
                ensure_eq!(entry.kind, EntryKind::Folder, "sub's kind");
                ensure_eq!(entry.size, None, "a folder's size");
            }
        }
        // A listing and a stat tell the same story.
        let stat = ctx.store.stat(&entry.path).await?;
        ensure_eq!(stat.kind, entry.kind, "stat's kind against the listing's");
        ensure_eq!(stat.size, entry.size, "stat's size against the listing's");
        ensure_eq!(
            stat.modified,
            entry.modified,
            "stat's time against the listing's"
        );
        ensure_eq!(
            stat.version,
            entry.version,
            "stat's version against the listing's"
        );
        ensure_eq!(
            stat.store_id,
            entry.store_id,
            "stat's store_id against the listing's"
        );
    }
    Ok(())
}

async fn list_missing_and_file(ctx: &Ctx<'_>) -> Check {
    let missing = ctx
        .store
        .list(&ctx.p("no-such-folder"))
        .await
        .map(|_| "a stream");
    refused(
        missing,
        ErrorKind::NotFound,
        None,
        "listing a missing folder",
    )?;
    ctx.need_write()?;
    ctx.put("file.txt", "x").await?;
    let file = ctx.store.list(&ctx.p("file.txt")).await.map(|_| "a stream");
    refused(
        file,
        ErrorKind::Conflict,
        Some(Reason::NotAFolder),
        "listing a file",
    )?;
    Ok(())
}

async fn list_can_be_dropped_early(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let dir = ctx.p("many");
    let writes = (0..40).map(|i| {
        let path = dir.join_unchecked(&format!("file-{i:02}.txt"));
        async move { ctx.store.write_bytes(&path, Bytes::from_static(b"x")).await }
    });
    for written in join_all(writes).await {
        written?;
    }
    {
        let mut listing = ctx.store.list(&dir).await?;
        for _ in 0..3 {
            match listing.next().await {
                Some(entry) => drop(entry?),
                None => {
                    return Err(Stop::Fail(
                        "a listing of 40 files ended after fewer than 3".into(),
                    ));
                }
            }
        }
        // Dropped here with 37 entries unread.
    }
    {
        let mut walking = ctx.store.walk(&ctx.dir).await?;
        let _ = walking.next().await;
    }
    ensure_eq!(
        ctx.store.list_all(&dir).await?.len(),
        40,
        "a full listing after an abandoned one"
    );
    Ok(())
}

async fn walk_yields_everything_parents_first(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let files = [
        "top.txt",
        "a/one.txt",
        "a/b/two.txt",
        "a/b/c/three.txt",
        "z/last.txt",
    ];
    for file in files {
        ctx.put(file, "x").await?;
    }
    let expected: BTreeSet<RelPath> = files
        .iter()
        .map(|file| ctx.p(file))
        .chain(["a", "a/b", "a/b/c", "z"].map(|folder| ctx.p(folder)))
        .collect();

    let walked = ctx.store.walk_all(&ctx.dir).await?;
    let paths: Vec<&RelPath> = walked.iter().map(|entry| &entry.path).collect();
    let unique: BTreeSet<RelPath> = paths.iter().map(|path| (*path).clone()).collect();
    ensure_eq!(unique.len(), paths.len(), "every entry is walked once");
    ensure_eq!(unique, expected, "the set of paths walked");
    for (i, entry) in walked.iter().enumerate() {
        let Some(parent) = entry.path.parent() else {
            continue;
        };
        if parent == ctx.dir {
            continue;
        }
        let parent_at = paths.iter().position(|path| **path == parent);
        ensure!(
            parent_at.is_some_and(|at| at < i),
            "{:?} was walked before its folder {parent:?}",
            entry.path
        );
        let kind = if files.iter().any(|file| ctx.p(file) == entry.path) {
            EntryKind::File
        } else {
            EntryKind::Folder
        };
        ensure_eq!(entry.kind, kind, "the kind of {:?}", entry.path);
    }
    // A walk of a subfolder yields paths from the location root too.
    let below: BTreeSet<RelPath> = ctx
        .store
        .walk_all(&ctx.p("a/b"))
        .await?
        .into_iter()
        .map(|entry| entry.path)
        .collect();
    ensure_eq!(
        below,
        BTreeSet::from([
            ctx.p("a/b/two.txt"),
            ctx.p("a/b/c"),
            ctx.p("a/b/c/three.txt")
        ]),
        "a walk of a subfolder"
    );
    Ok(())
}

async fn walk_missing_is_not_found(ctx: &Ctx<'_>) -> Check {
    let missing = ctx
        .store
        .walk(&ctx.p("no-such-folder"))
        .await
        .map(|_| "a stream");
    refused(
        missing,
        ErrorKind::NotFound,
        None,
        "walking a missing folder",
    )
}

async fn create_dir_makes_parents_and_repeats(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let deep = ctx.p("x/y/z");
    ctx.store.create_dir(&deep).await?;
    ctx.store.create_dir(&deep).await?;
    ctx.store.create_dir(&ctx.p("x")).await?;
    if ctx.has(Ability::EmptyFolders) {
        for folder in ["x", "x/y", "x/y/z"] {
            ensure_eq!(
                ctx.store.stat(&ctx.p(folder)).await?.kind,
                EntryKind::Folder,
                "{folder} after create_dir"
            );
        }
        ensure_eq!(
            ctx.store.list_all(&deep).await?.len(),
            0,
            "a new folder's listing"
        );
        ensure_eq!(
            ctx.names("x").await?,
            BTreeSet::from(["y".to_owned()]),
            "x's listing"
        );
    } else {
        ensure!(
            !ctx.store.exists(&deep).await?,
            "an empty folder exists on a store that declares it cannot hold one"
        );
    }
    // Creating a folder that already holds something changes nothing.
    ctx.put("x/y/z/file.txt", "kept").await?;
    ctx.store.create_dir(&deep).await?;
    ensure_eq!(
        ctx.text("x/y/z/file.txt").await?,
        "kept",
        "a file after create_dir above it"
    );
    Ok(())
}

async fn create_dir_over_a_file_is_refused(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("file", "x").await?;
    let not_a_folder = Some(Reason::NotAFolder);
    refused(
        ctx.store.create_dir(&ctx.p("file")).await,
        ErrorKind::Conflict,
        not_a_folder,
        "create_dir where a file is",
    )?;
    refused(
        ctx.store.create_dir(&ctx.p("file/below/deeper")).await,
        ErrorKind::Conflict,
        not_a_folder,
        "create_dir below a file",
    )?;
    ensure_eq!(ctx.text("file").await?, "x", "the file afterwards");
    Ok(())
}

async fn folders_exist_only_while_full_where_declared(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    if ctx.has(Ability::EmptyFolders) {
        skip!("the store declares empty folders");
    }
    ctx.put("d/e/only.txt", "x").await?;
    ensure_eq!(
        ctx.store.stat(&ctx.p("d/e")).await?.kind,
        EntryKind::Folder,
        "a folder with a file"
    );
    ctx.store.delete(&ctx.p("d/e/only.txt")).await?;
    for folder in ["d/e", "d"] {
        refused(
            ctx.store.stat(&ctx.p(folder)).await,
            ErrorKind::NotFound,
            None,
            "stat of a folder whose last file went",
        )?;
        let listed = ctx.store.list(&ctx.p(folder)).await.map(|_| "a stream");
        refused(
            listed,
            ErrorKind::NotFound,
            None,
            "listing a folder whose last file went",
        )?;
    }
    Ok(())
}

async fn delete_file_and_empty_folder(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("d/gone.txt", "x").await?;
    ctx.put("d/stays.txt", "y").await?;
    ctx.store.delete(&ctx.p("d/gone.txt")).await?;
    ensure!(
        !ctx.store.exists(&ctx.p("d/gone.txt")).await?,
        "a deleted file is still there"
    );
    ensure_eq!(
        ctx.names("d").await?,
        BTreeSet::from(["stays.txt".to_owned()]),
        "what is left"
    );
    if ctx.has(Ability::EmptyFolders) {
        ctx.store.create_dir(&ctx.p("hollow")).await?;
        ctx.store.delete(&ctx.p("hollow")).await?;
        ensure!(
            !ctx.store.exists(&ctx.p("hollow")).await?,
            "a deleted folder is still there"
        );
        // A folder emptied by deleting its files can then be deleted.
        ctx.store.delete(&ctx.p("d/stays.txt")).await?;
        ctx.store.delete(&ctx.p("d")).await?;
        ensure!(
            !ctx.store.exists(&ctx.p("d")).await?,
            "an emptied folder is still there"
        );
    }
    Ok(())
}

async fn delete_missing_and_non_empty(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    refused(
        ctx.store.delete(&ctx.p("never-was")).await,
        ErrorKind::NotFound,
        None,
        "deleting nothing",
    )?;
    ctx.put("full/a.txt", "x").await?;
    refused(
        ctx.store.delete(&ctx.p("full")).await,
        ErrorKind::Conflict,
        Some(Reason::FolderNotEmpty),
        "deleting a folder that has a file",
    )?;
    ensure_eq!(
        ctx.text("full/a.txt").await?,
        "x",
        "the file in the folder afterwards"
    );
    ctx.store.delete(&ctx.p("full/a.txt")).await?;
    refused(
        ctx.store.delete(&ctx.p("full/a.txt")).await,
        ErrorKind::NotFound,
        None,
        "deleting twice",
    )?;
    Ok(())
}

async fn rename_moves_a_file(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let before = ctx.put("old.txt", "content").await?;
    let (from, to) = (ctx.p("old.txt"), ctx.p("into/new/folders/new.txt"));
    let result = ctx.store.rename(&from, &to).await;
    if !ctx.has(Ability::Rename) {
        missing_ability(result, "rename, without Rename")?;
        ensure_eq!(
            ctx.text("old.txt").await?,
            "content",
            "the file after a refused rename"
        );
        return Ok(());
    }
    let after = result?;
    ensure_eq!(after.path, to, "the returned entry's path");
    ensure_eq!(after.size, Some(7), "the returned entry's size");
    ensure!(
        !ctx.store.exists(&from).await?,
        "the old name is still there"
    );
    ensure_eq!(
        ctx.text("into/new/folders/new.txt").await?,
        "content",
        "the content at the new name"
    );
    if ctx.has(Ability::StableIds) {
        ensure_eq!(
            after.store_id,
            before.store_id,
            "the identity across a rename"
        );
    }
    if let (Some(was), Some(is)) = (before.modified, after.modified) {
        ensure!(
            was.same_as(is),
            "a rename changed the modified time from {was:?} to {is:?}"
        );
    }
    refused(
        ctx.store
            .rename(&ctx.p("not-there"), &ctx.p("anywhere"))
            .await,
        ErrorKind::NotFound,
        None,
        "renaming nothing",
    )?;
    // Renaming something to itself changes nothing and is not an error.
    ctx.store.rename(&to, &to).await?;
    ensure_eq!(
        ctx.text("into/new/folders/new.txt").await?,
        "content",
        "after renaming to itself"
    );
    Ok(())
}

async fn rename_refuses_an_existing_destination(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    if !ctx.has(Ability::Rename) {
        skip!("the store does not declare rename");
    }
    ctx.put("a.txt", "from").await?;
    ctx.put("b.txt", "already here").await?;
    ctx.put("dir/inside.txt", "x").await?;
    let exists = Some(Reason::AlreadyExists);
    refused(
        ctx.store.rename(&ctx.p("a.txt"), &ctx.p("b.txt")).await,
        ErrorKind::Conflict,
        exists,
        "renaming onto a file",
    )?;
    refused(
        ctx.store.rename(&ctx.p("a.txt"), &ctx.p("dir")).await,
        ErrorKind::Conflict,
        exists,
        "renaming a file onto a folder",
    )?;
    refused(
        ctx.store.rename(&ctx.p("dir"), &ctx.p("b.txt")).await,
        ErrorKind::Conflict,
        exists,
        "renaming a folder onto a file",
    )?;
    ensure_eq!(
        ctx.text("a.txt").await?,
        "from",
        "the source after a refused rename"
    );
    ensure_eq!(
        ctx.text("b.txt").await?,
        "already here",
        "the destination after a refused rename"
    );
    ensure_eq!(
        ctx.text("dir/inside.txt").await?,
        "x",
        "the folder after a refused rename"
    );
    Ok(())
}

async fn rename_moves_a_folder_with_its_contents(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    if !ctx.has(Ability::Rename) {
        skip!("the store does not declare rename");
    }
    ctx.put("album/one.jpg", "1").await?;
    ctx.put("album/raw/two.dng", "22").await?;
    let moved = ctx
        .store
        .rename(&ctx.p("album"), &ctx.p("archive/2026/album"))
        .await?;
    ensure_eq!(moved.kind, EntryKind::Folder, "the returned entry's kind");
    ensure!(
        !ctx.store.exists(&ctx.p("album")).await?,
        "the old folder is still there"
    );
    ensure_eq!(
        ctx.text("archive/2026/album/one.jpg").await?,
        "1",
        "a file that moved with its folder"
    );
    ensure_eq!(
        ctx.text("archive/2026/album/raw/two.dng").await?,
        "22",
        "a deeper file that moved"
    );
    Ok(())
}

async fn rename_into_itself_is_refused(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    if !ctx.has(Ability::Rename) {
        skip!("the store does not declare rename");
    }
    ctx.put("outer/file.txt", "x").await?;
    refused(
        ctx.store
            .rename(&ctx.p("outer"), &ctx.p("outer/inner/outer"))
            .await,
        ErrorKind::Unsupported,
        None,
        "moving a folder into itself",
    )?;
    ensure_eq!(
        ctx.text("outer/file.txt").await?,
        "x",
        "the folder afterwards"
    );
    Ok(())
}

async fn rename_can_change_only_the_case(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    if !ctx.has(Ability::Rename) {
        skip!("the store does not declare rename");
    }
    ctx.put("d/report.txt", "r").await?;
    let renamed = ctx
        .store
        .rename(&ctx.p("d/report.txt"), &ctx.p("d/REPORT.txt"))
        .await?;
    ensure_eq!(renamed.name(), "REPORT.txt", "the returned entry's name");
    ensure_eq!(
        ctx.names("d").await?,
        BTreeSet::from(["REPORT.txt".to_owned()]),
        "the folder after a change of case"
    );
    ensure_eq!(
        ctx.text("d/REPORT.txt").await?,
        "r",
        "the content after a change of case"
    );
    Ok(())
}

async fn copy_duplicates_a_file(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let original = ctx.put("src.txt", "copy me").await?;
    let (from, to) = (ctx.p("src.txt"), ctx.p("made/for/it/dst.txt"));
    let result = ctx.store.copy(&from, &to).await;
    if !ctx.has(Ability::Copy) {
        return missing_ability(result, "copy, without Copy");
    }
    let copy = result?;
    ensure_eq!(copy.path, to, "the returned entry's path");
    ensure_eq!(copy.size, Some(7), "the returned entry's size");
    ensure_eq!(
        ctx.text("src.txt").await?,
        "copy me",
        "the source after a copy"
    );
    ensure_eq!(
        ctx.text("made/for/it/dst.txt").await?,
        "copy me",
        "the copy"
    );
    if ctx.has(Ability::StableIds) {
        ensure!(
            copy.store_id != original.store_id,
            "a copy has the identity of its source"
        );
    }
    if ctx.has(Ability::SetModified)
        && let (Some(was), Some(is)) = (original.modified, copy.modified)
    {
        ensure!(
            was.same_as(is),
            "a copy did not keep the modified time: {was:?} became {is:?}"
        );
    }
    // The two are independent afterwards.
    ctx.put("src.txt", "changed").await?;
    ensure_eq!(
        ctx.text("made/for/it/dst.txt").await?,
        "copy me",
        "the copy after its source changed"
    );
    Ok(())
}

async fn copy_refusals(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    if !ctx.has(Ability::Copy) {
        skip!("the store does not declare copy");
    }
    ctx.put("a.txt", "a").await?;
    ctx.put("b.txt", "b").await?;
    ctx.put("dir/x", "x").await?;
    refused(
        ctx.store.copy(&ctx.p("a.txt"), &ctx.p("b.txt")).await,
        ErrorKind::Conflict,
        Some(Reason::AlreadyExists),
        "copying onto a file",
    )?;
    ensure_eq!(
        ctx.text("b.txt").await?,
        "b",
        "the destination after a refused copy"
    );
    refused(
        ctx.store.copy(&ctx.p("missing"), &ctx.p("c.txt")).await,
        ErrorKind::NotFound,
        None,
        "copying nothing",
    )?;
    refused(
        ctx.store.copy(&ctx.p("dir"), &ctx.p("dir2")).await,
        ErrorKind::Conflict,
        Some(Reason::IsAFolder),
        "copying a folder",
    )?;
    refused(
        ctx.store.copy(&ctx.p("a.txt"), &ctx.p("a.txt")).await,
        ErrorKind::Conflict,
        Some(Reason::AlreadyExists),
        "copying a file onto itself",
    )?;
    ensure_eq!(
        ctx.text("a.txt").await?,
        "a",
        "a file after being copied onto itself"
    );
    Ok(())
}

async fn set_modified_sets_the_time(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("f.txt", "x").await?;
    let path = ctx.p("f.txt");
    // 2011-11-11T11:11:11.357Z, then a time before 2001.
    let times = [
        Timestamp::from_millis(1_321_009_871_357),
        Timestamp::from_millis(946_684_801_001),
    ];
    if !ctx.has(Ability::SetModified) {
        return missing_ability(
            ctx.store.set_modified(&path, times[0]).await,
            "set_modified, without SetModified",
        );
    }
    for wanted in times {
        let entry = ctx.store.set_modified(&path, wanted).await?;
        let seen = ctx.store.stat(&path).await?;
        ensure_eq!(
            entry.modified,
            seen.modified,
            "set_modified's entry against stat's"
        );
        let Some(got) = seen.modified else {
            return Err(Stop::Fail("no modified time after set_modified".to_owned()));
        };
        let off = got.as_millis().abs_diff(wanted.as_millis());
        ensure!(
            off < ctx.step(),
            "asked for {wanted:?}, got {got:?}: {off} ms off, step {}",
            ctx.step()
        );
    }
    ensure_eq!(
        ctx.text("f.txt").await?,
        "x",
        "the content after set_modified"
    );
    refused(
        ctx.store.set_modified(&ctx.p("missing"), times[0]).await,
        ErrorKind::NotFound,
        None,
        "set_modified on nothing",
    )?;
    Ok(())
}

async fn modified_times_are_present_where_declared(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let entry = ctx.put("d/f.txt", "x").await?;
    let listed = ctx.store.list_all(&ctx.p("d")).await?;
    let all = listed.iter().chain(std::iter::once(&entry));
    if ctx.has(Ability::ModifiedTimes) {
        for entry in all {
            ensure!(
                entry.modified.is_some(),
                "{:?} has no modified time",
                entry.path
            );
        }
        if let Some(modified) = entry.modified {
            let step = i64::from(ctx.can.modified_precision_ms.max(1));
            ensure!(
                modified.as_millis() % step == 0 || step == 1,
                "a time of {modified:?} on a store that declares a step of {step} ms"
            );
        }
    } else {
        for entry in all {
            ensure_eq!(
                entry.modified,
                None,
                "a modified time without ModifiedTimes, on {:?}",
                entry.path
            );
        }
    }
    Ok(())
}

async fn version_tags_follow_content(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let first = ctx.put("v.txt", "one").await?;
    let path = ctx.p("v.txt");
    if !ctx.has(Ability::VersionTags) {
        ensure_eq!(first.version, None, "a version tag without VersionTags");
        ensure_eq!(
            ctx.store.stat(&path).await?.version,
            None,
            "a version tag without VersionTags"
        );
        return Ok(());
    }
    ensure!(first.version.is_some(), "a written file has no version tag");
    ensure_eq!(
        ctx.store.stat(&path).await?.version,
        first.version,
        "the tag is stable while nothing changes"
    );
    ensure_eq!(
        ctx.store.stat(&path).await?.version,
        first.version,
        "the tag on a second look"
    );
    let second = ctx.put("v.txt", "two").await?;
    ensure!(
        second.version.is_some(),
        "a rewritten file has no version tag"
    );
    ensure!(
        second.version != first.version,
        "the tag did not change when the content did"
    );
    Ok(())
}

async fn stable_ids_survive_rename(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let a = ctx.put("a.txt", "a").await?;
    let b = ctx.put("b.txt", "b").await?;
    if !ctx.has(Ability::StableIds) {
        ensure_eq!(a.store_id, None, "an identity without StableIds");
        let listed = ctx.store.list_all(&ctx.dir).await?;
        ensure!(
            listed.iter().all(|e| e.store_id.is_none()),
            "a listed identity without StableIds"
        );
        return Ok(());
    }
    ensure!(
        a.store_id.is_some() && b.store_id.is_some(),
        "a written file has no identity"
    );
    ensure!(a.store_id != b.store_id, "two files share an identity");
    ensure_eq!(
        ctx.store.stat(&ctx.p("a.txt")).await?.store_id,
        a.store_id,
        "the identity on a second look"
    );
    // Rewriting in place keeps the identity apart from every other file's.
    let rewritten = ctx.put("a.txt", "a again").await?;
    ensure!(
        rewritten.store_id != b.store_id,
        "a rewritten file took another file's identity"
    );
    if ctx.has(Ability::Rename) {
        let moved = ctx
            .store
            .rename(&ctx.p("b.txt"), &ctx.p("sub/c.txt"))
            .await?;
        ensure_eq!(moved.store_id, b.store_id, "the identity after a rename");
        let listed = ctx.store.list_all(&ctx.p("sub")).await?;
        ensure_eq!(
            listed.first().and_then(|e| e.store_id.clone()),
            b.store_id,
            "the identity in a listing after a rename"
        );
    }
    Ok(())
}

async fn content_hashes_are_true(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let entry = ctx.put("h.txt", "hash me").await?;
    let seen = ctx.store.stat(&ctx.p("h.txt")).await?;
    if !ctx.has(Ability::ContentHash) {
        ensure_eq!(entry.hash, None, "a content hash without ContentHash");
        ensure_eq!(seen.hash, None, "a content hash without ContentHash");
        return Ok(());
    }
    // "Sometimes" is allowed (ARCHITECTURE §6.3): a store may leave the
    // hash out for some files. What it gives must be right.
    let Some(hash) = seen.hash else {
        skip!("the store declares content hashes but gave none for a small file");
    };
    let length = match hash.algorithm {
        HashAlgorithm::Md5 => 16,
        HashAlgorithm::Sha1 => 20,
        HashAlgorithm::Sha256 => 32,
        HashAlgorithm::Crc32c => 4,
    };
    ensure_eq!(
        hash.digest.len(),
        length,
        "the digest length for {:?}",
        hash.algorithm
    );
    if hash.algorithm == HashAlgorithm::Sha256 {
        ensure_eq!(
            &hash.digest[..],
            &Sha256::digest(b"hash me")[..],
            "the SHA-256 of the content"
        );
    }
    let other = ctx.put("h.txt", "hash me too").await?;
    if let Some(other) = other.hash {
        ensure!(
            other.digest != hash.digest,
            "the hash did not change with the content"
        );
    }
    Ok(())
}

async fn case_sensitivity_is_as_declared(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    ctx.put("d/Mixed.txt", "first").await?;
    let other = ctx.p("d/mIXED.TXT");
    let found = ctx.store.exists(&other).await?;
    if ctx.has(Ability::CaseSensitive) {
        ensure!(
            !found,
            "Mixed.txt answered to mIXED.TXT on a store that declares case-sensitive names"
        );
        ctx.put("d/mIXED.TXT", "second").await?;
        ensure_eq!(
            ctx.names("d").await?,
            BTreeSet::from(["Mixed.txt".to_owned(), "mIXED.TXT".to_owned()]),
            "two names that differ by case"
        );
        ensure_eq!(
            ctx.text("d/Mixed.txt").await?,
            "first",
            "the first of two names that differ by case"
        );
    } else {
        ensure!(
            found,
            "Mixed.txt did not answer to mIXED.TXT on a store that declares case-blind names"
        );
        ensure_eq!(
            ctx.text("d/mIXED.TXT").await?,
            "first",
            "reading through the other case"
        );
        // Writing through the other case replaces the one file, and the
        // name stays as first written.
        ctx.put("d/mIXED.TXT", "second").await?;
        ensure_eq!(
            ctx.names("d").await?,
            BTreeSet::from(["Mixed.txt".to_owned()]),
            "one file, under the name it was first given"
        );
        ensure_eq!(
            ctx.text("d/Mixed.txt").await?,
            "second",
            "the content after writing through the other case"
        );
        // The folder's case is ignored too.
        ensure!(
            ctx.store.exists(&ctx.p("D/Mixed.txt")).await?,
            "a folder did not answer to its other case"
        );
    }
    Ok(())
}

async fn normalization_is_as_declared(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    // "é" composed (U+00E9) and decomposed (e + U+0301).
    ctx.put("d/caf\u{e9}.txt", "composed").await?;
    let decomposed = ctx.p("d/cafe\u{301}.txt");
    let found = ctx.store.exists(&decomposed).await?;
    if ctx.has(Ability::NormalizationSensitive) {
        ensure!(
            !found,
            "a composed name answered to its decomposed form, against the declaration"
        );
        ctx.store
            .write_bytes(&decomposed, Bytes::from_static(b"decomposed"))
            .await?;
        ensure_eq!(
            ctx.store.list_all(&ctx.p("d")).await?.len(),
            2,
            "two Unicode forms of one name"
        );
        ensure_eq!(
            ctx.text("d/caf\u{e9}.txt").await?,
            "composed",
            "the composed file"
        );
    } else {
        ensure!(
            found,
            "a composed name did not answer to its decomposed form, against the declaration"
        );
        ctx.store
            .write_bytes(&decomposed, Bytes::from_static(b"decomposed"))
            .await?;
        ensure_eq!(
            ctx.store.list_all(&ctx.p("d")).await?.len(),
            1,
            "one file under either form"
        );
        ensure_eq!(
            ctx.text("d/caf\u{e9}.txt").await?,
            "decomposed",
            "the one file's content"
        );
    }
    Ok(())
}

async fn names_are_kept_as_written(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let long = "long-".repeat(40);
    let candidates = [
        "plain.txt",
        "with space.txt",
        ".leading-dot",
        "two..dots",
        "UPPER and lower",
        "tilde~ hash# percent% plus+ (paren) [bracket] {brace}",
        "amp&ersand, comma; semi = equals @ at ! bang $ dollar ' quote",
        "\u{65e5}\u{672c}\u{8a9e}.txt",
        "\u{1f600} emoji.txt",
        "\u{e9}t\u{e9}.txt",
        long.as_str(),
    ];
    let mut wanted = BTreeSet::new();
    for name in candidates {
        if ctx.can.names.check_name(name).is_err() {
            continue;
        }
        let path = ctx.dir.join_unchecked(name);
        ctx.store
            .write_bytes(&path, Bytes::copy_from_slice(name.as_bytes()))
            .await?;
        wanted.insert(name.to_owned());
    }
    ensure_eq!(
        ctx.names("").await?,
        wanted,
        "the names listed, exactly as written"
    );
    for name in &wanted {
        let content = ctx.store.read_all(&ctx.dir.join_unchecked(name)).await?;
        ensure_eq!(content.as_ref(), name.as_bytes(), "the content of {name:?}");
    }
    Ok(())
}

async fn deep_paths_work(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let deep = (0..12)
        .map(|i| format!("level-{i}"))
        .collect::<Vec<_>>()
        .join("/");
    let rel = format!("{deep}/leaf.txt");
    if ctx.can.names.check_path(&ctx.p(&rel)).is_err() {
        skip!("the store's declared path limit is shorter than the test path");
    }
    ctx.store
        .write_bytes(&ctx.p(&rel), Bytes::from_static(b"deep"))
        .await?;
    ensure_eq!(
        ctx.store.read_all(&ctx.p(&rel)).await?.as_ref(),
        b"deep",
        "a file twelve folders down"
    );
    let walked = ctx.store.walk_all(&ctx.dir).await?;
    ensure_eq!(walked.len(), 13, "twelve folders and a file");
    Ok(())
}

async fn concurrent_calls_do_not_interfere(ctx: &Ctx<'_>) -> Check {
    ctx.need_write()?;
    let content = |i: usize| format!("content of file {i}").repeat(i + 1);
    let writes = (0..24).map(|i| {
        let path = ctx
            .dir
            .join_unchecked(&format!("d{}", i % 4))
            .join_unchecked(&format!("f{i}.txt"));
        async move {
            ctx.store
                .write_bytes(&path, Bytes::from(content(i)))
                .await
                .map(|_| (i, path))
        }
    });
    let mut written = Vec::new();
    for result in join_all(writes).await {
        written.push(result?);
    }
    let reads = written.iter().map(|(i, path)| async move {
        let stream = ctx.store.read(path, None).await?;
        Ok::<_, Error>((*i, collect_bytes(stream).await?))
    });
    for result in join_all(reads).await {
        let (i, bytes) = result?;
        ensure_eq!(
            String::from_utf8_lossy(&bytes),
            content(i),
            "file {i} after concurrent writes"
        );
    }
    let walked = ctx.store.walk_all(&ctx.dir).await?;
    ensure_eq!(
        walked.iter().filter(|e| e.kind == EntryKind::File).count(),
        24,
        "the files walked"
    );
    Ok(())
}

async fn change_feed_reports_changes(ctx: &Ctx<'_>) -> Check {
    if !ctx.has(Ability::ChangeFeed) {
        return missing_ability(ctx.store.changes(None).await, "changes, without ChangeFeed");
    }
    ctx.need_write()?;
    ctx.put("existing.txt", "x").await?;
    let start = ctx.store.changes(None).await?;
    ensure!(
        start.changes.is_empty(),
        "asking for a first cursor returned changes"
    );
    ensure!(!start.reset, "a first cursor reported a reset");

    ctx.put("new.txt", "n").await?;
    ctx.store.delete(&ctx.p("existing.txt")).await?;

    let mut cursor = start.cursor;
    let mut upserted = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for _ in 0..1_000 {
        let page = ctx.store.changes(Some(&cursor)).await?;
        ensure!(!page.reset, "a fresh cursor was reported too old");
        for change in &page.changes {
            match change {
                Change::Upserted(entry) => upserted.insert(entry.path.clone()),
                Change::Removed { path, .. } => removed.insert(path.clone()),
                Change::Gone { .. } => false,
            };
        }
        cursor = page.cursor;
        if !page.more {
            break;
        }
    }
    ensure!(
        upserted.contains(&ctx.p("new.txt")),
        "the feed did not report a new file; it reported {upserted:?}"
    );
    ensure!(
        removed.contains(&ctx.p("existing.txt")),
        "the feed did not report a deletion; it reported {removed:?}"
    );
    let quiet = ctx.store.changes(Some(&cursor)).await?;
    ensure!(
        quiet.changes.is_empty() && !quiet.more,
        "a feed with nothing new reported {:?}",
        quiet.changes
    );
    Ok(())
}

async fn usage_reports_numbers(ctx: &Ctx<'_>) -> Check {
    let usage = ctx.store.usage().await;
    if !ctx.has(Ability::Usage) {
        return missing_ability(usage, "usage, without Usage");
    }
    let usage = usage?;
    ensure!(
        usage.used.is_some() || usage.available.is_some() || usage.total.is_some(),
        "usage reported no number at all"
    );
    if let (Some(used), Some(total)) = (usage.used, usage.total) {
        ensure!(
            used <= total,
            "used ({used}) is more than the total ({total})"
        );
    }
    if let (Some(available), Some(total)) = (usage.available, usage.total) {
        ensure!(
            available <= total,
            "available ({available}) is more than the total ({total})"
        );
    }
    Ok(())
}

async fn errors_name_their_path(ctx: &Ctx<'_>) -> Check {
    let path = ctx.p("not/here.txt");
    match ctx.store.stat(&path).await {
        Ok(entry) => return Err(Stop::Fail(format!("stat of nothing returned {entry:?}"))),
        Err(error) => {
            ensure_eq!(
                error.path(),
                Some(&path),
                "the path on a NotFound from stat"
            );
            ensure!(!error.is_retryable(), "a NotFound claims to be retryable");
            ensure_eq!(error.code(), "not_found", "the stable code of a NotFound");
        }
    }
    match ctx.store.read(&path, None).await {
        Ok(_) => return Err(Stop::Fail("read of nothing returned a stream".to_owned())),
        Err(error) => ensure_eq!(
            error.path(),
            Some(&path),
            "the path on a NotFound from read"
        ),
    }
    Ok(())
}

async fn probe_agrees_with_the_declaration(ctx: &Ctx<'_>) -> Check {
    let report = ctx.store.probe().await?;
    let surprises: Vec<String> = report
        .surprises()
        .map(|check| {
            format!(
                "{} declared {} but probed {} ({})",
                check.ability,
                check.declared,
                if check.outcome == ProbeOutcome::Present {
                    "present"
                } else {
                    "absent"
                },
                check.note
            )
        })
        .collect();
    ensure!(
        surprises.is_empty(),
        "the probe disagrees with the declaration: {}",
        surprises.join("; ")
    );
    if ctx.has(Ability::SetModified) && report.check(Ability::SetModified).is_some() {
        ensure!(
            report.abilities.modified_precision_ms <= ctx.can.modified_precision_ms.max(1),
            "times are kept to {} ms but the store declares {} ms",
            report.abilities.modified_precision_ms,
            ctx.can.modified_precision_ms
        );
    }
    // The probe cleans up after itself.
    let mut root = ctx.store.list(&RelPath::root()).await?;
    while let Some(entry) = root.next().await {
        let entry = entry?;
        ensure!(
            !entry.name().starts_with(crate::probe::SCRATCH_PREFIX),
            "the probe left {:?} behind",
            entry.path
        );
    }
    Ok(())
}
