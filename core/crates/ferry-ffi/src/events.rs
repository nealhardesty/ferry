//! The event stream (ARCHITECTURE §5.2).
//!
//! The app subscribes once and drives every live display from what
//! arrives. There is no polling across the boundary.
//!
//! The mechanism is a trait the app implements, [`EventListener`]. The core
//! calls it from its own threads, one event at a time and in order. On iOS
//! the app's implementation feeds an `AsyncStream`; on Android a `Flow`.
//!
//! A listener that falls far behind does not hold the core up and does not
//! grow a queue without bound: the oldest events are dropped and the
//! listener is told how many with [`Event::Missed`], which means "read the
//! current state again".

use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::broadcast::{self, error::RecvError};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::connections::ConnectionState;
use crate::core::DeviceEnvironment;
use crate::diagnostics::SelfTestStep;
use crate::error::FerryError;
use crate::files::FileProgress;
use crate::runtime;
use crate::vaults::LockReason;

/// A list of things the user defines. Named in
/// [`Event::DefinitionsChanged`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum Definition {
    /// Signed-in accounts.
    Accounts,
    /// Servers and buckets.
    Connections,
    /// Root folders.
    Locations,
    /// Vaults.
    Vaults,
    /// Favorites, and the order they are in.
    Favourites,
    /// Repositories (SPEC §11).
    Repositories,
}

/// How many undelivered events are kept for a slow listener.
const BACKLOG: usize = 512;

