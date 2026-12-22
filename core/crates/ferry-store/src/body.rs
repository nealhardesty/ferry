//! Streams of bytes and entries, and the body of a write.

use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use bytes::{Bytes, BytesMut};
use futures_core::Stream;
use futures_util::{StreamExt, stream};

use crate::entry::Entry;
use crate::error::{Error, Reason, Result};

/// A stream of file content. Dropping it stops the transfer.
pub type ByteStream = Pin<Box<dyn Stream<Item = Result<Bytes>> + Send + 'static>>;

/// A stream of entries. Dropping it stops the listing: a caller that has
/// seen enough just stops polling (ARCHITECTURE §6.1).
pub type EntryStream = Pin<Box<dyn Stream<Item = Result<Entry>> + Send + 'static>>;

/// Part of a file: `length` bytes starting at `offset`, or everything from
/// `offset` when `length` is `None`.
///
/// A range that reaches past the end of the file is cut short; a range that
/// starts at or past the end yields no bytes. Neither is an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ByteRange {
    /// The first byte to return.
    pub offset: u64,
    /// How many bytes to return. `None` means to the end.
    pub length: Option<u64>,
}

impl ByteRange {
    /// From `offset` to the end of the file.
    #[must_use]
    pub const fn from_offset(offset: u64) -> Self {
        Self {
            offset,
            length: None,
        }
    }

    /// `length` bytes starting at `offset`.
    #[must_use]
    pub const fn new(offset: u64, length: u64) -> Self {
        Self {
            offset,
            length: Some(length),
        }
    }

    /// The half-open span `start..end` this range covers in a file of
    /// `size` bytes, clamped to the file.
    #[must_use]
    pub fn clamp(self, size: u64) -> (u64, u64) {
        let start = self.offset.min(size);
        let end = match self.length {
            Some(length) => start.saturating_add(length).min(size),
            None => size,
        };
        (start, end)
    }
}

type Factory = Arc<dyn Fn() -> ByteStream + Send + Sync + 'static>;

enum Source {
    Bytes(Bytes),
    /// Behind a mutex only so that `Body` is `Sync` and can be borrowed
    /// across an await; the lock is never contended.
    Once(Mutex<ByteStream>),
    Restartable(Factory),
}

/// The content of a write.
///
/// A body is either *restartable* (bytes in memory, or a function that can
/// open the source again) or *one-shot* (a stream that can be read once).
/// The retry layer repeats a failed write only when its body is restartable
/// (ARCHITECTURE §6.4), so prefer [`Body::restartable`] whenever the source
/// can be reopened: a local file, a ranged read from another store.
pub struct Body {
    source: Source,
    size: Option<u64>,
}

impl Body {
    /// A body with no bytes.
    #[must_use]
    pub fn empty() -> Self {
        Self::from_bytes(Bytes::new())
    }

    /// A body held in memory. Restartable.
    #[must_use]
    pub fn from_bytes(bytes: impl Into<Bytes>) -> Self {
        let bytes = bytes.into();
        let size = Some(bytes.len() as u64);
        Self {
            source: Source::Bytes(bytes),
            size,
        }
    }

    /// A body that can be read once. Not restartable: if the write fails
    /// part-way, the retry layer reports the failure instead of repeating
    /// it.
    #[must_use]
    pub fn from_stream<S>(stream: S) -> Self
    where
        S: Stream<Item = Result<Bytes>> + Send + 'static,
    {
        Self {
            source: Source::Once(Mutex::new(Box::pin(stream))),
            size: None,
        }
    }

    /// A body that can be opened again from the beginning as often as
    /// needed. `open` is called once per attempt.
    #[must_use]
    pub fn restartable<F>(open: F) -> Self
    where
        F: Fn() -> ByteStream + Send + Sync + 'static,
    {
        Self {
            source: Source::Restartable(Arc::new(open)),
            size: None,
        }
    }

    /// States how many bytes the body will yield, when the caller knows.
    /// A hint for backends that must announce a length up front; it is not
    /// checked. To have the size verified, set
    /// [`WriteOptions::expected_size`](crate::WriteOptions::expected_size).
    #[must_use]
    pub fn with_size(mut self, size: u64) -> Self {
        self.size = Some(size);
        self
    }

