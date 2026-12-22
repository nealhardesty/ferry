//! What the tests share: two simulated stores behind an `Ops`, and ways to
//! wait for the queue.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_panics_doc
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ferry_db::{Db, LocationId, LocationSpec, TransferId, TransferState};
use ferry_ops::{Config, Job, Ops, StoreMap};
use ferry_store::backend::sim::SimStore;
use ferry_store::{Bytes, RelPath, Store};

pub struct World {
    pub ops: Ops,
    pub db: Db,
    pub stores: Arc<StoreMap>,
    /// Location A and its store.
    pub a: LocationId,
    pub sa: SimStore,
    /// Location B and its store.
    pub b: LocationId,
    pub sb: SimStore,
    pub dir: tempfile::TempDir,
}

impl World {
    pub fn new() -> Self {
        Self::with(SimStore::new(), SimStore::new(), |_| {})
    }

    pub fn with(sa: SimStore, sb: SimStore, configure: impl FnOnce(&mut Config)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        let a = db
            .create_location(&LocationSpec::device("A", "/a"), 1)
            .unwrap()
            .id;
        let b = db
            .create_location(&LocationSpec::device("B", "/b"), 1)
            .unwrap()
            .id;
        let stores = Arc::new(StoreMap::new());
        stores.insert(a, Arc::new(sa.clone()) as Arc<dyn Store>);
        stores.insert(b, Arc::new(sb.clone()) as Arc<dyn Store>);
        let mut config = Config::new(dir.path());
        configure(&mut config);
        let ops = Ops::new(db.clone(), stores.clone(), config);
        Self {
            ops,
            db,
            stores,
            a,
            sa,
            b,
            sb,
            dir,
        }
    }

    /// A second `Ops` over the same database and stores: the app after a
    /// restart.
    pub fn relaunch(&self) -> Ops {
        Ops::new(
            self.db.clone(),
            self.stores.clone(),
            Config::new(self.dir.path()),
        )
    }
}

pub fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

pub fn put(store: &SimStore, path: &str, content: &str) {
    store.put(&p(path), content.to_owned()).unwrap();
}

pub fn text(store: &SimStore, path: &str) -> Option<String> {
    store
        .get(&p(path))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Every file of a store by path, leaving out Ferry's temporary names.
pub fn files(store: &SimStore) -> BTreeMap<String, Bytes> {
    store.files()
}

/// Waits until a job is no longer queued or running.
pub async fn settled(ops: &Ops, id: TransferId) -> Job {
    for _ in 0..20_000 {
        let job = ops.job(id).unwrap();
        if !matches!(job.state, TransferState::Queued | TransferState::Running) {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("job {id} did not settle: {:?}", ops.job(id));
}

/// Waits until a job is asking its name-clash question.
pub async fn asking(ops: &Ops, id: TransferId) -> ferry_ops::ClashQuestion {
    for _ in 0..20_000 {
        let job = ops.job(id).unwrap();
        if let Some(question) = job.question {
            return question;
        }
        assert!(
            !job.state.is_finished(),
            "the job finished without asking: {job:?}"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("job {id} never asked");
}

/// Waits for a job and requires that it finished well.
pub async fn done(ops: &Ops, id: TransferId) -> Job {
    let job = settled(ops, id).await;
    assert_eq!(
        job.state,
        TransferState::Done,
        "{job:?}\nreport: {:?}",
        ops.job_report(id)
    );
    job
}

pub fn strings(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}