/// Something that happened in the core.
///
/// The list grows with the core: run started, run progress, run finished,
/// item failed, conflict raised, transfer progress, connection state
/// changed, vault locked or unlocked, server request served, settings
/// changed. Each is added here by the work that brings it.
// A record cannot be boxed across the boundary, and an event lives only
// until it is delivered.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum Event {
    /// The app reported a new environment (network, power, free space).
    EnvironmentChanged {
        /// What the app reported.
        environment: DeviceEnvironment,
    },
    /// The app lock was applied or lifted.
    AppLockChanged {
        /// Whether the app is now locked.
        locked: bool,
    },
    /// One check of a self-test finished.
    SelfTestProgress {
        /// The run this belongs to: [`SelfTestRun::id`](crate::SelfTestRun::id).
        run: u64,
        /// The check and how it went.
        step: SelfTestStep,
        /// How many checks have finished, this one included.
        done: u32,
        /// How many checks the run has.
        total: u32,
    },
    /// An account, connection, location, vault or favourite was added,
    /// changed or removed: read that list again.
    DefinitionsChanged {
        /// Which list.
        what: Definition,
    },
    /// What is known about reaching a connection changed
    /// (SPEC §16.3: unreachable is waiting, not failed). Published once
    /// for each change, whether a test or real use found it (SPEC §8.10),
    /// and not when only the time of last success is refreshed.
    ConnectionStateChanged {
        /// The connection.
        connection_id: i64,
        /// What is now known.
        state: ConnectionState,
    },
    /// A setting was changed or reset.
    SettingChanged {
        /// The setting's key, such as `security.vault_lock_after_secs`.
        key: String,
    },
    /// A vault was unlocked. Its location answers again.
    VaultUnlocked {
        /// The vault.
        vault_id: i64,
    },
    /// A vault was locked and its keys dropped (SPEC §10.5). Its location
    /// answers `Locked` until it is unlocked again.
    VaultLocked {
        /// The vault.
        vault_id: i64,
        /// Why.
        reason: LockReason,
    },
    /// A job in the queue changed: queued, started, paused, finished.
    TransferChanged {
        /// The job as it is now.
        transfer: crate::ops::TransferRecord,
    },
    /// A running job got further. At most ten a second for each job.
    TransferProgress {
        /// How far.
        progress: crate::ops::TransferProgress,
    },
    /// A job could not do one item and went on.
    TransferItemFailed {
        /// The job.
        transfer_id: i64,
        /// The item and why.
        failure: crate::ops::TransferFailure,
    },
    /// A job is waiting for [`crate::Core::answer_clash`].
    TransferNeedsAnswer {
        /// What it asks.
        question: crate::ops::ClashQuestion,
    },
    /// The queue as a whole got further.
    QueueProgress {
        /// The queue in one line.
        summary: crate::ops::QueueSummary,
    },
    /// A job changed what is in a folder: list it again.
    FolderChanged {
        /// The location.
        location_id: i64,
        /// The folder.
        path: String,
    },
    /// The store answered about a folder that was shown from the cache.
    ListingRefreshed {
        /// The location.
        location_id: i64,
        /// The folder.
        path: String,
        /// Whether what is there differs from what was shown.
        changed: bool,
    },
    /// The store could not be asked about a folder shown from the cache.
    ListingRefreshFailed {
        /// The location.
        location_id: i64,
        /// The folder.
        path: String,
        /// Why.
        error: crate::FerryError,
    },
    /// A sync was made, changed or deleted, a conflict was settled, or an
    /// exclusion changed: read the syncs again.
    SyncsChanged,
    /// Notices wait for [`Core::take_notices`](crate::Core::take_notices):
    /// something happened that the user should be told (SPEC §21.4).
    NoticesWaiting {
        /// How many wait now.
        count: u32,
    },
    /// A run began.
    SyncRunStarted {
        /// The run.
        run_id: i64,
        /// Its sync.
        sync_id: i64,
        /// What started it.
        trigger: crate::sync_runs::RunTrigger,
    },
    /// A target's two sides are being listed.
    SyncPairScanning {
        /// The run.
        run_id: i64,
        /// The pair.
        pair_id: i64,
    },
    /// A target's plan is ready.
    SyncPairPlanned {
        /// The run.
        run_id: i64,
        /// The pair.
        pair_id: i64,
        /// The plan's numbers.
        summary: crate::sync_runs::PlanSummary,
        /// The guards that tripped.
        guards: Vec<crate::sync_runs::SyncGuard>,
    },
    /// An item that touches a store began.
    SyncItemStarted {
        /// The run.
        run_id: i64,
        /// The pair.
        pair_id: i64,
        /// The item.
        item_id: i64,
        /// The path.
        path: String,
        /// What it does.
        action: crate::sync_runs::SyncAction,
        /// The side it writes to.
        side: Option<crate::syncs::SyncSide>,
        /// The bytes it will transfer.
        bytes: u64,
    },
    /// A transfer of a run moved on.
    SyncItemProgress {
        /// The run.
        run_id: i64,
        /// The item.
        item_id: i64,
        /// Bytes so far.
        bytes_done: u64,
        /// Bytes in all.
        bytes_total: u64,
    },
    /// An item ended.
    SyncItemFinished {
        /// The run.
        run_id: i64,
        /// The pair.
        pair_id: i64,
        /// The item.
        item_id: i64,
        /// The path.
        path: String,
        /// Done, failed or skipped.
        state: crate::sync_runs::SyncItemState,
        /// Why it failed or was skipped, as a code.
        code: Option<String>,
    },
    /// A conflict was raised.
    SyncConflictRaised {
        /// The run.
        run_id: i64,
        /// The pair.
        pair_id: i64,
        /// The path.
        path: String,
        /// Which kind.
        kind: crate::sync_runs::ConflictKind,
        /// How the sync's rule settled it; `None` when it waits in the
        /// inbox.
        resolution: Option<crate::sync_runs::ConflictResolution>,
    },
    /// A target is finished for this run.
    SyncPairFinished {
        /// The run.
        run_id: i64,
        /// The pair.
        pair_id: i64,
        /// How it went.
        result: crate::sync_runs::RunResult,
        /// The unmet condition or the guard, as a code.
        detail: Option<String>,
    },
    /// A run ended.
    SyncRunFinished {
        /// The run.
        run_id: i64,
        /// Its sync.
        sync_id: i64,
        /// How.
        result: crate::sync_runs::RunResult,
        /// The numbers of its history line.
        counts: crate::sync_runs::RunCounts,
    },
    /// A clone, or a run on a repository, got further. At most ten a
    /// second for each run.
    RepoProgress {
        /// The run this belongs to: its handle's `id()`.
        job: u64,
        /// The repository. `None` for a clone, which is not one yet.
        repo_id: Option<i64>,
        /// How far.
        progress: crate::git::RepoProgress,
    },
    /// Something about a repository may have changed: its files, its
    /// commits, its branch, or how its last sync went. Read its status
    /// again. Sent for a run that began or ended by itself too.
    RepoChanged {
        /// The repository.
        repo_id: i64,
    },
    /// A file being fetched for a viewer got further (SPEC §9.3).
    OpenProgress {
        /// The [`crate::OpenFileJob`]'s `id()`.
        job: u64,
        /// Bytes so far.
        bytes_done: u64,
        /// Bytes in all, when the store said.
        bytes_total: Option<u64>,
    },
    /// A file job moved on: a download, an upload, a delete.
    FileProgress {
        /// The job this belongs to: its handle's `id()`.
        job: u64,
        /// How far it has got.
        progress: FileProgress,
    },
    /// The listener fell behind and this many events were dropped. Read the
    /// current state again.
    Missed {
        /// How many events were dropped.
        count: u64,
    },
    /// The core has stopped. Nothing follows this.
    Stopped,
}

