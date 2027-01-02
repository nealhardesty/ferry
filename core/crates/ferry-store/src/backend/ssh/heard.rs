//! When the computer last gave a sign of life, as the socket sees it.
//!
//! An answer may have to wait behind megabytes of an upload, so that it is
//! late says nothing on a slow line. Two things do say something: bytes that
//! come in, and a write that had to wait and then got room, for only what
//! the computer has acknowledged makes room. That a write was taken at once
//! is no sign: the system takes some also when nobody listens any more.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::Instant;

/// The time of the last sign of life.
#[derive(Clone)]
pub(super) struct Heard {
    began: Instant,
    /// Milliseconds after `began`.
    last: Arc<AtomicU64>,
}

impl Heard {
    pub(super) fn new() -> Self {
        Self {
            began: Instant::now(),
            last: Arc::new(AtomicU64::new(0)),
        }
    }

    fn now(&self) {
        let at = u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last.fetch_max(at, Ordering::Relaxed);
    }

    fn last(&self) -> Instant {
        self.began + Duration::from_millis(self.last.load(Ordering::Relaxed))
    }

    /// Returns when nothing was heard for `patience`, counted from now.
    pub(super) async fn silent_for(&self, patience: Duration) {
        let asked = Instant::now();
        loop {
            let until = self.last().max(asked) + patience;
            if until <= Instant::now() {
                return;
            }
            tokio::time::sleep_until(until).await;
        }
    }
}

/// A socket that notes the signs of life on it.
pub(super) struct Listened<S> {
    socket: S,
    heard: Heard,
    /// The last write had to wait for room.
    was_full: bool,
}

impl<S> Listened<S> {
    pub(super) fn new(socket: S, heard: Heard) -> Self {
        Self {
            socket,
            heard,
            was_full: false,
        }
    }

    fn wrote(&mut self, written: Poll<io::Result<usize>>) -> Poll<io::Result<usize>> {
        match &written {
            Poll::Pending => self.was_full = true,
            Poll::Ready(Ok(_)) if self.was_full => {
                self.was_full = false;
                self.heard.now();
            }
            Poll::Ready(_) => {}
        }
        written
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Listened<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.socket).poll_read(cx, buf))?;
        if buf.filled().len() > before {
            self.heard.now();
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Listened<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.socket).poll_write(cx, buf);
        self.wrote(written)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.socket).poll_write_vectored(cx, bufs);
        self.wrote(written)
    }

    fn is_write_vectored(&self) -> bool {
        self.socket.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.socket).poll_shutdown(cx)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(4);

    async fn silence(heard: &Heard) -> Duration {
        let began = Instant::now();
        heard.silent_for(PATIENCE).await;
        began.elapsed()
    }

    #[tokio::test(start_paused = true)]
    async fn what_comes_in_is_a_sign_and_what_goes_out_at_once_is_none() {
        let (near, mut far) = tokio::io::duplex(64);
        let heard = Heard::new();
        let mut near = Listened::new(near, heard.clone());
        let busy = async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            far.write_all(b"x").await.unwrap();
            near.read_u8().await.unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
            near.write_all(b"taken by the system").await.unwrap();
        };
        let (took, ()) = tokio::join!(silence(&heard), busy);
        assert!((7000..7100).contains(&took.as_millis()), "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn room_that_was_waited_for_is_a_sign() {
        let (near, mut far) = tokio::io::duplex(64);
        let heard = Heard::new();
        let mut near = Listened::new(near, heard.clone());
        let upload = async {
            let _ = tokio::time::timeout(Duration::from_secs(60), near.write_all(&[0; 1024])).await;
        };
        // A computer that reads a little now and then, and then no more.
        let slow = async {
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_secs(3)).await;
                far.read_exact(&mut [0; 64]).await.unwrap();
            }
        };
        let (took, (), ()) = tokio::join!(silence(&heard), upload, slow);
        assert!((19_000..19_100).contains(&took.as_millis()), "{took:?}");
    }
}
