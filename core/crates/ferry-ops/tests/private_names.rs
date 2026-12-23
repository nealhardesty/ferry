//! SPEC §10.5: nothing that names a file inside a vault is written to
//! disk in the clear. A job that reads from or writes to such a location
//! keeps its paths in memory; its row in the database holds none.
//!
//! The database here is a file, and the test reads that file's bytes (and
//! its journal's) for the names.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::{done, put, settled, strings, text};
use ferry_db::{ClashPolicy, Db, LocationId, LocationSpec, PageRequest, TransferState};
use ferry_ops::{Config, NAMES_NOT_KEPT, Ops, StoreMap};
use ferry_store::Store;
use ferry_store::backend::sim::{Fault, Op, SimStore};

const NAME: &str = "tax-return-synthetic.pdf";
const FOLDER: &str = "letters-to-nobody";

struct Bench {
    dir: tempfile::TempDir,
    db: Db,
    stores: Arc<StoreMap>,
    plain: LocationId,
    vault: LocationId,
    s_plain: SimStore,
    s_vault: SimStore,
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path().join("ferry.db")).unwrap();
        let plain = db
            .create_location(&LocationSpec::device("Plain", "/plain"), 1)
            .unwrap()
            .id;
        let vault = db
            .create_location(&LocationSpec::device("Inside", "/inside"), 1)
            .unwrap()
            .id;
        let (s_plain, s_vault) = (SimStore::new(), SimStore::new());
        let stores = Arc::new(StoreMap::new());
        stores.insert(plain, Arc::new(s_plain.clone()) as Arc<dyn Store>);
        stores.insert(vault, Arc::new(s_vault.clone()) as Arc<dyn Store>);
        stores.keep_names_private(vault);
        Self {
            dir,
            db,
            stores,
            plain,
            vault,
            s_plain,
            s_vault,
        }
    }

    fn ops(&self) -> Ops {
        Ops::new(
            self.db.clone(),
            self.stores.clone(),
            Config::new(self.dir.path().join("work")),
        )
    }

    /// Whether any file under the bench's folder holds `needle`: the
    /// database, its write-ahead log, anything the queue left.
    fn on_disk(&self, needle: &str) -> Option<String> {
        fn search(at: &Path, needle: &[u8]) -> Option<String> {
            for entry in std::fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if let Some(found) = search(&path, needle) {
                        return Some(found);
                    }
                } else if std::fs::read(&path)
                    .unwrap()
                    .windows(needle.len())
                    .any(|window| window == needle)
                {
                    return Some(path.display().to_string());
                }
            }
            None
        }
        search(self.dir.path(), needle.as_bytes())
    }

    #[track_caller]
    fn nothing_on_disk(&self) {
        for needle in [NAME, FOLDER, "tax-return"] {
            assert_eq!(self.on_disk(needle), None, "{needle} is on disk");
        }
    }
}

