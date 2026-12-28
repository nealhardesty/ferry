#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt;
use proptest::prelude::*;

use super::*;
use crate::body::{bytes_stream, collect_bytes};
use crate::entry::EntryKind;
use crate::store::{Precondition, StoreExt};
use crate::testing::conformance;
use crate::{NameRules, Version};

fn p(s: &str) -> RelPath {
    RelPath::new(s).unwrap()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
}

// ---------------------------------------------------------------------------
// Conformance: the simulated store passes its own suite, however it is
// configured, and the suite catches a store that lies.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn conforms_with_every_ability() {
    let store = SimStore::new();
    let report = conformance::run(&store).await;
    report.assert_passed();
    // With everything on, only the checks for stores that lack something
    // are skipped.
    let skipped: Vec<_> = report.skipped().map(|r| r.name).collect();
    assert_eq!(
        skipped,
        [
            "read_only_location_refuses_changes",
            "folders_exist_only_while_full_where_declared"
        ]
    );
    assert!(store.tree().is_empty(), "the suite cleans up after itself");
}

#[tokio::test]
async fn conforms_with_each_ability_switched_off_alone() {
    for ability in Ability::ALL {
        let store = SimStore::with_abilities(Abilities::all().without(ability));
        let report = conformance::run(&store).await;
        assert!(report.is_ok(), "without {ability}:\n{report}");
        assert!(
            store.tree().is_empty(),
            "without {ability}: leftovers {:?}",
            store.tree()
        );
    }
}

#[tokio::test]
async fn conforms_with_each_ability_switched_on_alone() {
    for ability in Ability::ALL {
        // Without Write nothing can be tested, so it stays on.
        let store = SimStore::with_abilities(Abilities::none().with(Ability::Write).with(ability));
        let report = conformance::run(&store).await;
        assert!(report.is_ok(), "with only {ability}:\n{report}");
        assert!(store.abilities().is_coherent());
    }
    let read_only = SimStore::with_abilities(Abilities::all().without(Ability::Write));
    read_only.put(&p("already/here.txt"), "x").unwrap();
    let report = conformance::run(&read_only).await;
    assert!(report.is_ok(), "read-only:\n{report}");
    assert!(report.passed() >= 7, "read-only:\n{report}");
}

/// The shapes of the real stores in ARCHITECTURE §6.3.
fn profiles() -> Vec<(&'static str, Abilities)> {
    use Ability::*;
    let of = |abilities: &[Ability]| {
        abilities
            .iter()
            .fold(Abilities::none(), |set, ability| set.with(*ability))
    };
    vec![
        (
            "s3",
            of(&[
                Write,
                ModifiedTimes,
                VersionTags,
                ContentHash,
                Rename,
                Copy,
                CaseSensitive,
                NormalizationSensitive,
                AtomicWrites,
                WriteIfAbsent,
                WriteIfVersion,
                RangeReads,
            ])
            .with_names(NameRules::object_key()),
        ),
        (
            "smb",
            of(&[
                Write,
                ModifiedTimes,
                SetModified,
                StableIds,
                Rename,
                AtomicRename,
                EmptyFolders,
                RangeReads,
                Usage,
            ])
            .with_modified_precision_ms(1)
            .with_names(NameRules::portable()),
        ),
        (
            "fat",
            of(&[
                Write,
                ModifiedTimes,
                SetModified,
                Rename,
                AtomicRename,
                EmptyFolders,
                RangeReads,
                Usage,
            ])
            .with_modified_precision_ms(2_000)
            .with_names(NameRules::portable()),
        ),
        (
            "drive",
            of(&[
                Write,
                ModifiedTimes,
                SetModified,
                VersionTags,
                ContentHash,
                StableIds,
                Rename,
                AtomicRename,
                Copy,
                ChangeFeed,
                EmptyFolders,
                CaseSensitive,
                NormalizationSensitive,
                AtomicWrites,
                RangeReads,
                Usage,
            ]),
        ),
        (
            "apfs",
            of(&[
                Write,
                ModifiedTimes,
                SetModified,
                StableIds,
                Rename,
                AtomicRename,
                Copy,
                EmptyFolders,
                WriteIfAbsent,
                RangeReads,
                Usage,
            ])
            .with_names(NameRules::posix()),
        ),
        (
            "webdav",
            of(&[
                Write,
                ModifiedTimes,
                VersionTags,
                Rename,
                AtomicRename,
                Copy,
                EmptyFolders,
                CaseSensitive,
                NormalizationSensitive,
                RangeReads,
            ])
            .with_modified_precision_ms(1_000),
        ),
    ]
}

