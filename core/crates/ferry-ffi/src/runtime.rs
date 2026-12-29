//! The one runtime (ARCHITECTURE §4.1).
//!
//! `ferry-ffi` owns one multi-threaded Tokio runtime for the whole process.
//! It is created the first time the core is used and lives until the
//! process ends; [`Core::stop`](crate::Core::stop) ends the core's tasks
//! and leaves the idle worker threads parked, which costs nothing.
//!
//! # Why exported calls go through [`run`]
//!
//! UniFFI polls an exported `async fn` on whichever thread the caller's
//! executor wakes it on: a Swift concurrency thread or a Kotlin dispatcher,
//! where there is no Tokio context and where blocking would stall the app.
//! So every exported call moves its work onto this runtime and only awaits
//! the task's handle from outside. The app's threads never run core work,
//! and the core's code can use Tokio freely.

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::{Builder, Runtime};

use crate::error::FerryError;

/// The most worker threads the core uses. A phone has performance and
/// efficiency cores; four workers keep transfers moving without competing
/// with the interface. Blocking file work has its own, separate pool.
const MAX_WORKERS: usize = 4;
/// The most threads for blocking work (file system calls, SQLite).
const MAX_BLOCKING: usize = 16;

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

fn workers() -> usize {
    std::thread::available_parallelism()
        .map_or(2, std::num::NonZero::get)
        .clamp(2, MAX_WORKERS)
}

/// The process-wide runtime, created on first use.
///
/// # Errors
///
/// `Internal` when the operating system refused to create the threads.
pub fn handle() -> Result<&'static Runtime, FerryError> {
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(workers())
                .max_blocking_threads(MAX_BLOCKING)
                .thread_name("ferry-core")
                // Time always; the network driver whenever a backend that
                // needs one was built in. `enable_time` alone leaves SMB
                // and S3 panicking on their first socket (SPEC §27).
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|message| FerryError::internal("core.runtime.start", message))
}

/// Runs `work` on the core's runtime and waits for it from wherever the
/// caller is. Every exported `async fn` does its work through this.
///
/// # Errors
///
/// Whatever `work` returns; `Internal` if it panicked, so a bug in the core
/// becomes an error in the app instead of taking it down.
pub async fn run<T, F>(work: F) -> Result<T, FerryError>
where
    F: Future<Output = Result<T, FerryError>> + Send + 'static,
    T: Send + 'static,
{
    match handle()?.spawn(work).await {
        Ok(result) => result,
        Err(error) if error.is_cancelled() => Err(FerryError::cancelled()),
        Err(error) => Err(FerryError::internal("core.task.panicked", error)),
    }
}

/// As [`run`], and the work stops when the caller stops waiting: an
/// exported `async fn` whose Kotlin coroutine is cancelled drops its
/// future, and the work behind it is dropped at its next await. **A
/// cancelled Swift task does not**: the generated Swift goes on waiting
/// until there is an answer (UniFFI 0.33, read in the generated code), so
/// what a Swift caller must be able to stop needs a call that stops it,
/// as [`ThumbnailWait::cancel`](crate::thumbs::ThumbnailWait::cancel) is. For calls whose whole point is an answer (a picture, a
/// download), not for ones that must finish what they began.
///
/// # Errors
///
/// As [`run`].
pub async fn run_until_dropped<T, F>(work: F) -> Result<T, FerryError>
where
    F: Future<Output = Result<T, FerryError>> + Send + 'static,
    T: Send + 'static,
{
    struct Abort(tokio::task::AbortHandle);
    impl Drop for Abort {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    let task = handle()?.spawn(work);
    let _abort = Abort(task.abort_handle());
    match task.await {
        Ok(result) => result,
        Err(error) if error.is_cancelled() => Err(FerryError::cancelled()),
        Err(error) => Err(FerryError::internal("core.task.panicked", error)),
    }
}

/// Runs `work` to completion on the calling thread. For the command-line
/// tool and for tests; the apps never block.
///
/// # Errors
///
/// Whatever `work` returns, or `Internal` when the runtime cannot start.
pub fn block_on<T, F>(work: F) -> Result<T, FerryError>
where
    F: Future<Output = Result<T, FerryError>>,
{
    handle()?.block_on(work)
}

/// How many worker threads the runtime was built with, for Diagnostics.
#[must_use]
pub fn worker_count() -> usize {
    workers()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn work_runs_on_the_cores_own_threads() {
        let name = block_on(run(async {
            Ok(std::thread::current().name().map(str::to_owned))
        }));
        assert_eq!(name.ok().flatten().as_deref(), Some("ferry-core"));
    }

    #[test]
    fn a_panic_in_the_core_becomes_an_internal_error() {
        let result: Result<(), _> = block_on(run(async { panic!("a bug") }));
        let error = result.err();
        assert_eq!(
            error.as_ref().map(FerryError::kind),
            Some(ErrorKind::Internal)
        );
        assert_eq!(
            error.map(|e| e.detail().code),
            Some("core.task.panicked".to_owned())
        );
    }

    #[test]
    fn the_worker_count_is_bounded() {
        assert!((2..=MAX_WORKERS).contains(&worker_count()));
    }
}
