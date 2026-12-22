//! A small world for engine tests: an in-memory database, simulated
//! stores, a clock that only moves when told to.

#![allow(
    unreachable_pub,
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::missing_panics_doc
)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use ferry_db::{
    ConflictFilter, ConflictRule, Db, Location, LocationId, LocationSpec, PageRequest, PairId,
    RunResult, SyncId, SyncMode, SyncSpec,
};
use ferry_engine::{Clock, Engine, EngineConfig, RunOptions, RunReport, Stores};
use ferry_store::backend::sim::SimStore;
use ferry_store::{Abilities, Bytes, RelPath, Store};

/// A clock that moves one millisecond each time it is read, and
/// otherwise only when a test moves it.
#[derive(Debug)]
pub struct TestClock(AtomicI64);

impl TestClock {
    pub fn advance(&self, millis: i64) {
        self.0.fetch_add(millis, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now(&self) -> i64 {
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

/// Simulated stores by location, any of which can be switched off.
#[derive(Default)]
pub struct SimStores {
    stores: Mutex<HashMap<LocationId, Arc<dyn Store>>>,
    down: Mutex<HashSet<LocationId>>,
}

impl SimStores {
    pub fn add(&self, location: LocationId, store: Arc<dyn Store>) {
        self.stores.lock().unwrap().insert(location, store);
    }

    pub fn set_down(&self, location: LocationId, down: bool) {
        let mut set = self.down.lock().unwrap();
        if down {
            set.insert(location);
        } else {
            set.remove(&location);
        }
    }
}

#[async_trait]
impl Stores for SimStores {
    async fn open(&self, location: &Location) -> ferry_store::Result<Arc<dyn Store>> {
        if self.down.lock().unwrap().contains(&location.id) {
            return Err(ferry_store::Error::unreachable("the host is switched off"));
        }
        self.stores
            .lock()
            .unwrap()
            .get(&location.id)
            .cloned()
            .ok_or_else(|| ferry_store::Error::not_found("no such location"))
    }
}

/// How a world is made.
#[derive(Clone, Debug)]
pub struct Setup {
    pub mode: SyncMode,
    pub rule: ConflictRule,
    pub hub: Abilities,
    pub targets: Vec<Abilities>,
    pub use_trash: bool,
    pub guard_percent: u8,
    pub filter: String,
}

impl Setup {
    pub fn new(mode: SyncMode) -> Self {
        Self {
            mode,
            rule: ConflictRule::KeepBoth,
            hub: Abilities::all(),
            targets: vec![Abilities::all()],
            use_trash: true,
            guard_percent: 25,
            filter: String::new(),
        }
    }

    pub fn rule(mut self, rule: ConflictRule) -> Self {
        self.rule = rule;
        self
    }

    pub fn hub(mut self, abilities: Abilities) -> Self {
        self.hub = abilities;
        self
    }

    pub fn target(mut self, abilities: Abilities) -> Self {
        self.targets = vec![abilities];
        self
    }

    pub fn targets(mut self, n: usize) -> Self {
        self.targets = vec![Abilities::all(); n];
        self
    }

    pub fn filter(mut self, text: &str) -> Self {
        self.filter = text.to_owned();
        self
    }

    pub fn no_trash(mut self) -> Self {
        self.use_trash = false;
        self
    }

    pub fn build(self) -> World {
        World::build(self)
    }
}

/// One sync, its stores, and an engine over them.
pub struct World {
    pub db: Db,
    pub engine: Engine,
    pub clock: Arc<TestClock>,
    pub stores: Arc<SimStores>,
    pub hub: SimStore,
    pub hub_location: LocationId,
    pub targets: Vec<SimStore>,
    pub target_locations: Vec<LocationId>,
    pub sync: SyncId,
    pub pairs: Vec<PairId>,
}

pub fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// The start of simulated time is fixed inside `SimStore`; the engine's
/// clock starts a little after it.
pub const T0: i64 = 1_700_000_000_000;

impl World {
    pub fn new(mode: SyncMode) -> Self {
        Setup::new(mode).build()
    }

    pub fn build(setup: Setup) -> Self {
        let db = Db::open_in_memory().unwrap();
        let hub = SimStore::with_abilities(setup.hub);
        let clock = Arc::new(TestClock(AtomicI64::new(
            hub.now().as_millis().max(T0) + 60_000,
        )));
        let stores = Arc::new(SimStores::default());
        let hub_location = db
            .create_location(&LocationSpec::device("Hub", "/hub"), 1)
            .unwrap();
        stores.add(hub_location.id, Arc::new(hub.clone()));
        let mut targets = Vec::new();
        let mut target_locations = Vec::new();
        for (i, abilities) in setup.targets.iter().enumerate() {
            let store = SimStore::with_abilities(*abilities);
            let location = db
                .create_location(
                    &LocationSpec::device(format!("Target{i}"), format!("/target{i}")),
                    1,
                )
                .unwrap();
            stores.add(location.id, Arc::new(store.clone()));
            targets.push(store);
            target_locations.push(location.id);
        }
        let config = EngineConfig {
            clock: clock.clone(),
            retry_delays: vec![Duration::ZERO; 3],
            ..EngineConfig::default()
        };
        let engine = Engine::new(db.clone(), stores.clone(), config);
        let mut spec = SyncSpec::new("Test", hub_location.id, setup.mode);
        spec.conflict_rule = setup.rule;
        spec.use_trash = setup.use_trash;
        spec.guard_percent = setup.guard_percent;
        spec.filter_text = setup.filter;
        // Tests run with no network to speak of: no conditions.
        spec.conditions = Some(serde_json::json!({ "wifi_only": false }));
        let created = engine.create_sync(&spec, &target_locations).unwrap();
        Self {
            db,
            engine,
            clock,
            stores,
            hub,
            hub_location: hub_location.id,
            targets,
            target_locations,
            sync: created.sync.id,
            pairs: created.pairs.iter().map(|pair| pair.id).collect(),
        }
    }

    pub fn target(&self) -> &SimStore {
        &self.targets[0]
    }

    pub fn pair(&self) -> PairId {
        self.pairs[0]
    }

    /// A run that asks when a guard trips.
    pub async fn run(&self) -> RunReport {
        self.engine
            .run(self.sync, RunOptions::manual())
            .await
            .unwrap()
    }

    /// A run with everything approved in advance.
    pub async fn run_yes(&self) -> RunReport {
        self.engine
            .run(self.sync, RunOptions::manual().approve_everything())
            .await
            .unwrap()
    }

    /// The first run, approved, checked to have completed.
    pub async fn first_run(&self) -> RunReport {
        let report = self.run_yes().await;
        assert!(
            matches!(
                report.run.result,
                Some(RunResult::Done | RunResult::DoneWithIssues)
            ),
            "first run: {report:?}"
        );
        report
    }

    pub fn open_conflicts(&self) -> Vec<ferry_db::Conflict> {
        self.db
            .conflicts(ConflictFilter::open_in(self.sync), PageRequest::first(1000))
            .unwrap()
            .items
    }

    pub fn trash(&self, pair: PairId) -> Vec<ferry_db::TrashEntry> {
        self.db
            .trash_entries(pair, PageRequest::first(1000))
            .unwrap()
            .items
    }
}

/// A store's files that belong to the user: everything outside Ferry's
/// own names.
pub fn user_files(store: &SimStore) -> BTreeMap<String, Bytes> {
    store
        .files()
        .into_iter()
        .filter(|(path, _)| !is_internal(path))
        .collect()
}

/// A store's trash: path inside the trash folder to content.
pub fn trash_files(store: &SimStore) -> BTreeMap<String, Bytes> {
    store
        .files()
        .into_iter()
        .filter(|(path, _)| path.starts_with(".ferry-trash/"))
        .collect()
}

pub fn is_internal(path: &str) -> bool {
    path.split('/')
        .any(|name| name == ".ferry-trash" || name == ".ferry-id" || name.contains(".ferry-tmp-"))
}

pub fn put(store: &SimStore, path: &str, content: &str) {
    store.put(&p(path), content.as_bytes().to_vec()).unwrap();
}

pub fn text(store: &SimStore, path: &str) -> Option<String> {
    store
        .get(&p(path))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}