#[tokio::test]
async fn conforms_in_the_shape_of_each_real_store() {
    for (name, abilities) in profiles() {
        let store = SimStore::with_abilities(abilities);
        let report = conformance::run(&store).await;
        assert!(report.is_ok(), "as {name}:\n{report}");
        assert!(store.tree().is_empty(), "as {name}: leftovers");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Any combination of abilities at all is self-consistent.
    #[test]
    fn conforms_with_any_set_of_abilities(
        bits in prop::collection::vec(any::<bool>(), Ability::ALL.len()),
        step in prop::sample::select(vec![1_u32, 1_000, 2_000]),
    ) {
        let mut abilities = Abilities::none().with_modified_precision_ms(step);
        for (ability, on) in Ability::ALL.into_iter().zip(bits) {
            abilities.set(ability, on);
        }
        abilities.set(Ability::Write, true);
        let store = SimStore::with_abilities(abilities);
        let report = runtime().block_on(conformance::run(&store));
        prop_assert!(report.is_ok(), "{abilities:?}:\n{report}");
    }
}

/// A store that behaves one way and declares another.
#[derive(Debug)]
struct Liar {
    inner: SimStore,
    claims: Abilities,
}

#[async_trait]
impl Store for Liar {
    fn abilities(&self) -> Abilities {
        self.claims
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.list(dir).await
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.walk(dir).await
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.inner.stat(path).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        self.inner.read(path, range).await
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.inner.write(path, body, options).await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.inner.create_dir(path).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.inner.delete(path).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.inner.rename(from, to).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.inner.copy(from, to).await
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.inner.set_modified(path, time).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.inner.changes(cursor).await
    }
    async fn usage(&self) -> Result<Usage> {
        self.inner.usage().await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        crate::probe::run(self).await
    }
}

#[tokio::test]
async fn the_suite_catches_a_store_that_overstates_any_ability() {
    for ability in Ability::ALL {
        if matches!(ability, Ability::Write | Ability::AtomicRename) {
            // Write is the precondition of testing at all, and whether a
            // rename is one step cannot be seen through the interface.
            continue;
        }
        let has = Abilities::all().without(ability).coherent();
        // The lie is the one ability; what rests on it is declared
        // honestly.
        let liar = Liar {
            inner: SimStore::with_abilities(has),
            claims: has.with(ability),
        };
        let report = conformance::run(&liar).await;
        assert!(
            !report.is_ok(),
            "claiming {ability} without having it went unnoticed"
        );
    }
}

#[tokio::test]
async fn the_suite_catches_a_store_that_understates_any_ability() {
    for ability in Ability::ALL {
        if matches!(
            ability,
            Ability::Write | Ability::AtomicRename | Ability::AtomicWrites
        ) {
            // A store that is better than it says about atomicity only
            // costs a temporary name; nothing the engine does goes wrong.
            continue;
        }
        let claims = Abilities::all().without(ability).coherent();
        let liar = Liar {
            inner: SimStore::with_abilities(claims.with(ability)),
            claims,
        };
        let report = conformance::run(&liar).await;
        assert!(
            !report.is_ok(),
            "having {ability} without declaring it went unnoticed"
        );
    }
}

#[tokio::test]
async fn the_suite_catches_coarser_times_than_declared() {
    let liar = Liar {
        inner: SimStore::with_abilities(Abilities::all().with_modified_precision_ms(2_000)),
        claims: Abilities::all().with_modified_precision_ms(1),
    };
    let report = conformance::run(&liar).await;
    assert!(report.failed("set_modified_sets_the_time"), "{report}");
    assert!(report.failed("write_sets_the_modified_time"), "{report}");
    assert!(
        report.failed("probe_agrees_with_the_declaration"),
        "{report}"
    );
}

#[test]
fn a_report_reads_well() {
    let report = runtime().block_on(async {
        let liar = Liar {
            inner: SimStore::with_abilities(Abilities::all().without(Ability::Copy)),
            claims: Abilities::all(),
        };
        conformance::run(&liar).await
    });
    let text = report.to_string();
    assert!(text.contains("FAIL  copy_duplicates_a_file"), "{text}");
    assert!(text.contains("failed"), "{text}");
    let caught = std::panic::catch_unwind(|| report.assert_passed());
    assert!(caught.is_err(), "assert_passed must panic on a failure");
}

// ---------------------------------------------------------------------------
// The probe sees through the simulated store's switches.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_probe_finds_exactly_what_is_switched_on() {
    for (name, abilities) in profiles() {
        let store = SimStore::with_abilities(abilities);
        // Declare nothing but writing, and let the probe find the rest.
        let blank = Liar {
            inner: store.clone(),
            claims: Abilities::none().with(Ability::Write),
        };
        let report = crate::probe::run(&blank).await.unwrap();
        for ability in Ability::ALL {
            if ability == Ability::AtomicRename {
                continue;
            }
            assert_eq!(
                report.abilities.has(ability),
                abilities.has(ability),
                "as {name}: {ability} ({:?})",
                report.check(ability)
            );
        }
        if abilities.has(Ability::SetModified) {
            assert_eq!(
                report.abilities.modified_precision_ms, abilities.modified_precision_ms,
                "as {name}: precision"
            );
        }
        assert!(
            store.tree().is_empty(),
            "as {name}: the probe left {:?}",
            store.tree()
        );
    }
}

#[tokio::test]
async fn the_probe_reports_a_read_only_location_without_failing() {
    let store = SimStore::with_abilities(Abilities::all().without(Ability::Write));
    let report = store.probe().await.unwrap();
    assert!(!report.abilities.has(Ability::Write));
    assert!(
        report.abilities.has(Ability::Rename),
        "untested abilities stay as declared"
    );
    assert_eq!(
        report.check(Ability::Rename).unwrap().outcome,
        crate::ProbeOutcome::Untested
    );
}

#[tokio::test]
async fn the_probe_fails_only_when_the_store_is_out_of_reach() {
    let store = SimStore::new();
    store.inject(Fault::transient());
    assert_eq!(
        store.probe().await.unwrap_err().kind(),
        ErrorKind::Unreachable
    );
    store.clear_faults();
    // Out of reach half-way: still an error, and still no mess.
    store.inject(Fault::transient().on(OpSet::MUTATING).skip(4).times(1));
    assert_eq!(
        store.probe().await.unwrap_err().kind(),
        ErrorKind::Unreachable
    );
    assert!(store.tree().is_empty(), "leftovers: {:?}", store.tree());
}

#[tokio::test]
async fn the_probe_tightens_name_rules_the_store_does_not_keep() {
    // A store that silently accepts everything keeps its rules.
    let store = SimStore::new();
    let report = store.probe().await.unwrap();
    assert_eq!(report.abilities.names, NameRules::unrestricted());
    assert!(report.notes.is_empty());
    // One that refuses names with reserved characters is found out.
    let strict = SimStore::new();
    strict.inject(
        Fault::fail(Error::unsupported("bad name"))
            .on(Op::Write)
            .when(When::Before)
            .times(2)
            .skip(2),
    );
    let report = strict.probe().await.unwrap();
    assert!(report.abilities.names.forbid_reserved_characters);
    assert!(!report.abilities.names.forbid_reserved_names);
    assert_eq!(report.notes.len(), 1);
}