/// Implemented by the app: receives every event.
///
/// Called from the core's threads, never the interface thread, one event at
/// a time. An implementation must return quickly: hand the event to a
/// stream or a queue and come back.
#[uniffi::export(foreign)]
pub trait EventListener: Send + Sync {
    /// Called once for every event, in order.
    fn on_event(&self, event: Event);
}

/// A subscription to the event stream. Cancel it, or drop it, to stop
/// receiving.
///
/// Not called `Subscription`: Combine has a protocol of that name, and
/// SwiftUI re-exports Combine.
#[derive(Debug, uniffi::Object)]
pub struct EventSubscription {
    token: CancellationToken,
}

#[uniffi::export]
impl EventSubscription {
    /// Stops delivery. Events already handed to the listener stay delivered.
    pub fn cancel(&self) {
        self.token.cancel();
    }

    /// Whether events are still being delivered.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.token.is_cancelled()
    }
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

/// Where the core publishes events and listeners are attached.
#[derive(Debug)]
pub(crate) struct Bus {
    sender: Mutex<Option<broadcast::Sender<Event>>>,
}

impl Bus {
    pub(crate) fn new() -> Self {
        let (sender, _) = broadcast::channel(BACKLOG);
        Self {
            sender: Mutex::new(Some(sender)),
        }
    }

