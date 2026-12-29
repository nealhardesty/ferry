//! Cancellable work (ARCHITECTURE §4.1).
//!
//! Every long-running call returns a handle with a cancel method.
//! Cancellation takes effect between files, and between chunks inside a
//! transfer: the work checks [`JobContext::check`] at those points and
//! stops cleanly.
//!
//! UniFFI has no generics, so each kind of run exports its own small handle
//! type (see [`SelfTestRun`](crate::SelfTestRun)) and builds it on [`Job`],
//! which does the real work: one task on the core's runtime, one result
//! that any number of callers can wait for, one cancellation token.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::error::FerryError;
use crate::runtime;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

type Outcome<T> = Option<Result<T, FerryError>>;

/// A piece of work running on the core's runtime, which can be cancelled
/// and waited for.
#[derive(Debug)]
pub struct Job<T> {
    id: u64,
    token: CancellationToken,
    outcome: watch::Receiver<Outcome<T>>,
}

/// What the work itself is given: its identity, and the way to notice
/// cancellation.
#[derive(Debug, Clone)]
pub struct JobContext {
    id: u64,
    token: CancellationToken,
}

impl JobContext {
    /// The job's number, unique within the process. Events about the job
    /// carry it.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Call between files and between chunks.
    ///
    /// # Errors
    ///
    /// `Cancelled` once the job has been cancelled.
    pub fn check(&self) -> Result<(), FerryError> {
        if self.token.is_cancelled() {
            Err(FerryError::cancelled())
        } else {
            Ok(())
        }
    }

    /// Waits, unless cancelled first.
    ///
    /// # Errors
    ///
    /// `Cancelled` if the job was cancelled before the time was up.
    pub async fn sleep(&self, duration: Duration) -> Result<(), FerryError> {
        tokio::select! {
            biased;
            () = self.token.cancelled() => Err(FerryError::cancelled()),
            () = tokio::time::sleep(duration) => Ok(()),
        }
    }

    /// Runs `work`, giving up on it if the job is cancelled first. For
    /// awaits that cannot check for themselves, such as a call into an
    /// app-provided service.
    ///
    /// # Errors
    ///
    /// Whatever `work` returns, or `Cancelled`.
    pub async fn until_cancelled<T>(
        &self,
        work: impl Future<Output = Result<T, FerryError>>,
    ) -> Result<T, FerryError> {
        tokio::select! {
            biased;
            () = self.token.cancelled() => Err(FerryError::cancelled()),
            result = work => result,
        }
    }

    /// The token itself, for handing to code that takes one.
    #[must_use]
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }
}

impl<T: Clone + Send + Sync + 'static> Job<T> {
    /// Starts `work` on the core's runtime.
    ///
    /// The job is cancelled when `parent` is (the core stopping), and
    /// `tasks` tracks it so that stopping waits for it to wind down.
    ///
    /// # Errors
    ///
    /// `Internal` when the runtime cannot start.
    pub fn spawn<F, Fut>(
        tasks: &TaskTracker,
        parent: &CancellationToken,
        work: F,
    ) -> Result<Self, FerryError>
    where
        F: FnOnce(JobContext) -> Fut,
        Fut: Future<Output = Result<T, FerryError>> + Send + 'static,
    {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let token = parent.child_token();
        let (sender, outcome) = watch::channel(None);
        let future = work(JobContext {
            id,
            token: token.clone(),
        });
        tasks.spawn_on(
            async move {
                let result = future.await;
                // An error only means nobody kept the handle.
                let _ = sender.send(Some(result));
            },
            runtime::handle()?.handle(),
        );
        Ok(Self { id, token, outcome })
    }

    /// The job's number, unique within the process.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Asks the work to stop. It stops at its next check, and
    /// [`wait`](Self::wait) then returns `Cancelled`, unless the work
    /// finished first.
    pub fn cancel(&self) {
        self.token.cancel();
    }

    /// Whether [`cancel`](Self::cancel) has been called, or the core stopped.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Whether the work has ended, either way.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.outcome.borrow().is_some()
    }

    /// Waits for the work to end and returns its result. May be called any
    /// number of times, from any thread; needs no runtime of its own.
    ///
    /// # Errors
    ///
    /// Whatever the work returned; `Internal` if it panicked.
    pub async fn wait(&self) -> Result<T, FerryError> {
        let mut outcome = self.outcome.clone();
        let finished = outcome.wait_for(Option::is_some).await;
        match finished.as_deref() {
            Ok(Some(result)) => result.clone(),
            // The task ended without reporting: it panicked.
            Ok(None) | Err(_) => Err(FerryError::internal(
                "core.task.panicked",
                "the task ended without a result",
            )),
        }
    }
}