// ---------------------------------------------------------------------------
// Behaviour particular to the simulated store.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn it_is_deterministic() {
    async fn script(store: &SimStore) {
        store
            .write_bytes(&p("a/one.txt"), "1".into())
            .await
            .unwrap();
        store
            .write_bytes(&p("a/two.txt"), "22".into())
            .await
            .unwrap();
        store
            .rename(&p("a/one.txt"), &p("b/uno.txt"))
            .await
            .unwrap();
        store.copy(&p("a/two.txt"), &p("b/dos.txt")).await.unwrap();
        store.create_dir(&p("empty")).await.unwrap();
        store.delete(&p("a/two.txt")).await.unwrap();
        let _ = store.stat(&p("missing")).await;
    }
    let (one, two) = (SimStore::new(), SimStore::new());
    script(&one).await;
    script(&two).await;
    assert_eq!(one.tree(), two.tree(), "times and identities included");
    assert_eq!(one.log(), two.log());
    assert_eq!(one.now(), two.now());
    let listing = |s: SimStore| async move { s.walk_all(&RelPath::root()).await.unwrap() };
    assert_eq!(listing(one).await, listing(two).await);
}

#[tokio::test]
async fn the_clock_moves_only_with_changes() {
    let store = SimStore::new();
    let start = store.now();
    store.stat(&RelPath::root()).await.unwrap();
    let _ = store.list_all(&RelPath::root()).await.unwrap();
    assert_eq!(store.now(), start, "looking does not move the clock");

    let a = store.write_bytes(&p("a"), "x".into()).await.unwrap();
    let b = store.write_bytes(&p("b"), "x".into()).await.unwrap();
    let (ta, tb) = (a.modified.unwrap(), b.modified.unwrap());
    assert!(
        tb > ta && !ta.same_as(tb),
        "successive writes differ by more than the tolerance"
    );

    store.set_tick_ms(10);
    let c = store.write_bytes(&p("c"), "x".into()).await.unwrap();
    assert!(
        c.modified.unwrap().same_as(tb),
        "a small tick puts writes within the tolerance"
    );
    store.advance_clock(60_000);
    let d = store.write_bytes(&p("d"), "x".into()).await.unwrap();
    assert!(d.modified.unwrap().as_millis() - c.modified.unwrap().as_millis() >= 60_000);
}

#[tokio::test]
async fn coarse_times_are_truncated() {
    let store = SimStore::with_abilities(Abilities::all().with_modified_precision_ms(2_000));
    let wanted = Timestamp::from_millis(1_700_000_003_999);
    let entry = store
        .write(
            &p("f"),
            Body::from("x"),
            WriteOptions::new().modified(wanted),
        )
        .await
        .unwrap();
    assert_eq!(entry.modified.unwrap().as_millis(), 1_700_000_002_000);
    assert!(
        entry.modified.unwrap().same_as(wanted),
        "still the same time by SPEC §3"
    );
}

#[tokio::test]
async fn forks_and_snapshots_are_independent_and_cheap() {
    let store = SimStore::new();
    let big = Bytes::from(vec![7_u8; 1 << 20]);
    for i in 0..50 {
        store
            .put(&p(&format!("dir{}/file{i}", i % 5)), big.clone())
            .unwrap();
    }
    let before = store.snapshot();
    let fork = store.fork();
    assert_eq!(fork.files(), store.files());
    assert!(fork.log().is_empty());

    fork.write_bytes(&p("dir0/file0"), "changed".into())
        .await
        .unwrap();
    fork.delete(&p("dir1/file1")).await.unwrap();
    store
        .write_bytes(&p("only-in-original"), "x".into())
        .await
        .unwrap();

    assert_eq!(store.get(&p("dir0/file0")).unwrap().len(), 1 << 20);
    assert!(store.get(&p("dir1/file1")).is_some());
    assert!(fork.get(&p("only-in-original")).is_none());
    assert_eq!(before.files().len(), 50, "a snapshot does not move");
    assert_eq!(before.used(), 50 << 20);

    // Contents are shared, not copied: the fork's untouched file is the
    // very same allocation.
    let (a, b) = (
        store.get(&p("dir2/file2")).unwrap(),
        fork.get(&p("dir2/file2")).unwrap(),
    );
    assert_eq!(a.as_ptr(), b.as_ptr());

    store.restore(&before);
    assert_eq!(store.files(), before.files());
    assert!(store.get(&p("only-in-original")).is_none());
    assert_eq!(store.usage().await.unwrap().used, Some(50 << 20));
}

#[tokio::test]
async fn clones_share_one_store() {
    let store = SimStore::new();
    let other = store.clone();
    store.write_bytes(&p("shared"), "x".into()).await.unwrap();
    assert_eq!(other.read_all(&p("shared")).await.unwrap(), "x");
    assert_eq!(other.count(Op::Write), 1);
    let erased: Arc<dyn Store> = Arc::new(other);
    assert_eq!(erased.read_all(&p("shared")).await.unwrap(), "x");
}

#[tokio::test]
async fn the_log_records_every_call() {
    let store = SimStore::new();
    store
        .write_bytes(&p("a.txt"), "hello".into())
        .await
        .unwrap();
    let _ = store.stat(&p("nope")).await;
    store.rename(&p("a.txt"), &p("b.txt")).await.unwrap();
    let _ = store.read_all(&p("b.txt")).await.unwrap();

    let log = store.log();
    let summary: Vec<_> = log
        .iter()
        .map(|r| (r.seq, r.op, r.path.as_str(), r.error, r.bytes))
        .collect();
    assert_eq!(
        summary,
        [
            (1, Op::Write, "a.txt", None, 5),
            (2, Op::Stat, "nope", Some(ErrorKind::NotFound), 0),
            (3, Op::Rename, "a.txt", None, 0),
            (4, Op::Read, "b.txt", None, 5),
        ]
    );
    assert_eq!(log[2].to, Some(p("b.txt")));
    assert!(log[0].ok() && !log[1].ok());
    assert_eq!(store.calls(), 4);
    assert_eq!(store.count(Op::Stat), 1);

    assert_eq!(store.take_log().len(), 4);
    assert!(store.log().is_empty());
    store.set_logging(false);
    store.stat(&RelPath::root()).await.unwrap();
    assert!(store.log().is_empty());
    assert_eq!(store.calls(), 5, "calls are still counted");
}

