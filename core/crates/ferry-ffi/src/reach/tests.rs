//! A connection's state, kept by use: a simulated server behind a real
//! connection, under the layers and the watch.

use std::sync::Arc;

use ferry_db::ConnectionState as Stored;
use ferry_store::backend::sim::{Fault, Op, SimStore, injected};
use ferry_store::{RelPath, Store, StoreExt};

use super::*;
use crate::connections::ConnectionState;
use crate::core::Core;
use crate::core::testing::{device_draft, started};
use crate::events::testing::Recorder;
use crate::files::ListRequest;
use crate::sync_runs::{RunResult, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};

struct Rig {
    core: Arc<Core>,
    dir: tempfile::TempDir,
    server: SimStore,
    connection: i64,
    location: i64,
    recorder: Arc<Recorder>,
    _subscription: Arc<crate::events::EventSubscription>,
}

/// A connection never used, one location on it, and a simulated server
/// where its backend would be.
fn rig() -> Rig {
    rig_at("nas.local")
}

fn rig_at(host: &str) -> Rig {
    use crate::connections::{ConnectionSettings, SmbSettings, SmbSignIn};
    let (core, dir) = started();
    let db = core.database();
    let settings = ConnectionSettings::Smb {
        smb: SmbSettings {
            host: host.into(),
            away_host: None,
            port: 1,
            share: "media".into(),
            user: None,
            domain: None,
            sign_in: SmbSignIn::Guest,
        },
    };
    let (kind, json) = crate::backends::settings_json(&settings);
    let mut spec = ferry_db::ConnectionSpec::new(kind, "NAS");
    spec.settings = json;
    let connection = db.create_connection(&spec, now_ms()).unwrap();
    let remote = db
        .create_location(
            &ferry_db::LocationSpec::remote("Media", connection.id, ""),
            now_ms(),
        )
        .unwrap();
    let server = SimStore::new();
    server.put(&at("hello.txt"), "hello").unwrap();
    core.shared
        .registry
        .stand_in(remote.id.0, Arc::new(server.clone()));
    let recorder = Arc::new(Recorder::default());
    let subscription = core.subscribe(recorder.clone()).unwrap();
    Rig {
        core,
        dir,
        server,
        connection: connection.id.0,
        location: remote.id.0,
        recorder,
        _subscription: subscription,
    }
}

