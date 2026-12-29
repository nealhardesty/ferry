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
use ferry_store::{
    Abilities, Body, ByteRange, ByteStream, Bytes, ChangeCursor, ChangePage, Entry, EntryStream,
    ProbeReport, RelPath, Store, Timestamp, Usage, WriteOptions,
};
use std::sync::atomic::AtomicBool;
use tokio::sync::Notify;

/// Stops the world at a chosen store call: the app is killed there.
///
/// Every store of a world shares one gate. Armed with `n`, it lets `n`
/// calls through; the next one never returns, and nor does any after it.
/// The test then drops the run, which is what being killed is.
#[derive(Debug, Default)]
pub struct Gate {
    armed: AtomicBool,
    /// Whether the fatal call takes effect before the world stops.
    after: AtomicBool,
    left: AtomicI64,
    dead: AtomicBool,
    tripped: Notify,
    calls: AtomicI64,
}

impl Gate {
    pub fn arm(&self, calls: i64, after_effect: bool) {
        self.left.store(calls, Ordering::SeqCst);
        self.after.store(after_effect, Ordering::SeqCst);
        self.dead.store(false, Ordering::SeqCst);
        self.armed.store(true, Ordering::SeqCst);
    }

    pub fn disarm(&self) {
        self.armed.store(false, Ordering::SeqCst);
        self.dead.store(false, Ordering::SeqCst);
    }

    /// Calls seen since the world began.
    pub fn calls(&self) -> i64 {
        self.calls.load(Ordering::SeqCst)
    }

    /// Resolves when the world has stopped.
    pub async fn tripped(&self) {
        self.tripped.notified().await;
    }

    async fn check(&self, after: bool) {
        if !self.armed.load(Ordering::SeqCst) {
            return;
        }
        if !self.dead.load(Ordering::SeqCst) {
            if self.after.load(Ordering::SeqCst) != after {
                return;
            }
            if self.left.fetch_sub(1, Ordering::SeqCst) > 0 {
                return;
            }
            self.dead.store(true, Ordering::SeqCst);
            self.tripped.notify_one();
        }
        std::future::pending::<()>().await;
    }

    async fn before(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.check(false).await;
    }

    async fn after(&self) {
        self.check(true).await;
    }
}

/// A simulated store behind a [`Gate`].
#[derive(Debug, Clone)]
pub struct GatedStore {
    pub inner: SimStore,
    pub gate: Arc<Gate>,
    /// While set, the store lists as empty though its files are there:
    /// what the first listing of a newly picked folder can do on iOS
    /// (SPEC §6.9). Everything else answers truthfully.
    pub blind: Arc<AtomicBool>,
}

macro_rules! gated {
    ($self:ident, $call:expr) => {{
        $self.gate.before().await;
        let out = $call.await;
        $self.gate.after().await;
        out
    }};
}