#[tokio::test]
async fn edits_from_outside_skip_the_log_and_the_faults() {
    let store = SimStore::with_abilities(Abilities::all().without(Ability::Write));
    store.inject(Fault::transient());
    store.put(&p("a/b.txt"), "x").unwrap();
    store
        .put_at(&p("a/c.txt"), "y", Timestamp::from_secs(5))
        .unwrap();
    store.mkdir(&p("empty/deeper")).unwrap();
    store.add_link(&p("a/link")).unwrap();
    store.add_special(&p("a/socket")).unwrap();
    assert!(store.set_read_only(&p("a/b.txt"), true));
    assert!(store.set_hidden(&p("a/c.txt"), true));
    assert!(store.touch(&p("a/b.txt"), Timestamp::from_secs(9)));
    assert!(!store.touch(&p("missing"), Timestamp::from_secs(9)));
    assert!(store.log().is_empty());
    assert_eq!(store.calls(), 0);

    let tree = store.tree();
    assert_eq!(tree[&p("a/b.txt")].modified, Timestamp::from_secs(9));
    assert_eq!(tree[&p("a/c.txt")].modified, Timestamp::from_secs(5));
    assert_eq!(tree[&p("a/link")].kind, EntryKind::Link);
    assert_eq!(tree[&p("a/socket")].kind, EntryKind::Other);
    assert_eq!(tree[&p("empty/deeper")].kind, EntryKind::Folder);
    assert_eq!(store.files().len(), 2);
    assert!(store.remove(&p("a")));
    assert!(!store.remove(&p("a")));
    assert_eq!(store.files().len(), 0);
    assert_eq!(store.snapshot().used(), 0);
}

#[tokio::test]
async fn links_and_special_files_are_reported_and_not_followed() {
    let store = SimStore::new();
    store.put(&p("d/file"), "x").unwrap();
    store.add_link(&p("d/link")).unwrap();
    store.add_special(&p("d/pipe")).unwrap();

    let kinds: Vec<_> = store
        .list_all(&p("d"))
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.name().to_owned(), e.kind, e.size))
        .collect();
    assert_eq!(
        kinds,
        [
            ("file".to_owned(), EntryKind::File, Some(1)),
            ("link".to_owned(), EntryKind::Link, None),
            ("pipe".to_owned(), EntryKind::Other, None),
        ]
    );
    let read = store.read(&p("d/link"), None).await.err().unwrap();
    assert_eq!(
        (read.kind(), read.reason()),
        (ErrorKind::Unsupported, Some(Reason::IsALink))
    );
    assert_eq!(
        store.stat(&p("d/link/below")).await.unwrap_err().kind(),
        ErrorKind::NotFound
    );
    let listed = store.list(&p("d/link")).await.err().unwrap();
    assert_eq!(
        (listed.kind(), listed.reason()),
        (ErrorKind::Conflict, Some(Reason::NotAFolder))
    );
    assert_eq!(
        store.read(&p("d/pipe"), None).await.err().unwrap().kind(),
        ErrorKind::Unsupported
    );
    // A link can be deleted like a file; what it pointed at is not ours.
    store.delete(&p("d/link")).await.unwrap();
    assert_eq!(store.walk_all(&RelPath::root()).await.unwrap().len(), 3);
}

#[tokio::test]
async fn flags_show_in_entries_and_are_enforced() {
    let store = SimStore::new();
    store.put(&p(".dotfile"), "x").unwrap();
    store.put(&p("plain"), "x").unwrap();
    store.put(&p("locked"), "x").unwrap();
    store.set_hidden(&p("plain"), true);
    store.set_read_only(&p("locked"), true);

    assert!(
        store.stat(&p(".dotfile")).await.unwrap().hidden,
        "a dot-file is hidden"
    );
    assert!(store.stat(&p("plain")).await.unwrap().hidden);
    let locked = store.stat(&p("locked")).await.unwrap();
    assert!(locked.read_only && !locked.hidden);
    assert_eq!(
        store
            .write_bytes(&p("locked"), "y".into())
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Permission
    );
    assert_eq!(
        store.delete(&p("locked")).await.unwrap_err().kind(),
        ErrorKind::Permission
    );
    assert_eq!(store.get(&p("locked")).unwrap(), "x");
}

#[tokio::test]
async fn the_root_cannot_be_deleted_renamed_or_written() {
    let store = SimStore::new();
    store.put(&p("keep"), "x").unwrap();
    let root = RelPath::root();
    assert_eq!(
        store.delete(&root).await.unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        store
            .rename(&root, &p("elsewhere"))
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported
    );
    let rename_onto = store.rename(&p("keep"), &root).await.unwrap_err();
    assert_eq!(rename_onto.kind(), ErrorKind::Conflict);
    let write = store.write_bytes(&root, "x".into()).await.unwrap_err();
    assert_eq!(
        (write.kind(), write.reason()),
        (ErrorKind::Conflict, Some(Reason::IsAFolder))
    );
    let read = store.read(&root, None).await.err().unwrap();
    assert_eq!(read.reason(), Some(Reason::IsAFolder));
    store.create_dir(&root).await.unwrap();
    assert_eq!(store.files().len(), 1);
}

#[tokio::test]
async fn a_full_store_refuses_writes_as_quota() {
    let store = SimStore::new();
    store.set_capacity(Some(10));
    store.write_bytes(&p("a"), "12345".into()).await.unwrap();
    store.write_bytes(&p("b"), "12345".into()).await.unwrap();
    let full = store.write_bytes(&p("c"), "1".into()).await.unwrap_err();
    assert_eq!(full.kind(), ErrorKind::Quota);
    assert!(!full.is_retryable(), "a full store is not retried");
    assert!(!store.exists(&p("c")).await.unwrap());
    // Replacing a file counts only the difference.
    store.write_bytes(&p("a"), "abcde".into()).await.unwrap();
    assert_eq!(
        store.copy(&p("a"), &p("d")).await.unwrap_err().kind(),
        ErrorKind::Quota,
        "a copy needs space too"
    );
    let usage = store.usage().await.unwrap();
    assert_eq!(
        (usage.used, usage.available, usage.total),
        (Some(10), Some(0), Some(10))
    );
    store.delete(&p("b")).await.unwrap();
    assert_eq!(store.usage().await.unwrap().available, Some(5));
}

