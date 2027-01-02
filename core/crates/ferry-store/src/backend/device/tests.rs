#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use futures_util::StreamExt;
use proptest::prelude::*;
use tempfile::TempDir;

use super::*;
use crate::backend::sim::SimStore;
use crate::body::bytes_stream;
use crate::store::StoreExt;
use crate::testing::conformance;
use crate::{ErrorKind, ProbeOutcome};

fn p(s: &str) -> RelPath {
    RelPath::new(s).unwrap()
}

/// A store on a fresh temporary folder. Writes are not flushed to the
/// device: these tests make thousands of small files.
fn fresh() -> (TempDir, DeviceStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = DeviceStore::new(dir.path()).with_sync_writes(false);
    (dir, store)
}

async fn probed() -> (TempDir, DeviceStore) {
    let (dir, store) = fresh();
    let store = store.probed().await.unwrap();
    (dir, store)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
}

// ---------------------------------------------------------------------------
// Conformance and the probe, on the real file system under the temp folder.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn conforms_once_probed() {
    let (dir, store) = probed().await;
    let report = conformance::run(&store).await;
    report.assert_passed();
    let skipped: Vec<_> = report.skipped().map(|r| r.name).collect();
    assert_eq!(
        skipped,
        [
            "read_only_location_refuses_changes",
            "write_is_atomic_where_declared",
            "folders_exist_only_while_full_where_declared",
        ],
        "only the checks for abilities a device folder lacks are skipped"
    );
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "nothing is left behind"
    );
}

#[tokio::test]
async fn conforms_with_writes_flushed_to_the_device() {
    let dir = tempfile::tempdir().unwrap();
    let store = DeviceStore::new(dir.path()).probed().await.unwrap();
    conformance::run(&store).await.assert_passed();
}

#[tokio::test]
async fn conforms_behind_the_four_layers() {
    let (_dir, store) = probed().await;
    let stacked = crate::layer::stack(Arc::new(store), &crate::layer::LayerConfig::default());
    conformance::run(&*stacked).await.assert_passed();
}

#[tokio::test]
async fn the_probe_tests_the_volume_and_says_what_it_found() {
    let (dir, store) = fresh();
    let report = store.probe().await.unwrap();
    let found = report.abilities;
    eprintln!("probe of {}: {found:?}", std::env::consts::OS);
    for check in &report.checks {
        eprintln!(
            "  {:<24} {:?}: {}",
            check.ability.code(),
            check.outcome,
            check.note
        );
    }

    // What a local folder always has, whatever the volume.
    for ability in [
        Ability::Write,
        Ability::ModifiedTimes,
        Ability::SetModified,
        Ability::Rename,
        Ability::Copy,
        Ability::EmptyFolders,
        Ability::RangeReads,
        Ability::WriteIfAbsent,
    ] {
        assert!(found.has(ability), "{ability}: {:?}", report.check(ability));
    }
    // And what it never has.
    for ability in [
        Ability::VersionTags,
        Ability::ContentHash,
        Ability::ChangeFeed,
        Ability::WriteIfVersion,
        Ability::AtomicWrites,
    ] {
        assert!(
            !found.has(ability),
            "{ability}: {:?}",
            report.check(ability)
        );
    }
    assert_eq!(
        report.check(Ability::AtomicWrites).unwrap().outcome,
        ProbeOutcome::Absent,
        "the probe saw a half-written file, as the backend declares"
    );
    if cfg!(unix) {
        assert!(found.has(Ability::StableIds) && found.has(Ability::Usage));
    }
    assert!(matches!(found.modified_precision_ms, 1 | 1_000 | 2_000));

    // The two that vary really were tested, against the file system itself.
    let twin = dir.path().join("CaseTwin");
    std::fs::write(dir.path().join("casetwin"), "x").unwrap();
    assert_eq!(found.has(Ability::CaseSensitive), !twin.exists());
    assert_ne!(
        report.check(Ability::CaseSensitive).unwrap().outcome,
        ProbeOutcome::Untested
    );
    assert_ne!(
        report
            .check(Ability::NormalizationSensitive)
            .unwrap()
            .outcome,
        ProbeOutcome::Untested
    );
    std::fs::remove_file(dir.path().join("casetwin")).unwrap();

    // On this platform's own file system the declaration was already right.
    let surprises: Vec<_> = report.surprises().collect();
    assert!(
        surprises.is_empty(),
        "the platform default is wrong here: {surprises:?}"
    );
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "the probe cleaned up"
    );
}

