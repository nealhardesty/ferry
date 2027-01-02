use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};

use ferry_ffi::{
    CoreConfig, DeviceEnvironment, LocationDraft, NetworkKind, RunRecord, RunResult, Services,
    SyncConditions, SyncDraft, SyncMode, new_sync_draft, runtime,
};

use super::*;
use crate::system::Refused;

/// A clock that a test sets. It goes on by itself between.
struct Set {
    ahead_ms: AtomicI64,
    offset: AtomicI64,
}

impl Clock for Set {
    fn now_ms(&self) -> i64 {
        crate::now_ms() + self.ahead_ms.load(Ordering::SeqCst)
    }
    fn awake(&self) -> Duration {
        Duration::from_millis(u64::try_from(crate::now_ms()).unwrap())
    }
    fn utc_offset_minutes(&self) -> Option<i32> {
        i32::try_from(self.offset.load(Ordering::SeqCst)).ok()
    }
}

/// A computer that is as a test says.
#[derive(Default)]
struct Told(Mutex<DeviceEnvironment>, Mutex<Vec<Wants>>);

impl Circumstances for Told {
    fn look(&self, wants: Wants) -> DeviceEnvironment {
        self.1.lock().unwrap().push(wants);
        self.0.lock().unwrap().clone()
    }
}

/// Folders that are only looked at: what a watch adds is tested with it.
struct NoWatch;

impl Watching for NoWatch {
    fn refuses(&self, _folder: &Path) -> Option<Refused> {
        Some(Refused::Network)
    }
    fn watch(&mut self, _folder: &Path) -> Result<(), Refused> {
        Err(Refused::Network)
    }
    fn unwatch(&mut self, _folder: &Path) {}
}

struct Bench {
    dir: tempfile::TempDir,
    core: Arc<Core>,
    clock: Arc<Set>,
    computer: Arc<Told>,
    known: Known,
}

fn run<T>(work: impl Future<Output = T>) -> T {
    runtime::block_on(async { Ok(work.await) }).unwrap()
}

/// Waits until it is so, and says what never was.
async fn until<F: Future<Output = bool>>(what: &str, done: impl Fn() -> F) {
    for _ in 0..800 {
        if done().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{what}: never");
}

impl Bench {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let config = CoreConfig {
            documents_dir: at("documents"),
            support_dir: at("support"),
            caches_dir: at("caches"),
            temp_dir: at("tmp"),
        };
        Self {
            core: Core::start(config, Services::in_memory()).await.unwrap(),
            dir,
            clock: Arc::new(Set {
                ahead_ms: AtomicI64::new(0),
                offset: AtomicI64::new(0),
            }),
            computer: Arc::default(),
            known: Known::default(),
        }
    }

    fn start(&self, minute: Duration) {
        let parts = Parts {
            clock: Arc::clone(&self.clock) as _,
            circumstances: Arc::clone(&self.computer) as _,
            watching: Box::new(|_| Box::new(NoWatch)),
            look_every: Duration::from_millis(100),
            minute,
            known: Arc::clone(&self.known),
            ..Parts::of_this_computer(|| None)
        };
        tokio::spawn(ByItself::start(&self.core, parts).unwrap().run());
    }

    async fn folder(&self, name: &str) -> i64 {
        let draft = LocationDraft {
            name: name.to_owned(),
            connection_id: None,
            path: self.dir.path().join(name).to_string_lossy().into_owned(),
            bookmark: None,
            create_folder: true,
            probe: false,
        };
        self.core.add_location(draft).await.unwrap().id
    }

    async fn sync(&self, trigger: SyncTrigger, conditions: Option<SyncConditions>) -> i64 {
        let (a, b) = (self.folder("a").await, self.folder("b").await);
        let draft = SyncDraft {
            triggers: vec![trigger],
            conditions,
            ..new_sync_draft("Papers".into(), a, vec![b], SyncMode::TwoWay)
        };
        self.core.add_sync(draft).await.unwrap().sync.sync.id
    }

    async fn runs(&self, sync: i64) -> Vec<RunRecord> {
        let runs = self.core.sync_runs(sync, None, 50).await.unwrap().runs;
        runs.into_iter()
            .filter(|run| run.ended_ms.is_some())
            .collect()
    }

    async fn until_done(&self, sync: i64, count: usize) {
        until("that many runs done", || async {
            let done = |run: &&RunRecord| run.result == Some(RunResult::Done);
            self.runs(sync).await.iter().filter(done).count() >= count
        })
        .await;
    }
}