#[tokio::test]
async fn reads_come_in_chunks_of_the_chosen_size() {
    let store = SimStore::new();
    store.set_chunk_size(4);
    store.put(&p("f"), "0123456789").unwrap();
    let chunks: Vec<_> = store
        .read(&p("f"), None)
        .await
        .unwrap()
        .map(|c| c.unwrap())
        .collect::<Vec<_>>()
        .await;
    assert_eq!(chunks, ["0123", "4567", "89"]);
    let ranged: Vec<_> = store
        .read(&p("f"), Some(ByteRange::new(3, 5)))
        .await
        .unwrap()
        .map(|c| c.unwrap())
        .collect::<Vec<_>>()
        .await;
    assert_eq!(ranged, ["3456", "7"]);
    assert_eq!(store.log().last().unwrap().bytes, 5);
}

// ---------------------------------------------------------------------------
// Switches: the store behaves as each ability says.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn without_atomic_writes_a_partial_file_is_visible_and_left_behind() {
    let store = SimStore::with_abilities(Abilities::all().without(Ability::AtomicWrites));
    store.put(&p("f"), "old content").unwrap();
    store.inject(Fault::transient().on(Op::Write).once().when(When::Mid(3)));
    let body = Body::from_stream(bytes_stream([
        Bytes::from("ab"),
        Bytes::from("cd"),
        Bytes::from("ef"),
    ]));
    let failed = store
        .write(&p("f"), body, WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(failed.reason(), Some(Reason::Injected));
    assert_eq!(
        store.get(&p("f")).unwrap(),
        "abc",
        "exactly the bytes before the fault"
    );
    assert_eq!(
        store.log().last().unwrap().error,
        Some(ErrorKind::Unreachable)
    );

    // With atomic writes the same failure leaves the old file whole.
    let atomic = SimStore::new();
    atomic.put(&p("f"), "old content").unwrap();
    atomic.inject(Fault::transient().on(Op::Write).once().when(When::Mid(3)));
    atomic
        .write_bytes(&p("f"), "abcdef".into())
        .await
        .unwrap_err();
    assert_eq!(atomic.get(&p("f")).unwrap(), "old content");
    atomic.inject(Fault::transient().on(Op::Write).once().when(When::Mid(3)));
    atomic
        .write_bytes(&p("new"), "abcdef".into())
        .await
        .unwrap_err();
    assert!(atomic.get(&p("new")).is_none());
}

#[tokio::test]
async fn a_mid_write_fault_past_the_end_strikes_at_the_end() {
    let store = SimStore::with_abilities(Abilities::all().without(Ability::AtomicWrites));
    store.inject(
        Fault::transient()
            .on(Op::Write)
            .once()
            .when(When::Mid(1_000)),
    );
    store
        .write_bytes(&p("f"), "short".into())
        .await
        .unwrap_err();
    assert_eq!(
        store.get(&p("f")).unwrap(),
        "short",
        "all the bytes arrived, and it still failed"
    );
    assert_eq!(store.log()[0].bytes, 5);
}

#[tokio::test]
async fn without_one_step_rename_both_names_exist_in_between() {
    let store = SimStore::with_abilities(Abilities::all().without(Ability::AtomicRename));
    store.put(&p("from"), "x").unwrap();
    store.inject(Fault::transient().on(Op::Rename).once().when(When::Mid(0)));
    store.rename(&p("from"), &p("to")).await.unwrap_err();
    assert_eq!(
        store.files().len(),
        2,
        "interrupted between the copy and the delete"
    );
    assert_eq!(store.snapshot().used(), 2);

    // A retry now finds the destination taken: the caller has to look.
    let again = store.rename(&p("from"), &p("to")).await.unwrap_err();
    assert_eq!(again.reason(), Some(Reason::AlreadyExists));

    // On a store with one-step rename the same fault changes nothing.
    let atomic = SimStore::new();
    atomic.put(&p("from"), "x").unwrap();
    atomic.inject(Fault::transient().on(Op::Rename).once().when(When::Mid(0)));
    atomic.rename(&p("from"), &p("to")).await.unwrap_err();
    assert_eq!(atomic.files().keys().collect::<Vec<_>>(), ["from"]);
    atomic.rename(&p("from"), &p("to")).await.unwrap();
    assert_eq!(atomic.files().keys().collect::<Vec<_>>(), ["to"]);
}

#[tokio::test]
async fn without_empty_folders_folders_come_and_go_with_their_files() {
    let store = SimStore::with_abilities(Abilities::all().without(Ability::EmptyFolders));
    store.create_dir(&p("a/b")).await.unwrap();
    assert!(store.tree().is_empty());
    store.write_bytes(&p("a/b/f"), "x".into()).await.unwrap();
    assert_eq!(store.stat(&p("a")).await.unwrap().kind, EntryKind::Folder);
    store.rename(&p("a/b/f"), &p("c/f")).await.unwrap();
    assert_eq!(
        store.tree().keys().map(RelPath::as_str).collect::<Vec<_>>(),
        ["c", "c/f"]
    );
    store.delete(&p("c/f")).await.unwrap();
    assert!(store.tree().is_empty());
    // Switching the ability off sweeps existing empty folders away.
    let other = SimStore::new();
    other.mkdir(&p("hollow/inside")).unwrap();
    other.put(&p("full/f"), "x").unwrap();
    other.set_ability(Ability::EmptyFolders, false);
    assert_eq!(
        other.tree().keys().map(RelPath::as_str).collect::<Vec<_>>(),
        ["full", "full/f"]
    );
}