#[tokio::test]
async fn a_missing_root_is_not_found_not_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let store = DeviceStore::new(dir.path().join("does/not/exist"));
    assert_eq!(
        store.stat(&RelPath::root()).await.unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        store.list(&RelPath::root()).await.err().unwrap().kind(),
        ErrorKind::NotFound
    );
    assert_eq!(store.probe().await.unwrap_err().kind(), ErrorKind::NotFound);
    // Writing creates the folders on the way, the root included.
    store.write_bytes(&p("a.txt"), "x".into()).await.unwrap();
    assert_eq!(
        store.stat(&RelPath::root()).await.unwrap().kind,
        EntryKind::Folder
    );
}

// ---------------------------------------------------------------------------
// Links and special files (SPEC §6.3).
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[tokio::test]
async fn links_are_reported_and_never_followed() {
    use std::os::unix::fs::symlink;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "outside the location").unwrap();
    std::fs::create_dir(outside.path().join("sub")).unwrap();

    let (dir, store) = fresh();
    std::fs::write(dir.path().join("real.txt"), "real").unwrap();
    symlink(
        outside.path().join("secret.txt"),
        dir.path().join("file-link"),
    )
    .unwrap();
    symlink(outside.path(), dir.path().join("dir-link")).unwrap();
    symlink(dir.path().join("nowhere"), dir.path().join("dangling")).unwrap();

    let listed: BTreeMap<String, EntryKind> = store
        .list_all(&RelPath::root())
        .await
        .unwrap()
        .into_iter()
        .map(|entry| (entry.name().to_owned(), entry.kind))
        .collect();
    assert_eq!(
        listed,
        BTreeMap::from([
            ("dangling".to_owned(), EntryKind::Link),
            ("dir-link".to_owned(), EntryKind::Link),
            ("file-link".to_owned(), EntryKind::Link),
            ("real.txt".to_owned(), EntryKind::File),
        ])
    );
    assert_eq!(
        store.stat(&p("file-link")).await.unwrap().size,
        None,
        "a link has no content size"
    );

    // Reading a link, or through one, is refused.
    let read = store.read(&p("file-link"), None).await.err().unwrap();
    assert_eq!(
        (read.kind(), read.reason()),
        (ErrorKind::Unsupported, Some(Reason::IsALink))
    );
    assert_eq!(
        store
            .stat(&p("dir-link/secret.txt"))
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        store
            .read(&p("dir-link/secret.txt"), None)
            .await
            .err()
            .unwrap()
            .kind(),
        ErrorKind::NotFound
    );
    let listing = store.list(&p("dir-link")).await.err().unwrap();
    assert_eq!(
        (listing.kind(), listing.reason()),
        (ErrorKind::Conflict, Some(Reason::NotAFolder))
    );

    // A walk reports the links and does not go below them.
    let walked = store.walk_all(&RelPath::root()).await.unwrap();
    assert_eq!(walked.len(), 4);
    assert!(walked.iter().all(|entry| entry.path.depth() == 1));

    // Nothing is written through a link, to a file or below a folder.
    let through = store
        .write_bytes(&p("dir-link/planted.txt"), "x".into())
        .await
        .unwrap_err();
    assert_eq!(
        (through.kind(), through.reason()),
        (ErrorKind::Conflict, Some(Reason::NotAFolder))
    );
    let onto = store
        .write_bytes(&p("file-link"), "overwritten".into())
        .await
        .unwrap_err();
    assert_eq!(onto.reason(), Some(Reason::IsALink));
    assert!(store.create_dir(&p("dir-link/sub2")).await.is_err());
    assert!(
        store
            .rename(&p("real.txt"), &p("dir-link/moved.txt"))
            .await
            .is_err()
    );
    assert!(
        store
            .copy(&p("real.txt"), &p("dir-link/copied.txt"))
            .await
            .is_err()
    );
    assert!(
        store
            .copy(&p("file-link"), &p("copy-of-link"))
            .await
            .is_err()
    );
    assert!(
        store
            .set_modified(&p("file-link"), Timestamp::from_secs(1))
            .await
            .is_err()
    );
    assert_eq!(
        std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
        "outside the location"
    );
    assert_eq!(
        std::fs::read_dir(outside.path()).unwrap().count(),
        2,
        "nothing was planted outside"
    );

    // Deleting a link removes the link and nothing else.
    store.delete(&p("dir-link")).await.unwrap();
    store.delete(&p("file-link")).await.unwrap();
    store.delete(&p("dangling")).await.unwrap();
    assert!(outside.path().join("secret.txt").exists());
    assert!(outside.path().join("sub").exists());
    assert_eq!(store.list_all(&RelPath::root()).await.unwrap().len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn a_root_reached_through_a_link_is_still_the_root() {
    use std::os::unix::fs::symlink;
    let real = tempfile::tempdir().unwrap();
    let holder = tempfile::tempdir().unwrap();
    let alias = holder.path().join("alias");
    symlink(real.path(), &alias).unwrap();
    let store = DeviceStore::new(&alias).with_sync_writes(false);
    assert_eq!(
        store.stat(&RelPath::root()).await.unwrap().kind,
        EntryKind::Folder
    );
    store.write_bytes(&p("d/f.txt"), "x".into()).await.unwrap();
    assert_eq!(store.list_all(&p("d")).await.unwrap().len(), 1);
    assert!(real.path().join("d/f.txt").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn special_files_are_reported_as_other() {
    let (dir, store) = fresh();
    let socket = dir.path().join("sock");
    if let Err(error) = std::os::unix::net::UnixListener::bind(&socket) {
        eprintln!(
            "SKIPPED special_files_are_reported_as_other: cannot make a socket here: {error}"
        );
        return;
    }
    let entry = store.stat(&p("sock")).await.unwrap();
    assert_eq!((entry.kind, entry.size), (EntryKind::Other, None));
    assert_eq!(
        store.read(&p("sock"), None).await.err().unwrap().kind(),
        ErrorKind::Unsupported
    );
    assert!(store.copy(&p("sock"), &p("sock2")).await.is_err());
    store.delete(&p("sock")).await.unwrap();
}

// ---------------------------------------------------------------------------
// Flags, identities, usage.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn hidden_and_read_only_flags_are_reported() {
    let (dir, store) = fresh();
    store.write_bytes(&p(".hidden"), "x".into()).await.unwrap();
    store.write_bytes(&p("plain"), "x".into()).await.unwrap();
    store.create_dir(&p(".git")).await.unwrap();
    assert!(store.stat(&p(".hidden")).await.unwrap().hidden);
    assert!(store.stat(&p(".git")).await.unwrap().hidden);
    let plain = store.stat(&p("plain")).await.unwrap();
    assert!(!plain.hidden && !plain.read_only);

    let mut permissions = std::fs::metadata(dir.path().join("plain"))
        .unwrap()
        .permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(dir.path().join("plain"), permissions).unwrap();
    assert!(store.stat(&p("plain")).await.unwrap().read_only);
    let listed = store.list_all(&RelPath::root()).await.unwrap();
    assert!(
        listed
            .iter()
            .find(|e| e.name() == "plain")
            .unwrap()
            .read_only
    );
    assert!(
        !listed
            .iter()
            .find(|e| e.name() == ".git")
            .unwrap()
            .read_only
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_finder_hidden_flag_is_reported() {
    let (dir, store) = fresh();
    store.write_bytes(&p("flagged"), "x".into()).await.unwrap();
    let status = std::process::Command::new("chflags")
        .arg("hidden")
        .arg(dir.path().join("flagged"))
        .status();
    if !matches!(status, Ok(status) if status.success()) {
        eprintln!("SKIPPED the_finder_hidden_flag_is_reported: chflags is not available");
        return;
    }
    assert!(store.stat(&p("flagged")).await.unwrap().hidden);
}

#[cfg(unix)]
#[tokio::test]
async fn a_read_only_file_refuses_a_write_as_permission() {
    use std::os::unix::fs::PermissionsExt as _;
    let (dir, store) = fresh();
    store.write_bytes(&p("locked/f"), "x".into()).await.unwrap();
    std::fs::set_permissions(
        dir.path().join("locked/f"),
        std::fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    if std::fs::OpenOptions::new()
        .write(true)
        .open(dir.path().join("locked/f"))
        .is_ok()
    {
        eprintln!("SKIPPED a_read_only_file_refuses_a_write_as_permission: running as root");
        return;
    }
    let error = store
        .write_bytes(&p("locked/f"), "y".into())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission);
    assert_eq!(error.path(), Some(&p("locked/f")));
    // A folder that cannot be entered is Permission too, not NotFound.
    std::fs::set_permissions(
        dir.path().join("locked"),
        std::fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    let listing = store.list(&p("locked")).await.err().unwrap();
    let stat = store.stat(&p("locked/f")).await.unwrap_err();
    std::fs::set_permissions(
        dir.path().join("locked"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    assert_eq!(listing.kind(), ErrorKind::Permission);
    assert_eq!(stat.kind(), ErrorKind::Permission);
}

#[cfg(unix)]
#[tokio::test]
async fn identities_are_the_file_systems_own() {
    use std::os::unix::fs::MetadataExt as _;
    let (dir, store) = fresh();
    let entry = store.write_bytes(&p("f"), "x".into()).await.unwrap();
    let meta = std::fs::metadata(dir.path().join("f")).unwrap();
    assert_eq!(
        entry.store_id.unwrap().as_str(),
        format!("{:x}:{:x}", meta.dev(), meta.ino())
    );
    // Folders have one too, so a renamed folder can be followed (SPEC §6.4).
    store.create_dir(&p("d")).await.unwrap();
    let before = store.stat(&p("d")).await.unwrap().store_id;
    store.rename(&p("d"), &p("e")).await.unwrap();
    assert!(before.is_some());
    assert_eq!(store.stat(&p("e")).await.unwrap().store_id, before);
    // Rewriting in place keeps the identity.
    let again = store.write_bytes(&p("f"), "longer".into()).await.unwrap();
    assert_eq!(
        again.store_id.unwrap().as_str(),
        format!("{:x}:{:x}", meta.dev(), meta.ino())
    );
}

#[cfg(unix)]
#[tokio::test]
async fn usage_is_the_volumes() {
    let (_dir, store) = fresh();
    let usage = store.usage().await.unwrap();
    let (used, available, total) = (
        usage.used.unwrap(),
        usage.available.unwrap(),
        usage.total.unwrap(),
    );
    assert!(
        total > 0 && available <= total && used <= total,
        "{usage:?}"
    );
}

// ---------------------------------------------------------------------------
// Writes: honest about not being atomic.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_failed_write_leaves_what_had_arrived() {
    let (dir, store) = fresh();
    store
        .write_bytes(&p("f"), "the old content, which is longer".into())
        .await
        .unwrap();
    let body = Body::from_stream(futures_util::stream::iter([
        Ok(Bytes::from("new ")),
        Ok(Bytes::from("bytes")),
        Err(Error::unreachable("the source went away")),
    ]));
    let error = store
        .write(&p("f"), body, WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("f")).unwrap(),
        "new bytes",
        "no AtomicWrites: this is why the engine uses a temporary name (SPEC §6.6)"
    );
    let wrong = store
        .write(
            &p("g"),
            Body::from("abc"),
            WriteOptions::new().expect_size(4),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (wrong.kind(), wrong.reason()),
        (ErrorKind::Corrupt, Some(Reason::SizeMismatch))
    );
    assert!(!store.abilities().has(Ability::AtomicWrites));
}

#[tokio::test]
async fn write_sets_times_to_the_millisecond_and_before_1970() {
    let (_dir, store) = probed().await;
    let step = i64::from(store.abilities().modified_precision_ms);
    for millis in [1_580_608_922_468, 1, -86_400_000 + 250, 4_102_444_800_000] {
        let wanted = Timestamp::from_millis(millis);
        let entry = store
            .write(
                &p("f"),
                Body::from("x"),
                WriteOptions::new().modified(wanted),
            )
            .await
            .unwrap();
        let got = entry.modified.unwrap().as_millis();
        assert!(
            (got - millis).abs() < step,
            "{millis}: got {got}, step {step}"
        );
        assert_eq!(store.stat(&p("f")).await.unwrap().modified, entry.modified);
    }
    // A folder's time can be set too.
    store.create_dir(&p("d")).await.unwrap();
    let set = store
        .set_modified(&p("d"), Timestamp::from_secs(1_000_000))
        .await
        .unwrap();
    assert!(
        set.modified
            .unwrap()
            .same_as(Timestamp::from_secs(1_000_000))
    );
}

#[tokio::test]
async fn reads_come_in_chunks_and_ranges_seek() {
    let (_dir, store) = fresh();
    let store = store.with_chunk_size(4);
    store
        .write_bytes(&p("f"), "0123456789".into())
        .await
        .unwrap();
    let chunks: Vec<Bytes> = store
        .read(&p("f"), None)
        .await
        .unwrap()
        .map(|chunk| chunk.unwrap())
        .collect()
        .await;
    assert_eq!(chunks, ["0123", "4567", "89"]);
    let chunks: Vec<Bytes> = store
        .read(&p("f"), Some(ByteRange::new(3, 6)))
        .await
        .unwrap()
        .map(|chunk| chunk.unwrap())
        .collect()
        .await;
    assert_eq!(chunks, ["3456", "78"]);
    // A megabyte in one-shot chunks, for good measure.
    let big: Vec<u8> = (0..1_048_576_u32).map(|i| (i % 253) as u8).collect();
    let body = Body::from_stream(bytes_stream(
        big.chunks(70_001)
            .map(Bytes::copy_from_slice)
            .collect::<Vec<_>>(),
    ));
    let store = store.with_chunk_size(256 * 1024);
    let entry = store
        .write(&p("big"), body, WriteOptions::new().expect_size(1_048_576))
        .await
        .unwrap();
    assert_eq!(entry.size, Some(1_048_576));
    assert_eq!(store.read_all(&p("big")).await.unwrap(), big);
    assert_eq!(
        store
            .read_range(&p("big"), ByteRange::new(1_000_000, 100))
            .await
            .unwrap(),
        &big[1_000_000..1_000_100]
    );
}

#[tokio::test]
async fn the_root_cannot_be_deleted_renamed_or_written() {
    let (dir, store) = fresh();
    store.write_bytes(&p("keep"), "x".into()).await.unwrap();
    let root = RelPath::root();
    assert_eq!(
        store.delete(&root).await.unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        store.rename(&root, &p("x")).await.unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    assert_eq!(
        store.rename(&p("keep"), &root).await.unwrap_err().kind(),
        ErrorKind::Conflict
    );
    assert_eq!(
        store
            .write_bytes(&root, "x".into())
            .await
            .unwrap_err()
            .reason(),
        Some(Reason::IsAFolder)
    );
    assert_eq!(
        store.read(&root, None).await.err().unwrap().reason(),
        Some(Reason::IsAFolder)
    );
    store.create_dir(&root).await.unwrap();
    assert!(dir.path().join("keep").exists());
}

#[tokio::test]
async fn a_read_only_declaration_refuses_every_change() {
    let (dir, store) = fresh();
    store.write_bytes(&p("f"), "x".into()).await.unwrap();
    let locked = store.with_abilities(store.abilities().without(Ability::Write));
    for error in [
        locked.write_bytes(&p("g"), "x".into()).await.err(),
        locked.create_dir(&p("d")).await.err(),
        locked.delete(&p("f")).await.err(),
        locked.rename(&p("f"), &p("g")).await.err(),
        locked.copy(&p("f"), &p("g")).await.err(),
        locked.set_modified(&p("f"), Timestamp::EPOCH).await.err(),
    ] {
        assert_eq!(error.unwrap().kind(), ErrorKind::Permission);
    }
    assert_eq!(locked.read_all(&p("f")).await.unwrap(), "x");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    // And the probe reports it without touching the folder.
    let report = locked.probe().await.unwrap();
    assert!(!report.abilities.has(Ability::Write));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

// ---------------------------------------------------------------------------
// Folder access (ARCHITECTURE §7.1, §9.3).
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct CountingAccess {
    opened: AtomicUsize,
    open_now: Arc<AtomicUsize>,
    refuse: std::sync::atomic::AtomicBool,
}

struct Guard(Arc<AtomicUsize>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl FolderAccess for CountingAccess {
    fn begin(&self) -> Result<Box<dyn Send>> {
        if self.refuse.load(Ordering::SeqCst) {
            return Err(Error::permission("the bookmark is stale"));
        }
        self.opened.fetch_add(1, Ordering::SeqCst);
        self.open_now.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Guard(Arc::clone(&self.open_now))))
    }
}

#[tokio::test]
async fn folder_access_is_opened_around_every_operation_and_always_closed() {
    let (_dir, store) = fresh();
    let access = Arc::new(CountingAccess::default());
    let store = store.with_access(access.clone());

    store
        .write_bytes(&p("d/f"), "content".into())
        .await
        .unwrap();
    assert!(access.opened.load(Ordering::SeqCst) >= 1);
    assert_eq!(
        access.open_now.load(Ordering::SeqCst),
        0,
        "closed when the write returned"
    );

    // A stream holds access for as long as it lives.
    let mut reading = store
        .with_chunk_size(2)
        .read(&p("d/f"), None)
        .await
        .unwrap();
    reading.next().await.unwrap().unwrap();
    assert_eq!(access.open_now.load(Ordering::SeqCst), 1);
    drop(reading);
    assert_eq!(access.open_now.load(Ordering::SeqCst), 0);

    let listed = store.list_all(&p("d")).await.unwrap();
    assert_eq!(listed.len(), 1);
    // The listing's thread lets go a moment after its last entry.
    for _ in 0..200 {
        if access.open_now.load(Ordering::SeqCst) == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(access.open_now.load(Ordering::SeqCst), 0);

    let _ = store.stat(&p("missing")).await;
    let _ = store.read(&p("missing"), None).await;
    let _ = store.rename(&p("missing"), &p("x")).await;
    assert_eq!(
        access.open_now.load(Ordering::SeqCst),
        0,
        "closed after failures too"
    );

    // Access refused is Permission, and nothing is attempted.
    access.refuse.store(true, Ordering::SeqCst);
    let before = access.opened.load(Ordering::SeqCst);
    assert_eq!(
        store.stat(&p("d/f")).await.unwrap_err().kind(),
        ErrorKind::Permission
    );
    assert_eq!(
        store.list(&p("d")).await.err().unwrap().kind(),
        ErrorKind::Permission
    );
    assert_eq!(
        store
            .write_bytes(&p("g"), "x".into())
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Permission
    );
    assert_eq!(access.opened.load(Ordering::SeqCst), before);
}

// ---------------------------------------------------------------------------
// The simulated store and the real file system agree.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Step {
    Write(usize, u8),
    WriteIfAbsent(usize),
    Delete(usize),
    Rename(usize, usize),
    Copy(usize, usize),
    CreateDir(usize),
    Stat(usize),
    List(usize),
    Read(usize, u8, u8),
}

/// Few names, close together, with case variants: collisions are the point.
const PATHS: [&str; 12] = [
    "a",
    "A",
    "b",
    "d",
    "d/a",
    "d/B",
    "D/b",
    "d/e",
    "d/e/f",
    "x/y",
    "X",
    "caf\u{e9}",
];

fn step() -> impl Strategy<Value = Step> {
    let path = 0..PATHS.len();
    prop_oneof![
        5 => (path.clone(), any::<u8>()).prop_map(|(i, b)| Step::Write(i, b)),
        1 => path.clone().prop_map(Step::WriteIfAbsent),
        3 => path.clone().prop_map(Step::Delete),
        4 => (path.clone(), path.clone()).prop_map(|(a, b)| Step::Rename(a, b)),
        2 => (path.clone(), path.clone()).prop_map(|(a, b)| Step::Copy(a, b)),
        2 => path.clone().prop_map(Step::CreateDir),
        2 => path.clone().prop_map(Step::Stat),
        2 => path.clone().prop_map(Step::List),
        2 => (path, any::<u8>(), any::<u8>()).prop_map(|(i, o, l)| Step::Read(i, o, l)),
    ]
}

/// What a caller can tell about how a call went.
fn verdict<T>(result: &Result<T>) -> Option<(ErrorKind, Option<Reason>)> {
    result
        .as_ref()
        .err()
        .map(|error| (error.kind(), error.reason()))
}

/// Everything a caller can see of a store: paths as written, kinds, sizes
/// and contents.
async fn picture(store: &dyn Store) -> BTreeMap<String, (EntryKind, Option<Vec<u8>>)> {
    let mut seen = BTreeMap::new();
    for entry in store.walk_all(&RelPath::root()).await.unwrap() {
        let content = match entry.kind {
            EntryKind::File => Some(store.read_all(&entry.path).await.unwrap().to_vec()),
            _ => None,
        };
        seen.insert(entry.path.as_str().to_owned(), (entry.kind, content));
    }
    seen
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Any sequence of calls gets the same answers, the same errors and the
    /// same resulting tree from the simulated store as from a real folder.
    /// This is what makes engine tests on the simulated store mean
    /// something about a phone's own storage.
    #[test]
    fn the_simulated_store_behaves_like_a_real_folder(
        steps in prop::collection::vec(step(), 1..40)
    ) {
        runtime().block_on(async {
            let (_dir, device) = probed().await;
            let sim = SimStore::with_abilities(device.abilities());
            let stores: [&dyn Store; 2] = [&sim, &device];
            for (n, step) in steps.iter().enumerate() {
                let mut answers = Vec::new();
                for store in stores {
                    let answer = match step {
                        Step::Write(i, byte) => {
                            let content = vec![*byte; usize::from(byte % 7)];
                            verdict(&store.write_bytes(&p(PATHS[*i]), content.into()).await)
                        }
                        Step::WriteIfAbsent(i) => verdict(
                            &store
                                .write(&p(PATHS[*i]), Body::from("new"), WriteOptions::new().if_absent())
                                .await,
                        ),
                        Step::Delete(i) => verdict(&store.delete(&p(PATHS[*i])).await),
                        Step::Rename(a, b) => {
                            verdict(&store.rename(&p(PATHS[*a]), &p(PATHS[*b])).await)
                        }
                        Step::Copy(a, b) => verdict(&store.copy(&p(PATHS[*a]), &p(PATHS[*b])).await),
                        Step::CreateDir(i) => verdict(&store.create_dir(&p(PATHS[*i])).await),
                        Step::Stat(i) => {
                            let stat = store.stat(&p(PATHS[*i])).await;
                            if let Ok(entry) = &stat {
                                answers.push(format!("{:?} {:?}", entry.kind, entry.size));
                            }
                            verdict(&stat)
                        }
                        Step::List(i) => {
                            let listed = store.list_all(&p(PATHS[*i])).await;
                            if let Ok(entries) = &listed {
                                let mut names: Vec<_> =
                                    entries.iter().map(|e| e.name().to_owned()).collect();
                                names.sort();
                                answers.push(format!("{names:?}"));
                            }
                            verdict(&listed)
                        }
                        Step::Read(i, offset, length) => {
                            let range = ByteRange::new(u64::from(offset % 8), u64::from(length % 8));
                            let read = store.read_range(&p(PATHS[*i]), range).await;
                            if let Ok(bytes) = &read {
                                answers.push(format!("{bytes:?}"));
                            }
                            verdict(&read)
                        }
                    };
                    answers.push(format!("{answer:?}"));
                }
                let half = answers.len() / 2;
                prop_assert_eq!(
                    &answers[..half], &answers[half..],
                    "step {} ({:?}): the simulated store (left) and the folder (right) disagree",
                    n, step
                );
                prop_assert_eq!(
                    picture(&sim).await, picture(&device).await,
                    "after step {} ({:?})", n, step
                );
            }
            Ok(())
        })?;
    }
}

/// SPEC §6.19: the top folder's ID names the folder for as long as it
/// lives, and no other folder.
#[cfg(unix)]
#[tokio::test]
async fn the_top_folders_id_follows_the_folder_and_is_no_other_folders() {
    let dir = tempfile::tempdir().unwrap();
    let side = dir.path().join("side");
    std::fs::create_dir(&side).unwrap();
    let id = |path: &std::path::Path| {
        let store = DeviceStore::new(path);
        async move { store.stat(&RelPath::root()).await.unwrap().store_id }
    };
    let Some(first) = id(&side).await else {
        // A volume that keeps no file numbers, or no time of making:
        // there is no ID, and a sync on it has none.
        eprintln!("\n*** SKIPPED: this volume gives a folder no ID; nothing was proven. ***\n");
        return;
    };
    // The same through another store, after files come and go in it, and
    // after the folder is renamed and moved.
    std::fs::write(side.join("a.txt"), b"a").unwrap();
    std::fs::remove_file(side.join("a.txt")).unwrap();
    assert_eq!(id(&side).await, Some(first.clone()));
    let moved = dir.path().join("elsewhere");
    std::fs::rename(&side, &moved).unwrap();
    assert_eq!(id(&moved).await, Some(first.clone()));
    // Another folder at the old address is another folder, and so is one
    // made after this one is deleted, whatever file number it is given.
    std::fs::create_dir(&side).unwrap();
    assert_ne!(id(&side).await, Some(first.clone()));
    for _ in 0..20 {
        std::fs::remove_dir(&side).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        std::fs::create_dir(&side).unwrap();
        assert_ne!(id(&side).await, Some(first.clone()));
    }
    // It is not the ID the folder has as an entry of its parent.
    let parent = DeviceStore::new(dir.path());
    let as_entry = parent.stat(&p("elsewhere")).await.unwrap().store_id;
    assert_ne!(as_entry, Some(first));
}

/// Adding a location left `.~probe-…/café` on an exFAT drive (SPEC §27).
/// With `TMPDIR` there this is the real thing.
#[tokio::test]
async fn the_probe_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    DeviceStore::new(dir.path()).probe().await.unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

// ---------------------------------------------------------------------------
// A disk that fails, and a drive whose server is gone.
// ---------------------------------------------------------------------------

#[test]
fn a_drive_that_a_server_holds_is_known_by_the_list_of_mounts() {
    let mounts = "\
22 1 8:1 / / rw,relatime - ext4 /dev/sda1 rw
40 22 0:35 / /mnt/c rw,noatime - 9p C:\\134 rw,aname=drvfs
41 22 0:36 / /mnt/my\\040nas rw - cifs //nas/files rw,soft
42 22 8:2 / /mnt/stick rw - fuseblk /dev/sdb1 rw
43 22 0:37 / /home/one/far rw - fuse.sshfs one@far: rw
44 41 8:3 / /mnt/my\\040nas/disk rw - ext4 /dev/sdc1 rw
45 22 0:38 / /storage/emulated rw - fuse /dev/fuse rw
";
    let is = |folder: &str| a_servers(mounts, Path::new(folder));
    for folder in ["/mnt/my nas", "/mnt/my nas/papers", "/home/one/far/a"] {
        assert!(is(folder), "{folder}");
    }
    for folder in [
        "/home/one",
        "/mnt/c/a",
        "/mnt/stick/a",
        "/mnt/my nas/disk/a",
        "/storage/emulated/0",
    ] {
        assert!(!is(folder), "{folder}");
    }
    assert!(windows_holds(mounts, Path::new("/mnt/c/Users")));
    assert!(!windows_holds(mounts, Path::new("/home/one")));
    assert!(!a_servers("nothing that makes sense", Path::new("/")));
    let (dir, store) = fresh();
    assert!(!on_a_server(dir.path()));
    let disk = || Error::from_io(io::Error::from(rustix::io::Errno::IO));
    assert_eq!(store.inner.blame(disk()).reason(), Some(Reason::DiskError));
    let gone = disk().of_a_server();
    assert_eq!(gone.kind(), ErrorKind::Unreachable);
    assert!(gone.is_retryable() && gone.reason().is_none());
}

/// Linux gives a real "input/output error" for a process's own memory at
/// an address where nothing is.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_read_that_the_system_cannot_do_is_a_fault_of_the_disk() {
    let store = DeviceStore::new("/proc/self");
    let mut file = tokio::fs::File::open("/proc/self/mem").await.unwrap();
    let real = file.read(&mut [0; 8]).await.unwrap_err();
    assert_eq!(
        real.raw_os_error(),
        Some(rustix::io::Errno::IO.raw_os_error())
    );
    let error = store.inner.failed(real, &p("mem"));
    assert_eq!(error.kind(), ErrorKind::Corrupt);
    assert_eq!(error.reason(), Some(Reason::DiskError));
}