    /// The number of bytes the body will yield, if known.
    #[must_use]
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    /// Whether the body can be produced again after a failed attempt.
    #[must_use]
    pub fn is_restartable(&self) -> bool {
        !matches!(self.source, Source::Once(_))
    }

    /// A second handle on the same content, when the body is restartable.
    #[must_use]
    pub fn try_clone(&self) -> Option<Self> {
        let source = match &self.source {
            Source::Bytes(bytes) => Source::Bytes(bytes.clone()),
            Source::Restartable(open) => Source::Restartable(Arc::clone(open)),
            Source::Once(_) => return None,
        };
        Some(Self {
            source,
            size: self.size,
        })
    }

    /// The content as a stream.
    pub fn into_stream(self) -> ByteStream {
        match self.source {
            Source::Bytes(bytes) if bytes.is_empty() => Box::pin(stream::empty()),
            Source::Bytes(bytes) => Box::pin(stream::once(async move { Ok(bytes) })),
            Source::Once(stream) => stream.into_inner().unwrap_or_else(PoisonError::into_inner),
            Source::Restartable(open) => open(),
        }
    }

    /// The same body with every attempt's stream passed through `wrap`.
    /// Restartable bodies stay restartable. This is how a layer watches or
    /// meters a write without buffering it.
    #[must_use]
    pub fn map_stream<F>(self, wrap: F) -> Self
    where
        F: Fn(ByteStream) -> ByteStream + Send + Sync + 'static,
    {
        let size = self.size;
        let source = match self.source {
            Source::Once(stream) => Source::Once(Mutex::new(wrap(
                stream.into_inner().unwrap_or_else(PoisonError::into_inner),
            ))),
            Source::Bytes(bytes) => Source::Restartable(Arc::new(move || {
                wrap(Body::from_bytes(bytes.clone()).into_stream())
            })),
            Source::Restartable(open) => Source::Restartable(Arc::new(move || wrap(open()))),
        };
        Self { source, size }
    }

    /// Reads the whole body into memory.
    ///
    /// # Errors
    ///
    /// The first error the stream yields.
    pub async fn collect(self) -> Result<Bytes> {
        if let Source::Bytes(bytes) = self.source {
            return Ok(bytes);
        }
        collect_bytes(self.into_stream()).await
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = match &self.source {
            Source::Bytes(_) => "bytes",
            Source::Once(_) => "one-shot stream",
            Source::Restartable(_) => "restartable stream",
        };
        f.debug_struct("Body")
            .field("source", &source)
            .field("size", &self.size)
            .finish()
    }
}

impl From<Bytes> for Body {
    fn from(bytes: Bytes) -> Self {
        Self::from_bytes(bytes)
    }
}

impl From<Vec<u8>> for Body {
    fn from(bytes: Vec<u8>) -> Self {
        Self::from_bytes(bytes)
    }
}

impl From<&'static [u8]> for Body {
    fn from(bytes: &'static [u8]) -> Self {
        Self::from_bytes(bytes)
    }
}

impl From<&'static str> for Body {
    fn from(text: &'static str) -> Self {
        Self::from_bytes(text)
    }
}

impl From<String> for Body {
    fn from(text: String) -> Self {
        Self::from_bytes(text)
    }
}

/// Reads a whole byte stream into memory.
///
/// # Errors
///
/// The first error the stream yields.
pub async fn collect_bytes(mut stream: ByteStream) -> Result<Bytes> {
    let mut first: Option<Bytes> = None;
    let mut rest: Option<BytesMut> = None;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        match (&mut first, &mut rest) {
            (None, None) => first = Some(chunk),
            (Some(head), None) => {
                let mut all = BytesMut::with_capacity(head.len() + chunk.len());
                all.extend_from_slice(head);
                all.extend_from_slice(&chunk);
                rest = Some(all);
            }
            (_, Some(all)) => all.extend_from_slice(&chunk),
        }
    }
    Ok(match (first, rest) {
        (_, Some(all)) => all.freeze(),
        (Some(only), None) => only,
        (None, None) => Bytes::new(),
    })
}

/// Reads a whole entry stream into a vector.
///
/// # Errors
///
/// The first error the stream yields.
pub async fn collect_entries(mut stream: EntryStream) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    while let Some(entry) = stream.next().await {
        entries.push(entry?);
    }
    Ok(entries)
}