    /// Publishes an event. With no listener it is dropped: events describe
    /// change, and state can always be read directly.
    pub(crate) fn emit(&self, event: Event) {
        let guard = self.sender.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sender) = guard.as_ref() {
            // An error only means nobody is listening.
            let _ = sender.send(event);
        }
    }

    /// A receiver for a reader inside the core. `None` once stopped.
    pub(crate) fn receiver(&self) -> Option<broadcast::Receiver<Event>> {
        self.sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(broadcast::Sender::subscribe)
    }

    /// Publishes [`Event::Stopped`] and closes the stream. Listeners receive
    /// what was already published, then end.
    pub(crate) fn close(&self) {
        let sender = self
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(sender) = sender {
            let _ = sender.send(Event::Stopped);
        }
    }

    /// Attaches a listener. Its events are delivered by a task tracked in
    /// `tasks`, so stopping the core waits for the last delivery.
    pub(crate) fn subscribe(
        &self,
        listener: Arc<dyn EventListener>,
        tasks: &TaskTracker,
    ) -> Result<Arc<EventSubscription>, FerryError> {
        let receiver = self
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(broadcast::Sender::subscribe);
        let Some(mut receiver) = receiver else {
            return Err(FerryError::internal("core.stopped", "the core has stopped"));
        };
        let token = CancellationToken::new();
        let stop = token.clone();
        tasks.spawn_on(
            async move {
                loop {
                    let next = tokio::select! {
                        biased;
                        () = stop.cancelled() => break,
                        next = receiver.recv() => next,
                    };
                    match next {
                        Ok(event) => listener.on_event(event),
                        Err(RecvError::Lagged(count)) => listener.on_event(Event::Missed { count }),
                        Err(RecvError::Closed) => break,
                    }
                }
            },
            runtime::handle()?.handle(),
        );
        Ok(Arc::new(EventSubscription { token }))
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! A listener for tests: remembers what it was told.

    use super::*;

    /// Collects events and lets a test wait for one.
    #[derive(Debug, Default)]
    pub(crate) struct Recorder {
        seen: Mutex<Vec<Event>>,
        changed: tokio::sync::Notify,
    }

    impl Recorder {
        pub(crate) fn events(&self) -> Vec<Event> {
            self.seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        /// Waits until an event matching `wanted` has arrived.
        pub(crate) async fn wait_for(&self, wanted: impl Fn(&Event) -> bool) -> Event {
            loop {
                let notified = self.changed.notified();
                if let Some(found) = self.events().into_iter().find(|e| wanted(e)) {
                    return found;
                }
                notified.await;
            }
        }
    }

    impl EventListener for Recorder {
        fn on_event(&self, event: Event) {
            self.seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
            self.changed.notify_waiters();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Recorder;
    use super::*;

    #[test]
    fn a_listener_receives_events_in_order_then_the_end() {
        let bus = Bus::new();
        let tasks = TaskTracker::new();
        let recorder = Arc::new(Recorder::default());
        let subscription = bus.subscribe(recorder.clone(), &tasks);
        assert!(subscription.is_ok());

        bus.emit(Event::AppLockChanged { locked: true });
        bus.emit(Event::AppLockChanged { locked: false });
        bus.close();
        tasks.close();
        let waited = runtime::block_on(async {
            tasks.wait().await;
            Ok(())
        });
        assert!(waited.is_ok());

        assert_eq!(
            recorder.events(),
            [
                Event::AppLockChanged { locked: true },
                Event::AppLockChanged { locked: false },
                Event::Stopped,
            ]
        );
    }

    #[test]
    fn a_cancelled_subscription_receives_nothing_more() {
        let bus = Bus::new();
        let tasks = TaskTracker::new();
        let recorder = Arc::new(Recorder::default());
        let subscription = bus.subscribe(recorder.clone(), &tasks);
        let Ok(subscription) = subscription else {
            panic!("subscribing failed")
        };
        assert!(subscription.is_active());
        subscription.cancel();
        assert!(!subscription.is_active());
        tasks.close();
        let waited = runtime::block_on(async {
            tasks.wait().await;
            Ok(())
        });
        assert!(waited.is_ok());
        bus.emit(Event::AppLockChanged { locked: true });
        assert!(recorder.events().is_empty());
    }

    #[test]
    fn a_slow_listener_is_told_how_much_it_missed() {
        let bus = Bus::new();
        let tasks = TaskTracker::new();
        let recorder = Arc::new(Recorder::default());
        // Publish more than the backlog before the delivery task can run:
        // block_on holds this thread, and the events are sent synchronously.
        let result = runtime::block_on(async {
            let _subscription = bus.subscribe(recorder.clone(), &tasks)?;
            for _ in 0..(BACKLOG * 4) {
                bus.emit(Event::AppLockChanged { locked: true });
            }
            bus.close();
            tasks.close();
            tasks.wait().await;
            Ok(())
        });
        assert!(result.is_ok());
        let events = recorder.events();
        assert_eq!(events.last(), Some(&Event::Stopped));
        // Whether anything was missed depends on scheduling; when it was,
        // the count plus what arrived accounts for every event.
        let missed: u64 = events
            .iter()
            .map(|e| match e {
                Event::Missed { count } => *count,
                _ => 0,
            })
            .sum();
        let delivered = events
            .iter()
            .filter(|e| matches!(e, Event::AppLockChanged { .. } | Event::Stopped))
            .count() as u64;
        assert_eq!(missed + delivered, (BACKLOG * 4) as u64 + 1);
    }

    #[test]
    fn subscribing_after_the_core_stopped_is_an_error() {
        let bus = Bus::new();
        bus.close();
        let tasks = TaskTracker::new();
        let result = bus.subscribe(Arc::new(Recorder::default()), &tasks);
        assert!(result.is_err());
    }
}