const ON_CHANGE: SyncTrigger = SyncTrigger::OnChange { delay_secs: 0 };

#[test]
fn a_change_is_synced_and_a_disk_that_was_away_is_synced_when_it_is_back() {
    run(async {
        let bench = Bench::new().await;
        let (a, b) = (bench.dir.path().join("a"), bench.dir.path().join("b"));
        let sync = bench.sync(ON_CHANGE, None).await;
        bench.start(Duration::from_millis(200));
        std::fs::write(a.join("one"), "one").unwrap();
        until("the file", || async { b.join("one").exists() }).await;
        until("rest", || async { bench.core.running_syncs().is_empty() }).await;

        // Pulled out, and its content with it: nothing is deleted.
        let aside = bench.dir.path().join("aside");
        std::fs::rename(&b, &aside).unwrap();
        std::fs::write(a.join("two"), "two").unwrap();
        until("it waits", || async {
            let all = crate::state::read(&bench.core, &bench.known).await;
            let now = all.unwrap().into_iter().find(|has| has.id == sync).unwrap();
            now.waiting_for.is_some_and(|why| why.code == "folder_away") && now.needs.is_empty()
        })
        .await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(a.join("one").exists() && a.join("two").exists());
        assert!(!b.exists(), "nothing was made where the disk was");
        let tried = bench.runs(sync).await.len();
        std::fs::write(a.join("three"), "three").unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(
            bench.runs(sync).await.len(),
            tried,
            "not tried again and again"
        );

        std::fs::rename(&aside, &b).unwrap();
        until("the second file", || async { b.join("two").exists() }).await;
        assert!(a.join("one").exists() && b.join("one").exists());
        bench.core.stop().await;
    });
}

/// A daemon that was killed in the middle of a run goes on with it when it
/// is started again, with nothing changed and nobody asking.
#[test]
fn a_run_cut_off_by_a_kill_waits_with_its_time_and_goes_on_by_itself() {
    run(async {
        let bench = Bench::new().await;
        let (a, b) = (bench.dir.path().join("a"), bench.dir.path().join("b"));
        let sync = bench.sync(ON_CHANGE, None).await;
        std::fs::write(a.join("rest"), "rest").unwrap();
        let pause = 5 * 60_000;
        let ended = crate::now_ms() - pause + 4000;
        let db = bench.core.database();
        let (id, by) = (ferry_db::SyncId(sync), ferry_db::RunTrigger::OnChange);
        let cut = db.start_run(id, by, ended - 1000).unwrap();
        let (how, code) = (ferry_db::RunResult::Failed, Some(ferry_db::INTERRUPTED));
        db.finish_run(cut.id, how, None, code, ended).unwrap();

        bench.start(Duration::from_secs(3600));
        let all = crate::state::read(&bench.core, &bench.known).await.unwrap();
        let now = all.into_iter().find(|has| has.id == sync).unwrap();
        assert_eq!(now.standing, "waiting", "{now:?}");
        assert_eq!(now.needs, [], "it goes on by itself");
        assert_eq!(now.retry_at_ms, Some(ended + pause));
        assert!(now.waiting_for.unwrap().words.is_some());
        assert!(!b.join("rest").exists());

        until("it goes on", || async { b.join("rest").exists() }).await;
        assert!(crate::now_ms() >= ended + pause);
        bench.until_done(sync, 1).await;
        bench.core.stop().await;
    });
}

