//! System transfers through the boundary, with a simulated server and a
//! stand-in for the system's session that does what the system would.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use ferry_store::backend::sim::SimStore;

use super::*;
use crate::background::{DueRequest, WakeKind};
use crate::core::testing::{device_draft, started};
use crate::sync_runs::{RunResult, RunTrigger};
use crate::syncs::{SyncConditions, SyncDraft, SyncMode, SyncTrigger, new_sync_draft};

/// The system's session: takes requests, and stops them when told.
#[derive(Default)]
struct FakeSystem {
    taken: Mutex<Vec<SystemTransferRequest>>,
    cancelled: Mutex<Vec<i64>>,
    refuses: AtomicBool,
    cannot_stop: AtomicBool,
}

#[async_trait::async_trait]
impl SystemTransfers for FakeSystem {
    async fn begin(&self, request: SystemTransferRequest) -> Result<(), FerryError> {
        if self.refuses.load(Ordering::SeqCst) {
            return Err(FerryError::new(ErrorKind::Internal, "app.session.full"));
        }
        self.taken.lock().unwrap().push(request);
        Ok(())
    }

    async fn cancel(&self, transfer_id: i64) -> Result<(), FerryError> {
        if self.cannot_stop.load(Ordering::SeqCst) {
            return Err(FerryError::new(ErrorKind::Internal, "app.session.gone"));
        }
        self.cancelled.lock().unwrap().push(transfer_id);
        self.taken
            .lock()
            .unwrap()
            .retain(|request| request.transfer_id != transfer_id);
        Ok(())
    }
}

impl FakeSystem {
    fn take(&self) -> Vec<SystemTransferRequest> {
        std::mem::take(&mut *self.taken.lock().unwrap())
    }
}

/// The path a simulated request is for, read back out of its address.
fn path_in(url: &str) -> RelPath {
    let rest = url
        .strip_prefix("sim://upload/")
        .or_else(|| url.strip_prefix("sim://download/"))
        .expect("a simulated address");
    RelPath::new(rest.split('?').next().unwrap()).unwrap()
}

/// Does what the system does with a request, against the simulated
/// server, and says how it went.
fn carry_out(
    request: &SystemTransferRequest,
    server: &SimStore,
    scratch: &Path,
) -> SystemTransferOutcome {
    let path = path_in(&request.url);
    if request.upload {
        assert_eq!(request.method, "PUT");
        let bytes = std::fs::read(request.local_path.as_ref().unwrap()).unwrap();
        server.put(&path, bytes).unwrap();
        SystemTransferOutcome {
            http_status: Some(200),
            ..SystemTransferOutcome::default()
        }
    } else {
        assert_eq!(request.method, "GET");
        assert_eq!(request.local_path, None);
        std::fs::create_dir_all(scratch).unwrap();
        let left = scratch.join(format!("CFNetworkDownload_{}.tmp", request.transfer_id));
        std::fs::write(&left, server.get(&path).unwrap()).unwrap();
        SystemTransferOutcome {
            http_status: Some(200),
            downloaded_path: Some(left.to_string_lossy().into_owned()),
            ..SystemTransferOutcome::default()
        }
    }
}

fn copied(run: &crate::sync_runs::RunOutcome) -> u64 {
    run.run.counts.files_to_target + run.run.counts.files_to_hub
}

struct Rig {
    core: Arc<Core>,
    dir: tempfile::TempDir,
    system: Arc<FakeSystem>,
    server: SimStore,
    sync: i64,
    hub: i64,
}

impl Rig {
    fn here(&self) -> std::path::PathBuf {
        self.dir.path().join("here")
    }

    fn scratch(&self) -> std::path::PathBuf {
        self.dir.path().join("system-downloads")
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let file = self.here().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.here().join(path)).ok()
    }

    fn on_server(&self, path: &str) -> Option<Vec<u8>> {
        self.server
            .get(&RelPath::new(path).unwrap())
            .map(|bytes| bytes.to_vec())
    }

    async fn run(&self) -> crate::sync_runs::RunOutcome {
        let first = self
            .core
            .start_sync(self.sync, RunTrigger::Manual)
            .unwrap()
            .wait()
            .await
            .unwrap();
        if first.needs_approval {
            return self
                .core
                .approve_run(first.run.id)
                .unwrap()
                .wait()
                .await
                .unwrap();
        }
        first
    }
}