fn at(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

impl Rig {
    async fn record(&self) -> crate::connections::ConnectionRecord {
        self.core.connection(self.connection).await.unwrap()
    }

    async fn state(&self) -> ConnectionState {
        self.record().await.state
    }

    fn writes(&self) -> u64 {
        self.core.shared.registry.reach.writes()
    }

    async fn list(&self) -> Result<crate::files::EntryPage, FerryError> {
        self.core
            .list(self.location, String::new(), ListRequest::default())
            .await
    }

    async fn store(&self) -> Arc<dyn Store> {
        self.core.shared.store(self.location).await.unwrap()
    }

    /// Every state change said so far, in order. Events are delivered by
    /// a task, in the order they were emitted: one more is sent and waited
    /// for, so everything before it has arrived.
    async fn changes(&self) -> Vec<ConnectionState> {
        let key = format!("reach.test.{}", self.recorder.events().len());
        self.core
            .shared
            .bus
            .emit(Event::SettingChanged { key: key.clone() });
        self.recorder
            .wait_for(|event| matches!(event, Event::SettingChanged { key: k } if *k == key))
            .await;
        self.recorder
            .events()
            .into_iter()
            .filter_map(|event| match event {
                Event::ConnectionStateChanged {
                    connection_id,
                    state,
                } if connection_id == self.connection => Some(state),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_connection_nobody_has_used_is_unknown() {
    let rig = rig();
    crate::runtime::block_on(async {
        // Opening its store asks the server nothing.
        let store = rig.store().await;
        let _ = store.abilities();
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::Unknown);
        assert_eq!(record.last_success_ms, None);
        assert_eq!(rig.writes(), 0);
        assert!(rig.changes().await.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn browsing_a_connection_that_was_never_tested_makes_it_ok() {
    let rig = rig();
    crate::runtime::block_on(async {
        let began = now_ms();
        let page = rig.list().await?;
        assert_eq!(page.entries.len(), 1);
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::Ok);
        assert_eq!(record.state_code, None);
        assert!(record.last_success_ms.is_some_and(|at| at >= began));
        assert_eq!(rig.changes().await, [ConnectionState::Ok]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_sync_run_through_a_connection_makes_it_ok() {
    let rig = rig();
    crate::runtime::block_on(async {
        let here = rig.dir.path().join("here");
        let hub = rig
            .core
            .add_location(device_draft("Here", &here, true))
            .await?
            .id;
        std::fs::write(here.join("mine.txt"), b"mine").unwrap();
        let draft = new_sync_draft("Both".into(), hub, vec![rig.location], SyncMode::TwoWay);
        let sync = rig.core.add_sync(draft).await?.sync.sync.id;
        assert_eq!(rig.state().await, ConnectionState::Unknown);

        let mut outcome = rig
            .core
            .start_sync(sync, RunTrigger::Manual)?
            .wait()
            .await?;
        if outcome.needs_approval {
            outcome = rig.core.approve_run(outcome.run.id)?.wait().await?;
        }
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");
        assert_eq!(
            rig.server.get(&at("mine.txt")).as_deref(),
            Some(&b"mine"[..])
        );
        assert_eq!(rig.state().await, ConnectionState::Ok);
        assert_eq!(rig.changes().await, [ConnectionState::Ok]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_refused_sign_in_shows_at_once_and_a_later_success_clears_it() {
    let rig = rig();
    crate::runtime::block_on(async {
        let store = rig.store().await;
        store.stat(&at("hello.txt")).await.unwrap();
        assert_eq!(rig.state().await, ConnectionState::Ok);
        let reached = rig.record().await.last_success_ms;

        rig.server
            .inject(Fault::fail(ferry_store::Error::auth("refused")));
        let error = store.stat(&at("hello.txt")).await.unwrap_err();
        assert_eq!(error.kind(), ferry_store::ErrorKind::Auth);
        // Through a listing too: the failure arrives the same way.
        assert_eq!(rig.list().await.unwrap_err().kind(), ErrorKind::Auth);
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::NeedsSignIn);
        assert_eq!(record.state_code.as_deref(), Some("store.auth"));
        assert_eq!(
            record.last_success_ms, reached,
            "when it last answered is kept"
        );

        rig.server.clear_faults();
        store.stat(&at("hello.txt")).await.unwrap();
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::Ok);
        assert_eq!(record.state_code, None);
        assert_eq!(
            rig.changes().await,
            [
                ConnectionState::Ok,
                ConnectionState::NeedsSignIn,
                ConnectionState::Ok
            ],
            "one event for each change, and none for the second refusal"
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_server_that_does_not_answer_is_unreachable_until_it_does() {
    let rig = rig();
    crate::runtime::block_on(async {
        let store = rig.store().await;
        // Not retryable, so the retry layer does not wait it out.
        rig.server.inject(Fault::fail(
            ferry_store::Error::unreachable("no route").with_retryable(false),
        ));
        store.stat(&at("hello.txt")).await.unwrap_err();
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::Unreachable);
        assert_eq!(record.state_code.as_deref(), Some("store.unreachable"));
        assert_eq!(record.last_success_ms, None);

        rig.server.clear_faults();
        assert_eq!(store.read_all(&at("hello.txt")).await.unwrap(), "hello");
        assert_eq!(rig.state().await, ConnectionState::Ok);
        assert_eq!(
            rig.changes().await,
            [ConnectionState::Unreachable, ConnectionState::Ok]
        );
        Ok(())
    })
    .unwrap();
}

/// SPEC §8.8: a server reached only over Tailscale, with Tailscale off,
/// is not tried. The connection says so, with the code the app words as
/// "Tailscale is off", and is fine again at the first answer.
#[test]
fn a_connection_tailscale_being_off_puts_out_of_reach_says_so() {
    use crate::core::{DeviceEnvironment, NetworkKind};
    let rig = rig_at("nas.tailnet-name.ts.net");
    crate::runtime::block_on(async {
        rig.store().await.stat(&at("hello.txt")).await.unwrap();
        let environment = |addresses: &[&str]| DeviceEnvironment {
            network: NetworkKind::Wifi,
            tailscale_addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
            ..DeviceEnvironment::default()
        };
        rig.core.report_environment(environment(&[]));
        for _ in 0..3 {
            assert!(rig.core.shared.store(rig.location).await.is_err());
        }
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::Unreachable);
        assert_eq!(
            record.state_code.as_deref(),
            Some("store.unreachable.tailscale_off")
        );
        assert_eq!(rig.writes(), 2, "refused three times, written once");

        rig.core
            .report_environment(environment(&["100.101.102.103"]));
        rig.store().await.stat(&at("hello.txt")).await.unwrap();
        assert_eq!(rig.state().await, ConnectionState::Ok);
        assert_eq!(
            rig.changes().await,
            [
                ConnectionState::Ok,
                ConnectionState::Unreachable,
                ConnectionState::Ok
            ]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_failure_that_is_not_about_the_connection_changes_nothing() {
    let rig = rig();
    crate::runtime::block_on(async {
        let store = rig.store().await;
        // Before anything is known, and after.
        for round in 0..2 {
            let before = (rig.record().await, rig.writes());
            store.stat(&at("missing.txt")).await.unwrap_err();
            for kind in [
                ferry_store::ErrorKind::Permission,
                ferry_store::ErrorKind::Conflict,
                ferry_store::ErrorKind::Quota,
                ferry_store::ErrorKind::Cancelled,
                ferry_store::ErrorKind::Internal,
            ] {
                // Not retryable, so the retry layer passes it on at once.
                rig.server
                    .inject(Fault::fail(injected(kind).with_retryable(false)).on(Op::Stat));
                let error = store.stat(&at("hello.txt")).await.unwrap_err();
                assert_eq!(error.kind(), kind);
                rig.server.clear_faults();
            }
            assert_eq!((rig.record().await, rig.writes()), before, "round {round}");
            store.stat(&at("hello.txt")).await.unwrap();
        }
        assert_eq!(rig.changes().await, [ConnectionState::Ok]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_database_is_written_on_a_change_and_then_every_five_minutes_at_most() {
    let rig = rig();
    crate::runtime::block_on(async {
        let store = rig.store().await;
        for _ in 0..200 {
            store.stat(&at("hello.txt")).await.unwrap();
        }
        store.list_all(&RelPath::root()).await.unwrap();
        store.write_bytes(&at("new.txt"), "x".into()).await.unwrap();
        assert_eq!(rig.writes(), 1, "202 requests, one write");
        let first = rig.record().await.last_success_ms.unwrap();

        // Just inside five minutes: still nothing.
        let age = |ms: i64| {
            let mut known = rig.core.shared.registry.reach.known();
            let entry = known.get_mut(&rig.connection).unwrap();
            entry.reached_ms = Some(now_ms() - ms);
        };
        age(REFRESH_MS - 30_000);
        store.stat(&at("hello.txt")).await.unwrap();
        assert_eq!(rig.writes(), 1);

        // Past it: the time is written again, once, and no event says so.
        age(REFRESH_MS + 1);
        for _ in 0..50 {
            store.stat(&at("hello.txt")).await.unwrap();
        }
        assert_eq!(rig.writes(), 2);
        assert!(rig.record().await.last_success_ms.unwrap() >= first);

        // A failure that repeats is written once.
        rig.server
            .inject(Fault::fail(injected(ferry_store::ErrorKind::Auth)));
        for _ in 0..50 {
            store.stat(&at("hello.txt")).await.unwrap_err();
        }
        assert_eq!(rig.writes(), 3);
        assert_eq!(
            rig.changes().await,
            [ConnectionState::Ok, ConnectionState::NeedsSignIn]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn requests_ending_together_make_one_change() {
    let rig = rig();
    crate::runtime::block_on(async {
        let store = rig.store().await;
        let calls = (0..32).map(|_| {
            let store = Arc::clone(&store);
            tokio::spawn(async move { store.stat(&at("hello.txt")).await.map(|_| ()) })
        });
        for call in futures_util::future::join_all(calls).await {
            call.unwrap().unwrap();
        }
        assert_eq!(rig.writes(), 1);
        assert_eq!(rig.changes().await, [ConnectionState::Ok]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn recording_never_fails_the_request_it_describes() {
    let rig = rig();
    crate::runtime::block_on(async {
        let store = rig.store().await;
        // The connection's row is gone from under a live store: nothing
        // can be recorded, and the request is answered all the same.
        let db = rig.core.database();
        db.delete_location(ferry_db::LocationId(rig.location))
            .unwrap();
        db.delete_connection(ConnectionId(rig.connection)).unwrap();
        store.stat(&at("hello.txt")).await.unwrap();
        rig.server
            .inject(Fault::fail(injected(ferry_store::ErrorKind::Auth)));
        let error = store.stat(&at("hello.txt")).await.unwrap_err();
        assert_eq!(error.kind(), ferry_store::ErrorKind::Auth);
        assert_eq!(rig.writes(), 0);
        assert!(rig.changes().await.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_test_that_learned_nothing_does_not_take_away_what_use_found() {
    let rig = rig();
    crate::runtime::block_on(async {
        let shared = &rig.core.shared;
        // Over Unknown, the code of why is kept, as it always was.
        shared.note_connection(
            rig.connection,
            Stored::Unknown,
            Some("store.backend.not-built"),
            true,
        );
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::Unknown);
        assert_eq!(
            record.state_code.as_deref(),
            Some("store.backend.not-built")
        );

        rig.store().await.stat(&at("hello.txt")).await.unwrap();
        shared.note_connection(
            rig.connection,
            Stored::Unknown,
            Some("store.not_found"),
            true,
        );
        let record = rig.record().await;
        assert_eq!(record.state, ConnectionState::Ok);
        assert_eq!(record.state_code, None);

        // A test that was answered writes its time even inside the five
        // minutes: a person asked.
        let writes = rig.writes();
        shared.note_connection(rig.connection, Stored::Ok, None, true);
        assert_eq!(rig.writes(), writes + 1);
        assert_eq!(rig.changes().await, [ConnectionState::Ok]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn changing_a_connection_reads_its_state_again() {
    let rig = rig();
    crate::runtime::block_on(async {
        rig.store().await.stat(&at("hello.txt")).await.unwrap();
        assert!(
            rig.core
                .shared
                .registry
                .reach
                .known()
                .contains_key(&rig.connection)
        );
        rig.core
            .shared
            .registry
            .forget_connection(rig.connection, &[]);
        assert!(rig.core.shared.registry.reach.known().is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn only_auth_and_unreachable_say_something() {
    for kind in [
        ErrorKind::NotFound,
        ErrorKind::Permission,
        ErrorKind::Conflict,
        ErrorKind::Unsupported,
        ErrorKind::Corrupt,
        ErrorKind::Quota,
        ErrorKind::Locked,
        ErrorKind::Cancelled,
        ErrorKind::Internal,
    ] {
        assert_eq!(state_of_failure(kind), None, "{kind:?}");
    }
    assert_eq!(state_of_failure(ErrorKind::Auth), Some(Stored::NeedsSignIn));
    assert_eq!(
        state_of_failure(ErrorKind::Unreachable),
        Some(Stored::Unreachable)
    );
}