/// Declares the handle of one kind of run: an object with `id()`,
/// `cancel()`, `is_cancelled()`, `is_finished()` and an async `wait()` that
/// returns the run's report (ARCHITECTURE §9.6, "A cancellable run").
///
/// UniFFI has no generics, so each kind of run needs its own type; this
/// writes it. The report is named by identifier, not by path, because the
/// export macro reads the tokens.
macro_rules! job_handle {
    ($(#[$meta:meta])* $name:ident => $report:ident) => {
        $(#[$meta])*
        #[derive(Debug, uniffi::Object)]
        pub struct $name {
            job: $crate::job::Job<$report>,
        }

        impl $name {
            pub(crate) fn new(job: $crate::job::Job<$report>) -> std::sync::Arc<Self> {
                std::sync::Arc::new(Self { job })
            }
        }

        #[uniffi::export]
        impl $name {
            /// The run's number, unique within the process. Events about
            /// the run carry it.
            #[must_use]
            pub fn id(&self) -> u64 {
                self.job.id()
            }

            /// Asks the run to stop. It stops at its next check: between
            /// files, and between chunks inside a transfer.
            pub fn cancel(&self) {
                self.job.cancel();
            }

            /// Whether the run was asked to stop, or the core stopped.
            #[must_use]
            pub fn is_cancelled(&self) -> bool {
                self.job.is_cancelled()
            }

            /// Whether the run has ended, either way.
            #[must_use]
            pub fn is_finished(&self) -> bool {
                self.job.is_finished()
            }

            /// Waits for the run to end and returns its report. May be
            /// called any number of times.
            ///
            /// # Errors
            ///
            /// `Cancelled` when the run was cancelled; otherwise whatever
            /// stopped it.
            pub async fn wait(&self) -> Result<$report, $crate::error::FerryError> {
                self.job.wait().await
            }
        }
    };
}
pub(crate) use job_handle;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    fn spawn_counting(
        tasks: &TaskTracker,
        root: &CancellationToken,
        steps: u32,
    ) -> Result<Job<u32>, FerryError> {
        Job::spawn(tasks, root, |job| async move {
            let mut done = 0;
            for _ in 0..steps {
                job.sleep(Duration::from_millis(2)).await?;
                done += 1;
            }
            Ok(done)
        })
    }

    #[test]
    fn a_job_finishes_and_can_be_waited_for_twice() {
        let (tasks, root) = (TaskTracker::new(), CancellationToken::new());
        let result = runtime::block_on(async {
            let job = spawn_counting(&tasks, &root, 3)?;
            let first = job.wait().await?;
            let second = job.wait().await?;
            assert!(job.is_finished());
            assert!(!job.is_cancelled());
            Ok((first, second))
        });
        assert_eq!(result, Ok((3, 3)));
    }

    #[test]
    fn cancelling_stops_the_work_at_its_next_check() {
        let (tasks, root) = (TaskTracker::new(), CancellationToken::new());
        let result = runtime::block_on(async {
            let job = spawn_counting(&tasks, &root, 1_000_000)?;
            job.cancel();
            assert!(job.is_cancelled());
            job.wait().await
        });
        assert_eq!(result.err().map(|e| e.kind()), Some(ErrorKind::Cancelled));
    }

    #[test]
    fn stopping_the_parent_cancels_every_job() {
        let (tasks, root) = (TaskTracker::new(), CancellationToken::new());
        let result = runtime::block_on(async {
            let a = spawn_counting(&tasks, &root, 1_000_000)?;
            let b = spawn_counting(&tasks, &root, 1_000_000)?;
            assert_ne!(a.id(), b.id());
            root.cancel();
            tasks.close();
            tasks.wait().await;
            Ok((a.wait().await.err(), b.wait().await.err()))
        });
        let kinds = result.map(|(a, b)| (a.map(|e| e.kind()), b.map(|e| e.kind())));
        assert_eq!(
            kinds,
            Ok((Some(ErrorKind::Cancelled), Some(ErrorKind::Cancelled)))
        );
    }

    #[test]
    fn a_job_that_panics_reports_an_internal_error() {
        let (tasks, root) = (TaskTracker::new(), CancellationToken::new());
        let result = runtime::block_on(async {
            let job: Job<u32> = Job::spawn(&tasks, &root, |_| async { panic!("a bug") })?;
            job.wait().await
        });
        assert_eq!(result.err().map(|e| e.kind()), Some(ErrorKind::Internal));
    }
}