/// A two-way sync between a folder on this device and a folder on a
/// simulated server that can hand transfers to the system, in step, with
/// the system's session in place.
fn rig() -> Rig {
    let (core, dir) = started();
    let hub = crate::runtime::block_on(core.add_location(device_draft(
        "Here",
        &dir.path().join("here"),
        true,
    )))
    .unwrap()
    .id;
    let db = core.database();
    let connection = db
        .create_connection(
            &ferry_db::ConnectionSpec::new(ferry_db::ConnectionKind::S3, "Bucket"),
            now_ms(),
        )
        .unwrap();
    let remote = db
        .create_location(
            &ferry_db::LocationSpec::remote("Bucket", connection.id, ""),
            now_ms(),
        )
        .unwrap();
    let server = SimStore::new();
    server.set_direct(true);
    core.shared
        .registry
        .attach(remote.id.0, Arc::new(server.clone()));
    let draft = SyncDraft {
        triggers: vec![
            SyncTrigger::Every { minutes: 60 },
            SyncTrigger::OnChange { delay_secs: 0 },
        ],
        conditions: Some(SyncConditions {
            wifi_only: false,
            wifi_names: Vec::new(),
            charging: false,
            tailscale: false,
            not_low_power: false,
        }),
        ..new_sync_draft("Photos".into(), hub, vec![remote.id.0], SyncMode::TwoWay)
    };
    let sync = crate::runtime::block_on(core.add_sync(draft))
        .unwrap()
        .sync
        .sync
        .id;
    let system = Arc::new(FakeSystem::default());
    let rig = Rig {
        core,
        dir,
        system,
        server,
        sync,
        hub,
    };
    rig.write("first.txt", b"first");
    rig
}

fn settled() -> Rig {
    let rig = rig();
    rig.core.set_system_transfers(rig.system.clone());
    let done = crate::runtime::block_on(async { Ok(rig.run().await) }).unwrap();
    assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
    assert_eq!(rig.on_server("first.txt").as_deref(), Some(&b"first"[..]));
    rig
}

