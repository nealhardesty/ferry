//! Cancellation (ARCHITECTURE §4.1).
//!
//! Two mechanisms, and they compose:
//!
//! 1. **Dropping cancels.** Every operation is a future and every listing or
//!    read is a stream; dropping one stops the work behind it. No backend
//!    may leave a lock held or a task running when that happens. The only
//!    thing a dropped *write* may leave is a partial file, and only on a
//!    store without [`Ability::AtomicWrites`](crate::Ability::AtomicWrites),
//!    which is why the engine writes to a temporary name there (SPEC §6.6).
//! 2. **A [`CancelToken`]** for callers that hand work to other tasks. The
//!    handle a long-running call returns across the binding holds one;
//!    [`CancelToken::run`] turns it into mechanism 1 and yields
//!    [`ErrorKind::Cancelled`](crate::ErrorKind::Cancelled).

use std::future::Future;
use std::sync::Arc;

use futures_util::StreamExt;
use tokio::sync::watch;

use crate::body::{ByteStream, EntryStream};
use crate::error::{Error, Result};

/// A flag that can be raised once, from anywhere, and waited on.
///
/// Clones share the flag. Cancelling takes effect between files and between
/// chunks inside a transfer (ARCHITECTURE §4.1).
#[derive(Clone, Debug)]
pub struct CancelToken {
    raised: Arc<watch::Sender<bool>>,
}

impl CancelToken {
    /// A token that has not been cancelled.
    #[must_use]
    pub fn new() -> Self {
        let (raised, _) = watch::channel(false);
        Self {
            raised: Arc::new(raised),
        }
    }

    /// Cancels. Idempotent.
    pub fn cancel(&self) {
        self.raised.send_replace(true);
    }

    /// Whether [`cancel`](Self::cancel) has been called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        *self.raised.borrow()
    }

    /// `Err(Cancelled)` once cancelled. For loops: call it between items.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Cancelled`](crate::ErrorKind::Cancelled).
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::cancelled())
        } else {
            Ok(())
        }
    }

    /// Completes when the token is cancelled. Never completes otherwise.
    pub async fn cancelled(&self) {
        let mut watching = self.raised.subscribe();
        // The sender lives as long as `self`, so this cannot fail while we
        // are borrowed; if it somehow does, the token can never be raised.
        if watching.wait_for(|raised| *raised).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// Runs `work` until it finishes or the token is cancelled, whichever
    /// comes first. On cancellation `work` is dropped where it stands.
    ///
    /// # Errors
    ///
    /// Whatever `work` returns, or `Cancelled`.
    pub async fn run<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        if self.is_cancelled() {
            return Err(Error::cancelled());
        }
        tokio::select! {
            biased;
            () = self.cancelled() => Err(Error::cancelled()),
            done = work => done,
        }
    }

    /// A byte stream that ends with `Cancelled` once the token is raised.
    pub fn guard_bytes(&self, stream: ByteStream) -> ByteStream {
        Box::pin(self.guard(stream))
    }

    /// An entry stream that ends with `Cancelled` once the token is raised.
    pub fn guard_entries(&self, stream: EntryStream) -> EntryStream {
        Box::pin(self.guard(stream))
    }

    fn guard<T: Send + 'static>(
        &self,
        stream: std::pin::Pin<Box<dyn futures_core::Stream<Item = Result<T>> + Send>>,
    ) -> impl futures_core::Stream<Item = Result<T>> + Send + 'static {
        let token = self.clone();
        futures_util::stream::unfold(Some(stream), move |state| {
            let token = token.clone();
            async move {
                let mut stream = state?;
                if token.is_cancelled() {
                    return Some((Err(Error::cancelled()), None));
                }
                tokio::select! {
                    biased;
                    () = token.cancelled() => Some((Err(Error::cancelled()), None)),
                    item = stream.next() => item.map(|item| (item, Some(stream))),
                }
            }
        })
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::Duration;

    use bytes::Bytes;

    use super::*;
    use crate::ErrorKind;
    use crate::body::bytes_stream;

    #[tokio::test]
    async fn work_finishes_when_nobody_cancels() {
        let token = CancelToken::new();
        assert!(!token.is_cancelled());
        assert!(token.check().is_ok());
        assert_eq!(token.run(async { Ok(7) }).await.unwrap(), 7);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_drops_the_work() {
        let token = CancelToken::new();
        let remote = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            remote.cancel();
        });
        let result: Result<()> = token
            .run(async {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Ok(())
            })
            .await;
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Cancelled);
        assert!(token.is_cancelled());
        assert_eq!(token.check().unwrap_err().kind(), ErrorKind::Cancelled);
        // Already cancelled: the work is never started.
        let late: Result<()> = token.run(async { panic!("must not run") }).await;
        assert_eq!(late.unwrap_err().kind(), ErrorKind::Cancelled);
    }

    #[tokio::test]
    async fn a_guarded_stream_ends_with_cancelled() {
        let token = CancelToken::new();
        let mut stream = token.guard_bytes(bytes_stream([
            Bytes::from("a"),
            Bytes::from("b"),
            Bytes::from("c"),
        ]));
        assert_eq!(stream.next().await.unwrap().unwrap(), "a");
        token.cancel();
        token.cancel();
        assert_eq!(
            stream.next().await.unwrap().unwrap_err().kind(),
            ErrorKind::Cancelled
        );
        assert!(
            stream.next().await.is_none(),
            "nothing after the cancellation"
        );
    }

    #[tokio::test]
    async fn a_guarded_stream_passes_everything_when_not_cancelled() {
        let token = CancelToken::new();
        let stream = token.guard_bytes(bytes_stream([Bytes::from("a"), Bytes::from("b")]));
        assert_eq!(crate::body::collect_bytes(stream).await.unwrap(), "ab");
    }
}