#[async_trait]
impl Store for GatedStore {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }
    async fn list(&self, dir: &RelPath) -> ferry_store::Result<EntryStream> {
        if self.blind.load(Ordering::SeqCst) {
            return Ok(ferry_store::entries_stream(Vec::new()));
        }
        gated!(self, self.inner.list(dir))
    }
    async fn walk(&self, dir: &RelPath) -> ferry_store::Result<EntryStream> {
        if self.blind.load(Ordering::SeqCst) {
            return Ok(ferry_store::entries_stream(Vec::new()));
        }
        gated!(self, self.inner.walk(dir))
    }
    async fn stat(&self, path: &RelPath) -> ferry_store::Result<Entry> {
        gated!(self, self.inner.stat(path))
    }
    async fn read(
        &self,
        path: &RelPath,
        range: Option<ByteRange>,
    ) -> ferry_store::Result<ByteStream> {
        gated!(self, self.inner.read(path, range))
    }
    async fn write(
        &self,
        path: &RelPath,
        body: Body,
        options: WriteOptions,
    ) -> ferry_store::Result<Entry> {
        gated!(self, self.inner.write(path, body, options))
    }
    async fn create_dir(&self, path: &RelPath) -> ferry_store::Result<()> {
        gated!(self, self.inner.create_dir(path))
    }
    async fn delete(&self, path: &RelPath) -> ferry_store::Result<()> {
        gated!(self, self.inner.delete(path))
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> ferry_store::Result<Entry> {
        gated!(self, self.inner.rename(from, to))
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> ferry_store::Result<Entry> {
        gated!(self, self.inner.copy(from, to))
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> ferry_store::Result<Entry> {
        gated!(self, self.inner.set_modified(path, time))
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> ferry_store::Result<ChangePage> {
        gated!(self, self.inner.changes(cursor))
    }
    async fn usage(&self) -> ferry_store::Result<Usage> {
        gated!(self, self.inner.usage())
    }
    async fn probe(&self) -> ferry_store::Result<ProbeReport> {
        gated!(self, self.inner.probe())
    }
}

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

/// Stores that do something of a test's own each time one is opened. A run
/// opens its hub first, so that is a moment after its start and before its
/// end.
pub struct MeddlingStores {
    pub inner: Arc<SimStores>,
    pub meddle: Box<dyn Fn() + Send + Sync>,
}

#[async_trait]
impl Stores for MeddlingStores {
    async fn open(&self, location: &Location) -> ferry_store::Result<Arc<dyn Store>> {
        (self.meddle)();
        self.inner.open(location).await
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
    /// Every location is a folder on a connection, not on this device:
    /// the kind whose change feed the engine uses (SPEC §6.23).
    pub remote: bool,
    /// The sync asks before every first run (SPEC §6.10).
    pub review_first_run: bool,
}

pub fn engine_config(clock: &Arc<TestClock>) -> EngineConfig {
    EngineConfig {
        clock: clock.clone(),
        retry_delays: vec![Duration::ZERO; 3],
        ..EngineConfig::default()
    }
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
            remote: false,
            review_first_run: false,
        }
    }

    pub fn review_first_run(mut self) -> Self {
        self.review_first_run = true;
        self
    }

    pub fn remote(mut self) -> Self {
        self.remote = true;
        self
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
    pub gate: Arc<Gate>,
    /// Set to make the hub list as empty (see [`GatedStore::blind`]).
    pub hub_blind: Arc<AtomicBool>,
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
        let spec_of = |name: String, root: String| -> LocationSpec {
            if setup.remote {
                let connection = db
                    .create_connection(
                        &ferry_db::ConnectionSpec::new(
                            ferry_db::ConnectionKind::GoogleDrive,
                            name.clone(),
                        ),
                        1,
                    )
                    .unwrap();
                LocationSpec::remote(name, connection.id, root)
            } else {
                LocationSpec::device(name, root)
            }
        };
        let hub_location = db
            .create_location(&spec_of("Hub".to_owned(), "/hub".to_owned()), 1)
            .unwrap();
        let gate = Arc::new(Gate::default());
        let hub_blind = Arc::new(AtomicBool::new(false));
        let gated = |inner: &SimStore| -> Arc<dyn Store> {
            Arc::new(GatedStore {
                inner: inner.clone(),
                gate: gate.clone(),
                blind: Arc::new(AtomicBool::new(false)),
            })
        };
        stores.add(
            hub_location.id,
            Arc::new(GatedStore {
                inner: hub.clone(),
                gate: gate.clone(),
                blind: hub_blind.clone(),
            }),
        );
        let mut targets = Vec::new();
        let mut target_locations = Vec::new();
        for (i, abilities) in setup.targets.iter().enumerate() {
            let store = SimStore::with_abilities(*abilities);
            let location = db
                .create_location(&spec_of(format!("Target{i}"), format!("/target{i}")), 1)
                .unwrap();
            stores.add(location.id, gated(&store));
            targets.push(store);
            target_locations.push(location.id);
        }
        let engine = Engine::new(db.clone(), stores.clone(), engine_config(&clock));
        let mut spec = SyncSpec::new("Test", hub_location.id, setup.mode);
        spec.conflict_rule = setup.rule;
        spec.use_trash = setup.use_trash;
        spec.guard_percent = setup.guard_percent;
        spec.filter_text = setup.filter;
        spec.review_first_run = setup.review_first_run;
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
            gate,
            hub_blind,
        }
    }

    /// The app starts again after being killed: a new engine over the same
    /// database and the same stores, and crash recovery as at start-up.
    pub fn restart(&mut self) {
        self.gate.disarm();
        self.engine = Engine::new(
            self.db.clone(),
            self.stores.clone(),
            engine_config(&self.clock),
        );
        self.engine.recover().unwrap();
    }

    /// Sets the engine's clock.
    pub fn set_clock(&self, millis: i64) {
        self.clock.0.store(millis, Ordering::SeqCst);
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
        .filter(|(path, _)| path.starts_with(".sync-trash/"))
        .collect()
}

pub fn is_internal(path: &str) -> bool {
    path.split('/').any(ferry_engine::filter::is_internal_name)
}

pub fn put(store: &SimStore, path: &str, content: &str) {
    store.put(&p(path), content.as_bytes().to_vec()).unwrap();
}

pub fn text(store: &SimStore, path: &str) -> Option<String> {
    store
        .get(&p(path))
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}