/// Where a disk was there may be an empty folder, which a mount leaves.
#[test]
fn an_empty_folder_in_a_disks_place_deletes_nothing_and_the_disk_settles_it() {
    run(async {
        let bench = Bench::new().await;
        let (a, b) = (bench.dir.path().join("a"), bench.dir.path().join("b"));
        let sync = bench.sync(ON_CHANGE, None).await;
        for name in 0..30 {
            std::fs::write(a.join(name.to_string()), "1").unwrap();
        }
        bench.start(Duration::from_millis(200));
        until("the files", || async { b.join("29").exists() }).await;
        until("rest", || async { bench.core.running_syncs().is_empty() }).await;

        let aside = bench.dir.path().join("aside");
        std::fs::rename(&b, &aside).unwrap();
        std::fs::create_dir(&b).unwrap();
        let standing = || async { bench.core.sync_standing(sync).await.unwrap().state };
        until("it asks", || async {
            standing().await == StandingState::NeedsApproval
        })
        .await;
        // However often something happens, it only waits.
        for name in ["x", "y", "z"] {
            std::fs::write(a.join(name), "2").unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        assert_eq!(std::fs::read_dir(&a).unwrap().count(), 33);
        assert_eq!(standing().await, StandingState::NeedsApproval);

        std::fs::remove_dir_all(&b).unwrap();
        std::fs::rename(&aside, &b).unwrap();
        until("all is well", || async { b.join("z").exists() }).await;
        until("nobody is asked", || async {
            standing().await == StandingState::Idle
        })
        .await;
        assert_eq!(std::fs::read_dir(&a).unwrap().count(), 33);
        bench.core.stop().await;
    });
}

#[test]
fn a_computer_that_slept_looks_again_at_once_and_asks_only_for_what_is_wanted() {
    run(async {
        let bench = Bench::new().await;
        let on_power = SyncConditions {
            wifi_only: false,
            wifi_names: Vec::new(),
            charging: true,
            tailscale: false,
            not_low_power: false,
        };
        let environment = |on_power| DeviceEnvironment {
            on_power,
            network: NetworkKind::Other,
            ..DeviceEnvironment::default()
        };
        *bench.computer.0.lock().unwrap() = environment(false);
        bench.start(Duration::from_millis(200));
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(bench.computer.1.lock().unwrap().is_empty(), "nobody asks");

        let every = SyncTrigger::Every { minutes: 15 };
        let sync = bench.sync(every, Some(on_power)).await;
        until("it waits for power", || async {
            let standing = bench.core.sync_standing(sync).await.unwrap();
            standing.state == StandingState::Waiting
        })
        .await;
        let done = |run: &RunRecord| run.result == Some(RunResult::Done);
        assert!(!bench.runs(sync).await.iter().any(done));
        let wants = Wants {
            power: true,
            ..Wants::default()
        };
        assert!(
            bench
                .computer
                .1
                .lock()
                .unwrap()
                .iter()
                .all(|asked| *asked == wants)
        );
        *bench.computer.0.lock().unwrap() = environment(true);
        bench.until_done(sync, 1).await;

        // Hours later by the clock, and no time awake.
        let asked = bench.computer.1.lock().unwrap().len();
        bench.clock.offset.store(120, Ordering::SeqCst);
        bench.clock.ahead_ms.store(8 * 3_600_000, Ordering::SeqCst);
        until("it looked around", || async {
            bench.computer.1.lock().unwrap().len() > asked
        })
        .await;
        bench.core.stop().await;
    });
}

#[test]
fn a_jump_is_told_from_time_that_went_by() {
    let at = |now_ms, awake| Looked {
        now_ms,
        awake: Duration::from_secs(awake),
    };
    assert!(!at(0, 0).jumped_to(at(60_000, 60)));
    assert!(!at(0, 0).jumped_to(at(63_000, 60)), "a busy computer");
    assert!(at(0, 0).jumped_to(at(3_600_000, 60)), "it slept");
    assert!(
        at(0, 0).jumped_to(at(-3_600_000, 60)),
        "the clock was set back"
    );
}
