//! The one stream of events (ARCHITECTURE §5.2).
//!
//! Every live display is driven from here: the Transfers sheet, the
//! progress mark on a folder that is refreshing, the name-clash question.
//! `ferry-ffi` forwards these into the single stream the apps subscribe to.
//! Nothing is polled.

use ferry_db::{LocationId, TransferId};
use tokio::sync::broadcast;

use crate::error::OpsError;
use crate::queue::{ClashQuestion, ItemFailure, Job, JobProgress, QueueSummary};

/// Something that happened.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
// A whole job is much the largest thing carried. It is carried whole, and
// not boxed, so that every variant crosses to the apps as a plain record.
#[allow(clippy::large_enum_variant)]
pub enum OpsEvent {
    /// A job was queued, started, paused, resumed, interrupted or finished.
    /// Carries the whole job as it now is.
    JobChanged(Job),
    /// A running job got further. Sent at most ten times a second for each
    /// job; a display that misses one loses nothing.
    JobProgress(JobProgress),
    /// One item of a job failed and the job went on (SPEC §9.2).
    JobItemFailed {
        /// The job.
        job: TransferId,
        /// What failed and why.
        failure: ItemFailure,
    },
    /// A job met a name that is taken and its rule is to ask (SPEC §9.2).
    /// It waits for [`Ops::answer_clash`](crate::Ops::answer_clash).
    JobNeedsAnswer(ClashQuestion),
    /// The queue as a whole: how many jobs, how far along.
    QueueProgress(QueueSummary),
    /// An operation changed what is in this folder. A list showing it
    /// should ask again.
    FolderChanged {
        /// The location.
        location: LocationId,
        /// The folder.
        path: String,
    },
    /// A list that was answered from the cache has now been checked against
    /// the store (SPEC §16.4).
    ListingRefreshed {
        /// The location.
        location: LocationId,
        /// The folder.
        path: String,
        /// Whether the store's answer differs from what was shown.
        changed: bool,
    },
    /// The store could not be asked. The cached list stays; the error's
    /// kind names the banner: offline, needs sign-in, locked (SPEC §16.4).
    ListingRefreshFailed {
        /// The location.
        location: LocationId,
        /// The folder.
        path: String,
        /// Why.
        error: OpsError,
    },
    /// A file being fetched for a viewer got further (SPEC §9.3).
    OpenProgress {
        /// The task, as [`OpenTask::id`](crate::OpenTask::id) gave it.
        task: u64,
        /// Bytes so far.
        bytes_done: u64,
        /// Bytes in all, when the store said.
        bytes_total: Option<u64>,
    },
    /// The subscriber was too slow and this many events were dropped. Ask
    /// for the current state again.
    Lagged {
        /// How many were missed.
        missed: u64,
    },
}

/// A subscription to the events.
#[derive(Debug)]
pub struct EventStream {
    receiver: broadcast::Receiver<OpsEvent>,
}

impl EventStream {
    pub(crate) fn new(receiver: broadcast::Receiver<OpsEvent>) -> Self {
        Self { receiver }
    }

    /// The next event. `None` once the [`Ops`](crate::Ops) is gone.
    pub async fn next(&mut self) -> Option<OpsEvent> {
        match self.receiver.recv().await {
            Ok(event) => Some(event),
            Err(broadcast::error::RecvError::Lagged(missed)) => Some(OpsEvent::Lagged { missed }),
            Err(broadcast::error::RecvError::Closed) => None,
        }
    }

    /// An event that is already waiting, without waiting for one.
    pub fn try_next(&mut self) -> Option<OpsEvent> {
        match self.receiver.try_recv() {
            Ok(event) => Some(event),
            Err(broadcast::error::TryRecvError::Lagged(missed)) => {
                Some(OpsEvent::Lagged { missed })
            }
            Err(broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed) => {
                None
            }
        }
    }
}
