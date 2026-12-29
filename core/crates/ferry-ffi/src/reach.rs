//! A connection's state follows real use (SPEC §8.10).
//!
//! What is known about reaching a connection used to be written by one
//! thing only, the test a person asks for. A connection that was added,
//! browsed and synced every night without anyone pressing Test said *never
//! tried* for ever; one that was tested once and has refused its password
//! since said *fine*.
//!
//! Now every store built for a location on a connection is wrapped in
//! [`ferry_store::layer::Watch`], outside the four layers, and its watcher
//! is here. A request the server answered records `Ok` and the time; a
//! failure of kind `Auth` records `NeedsSignIn`; one of kind `Unreachable`
//! records `Unreachable`. Any other failure (a missing path, a refusal on
//! one folder, a conflict, a cancelled request) says nothing about the
//! connection and changes nothing.
//!
//! **It is recorded in one place, and seldom.** The registry builds the
//! stores, so every screen, sync and transfer is covered without knowing.
//! What the database holds for each connection is remembered in memory;
//! the database is written only when the state or its code changes, or
//! when the time of last success it holds is more than [`REFRESH_MS`]
//! old. Recording never fails or delays the request it describes: an
//! error from the database is dropped, and the next request tries again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use ferry_db::{ConnectionId, ConnectionState};
use ferry_store::Store;
use ferry_store::layer::{Watch, Watcher};

use crate::convert::now_ms;
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;

/// How old the stored time of last success may grow before a success
/// writes it again: five minutes. The app says "Connected · 5 minutes
/// ago" from it, so it need not be finer.
pub(crate) const REFRESH_MS: i64 = 5 * 60 * 1000;

/// What the database holds for one connection, as last read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Known {
    pub(crate) state: ConnectionState,
    pub(crate) code: Option<String>,
    /// The stored time of last success.
    pub(crate) reached_ms: Option<i64>,
}

/// What is remembered so that the database is not asked or written at
/// every request.
#[derive(Debug, Default)]
pub(crate) struct Reach {
    known: Mutex<HashMap<i64, Known>>,
    /// How many times a state was written: what the tests of the
    /// throttle count.
    writes: AtomicU64,
}

impl Reach {
    pub(crate) fn known(&self) -> MutexGuard<'_, HashMap<i64, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets one connection: it was changed or removed, so what the
    /// database holds is read again at the next request.
    pub(crate) fn forget(&self, id: i64) {
        self.known().remove(&id);
    }

    pub(crate) fn clear(&self) {
        self.known().clear();
    }

    /// How many times a connection's state has been written.
    #[cfg(test)]
    pub(crate) fn writes(&self) -> u64 {
        self.writes.load(Ordering::Relaxed)
    }
}

/// What a failure says about the connection it was met on: `None` when it
/// says nothing.
pub(crate) fn state_of_failure(kind: ErrorKind) -> Option<ConnectionState> {
    match kind {
        ErrorKind::Auth => Some(ConnectionState::NeedsSignIn),
        ErrorKind::Unreachable => Some(ConnectionState::Unreachable),
        _ => None,
    }
}

/// The watcher of one connection's stores.
struct ConnectionWatcher {
    shared: Weak<Shared>,
    connection: i64,
}

impl std::fmt::Debug for ConnectionWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionWatcher")
            .field("connection", &self.connection)
            .finish_non_exhaustive()
    }
}

impl Watcher for ConnectionWatcher {
    fn reached(&self) {
        if let Some(shared) = self.shared.upgrade() {
            shared.note_connection(self.connection, ConnectionState::Ok, None, false);
        }
    }

    fn failed(&self, error: &ferry_store::Error) {
        // The kinds that say something, checked before anything is built.
        if !matches!(
            error.kind(),
            ferry_store::ErrorKind::Auth | ferry_store::ErrorKind::Unreachable
        ) {
            return;
        }
        if let Some(shared) = self.shared.upgrade() {
            shared.note_failure(self.connection, &FerryError::from(error.clone()));
        }
    }
}

impl Shared {
    /// `store` with its requests watched on behalf of `connection`.
    pub(crate) fn watched(&self, connection: i64, store: Arc<dyn Store>) -> Arc<dyn Store> {
        let watcher = Arc::new(ConnectionWatcher {
            shared: self.this.clone(),
            connection,
        });
        Arc::new(Watch::new(store, watcher))
    }

    /// Records what a failure met on a connection says about it, if it
    /// says anything.
    pub(crate) fn note_failure(&self, connection: i64, error: &FerryError) {
        if let Some(state) = state_of_failure(error.kind()) {
            self.note_connection(connection, state, Some(&error.detail().code), false);
        }
    }

    /// Records what was just learned about reaching a connection, and
    /// emits [`Event::ConnectionStateChanged`] when the state is a
    /// different one.
    ///
    /// `Unknown` means nothing was learned: it is written only over
    /// `Unknown`, to keep the code of why (a backend this build lacks),
    /// and never takes away an answer real use gave.
    ///
    /// `asked` is the test a person asked for: its answer is always
    /// written, so its time is exact. Otherwise the database is written
    /// only on a change, or to refresh a time of last success more than
    /// [`REFRESH_MS`] old.
    ///
    /// Never fails: a connection that is gone, or a database that cannot
    /// be written, leaves things as they were.
    pub(crate) fn note_connection(
        &self,
        connection: i64,
        state: ConnectionState,
        code: Option<&str>,
        asked: bool,
    ) {
        let reach = &self.registry.reach;
        let now = now_ms();
        // Held across the write, so that two requests ending together
        // make one change and one event.
        let mut known = reach.known();
        let before = match known.get(&connection) {
            Some(before) => before.clone(),
            None => match self.db.connection(ConnectionId(connection)) {
                Ok(row) => Known {
                    state: row.state,
                    code: row.state_detail,
                    reached_ms: row.last_success_at,
                },
                Err(_) => return,
            },
        };
        let changed = before.state != state;
        if state == ConnectionState::Unknown && changed {
            known.insert(connection, before);
            return;
        }
        let stale = state == ConnectionState::Ok
            && before
                .reached_ms
                .is_none_or(|at| now < at || now - at >= REFRESH_MS);
        if !(asked || changed || stale || before.code.as_deref() != code) {
            known.insert(connection, before);
            return;
        }
        if self
            .db
            .set_connection_state(ConnectionId(connection), state, code, now)
            .is_err()
        {
            // Read again next time: what the database holds is not known.
            known.remove(&connection);
            return;
        }
        reach.writes.fetch_add(1, Ordering::Relaxed);
        known.insert(
            connection,
            Known {
                state,
                code: code.map(str::to_owned),
                reached_ms: if state == ConnectionState::Ok {
                    Some(now)
                } else {
                    before.reached_ms
                },
            },
        );
        drop(known);
        if changed {
            self.bus.emit(Event::ConnectionStateChanged {
                connection_id: connection,
                state: state.into(),
            });
        }
    }
}

#[cfg(test)]
mod tests;