#[tokio::test]
async fn a_job_into_a_private_location_stores_no_name_and_still_shows_and_runs() {
    let bench = Bench::new();
    let ops = bench.ops();
    put(&bench.s_plain, NAME, "figures");
    put(&bench.s_vault, &format!("{FOLDER}/old.txt"), "old");
    bench
        .s_vault
        .inject(Fault::delay(Duration::from_millis(30)).on(Op::Write));

    let job = ops
        .copy(
            bench.plain,
            strings(&[NAME]),
            bench.vault,
            FOLDER,
            ClashPolicy::Ask,
        )
        .unwrap();
    // While it runs, the caller sees the job whole...
    assert_eq!(job.source_paths, strings(&[NAME]));
    assert_eq!(job.dest_path.as_deref(), Some(FOLDER));
    assert_eq!(
        ops.jobs(PageRequest::first(10)).unwrap().items[0].source_paths,
        strings(&[NAME])
    );
    // ...and the row holds no path at all.
    let row = bench.db.transfer(job.id).unwrap();
    assert!(row.source_paths.is_empty());
    assert_eq!(row.dest_path.as_deref(), Some(""));
    assert_eq!(row.dest_location, Some(bench.vault));
    bench.nothing_on_disk();

    done(&ops, job.id).await;
    assert_eq!(
        text(&bench.s_vault, &format!("{FOLDER}/{NAME}")).as_deref(),
        Some("figures")
    );
    bench.nothing_on_disk();

    // Out of the private location, the same: the names are the vault's.
    bench.s_vault.clear_faults();
    let out = ops
        .copy(
            bench.vault,
            strings(&[&format!("{FOLDER}/{NAME}")]),
            bench.plain,
            "restored",
            ClashPolicy::Ask,
        )
        .unwrap();
    done(&ops, out.id).await;
    assert_eq!(
        text(&bench.s_plain, &format!("restored/{NAME}")).as_deref(),
        Some("figures")
    );
    // The plain store's own file is its own business; the database is not.
    assert!(bench.db.transfer(out.id).unwrap().source_paths.is_empty());
    bench.nothing_on_disk();

    // A failure names its path to the caller, and not to the row.
    bench
        .s_vault
        .inject(Fault::fail(ferry_store::Error::permission("no")).on(Op::Delete));
    let missing = ops
        .delete(bench.vault, strings(&[&format!("{FOLDER}/{NAME}")]))
        .unwrap();
    let failed = settled(&ops, missing.id).await;
    assert_eq!(failed.state, TransferState::Failed);
    assert!(
        failed
            .error_path
            .as_deref()
            .is_some_and(|p| p.contains(NAME)),
        "{failed:?}"
    );
    assert_eq!(bench.db.transfer(missing.id).unwrap().error_path, None);
    bench.nothing_on_disk();

    // A job between two ordinary locations is stored as it always was.
    put(&bench.s_plain, "ordinary.txt", "x");
    let plain = ops
        .copy(
            bench.plain,
            strings(&["ordinary.txt"]),
            bench.plain,
            "copies",
            ClashPolicy::Ask,
        )
        .unwrap();
    done(&ops, plain.id).await;
    assert_eq!(
        bench.db.transfer(plain.id).unwrap().source_paths,
        strings(&["ordinary.txt"])
    );
}

#[tokio::test]
async fn an_interrupted_job_on_a_private_location_leaves_no_name_and_cannot_be_resumed() {
    let bench = Bench::new();
    let ops = bench.ops();
    for n in 0..4 {
        put(&bench.s_plain, &format!("{FOLDER}/{n}-{NAME}"), "figures");
    }
    bench
        .s_vault
        .inject(Fault::delay(Duration::from_secs(5)).on(Op::Write));
    let running = ops
        .copy(
            bench.plain,
            strings(&[FOLDER]),
            bench.vault,
            "",
            ClashPolicy::Ask,
        )
        .unwrap();
    let queued = ops
        .copy(
            bench.plain,
            strings(&[FOLDER]),
            bench.vault,
            "again",
            ClashPolicy::Ask,
        )
        .unwrap();
    ops.pause(queued.id).unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    // The app is killed here: nothing gets to tidy up. What is on disk
    // now is all a later launch, or anyone with the device, will find.
    assert_eq!(
        bench.db.transfer(running.id).unwrap().state,
        TransferState::Running
    );
    bench.nothing_on_disk();
    ops.shutdown().await; // stops the old tasks so they cannot interfere
    bench
        .db
        .set_transfer_state(running.id, TransferState::Running, 5)
        .unwrap();
    bench.s_vault.clear_faults();
    drop(ops);

    // The next launch has rows with no names. It says so, and does not
    // pretend it could carry on.
    let relaunched = bench.ops();
    relaunched.start().unwrap();
    for id in [running.id, queued.id] {
        let job = relaunched.job(id).unwrap();
        assert_eq!(job.state, TransferState::Failed, "{job:?}");
        assert_eq!(job.error_code.as_deref(), Some(NAMES_NOT_KEPT));
        assert!(job.source_paths.is_empty());
        assert!(relaunched.resume(id).is_err(), "nothing says what to copy");
    }
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        relaunched.job(running.id).unwrap().state,
        TransferState::Failed
    );
    bench.nothing_on_disk();
    // It can be taken off the list like any finished job.
    relaunched.remove_job(running.id).unwrap();
    assert_eq!(relaunched.clear_finished_jobs().unwrap(), 1);
}