#[test]
fn nothing_is_handed_over_without_a_session_or_behind_a_plan_that_waits_for_approval() {
    let rig = rig();
    crate::runtime::block_on(async {
        let error = rig
            .core
            .hand_over_transfers(rig.sync, 10)
            .await
            .unwrap_err();
        assert_eq!(error.detail().code, "transfers.system.none");
        assert_eq!(error.kind(), ErrorKind::Unsupported);

        // A first run is a run's to make, whether or not it would ask
        // (SPEC §6.20, 29): nothing of it is given to the system.
        rig.core.set_system_transfers(rig.system.clone());
        assert!(rig.core.hand_over_transfers(rig.sync, 10).await?.is_empty());
        // Nor is anything given behind a plan that waits for a person:
        // here, a sync set to review its first run.
        let mut settings = rig.core.sync(rig.sync).await?.sync.settings;
        settings.review_first_run = true;
        rig.core.update_sync(rig.sync, settings).await?;
        let asked = rig
            .core
            .start_sync(rig.sync, RunTrigger::Manual)?
            .wait()
            .await?;
        assert!(asked.needs_approval);
        assert!(rig.core.hand_over_transfers(rig.sync, 10).await?.is_empty());
        assert!(rig.system.take().is_empty());
        assert!(rig.on_server("first.txt").is_none());
        assert!(rig.core.system_transfers(None, false).await?.is_empty());
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn an_upload_is_handed_over_verified_and_recorded_once() {
    let rig = settled();
    crate::runtime::block_on(async {
        rig.write("album/new.jpg", b"a new photograph");
        // An edit replaces a file: that is a run's work, not the
        // system's.
        rig.write("first.txt", b"first, edited");

        let handed = rig.core.hand_over_transfers(rig.sync, 10).await?;
        assert_eq!(handed.len(), 1, "{handed:?}");
        let record = &handed[0];
        assert_eq!(record.state, SystemTransferState::Handed);
        assert!(record.upload);
        assert_eq!((record.path.as_str(), record.size), ("album/new.jpg", 16));
        let requests = rig.system.take();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.transfer_id, record.id);
        assert_eq!(request.name, "new.jpg");
        assert_eq!(
            request.local_path.as_deref(),
            Some(rig.here().join("album/new.jpg").to_str().unwrap())
        );
        assert!(request.good_until_ms > now_ms());
        // Asked again while the system has it: not handed over twice.
        assert!(rig.core.hand_over_transfers(rig.sync, 10).await?.is_empty());

        // The request is a permission. It is in no Debug output, no row
        // of the database and no line of the log.
        assert!(request.url.contains("sim-secret-signature"));
        assert_eq!(request.headers[0].value, "sim-secret-token");
        let debug = format!("{request:?} {:?}", request.headers);
        assert!(
            !debug.contains("sim-secret") && !debug.contains("sim://"),
            "{debug}"
        );
        let stored =
            serde_json::to_string(&rig.core.database().system_transfers(None, false).unwrap())
                .unwrap();
        assert!(
            !stored.contains("sim-secret") && !stored.contains("sim://"),
            "{stored}"
        );
        let out = rig.dir.path().join("log.txt");
        rig.core
            .export_log(out.to_string_lossy().into_owned())
            .await?;
        let log = std::fs::read_to_string(&out).unwrap();
        assert!(log.contains("handed to the system"), "{log}");
        assert!(
            !log.contains("sim-secret") && !log.contains("sim://"),
            "{log}"
        );

        // Reported done before a byte arrived: not believed.
        rig.core.system_transfer_progress(record.id, 7);
        assert_eq!(
            rig.core.system_transfers(Some(rig.sync), true).await?[0].bytes_done,
            7
        );

        // The system does its part and says so.
        let outcome = carry_out(request, &rig.server, &rig.scratch());
        let done = rig
            .core
            .system_transfer_finished(record.id, outcome)
            .await?;
        assert_eq!(done.state, SystemTransferState::Done, "{done:?}");
        assert_eq!((done.bytes_done, done.error_code.as_deref()), (16, None));
        assert!(done.finished_ms.is_some());
        let snapshot = rig
            .core
            .database()
            .load_snapshot(ferry_db::PairId(done.pair_id))
            .unwrap();
        assert!(snapshot.iter().any(|row| row.path == "album/new.jpg"));

        // Told again, and told it failed: what was decided stands.
        let again = rig
            .core
            .system_transfer_finished(
                record.id,
                SystemTransferOutcome {
                    http_status: Some(500),
                    ..SystemTransferOutcome::default()
                },
            )
            .await?;
        assert_eq!(again, done);
        assert!(rig.core.system_transfers(None, true).await?.is_empty());

        // The run after has only the edit left to carry.
        let run = rig.run().await;
        assert_eq!(run.run.result, Some(RunResult::Done), "{run:?}");
        assert_eq!(
            copied(&run),
            1,
            "the edit, and not the photograph again: {run:?}"
        );
        assert_eq!(
            rig.on_server("first.txt").as_deref(),
            Some(&b"first, edited"[..])
        );
        assert_eq!(
            rig.on_server("album/new.jpg").as_deref(),
            Some(&b"a new photograph"[..])
        );
        assert!(rig.system.cancelled.lock().unwrap().is_empty());
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_download_is_put_in_place_by_the_core_and_the_systems_copy_is_removed() {
    let rig = settled();
    crate::runtime::block_on(async {
        rig.server
            .put(&RelPath::new("from/server.bin").unwrap(), "from the server")
            .unwrap();
        let handed = rig.core.hand_over_transfers(rig.sync, 10).await?;
        assert_eq!(handed.len(), 1, "{handed:?}");
        assert!(!handed[0].upload);
        let request = rig.system.take().remove(0);
        assert!(rig.read("from/server.bin").is_none());

        // Finished, it says, but with nowhere named: not believed.
        let nowhere = rig
            .core
            .system_transfer_finished(
                handed[0].id,
                SystemTransferOutcome {
                    http_status: Some(200),
                    ..SystemTransferOutcome::default()
                },
            )
            .await?;
        assert_eq!(nowhere.state, SystemTransferState::Failed);
        assert_eq!(nowhere.error_code.as_deref(), Some("not_arrived"));
        assert!(rig.read("from/server.bin").is_none());

        // Handed over again, and this time it arrives.
        let handed = rig.core.hand_over_transfers(rig.sync, 10).await?;
        let request_again = rig.system.take().remove(0);
        assert_ne!(request_again.transfer_id, request.transfer_id);
        let outcome = carry_out(&request_again, &rig.server, &rig.scratch());
        let left = outcome.downloaded_path.clone().unwrap();
        let done = rig
            .core
            .system_transfer_finished(handed[0].id, outcome)
            .await?;
        assert_eq!(done.state, SystemTransferState::Done, "{done:?}");
        assert_eq!(
            rig.read("from/server.bin").as_deref(),
            Some(&b"from the server"[..])
        );
        assert!(!Path::new(&left).exists(), "the system's copy is removed");
        let run = rig.run().await;
        assert_eq!(run.run.result, Some(RunResult::Done));
        assert_eq!(copied(&run), 0, "{run:?}");
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_transfer_that_failed_or_cannot_be_verified_records_nothing_and_a_run_carries_the_file() {
    let rig = settled();
    crate::runtime::block_on(async {
        rig.write("a.bin", b"aaaa");
        rig.write("b.bin", b"bbbb");
        rig.write("c.bin", b"cccc");
        rig.write("d.bin", b"dddd");
        let handed = rig.core.hand_over_transfers(rig.sync, 3).await?;
        assert_eq!(handed.len(), 3, "no more than was asked for");
        let requests = rig.system.take();
        let of = |name: &str| {
            requests
                .iter()
                .find(|request| request.name == name)
                .unwrap_or_else(|| panic!("{name} was handed over"))
        };
        let end = |id: i64, status: Option<u16>| {
            let core = rig.core.clone();
            async move {
                core.system_transfer_finished(
                    id,
                    SystemTransferOutcome {
                        http_status: status,
                        error: Some(
                            "NSURLErrorDomain -1001, Authorization: Bearer abc.def.ghi".into(),
                        ),
                        ..SystemTransferOutcome::default()
                    },
                )
                .await
                .unwrap()
            }
        };
        let names: Vec<&str> = requests.iter().map(|r| r.name.as_str()).collect();

        // Refused by the server.
        let refused = end(of(names[0]).transfer_id, Some(403)).await;
        assert_eq!(refused.state, SystemTransferState::Failed);
        assert_eq!(refused.error_code.as_deref(), Some("http_403"));
        // No answer at all.
        let silent = end(of(names[1]).transfer_id, None).await;
        assert_eq!(silent.error_code.as_deref(), Some("no_answer"));
        // "200", and the file is on the server, but the file here was
        // edited while the system had it.
        let third = of(names[2]);
        carry_out(third, &rig.server, &rig.scratch());
        rig.write(names[2], b"edited, and longer");
        let changed = end(third.transfer_id, Some(200)).await;
        assert_eq!(changed.state, SystemTransferState::Failed);
        assert_eq!(changed.error_code.as_deref(), Some("source_changed"));

        // The system's own words are in the log, without the token.
        let out = rig.dir.path().join("log.txt");
        rig.core
            .export_log(out.to_string_lossy().into_owned())
            .await?;
        let log = std::fs::read_to_string(&out).unwrap();
        assert!(log.contains("NSURLErrorDomain -1001"), "{log}");
        assert!(!log.contains("abc.def.ghi"), "{log}");

        // Nothing was recorded for any of them, so a run does the work,
        // and no content is lost: the server's older copy of the edited
        // file is kept beside the newer one or in the trash.
        let run = rig.run().await;
        assert!(
            matches!(
                run.run.result,
                Some(RunResult::Done | RunResult::DoneWithIssues)
            ),
            "{run:?}"
        );
        for name in ["a.bin", "b.bin", "c.bin", "d.bin"] {
            assert!(rig.on_server(name).is_some(), "{name}");
        }
        let everything: Vec<Vec<u8>> = rig
            .server
            .files()
            .into_values()
            .map(|b| b.to_vec())
            .collect();
        assert!(
            everything
                .iter()
                .any(|bytes| bytes == b"edited, and longer")
        );
        assert!(
            everything
                .iter()
                .any(|bytes| bytes.len() == 4 && bytes[0] == names[2].as_bytes()[0])
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_run_takes_back_what_the_system_holds_and_does_not_start_until_it_has() {
    let rig = settled();
    crate::runtime::block_on(async {
        rig.write("big.bin", b"a large file");
        let handed = rig.core.hand_over_transfers(rig.sync, 10).await?;
        assert_eq!(handed.len(), 1);

        // A change is noticed; nothing starts by itself, and an
        // unattended wake leaves the sync to the system and says why.
        let mut looks = 0;
        while rig.core.sync_standing(rig.sync).await?.trigger.is_none() {
            looks += 1;
            assert!(looks < 400, "the change was never noticed");
            rig.core.note_changed(rig.hub);
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        // Nobody waits any more to run it for the change.
        while !rig.core.shared.nothing_settles() {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(rig.core.running_syncs().is_empty());
        assert!(rig.core.run_due(false)?.is_empty());
        let wake = rig
            .core
            .run_due_until(DueRequest {
                wake: WakeKind::BackgroundRefresh,
                deadline_ms: None,
                sync_id: None,
                in_background: true,
            })?
            .wait()
            .await?;
        assert!(wake.ran.is_empty(), "{wake:?}");
        let waiting: Vec<&str> = wake.waiting.iter().map(|w| w.reason.as_str()).collect();
        assert_eq!(waiting, ["handed_over"]);
        assert!(wake.waiting[0].retry_at_ms.is_some());
        assert!(rig.on_server("big.bin").is_none());
        assert!(rig.system.cancelled.lock().unwrap().is_empty());

        // The session cannot stop it: no run starts, nothing is copied.
        rig.system.cannot_stop.store(true, Ordering::SeqCst);
        let refused = rig
            .core
            .start_sync(rig.sync, RunTrigger::Manual)?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "transfers.system.busy");
        assert!(crate::codes::words_for("transfers.system.busy").is_some());
        assert!(rig.on_server("big.bin").is_none());
        assert_eq!(
            rig.core.system_transfers(Some(rig.sync), true).await?.len(),
            1
        );

        // It can: the transfer is withdrawn, and the run carries the file.
        rig.system.cannot_stop.store(false, Ordering::SeqCst);
        let run = rig.run().await;
        assert_eq!(run.run.result, Some(RunResult::Done), "{run:?}");
        assert_eq!(*rig.system.cancelled.lock().unwrap(), [handed[0].id]);
        assert_eq!(
            rig.on_server("big.bin").as_deref(),
            Some(&b"a large file"[..])
        );
        let all = rig.core.system_transfers(Some(rig.sync), false).await?;
        assert_eq!(all[0].state, SystemTransferState::Withdrawn);
        assert_eq!(all[0].error_code.as_deref(), Some("run_starting"));

        // The system reports the withdrawn one late, as done: nothing
        // changes.
        let late = rig
            .core
            .system_transfer_finished(
                handed[0].id,
                SystemTransferOutcome {
                    http_status: Some(200),
                    ..SystemTransferOutcome::default()
                },
            )
            .await?;
        assert_eq!(late.state, SystemTransferState::Withdrawn);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_request_the_system_does_not_take_and_one_cancelled_by_hand_end_at_once() {
    let rig = settled();
    crate::runtime::block_on(async {
        rig.write("one.bin", b"one");
        rig.system.refuses.store(true, Ordering::SeqCst);
        let handed = rig.core.hand_over_transfers(rig.sync, 10).await?;
        assert_eq!(handed[0].state, SystemTransferState::Failed);
        assert_eq!(handed[0].error_code.as_deref(), Some("not_taken"));

        rig.system.refuses.store(false, Ordering::SeqCst);
        let handed = rig.core.hand_over_transfers(rig.sync, 10).await?;
        assert_eq!(handed[0].state, SystemTransferState::Handed);
        let cancelled = rig.core.cancel_system_transfer(handed[0].id).await?;
        assert_eq!(cancelled.state, SystemTransferState::Withdrawn);
        assert_eq!(cancelled.error_code.as_deref(), Some("cancelled"));
        assert_eq!(*rig.system.cancelled.lock().unwrap(), [handed[0].id]);
        // Cancelling what has ended changes nothing and asks nobody.
        assert_eq!(
            rig.core.cancel_system_transfer(handed[0].id).await?,
            cancelled
        );
        assert_eq!(rig.system.cancelled.lock().unwrap().len(), 1);
        // Unknown: said so.
        assert_eq!(
            rig.core
                .system_transfer_finished(9999, SystemTransferOutcome::default())
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::NotFound
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}
