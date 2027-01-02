//! Keeping the queue away from locations that are about to lead elsewhere
//! (SPEC §6.19).
//!
//! The order is what makes it safe. Nothing starts on them any more; what
//! runs is stopped and waited for; the change and the end of every job on
//! them are one transaction (`ferry-db`); what was built for the old place
//! is dropped; and only then is the queue let go. If the app dies before the
//! transaction, the jobs are interrupted and the place is the old one. After
//! it, there are none.

use std::time::Duration;

use ferry_db::{LED_ELSEWHERE, LocationId, TransferId, TransferState};
use ferry_store::ErrorKind;

use super::{Stop, lock};
use crate::error::{OpsError, OpsResult};
use crate::event::OpsEvent;
use crate::ops::Ops;

/// How long a job may take to stop.
const STOPPING: Duration = Duration::from_secs(30);

/// Locations on which no job runs, and none starts, while this is kept
/// ([`Ops::hold`]).
#[must_use]
pub struct Held {
    ops: Ops,
    id: u64,
    locations: Vec<LocationId>,
    /// What ran, and goes on if nothing was changed after all.
    stopped: Vec<TransferId>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("locations", &self.locations)
            .finish_non_exhaustive()
    }
}

impl Held {
    /// Whether all of these are held.
    #[must_use]
    pub fn covers(&self, locations: &[LocationId]) -> bool {
        locations.iter().all(|one| self.locations.contains(one))
    }
}

impl Ops {
    /// Stops every running job that reads from or writes to one of
    /// `locations`, waits until they have stopped, and starts none there
    /// until the answer is dropped. What was stopped then goes on, unless it
    /// was ended meanwhile because the location leads elsewhere.
    ///
    /// # Errors
    ///
    /// `Conflict` when a job does not stop in half a minute. Everything goes
    /// on as before then.
    pub async fn hold(&self, locations: &[LocationId]) -> OpsResult<Held> {
        let id = self.fresh_id();
        let mut held = Held {
            ops: self.clone(),
            id,
            locations: locations.to_vec(),
            stopped: Vec::new(),
        };
        lock(&self.inner.queue.held).insert(id, held.locations.clone());
        // Whoever starts jobs keeps this lock from the look at what is held
        // until the job is in the list, so none is missed.
        let running: Vec<_> = lock(&self.inner.queue.running).values().cloned().collect();
        let mut ending = Vec::new();
        for control in running {
            match self.inner.db.transfer(control.id) {
                Ok(row) if !row.is_on(locations) => continue,
                Err(ferry_db::Error::NotFound { .. }) => continue,
                Ok(_) => {}
                Err(error) => return Err(error.into()),
            }
            let mut stop = lock(&control.stop);
            // One a person paused or cancelled a moment ago stays so.
            if stop.is_none() {
                *stop = Some(Stop::Shutdown);
                held.stopped.push(control.id);
            }
            drop(stop);
            control.token.cancel();
            ending.push(control.id);
        }
        let stopped = async {
            while ending
                .iter()
                .any(|job| lock(&self.inner.queue.running).contains_key(job))
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        if tokio::time::timeout(STOPPING, stopped).await.is_err() {
            return Err(OpsError::new(
                ErrorKind::Conflict,
                "a transfer there did not stop",
            ));
        }
        Ok(held)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let ops = &self.ops;
        lock(&ops.inner.queue.held).remove(&self.id);
        for row in ops
            .inner
            .db
            .open_transfers_on(&self.locations)
            .unwrap_or_default()
        {
            if row.error_code.as_deref() == Some(LED_ELSEWHERE) {
                ops.emit(OpsEvent::JobChanged(ops.live(&row)));
            } else if row.state == TransferState::Interrupted && self.stopped.contains(&row.id) {
                let _ = ops.resume(row.id);
            }
        }
        ops.pump();
        ops.emit_queue();
    }
}