/// A byte stream over chunks already in memory.
pub fn bytes_stream<I>(chunks: I) -> ByteStream
where
    I: IntoIterator<Item = Bytes>,
    I::IntoIter: Send + 'static,
{
    Box::pin(stream::iter(chunks.into_iter().map(Ok)))
}

/// An entry stream over entries already in memory.
pub fn entries_stream<I>(entries: I) -> EntryStream
where
    I: IntoIterator<Item = Entry>,
    I::IntoIter: Send + 'static,
{
    Box::pin(stream::iter(entries.into_iter().map(Ok)))
}

/// The error for a body that had to be repeated and could not be.
pub(crate) fn not_restartable() -> Error {
    Error::unsupported("the write's content can only be produced once")
        .with_reason(Reason::NotRestartable)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn ranges_clamp_to_the_file() {
        assert_eq!(ByteRange::new(2, 3).clamp(10), (2, 5));
        assert_eq!(ByteRange::new(8, 5).clamp(10), (8, 10));
        assert_eq!(ByteRange::new(10, 5).clamp(10), (10, 10));
        assert_eq!(ByteRange::new(99, 5).clamp(10), (10, 10));
        assert_eq!(ByteRange::from_offset(4).clamp(10), (4, 10));
        assert_eq!(ByteRange::new(0, 0).clamp(10), (0, 0));
        assert_eq!(ByteRange::new(1, u64::MAX).clamp(10), (1, 10));
    }

    #[tokio::test]
    async fn bytes_bodies_restart_and_know_their_size() {
        let body = Body::from("hello");
        assert!(body.is_restartable());
        assert_eq!(body.size(), Some(5));
        let twin = body.try_clone().unwrap();
        assert_eq!(body.collect().await.unwrap(), "hello");
        assert_eq!(collect_bytes(twin.into_stream()).await.unwrap(), "hello");
        assert_eq!(Body::empty().collect().await.unwrap().len(), 0);
        assert_eq!(
            collect_bytes(Body::empty().into_stream())
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn one_shot_bodies_do_not_clone() {
        let body = Body::from_stream(bytes_stream([Bytes::from("ab"), Bytes::from("cd")]));
        assert!(!body.is_restartable());
        assert!(body.try_clone().is_none());
        assert_eq!(body.size(), None);
        assert_eq!(body.with_size(4).collect().await.unwrap(), "abcd");
    }

    #[tokio::test]
    async fn restartable_bodies_open_once_per_attempt() {
        let opened = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&opened);
        let body = Body::restartable(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            bytes_stream([Bytes::from("x"), Bytes::from("y")])
        });
        assert!(body.is_restartable());
        let second = body.try_clone().unwrap();
        assert_eq!(
            opened.load(Ordering::SeqCst),
            0,
            "nothing opens until it is read"
        );
        assert_eq!(body.collect().await.unwrap(), "xy");
        assert_eq!(second.collect().await.unwrap(), "xy");
        assert_eq!(opened.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn mapping_keeps_restartability() {
        let seen = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&seen);
        let wrap = move |inner: ByteStream| -> ByteStream {
            let count = Arc::clone(&count);
            Box::pin(inner.inspect(move |chunk| {
                if let Ok(chunk) = chunk {
                    count.fetch_add(chunk.len(), Ordering::SeqCst);
                }
            }))
        };
        let body = Body::from("abc").map_stream(wrap.clone());
        assert!(body.is_restartable());
        assert_eq!(body.size(), Some(3));
        let again = body.try_clone().unwrap();
        assert_eq!(body.collect().await.unwrap(), "abc");
        assert_eq!(again.collect().await.unwrap(), "abc");
        assert_eq!(seen.load(Ordering::SeqCst), 6);

        let once = Body::from_stream(bytes_stream([Bytes::from("zz")])).map_stream(wrap);
        assert!(!once.is_restartable());
        assert_eq!(once.collect().await.unwrap(), "zz");
        assert_eq!(seen.load(Ordering::SeqCst), 8);
    }

    #[tokio::test]
    async fn collecting_stops_at_the_first_error() {
        let stream: ByteStream = Box::pin(stream::iter([
            Ok(Bytes::from("a")),
            Err(Error::unreachable("gone")),
            Ok(Bytes::from("b")),
        ]));
        assert_eq!(
            collect_bytes(stream).await.unwrap_err().kind(),
            crate::ErrorKind::Unreachable
        );
    }
}
