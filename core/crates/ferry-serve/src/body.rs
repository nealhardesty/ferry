//! The body of a response.

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use futures_core::Stream;
use http_body::{Frame, SizeHint};

use crate::observe::{RequestObserver, RequestRecord};

type Chunks = Pin<Box<dyn Stream<Item = ferry_store::Result<Bytes>> + Send + 'static>>;

enum Kind {
    Empty,
    Full(Bytes),
    Stream {
        chunks: Chunks,
        /// How many bytes are still to come, when that is known.
        remaining: Option<u64>,
    },
}

/// Reports a request when its body is finished with, however that happens.
struct Meter {
    observer: Arc<dyn RequestObserver>,
    record: RequestRecord,
}

impl Drop for Meter {
    fn drop(&mut self) {
        self.observer.served(&self.record);
    }
}

/// A response body: nothing, a few bytes held in memory, or a file being
/// streamed from a store.
///
/// A streamed body is pulled by the connection one chunk at a time, so a
/// slow client holds back the store instead of filling memory. If the
/// store fails part-way the body ends in an error, and the connection is
/// closed without completing the response: the client sees a short body,
/// not a wrong one.
pub struct Body {
    kind: Kind,
    meter: Option<Meter>,
}

impl Body {
    /// No bytes.
    pub(crate) fn empty() -> Self {
        Self {
            kind: Kind::Empty,
            meter: None,
        }
    }

    /// Bytes held in memory.
    pub(crate) fn full(bytes: impl Into<Bytes>) -> Self {
        let bytes = bytes.into();
        Self {
            kind: if bytes.is_empty() {
                Kind::Empty
            } else {
                Kind::Full(bytes)
            },
            meter: None,
        }
    }

    /// A stream of chunks that will come to `length` bytes, when known.
    pub(crate) fn stream(chunks: Chunks, length: Option<u64>) -> Self {
        Self {
            kind: Kind::Stream {
                chunks,
                remaining: length,
            },
            meter: None,
        }
    }

    /// Reports `record`, with the bytes actually sent, to `observer` when
    /// this body is dropped.
    pub(crate) fn observed(
        mut self,
        observer: Arc<dyn RequestObserver>,
        record: RequestRecord,
    ) -> Self {
        self.meter = Some(Meter { observer, record });
        self
    }

    fn count(&mut self, bytes: usize) {
        if let Some(meter) = &mut self.meter {
            meter.record.bytes += bytes as u64;
        }
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.kind {
            Kind::Empty => "Body(empty)",
            Kind::Full(_) => "Body(bytes)",
            Kind::Stream { .. } => "Body(stream)",
        })
    }
}

impl http_body::Body for Body {
    type Data = Bytes;
    type Error = ferry_store::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = &mut *self;
        match &mut this.kind {
            Kind::Empty => Poll::Ready(None),
            Kind::Full(bytes) => {
                let bytes = std::mem::take(bytes);
                this.kind = Kind::Empty;
                this.count(bytes.len());
                Poll::Ready(Some(Ok(Frame::data(bytes))))
            }
            Kind::Stream { chunks, remaining } => match chunks.as_mut().poll_next(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(Some(Ok(chunk))) => {
                    if let Some(left) = remaining {
                        *left = left.saturating_sub(chunk.len() as u64);
                    }
                    this.count(chunk.len());
                    Poll::Ready(Some(Ok(Frame::data(chunk))))
                }
                Poll::Ready(Some(Err(error))) => {
                    this.kind = Kind::Empty;
                    Poll::Ready(Some(Err(error)))
                }
                Poll::Ready(None) => {
                    this.kind = Kind::Empty;
                    Poll::Ready(None)
                }
            },
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self.kind, Kind::Empty)
    }

    fn size_hint(&self) -> SizeHint {
        match &self.kind {
            Kind::Empty => SizeHint::with_exact(0),
            Kind::Full(bytes) => SizeHint::with_exact(bytes.len() as u64),
            Kind::Stream { remaining, .. } => {
                remaining.map_or_else(SizeHint::default, SizeHint::with_exact)
            }
        }
    }
}