#[tokio::test]
async fn case_blind_names_match_without_case_and_keep_their_spelling() {
    let store = SimStore::with_abilities(Abilities::all().without(Ability::CaseSensitive));
    store
        .write_bytes(&p("Photos/Beach.JPG"), "1".into())
        .await
        .unwrap();
    assert_eq!(store.read_all(&p("photos/beach.jpg")).await.unwrap(), "1");
    // stat answers at the path it was asked for; a listing shows the name
    // as written.
    assert_eq!(
        store.stat(&p("PHOTOS/BEACH.jpg")).await.unwrap().path,
        p("PHOTOS/BEACH.jpg")
    );
    let listed = store.list_all(&p("PHOTOS")).await.unwrap();
    assert_eq!(listed[0].path, p("PHOTOS/Beach.JPG"));
    assert_eq!(
        store.tree().keys().map(RelPath::as_str).collect::<Vec<_>>(),
        ["Photos", "Photos/Beach.JPG"]
    );

    let taken = store
        .rename(&p("photos/beach.jpg"), &p("PHOTOS/other"))
        .await;
    assert!(taken.is_ok());
    store.put(&p("Photos/a"), "a").unwrap();
    let clash = store
        .rename(&p("Photos/other"), &p("photos/A"))
        .await
        .unwrap_err();
    assert_eq!(clash.reason(), Some(Reason::AlreadyExists));
}

#[tokio::test]
async fn switching_case_sensitivity_off_merges_colliding_names() {
    let store = SimStore::new();
    store.put(&p("Readme"), "first in sort order").unwrap();
    store.put(&p("readme"), "second").unwrap();
    store.put(&p("README"), "zeroth").unwrap();
    store.set_ability(Ability::CaseSensitive, false);
    // SPEC §6.5: the first in sort order is the one that counts.
    assert_eq!(
        store.files().into_iter().collect::<Vec<_>>(),
        [("README".to_owned(), Bytes::from("zeroth"))]
    );
    assert_eq!(store.snapshot().used(), 6);
}

#[tokio::test]
async fn unicode_forms_are_one_name_unless_the_store_tells_them_apart() {
    let blind = SimStore::with_abilities(Abilities::all().without(Ability::NormalizationSensitive));
    blind
        .write_bytes(&p("caf\u{e9}"), "x".into())
        .await
        .unwrap();
    assert!(blind.exists(&p("cafe\u{301}")).await.unwrap());
    assert_eq!(
        blind.list_all(&RelPath::root()).await.unwrap()[0].name(),
        "caf\u{e9}",
        "as written"
    );

    let exact = SimStore::new();
    exact
        .write_bytes(&p("caf\u{e9}"), "x".into())
        .await
        .unwrap();
    assert!(!exact.exists(&p("cafe\u{301}")).await.unwrap());
}

#[tokio::test]
async fn version_preconditions_guard_a_replacement() {
    let store = SimStore::new();
    let first = store.write_bytes(&p("f"), "one".into()).await.unwrap();
    // Someone else changes the file between the plan and the write.
    store.put(&p("f"), "theirs").unwrap();
    let lost = store
        .write(
            &p("f"),
            Body::from("mine"),
            WriteOptions::new().if_version(first.version.clone().unwrap()),
        )
        .await
        .unwrap_err();
    assert_eq!(lost.reason(), Some(Reason::VersionMismatch));
    assert_eq!(store.get(&p("f")).unwrap(), "theirs", "nothing is lost");
    assert_eq!(Precondition::default(), Precondition::None);

    // The check is made again when the bytes have arrived: a change during
    // the transfer is caught too.
    let current = store.stat(&p("f")).await.unwrap().version.unwrap();
    let racing = store.clone();
    let body = Body::from_stream(futures_util::stream::once(async move {
        racing.put(&p("f"), "changed during the transfer").unwrap();
        Ok(Bytes::from("mine"))
    }));
    let lost = store
        .write(&p("f"), body, WriteOptions::new().if_version(current))
        .await
        .unwrap_err();
    assert_eq!(lost.reason(), Some(Reason::VersionMismatch));
    assert_eq!(store.get(&p("f")).unwrap(), "changed during the transfer");
    let unknown = store
        .write(
            &p("f"),
            Body::from("x"),
            WriteOptions::new().if_version(Version::new("v0")),
        )
        .await
        .unwrap_err();
    assert_eq!(unknown.kind(), ErrorKind::Conflict);
}

