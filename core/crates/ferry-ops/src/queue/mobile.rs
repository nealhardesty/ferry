//! Asking before a large transfer on mobile data (SPEC §9.7).
//!
//! A copy, a move or an import counts what it is about to carry before it
//! carries anything. That is where this asks: the size is known, and
//! nothing has gone over the network but listings. The job then waits, as
//! it does on a name clash, until a person says to go on or cancels it, or
//! until there is nothing left to ask, because Wi-Fi is back or the limit
//! was raised.
//!
//! Whether there is a limit at all just now is the caller's to say
//! ([`Ops::ask_above`]): this crate knows neither the network nor the
//! settings.

use std::sync::Arc;

use ferry_db::{LocationId, TransferId};
use ferry_store::{Entry, Error, Result};
use tokio::sync::oneshot;

use super::{DEVICE_FILES, JobControl, JobPhase, lock, uncarriable};
use crate::error::{OpsError, OpsResult};
use crate::event::OpsEvent;
use crate::ops::Ops;

/// What a job would send and receive over mobile data, and asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobileDataQuestion {
    /// The job that asks.
    pub job: TransferId,
    /// Bytes sent and received. A copy from one server to another passes
    /// through the device, and counts twice. Files whose size is not known
    /// are not in it.
    pub bytes: u64,
    /// Files, those of unknown size included.
    pub files: u64,
    /// Files whose size the store does not say. When there are any,
    /// `bytes` is the least it can be.
    pub unknown_files: u64,
    /// The job ran before and was stopped: it skips the files it copied
    /// in full, so `bytes` is the most it can be.
    pub resumed: bool,
}

impl MobileDataQuestion {
    fn passes(&self, limit: Option<u64>) -> bool {
        limit.is_some_and(|limit| self.files > 0 && (self.bytes > limit || self.unknown_files > 0))
    }
}

pub(super) struct Asked {
    pub(super) question: MobileDataQuestion,
    go_on: oneshot::Sender<()>,
}

impl Ops {
    /// From now on, asks before a copy, a move or an import that would
    /// send and receive more than this many bytes, or a number nobody
    /// knows. `None`, as it is at first, asks nothing, and lets go the
    /// jobs that are waiting for an answer.
    ///
    /// A job that is already carrying files goes on: it is asked about
    /// before it starts and never in the middle.
    pub fn ask_above(&self, limit: Option<u64>) {
        self.inner.queue.ask_above.send_if_modified(|now| {
            let changed = *now != limit;
            *now = limit;
            changed
        });
    }

    /// "Continue": the job goes on, and is not asked about again in this
    /// launch, whether it is paused, fails or changes network. The other
    /// answer is [`Ops::cancel`].
    ///
    /// # Errors
    ///
    /// `NotFound` when the job is not running; `Conflict` when it is not
    /// asking this.
    pub fn use_mobile_data(&self, id: TransferId) -> OpsResult<()> {
        let control = lock(&self.inner.queue.running)
            .get(&id)
            .cloned()
            .ok_or_else(|| {
                OpsError::new(ferry_store::ErrorKind::NotFound, "this job is not running")
            })?;
        let asked = lock(&control.mobile).take().ok_or_else(|| {
            OpsError::new(
                ferry_store::ErrorKind::Conflict,
                "this job is not asking about mobile data",
            )
        })?;
        lock(&self.inner.queue.agreed).insert(id);
        let _ = asked.go_on.send(());
        Ok(())
    }

    /// How many times a byte of a job crosses the network: once for each
    /// side that is reached over it. `within`: one location holds both
    /// ends and moves the bytes itself.
    pub(super) fn crossings(&self, source: LocationId, dest: LocationId, within: bool) -> u64 {
        if within {
            return 0;
        }
        [source, dest]
            .into_iter()
            .filter(|side| *side != DEVICE_FILES && self.inner.stores.uses_network(*side))
            .count() as u64
    }

    /// Lets a counted job go on to its files, asking first when it should.
    /// Afterwards the job is working.
    pub(super) async fn begin_carrying<'e>(
        &self,
        control: &Arc<JobControl>,
        files: impl Iterator<Item = &'e Entry>,
        crossings: u64,
        resumed: bool,
    ) -> Result<()> {
        let mut question = MobileDataQuestion {
            job: control.id,
            bytes: 0,
            files: 0,
            unknown_files: 0,
            resumed,
        };
        if crossings > 0 {
            for file in files.filter(|file| uncarriable(file).is_none()) {
                question.files += 1;
                match file.size {
                    Some(size) => {
                        question.bytes = question
                            .bytes
                            .saturating_add(size.saturating_mul(crossings))
                    }
                    None => question.unknown_files += 1,
                }
            }
        }
        let mut limit = self.inner.queue.ask_above.subscribe();
        let passes = question.passes(*limit.borrow_and_update());
        let asks = passes && !lock(&self.inner.queue.agreed).contains(&control.id);
        if asks {
            let (go_on, mut answer) = oneshot::channel();
            *lock(&control.mobile) = Some(Asked { question, go_on });
            control.set_phase(JobPhase::Asking);
            self.say_changed(control.id);
            self.progress(control, true);
            let answered = control
                .token
                .run(async {
                    loop {
                        tokio::select! {
                            answer = &mut answer => return answer.map_err(|_| Error::cancelled()),
                            changed = limit.changed() => {
                                if changed.is_err() || !question.passes(*limit.borrow_and_update()) {
                                    return Ok(());
                                }
                            }
                        }
                    }
                })
                .await;
            *lock(&control.mobile) = None;
            answered?;
        }
        control.set_phase(JobPhase::Working);
        if asks {
            self.say_changed(control.id);
        }
        self.progress(control, true);
        Ok(())
    }

    fn say_changed(&self, id: TransferId) {
        if let Ok(job) = self.job(id) {
            self.emit(OpsEvent::JobChanged(job));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_nobody_knows_is_asked_about() {
        let question = |bytes, files, unknown_files| MobileDataQuestion {
            job: TransferId(1),
            bytes,
            files,
            unknown_files,
            resumed: false,
        };
        assert!(question(101, 1, 0).passes(Some(100)));
        assert!(!question(100, 1, 0).passes(Some(100)));
        assert!(question(0, 1, 1).passes(Some(100)));
        assert!(question(5, 3, 1).passes(Some(100)));
        // Nothing to carry, or no limit: nothing to ask.
        assert!(!question(0, 0, 0).passes(Some(0)));
        assert!(!question(u64::MAX, 3, 1).passes(None));
    }
}