// ---------------------------------------------------------------------------
// Faults.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_fault_before_changes_nothing_and_one_after_changes_everything() {
    let store = SimStore::new();
    store.inject(Fault::transient().on(Op::Write).once());
    store.write_bytes(&p("f"), "x".into()).await.unwrap_err();
    assert!(store.get(&p("f")).is_none());

    store.inject(Fault::transient().on(Op::Write).once().when(When::After));
    let lost_reply = store.write_bytes(&p("f"), "x".into()).await.unwrap_err();
    assert!(lost_reply.is_retryable());
    assert_eq!(
        store.get(&p("f")).unwrap(),
        "x",
        "the write happened; only the reply was lost"
    );

    store.inject(Fault::transient().on(Op::Delete).once().when(When::After));
    store.delete(&p("f")).await.unwrap_err();
    assert!(store.get(&p("f")).is_none());
    assert_eq!(
        store.delete(&p("f")).await.unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

#[tokio::test]
async fn fail_after_cuts_the_store_off_until_cleared() {
    let store = SimStore::new();
    store.fail_after(2, injected(ErrorKind::Unreachable));
    store.write_bytes(&p("a"), "1".into()).await.unwrap();
    store.write_bytes(&p("b"), "2".into()).await.unwrap();
    for _ in 0..3 {
        assert_eq!(
            store
                .write_bytes(&p("c"), "3".into())
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::Unreachable
        );
        assert_eq!(
            store.stat(&p("a")).await.unwrap_err().kind(),
            ErrorKind::Unreachable
        );
    }
    store.clear_faults();
    store.write_bytes(&p("c"), "3".into()).await.unwrap();
    assert_eq!(store.files().len(), 3);
}

#[tokio::test]
async fn interrupting_after_every_possible_number_of_changes_is_recoverable() {
    // The shape of the test for promise P4 (SPEC §7): cut the store off
    // after n changes for every n, then finish the job, and compare.
    async fn job(store: &SimStore) -> Result<()> {
        for i in 0..4 {
            let path = p(&format!("d/f{i}"));
            if !store.exists(&path).await? {
                store
                    .write_bytes(&path, Bytes::from(format!("{i}")))
                    .await?;
            }
        }
        if store.exists(&p("d/f0")).await? {
            store.rename(&p("d/f0"), &p("d/renamed")).await?;
        }
        Ok(())
    }
    let reference = SimStore::new();
    job(&reference).await.unwrap();
    for n in 0..5 {
        let store = SimStore::new();
        store.inject(Fault::transient().on(OpSet::MUTATING).skip(n));
        job(&store).await.unwrap_err();
        store.clear_faults();
        job(&store).await.unwrap();
        // One run recreates f0 after the rename; the job is written to be
        // idempotent enough that files agree apart from that.
        let mut files = store.files();
        files.remove("d/f0");
        assert_eq!(files, reference.files(), "cut off after {n} changes");
    }
}

#[tokio::test]
async fn faults_strike_inside_streams() {
    let store = SimStore::new();
    store.set_chunk_size(2);
    store.put(&p("f"), "abcdefgh").unwrap();
    for i in 0..5 {
        store.put(&p(&format!("d/{i}")), "x").unwrap();
    }

    store.inject(Fault::transient().on(Op::Read).once().when(When::Mid(5)));
    let mut read = store.read(&p("f"), None).await.unwrap();
    let mut got = Vec::new();
    let error = loop {
        match read.next().await.unwrap() {
            Ok(chunk) => got.extend_from_slice(&chunk),
            Err(error) => break error,
        }
    };
    assert_eq!(got, b"abcde", "exactly five bytes, then the error");
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert!(
        read.next().await.is_none(),
        "the stream ends after its error"
    );

    store.inject(Fault::transient().on(Op::List).once().when(When::Mid(2)));
    let listed: Vec<_> = store.list(&p("d")).await.unwrap().collect().await;
    assert_eq!(listed.len(), 3);
    assert!(listed[0].is_ok() && listed[1].is_ok() && listed[2].is_err());

    store.inject(Fault::transient().on(Op::Walk).once().when(When::Mid(100)));
    let walked: Vec<_> = store.walk(&RelPath::root()).await.unwrap().collect().await;
    assert_eq!(
        walked.len(),
        8,
        "seven entries and, past the end, the error"
    );
    assert!(walked.last().unwrap().is_err());

    // And with no fault, everything flows.
    assert_eq!(
        collect_bytes(store.read(&p("f"), None).await.unwrap())
            .await
            .unwrap(),
        "abcdefgh"
    );
}

#[tokio::test(start_paused = true)]
async fn latency_is_tokio_time() {
    let store = SimStore::new();
    store.put(&p("f"), "abcdef").unwrap();
    store.set_chunk_size(3);
    store.set_latency(Duration::from_secs(1));
    store.inject(Fault::delay(Duration::from_secs(10)).on(Op::Stat).once());
    store.inject(
        Fault::delay(Duration::from_secs(100))
            .on(Op::Stat)
            .once()
            .when(When::After),
    );
    store.inject(
        Fault::delay(Duration::from_secs(1_000))
            .on(Op::Read)
            .once()
            .when(When::Mid(3)),
    );

    let start = tokio::time::Instant::now();
    store.stat(&p("f")).await.unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(111));

    let start = tokio::time::Instant::now();
    let mut read = store.read(&p("f"), None).await.unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(1));
    assert_eq!(read.next().await.unwrap().unwrap(), "abc");
    assert_eq!(start.elapsed(), Duration::from_secs(1));
    assert_eq!(read.next().await.unwrap().unwrap(), "def");
    assert_eq!(
        start.elapsed(),
        Duration::from_secs(1_001),
        "the stall came between the chunks"
    );
    assert!(read.next().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn calls_in_flight_are_counted_streams_included() {
    let store = SimStore::new();
    store.put(&p("f"), "abcdef").unwrap();
    store.set_latency(Duration::from_millis(10));
    assert_eq!(store.max_in_flight(), 0);

    let f = p("f");
    let reads = (0..5).map(|_| store.read_all(&f));
    futures_util::future::join_all(reads).await;
    assert_eq!(store.max_in_flight(), 5);
    assert_eq!(store.in_flight(), 0);

    let open = store.read(&p("f"), None).await.unwrap();
    assert_eq!(store.in_flight(), 1, "an open stream is still in flight");
    drop(open);
    assert_eq!(store.in_flight(), 0);

    // A call dropped while it waits stops counting, and changes nothing.
    let abandoned = tokio::time::timeout(
        Duration::from_millis(1),
        store.write_bytes(&p("g"), "x".into()),
    )
    .await;
    assert!(abandoned.is_err());
    assert_eq!(store.in_flight(), 0);
    assert!(store.get(&p("g")).is_none());
}

// ---------------------------------------------------------------------------
// The change feed.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_change_feed_pages_pairs_renames_and_resets() {
    let store = SimStore::new();
    store.set_feed_page(2);
    store.put(&p("before"), "x").unwrap();
    let start = store.changes(None).await.unwrap().cursor;

    let made = store.write_bytes(&p("a"), "1".into()).await.unwrap();
    store.rename(&p("a"), &p("b")).await.unwrap();
    store.put(&p("outside"), "another device did this").unwrap();
    store.delete(&p("before")).await.unwrap();

    let mut cursor = start.clone();
    let mut all = Vec::new();
    let mut pages = 0;
    loop {
        let page = store.changes(Some(&cursor)).await.unwrap();
        assert!(page.changes.len() <= 2);
        all.extend(page.changes);
        cursor = page.cursor;
        pages += 1;
        if !page.more {
            break;
        }
    }
    assert!(pages >= 2, "a small page size makes several pages");
    // "a" was written and then renamed away: its creation is covered by
    // its removal, which carries the identity that reappears at "b".
    let removed_a = all.iter().find_map(|c| match c {
        Change::Removed { path, store_id } if path == &p("a") => Some(store_id.clone()),
        _ => None,
    });
    assert_eq!(removed_a.unwrap(), made.store_id);
    let arrived_b = all.iter().find_map(|c| match c {
        Change::Upserted(entry) if entry.path == p("b") => Some(entry.store_id.clone()),
        _ => None,
    });
    assert_eq!(
        arrived_b.unwrap(),
        made.store_id,
        "a rename is a removal and an arrival of one identity"
    );
    assert!(
        all.iter().any(|c| c.path() == Some(&p("outside"))),
        "edits from outside are in the feed"
    );
    assert!(
        all.iter()
            .any(|c| matches!(c, Change::Removed { path, .. } if path == &p("before")))
    );

    // Nothing new: an empty page and the same position.
    let quiet = store.changes(Some(&cursor)).await.unwrap();
    assert!(quiet.changes.is_empty() && !quiet.more && !quiet.reset);

    // The store forgets its history: every old cursor is too old.
    store.expire_feed();
    let reset = store.changes(Some(&start)).await.unwrap();
    assert!(reset.reset && reset.changes.is_empty());
    let fresh = store.changes(Some(&reset.cursor)).await.unwrap();
    assert!(!fresh.reset);
    let nonsense = store
        .changes(Some(&ChangeCursor::new("not a cursor")))
        .await
        .unwrap();
    assert!(nonsense.reset);
}

// ---------------------------------------------------------------------------
// A model check: the persistent tree agrees with a plain map.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Step {
    Write(usize, u8),
    Delete(usize),
    Rename(usize, usize),
    Copy(usize, usize),
    Snapshot,
    Restore,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0..8_usize, any::<u8>()).prop_map(|(i, b)| Step::Write(i, b)),
        2 => (0..8_usize).prop_map(Step::Delete),
        2 => (0..8_usize, 0..8_usize).prop_map(|(a, b)| Step::Rename(a, b)),
        1 => (0..8_usize, 0..8_usize).prop_map(|(a, b)| Step::Copy(a, b)),
        1 => Just(Step::Snapshot),
        1 => Just(Step::Restore),
    ]
}

const PATHS: [&str; 8] = ["a", "b", "d/a", "d/b", "d/e/a", "d/e/b", "x/y/z", "x/w"];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn the_tree_agrees_with_a_plain_map(steps in prop::collection::vec(step(), 1..60)) {
        use std::collections::BTreeMap;
        let store = SimStore::new();
        store.set_logging(false);
        let mut model: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut saved: Option<(SimSnapshot, BTreeMap<String, Vec<u8>>)> = None;
        runtime().block_on(async {
            for step in steps {
                match step {
                    Step::Write(i, byte) => {
                        let content = vec![byte; usize::from(byte % 5)];
                        let result = store.write_bytes(&p(PATHS[i]), content.clone().into()).await;
                        // Refused exactly when a folder is in the way.
                        let blocked = model.keys().any(|k| k.starts_with(&format!("{}/", PATHS[i])));
                        prop_assert_eq!(result.is_err(), blocked);
                        if !blocked {
                            model.insert(PATHS[i].to_owned(), content);
                        }
                    }
                    Step::Delete(i) => {
                        let result = store.delete(&p(PATHS[i])).await;
                        prop_assert_eq!(result.is_ok(), model.remove(PATHS[i]).is_some());
                    }
                    Step::Rename(a, b) => {
                        let result = store.rename(&p(PATHS[a]), &p(PATHS[b])).await;
                        let (from, to) = (PATHS[a], PATHS[b]);
                        let allowed = model.contains_key(from)
                            && (a == b
                                || (!model.contains_key(to)
                                    && !model.keys().any(|k| k.starts_with(&format!("{to}/")))));
                        prop_assert_eq!(result.is_ok(), allowed, "rename {} -> {}: {:?}", from, to, result);
                        if allowed && a != b {
                            let content = model.remove(from).unwrap();
                            model.insert(to.to_owned(), content);
                        }
                    }
                    Step::Copy(a, b) => {
                        let result = store.copy(&p(PATHS[a]), &p(PATHS[b])).await;
                        let (from, to) = (PATHS[a], PATHS[b]);
                        let allowed = model.contains_key(from)
                            && !model.contains_key(to)
                            && !model.keys().any(|k| k.starts_with(&format!("{to}/")));
                        prop_assert_eq!(result.is_ok(), allowed);
                        if allowed {
                            let content = model[from].clone();
                            model.insert(to.to_owned(), content);
                        }
                    }
                    Step::Snapshot => saved = Some((store.snapshot(), model.clone())),
                    Step::Restore => {
                        if let Some((snapshot, then)) = &saved {
                            store.restore(snapshot);
                            model = then.clone();
                        }
                    }
                }
                let files: BTreeMap<String, Vec<u8>> =
                    store.files().into_iter().map(|(k, v)| (k, v.to_vec())).collect();
                prop_assert_eq!(&files, &model);
                let used: u64 = model.values().map(|v| v.len() as u64).sum();
                prop_assert_eq!(store.snapshot().used(), used);
                if let Some((snapshot, then)) = &saved {
                    let kept: BTreeMap<String, Vec<u8>> =
                        snapshot.files().into_iter().map(|(k, v)| (k, v.to_vec())).collect();
                    prop_assert_eq!(&kept, then, "a snapshot never moves");
                }
            }
            Ok(())
        })?;
    }
}

/// SPEC §6.19: the top folder has an ID while the store keeps IDs, the
/// same one whatever is done inside it, and another once it is replaced.
#[tokio::test]
async fn the_top_folder_has_an_id_until_it_is_replaced() {
    let store = SimStore::new();
    let read = |store: &SimStore| {
        let store = store.clone();
        async move {
            store
                .stat(&RelPath::root())
                .await
                .unwrap()
                .store_id
                .map(|id| id.as_str().to_owned())
        }
    };
    let first = read(&store).await;
    assert!(first.is_some() && first == store.top_id());
    store.put(&RelPath::new("a.txt").unwrap(), "a").unwrap();
    store.remove(&RelPath::new("a.txt").unwrap());
    assert_eq!(read(&store).await, first);
    assert_eq!(read(&store.fork()).await, first);
    store.replace_root();
    let second = read(&store).await;
    assert!(second.is_some() && second != first);
    store.replace_root();
    assert!(![first, second].contains(&read(&store).await));
    store.set_ability(Ability::StableIds, false);
    assert_eq!((read(&store).await, store.top_id()), (None, None));
}
