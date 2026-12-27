//! Layer 3: retry with backoff (ARCHITECTURE §6.4).

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{StreamExt, stream};

use crate::ability::{Abilities, Ability};
use crate::body::{Body, ByteRange, ByteStream, EntryStream, not_restartable};
use crate::entry::{Entry, Timestamp};
use crate::error::{Error, ErrorKind, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, Thumbnail, Usage,
    WriteOptions,
};

/// When to try again, and how long to wait first.
///
/// The wait before attempt *n* + 1 is `base_delay × factor^(n-1)`, capped at
/// `max_delay`, shortened by a random share of up to `jitter` so that
/// clients that failed together do not return together, and never shorter
/// than what the store asked for ([`Error::retry_after`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RetryPolicy {
    /// How many times a request is made in all, the first included. `1`
    /// turns retrying off.
    pub max_attempts: u32,
    /// The wait after the first failure.
    pub base_delay: Duration,
    /// The longest wait between two attempts.
    pub max_delay: Duration,
    /// What each wait is multiplied by after another failure.
    pub factor: f64,
    /// The share of each wait that is random: `0.0` for none, `1.0` for a
    /// wait anywhere between nothing and the full backoff.
    pub jitter: f64,
}

impl RetryPolicy {
    /// No retries: every failure is passed straight on.
    #[must_use]
    pub fn none() -> Self {
        Self {
            max_attempts: 1,
            ..Self::default()
        }
    }

    /// The same schedule without randomness, for tests that count time.
    #[must_use]
    pub fn without_jitter(mut self) -> Self {
        self.jitter = 0.0;
        self
    }

    /// The same schedule with a different number of attempts.
    #[must_use]
    pub fn with_max_attempts(mut self, attempts: u32) -> Self {
        self.max_attempts = attempts.max(1);
        self
    }

    /// The wait after `failures` failed attempts, before jitter.
    #[must_use]
    pub fn backoff(&self, failures: u32) -> Duration {
        let exponent = failures.saturating_sub(1).min(60);
        let scaled = self.base_delay.as_secs_f64() * self.factor.max(1.0).powi(exponent as i32);
        if scaled.is_finite() && scaled < self.max_delay.as_secs_f64() {
            Duration::from_secs_f64(scaled.max(0.0))
        } else {
            self.max_delay
        }
    }
}

impl Default for RetryPolicy {
    /// Four attempts, waiting about half a second, one second and two
    /// seconds between them.
    fn default() -> Self {
        Self {
            max_attempts: 4,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(30),
            factor: 2.0,
            jitter: 0.2,
        }
    }
}

/// Repeats safe operations on transient errors.
///
/// What is transient is the error's own say ([`Error::is_retryable`]):
/// `Unreachable` and `Quota` by default. `Auth`, `NotFound`, `Conflict`,
/// `Corrupt` and the rest are passed on at once.
///
/// What is safe to repeat:
///
/// * **Looking** (`stat`, `list`, `walk`, `changes`, `usage`, opening a
///   `read`): always.
/// * **A read that breaks part-way** is resumed from the byte it reached,
///   on stores with [`Ability::RangeReads`]. The caller sees one unbroken
///   stream. (If the file changed between the two halves the bytes are
///   mixed; the engine re-reads the source's details after every transfer
///   and discards the result when they moved, SPEC §6.6 step 4.)
/// * **A write**, only when its [`Body`] is restartable, and then from the
///   beginning. A one-shot body is sent once and its failure passed on.
/// * **`create_dir` and `set_modified`**: repeating them changes nothing.
/// * **`delete`**: when a repeat finds the path gone, that is success.
///   Either an earlier attempt did the work and its answer was lost, or
///   the path was never there; the layer cannot tell, and both leave what
///   the caller asked for. (A first attempt that finds nothing is still
///   `NotFound`.)
/// * **`rename`**: likewise, when a repeat finds the source gone and the
///   destination there.
/// * **`copy`**: repeated; a repeat that finds the destination taken is
///   reported as the `Conflict` it is, because nothing here can tell a
///   lost answer from someone else's file. The engine re-plans the item.
///
/// A precondition on a write is repeated with the write. After a lost
/// answer the repeat fails the precondition (the file the first attempt
/// wrote is in the way) and the caller gets `Conflict`: the safe reading,
/// since the engine then looks again before doing anything.
///
/// A listing or walk that breaks part-way is not resumed: its error is
/// passed on and the caller starts over.
#[derive(Debug)]
pub struct Retry {
    inner: Arc<dyn Store>,
    policy: RetryPolicy,
    /// State of the jitter generator. Not a secret and not for one: an
    /// xorshift is plenty to spread retries.
    noise: Arc<AtomicU64>,
}

impl Retry {
    /// Wraps `inner`, repeating by `policy`.
    #[must_use]
    pub fn new(inner: Arc<dyn Store>, policy: RetryPolicy) -> Self {
        Self {
            inner,
            policy,
            noise: Arc::new(AtomicU64::new(0x2545_f491_4f6c_dd1d)),
        }
    }

    /// Runs `attempt` until it succeeds, fails for good, or the attempts
    /// run out. `attempt` is told which attempt this is, from 1.
    async fn run<T, F, Fut>(&self, mut attempt: F) -> Result<T>
    where
        F: FnMut(u32) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        let mut failures = 0;
        loop {
            match attempt(failures + 1).await {
                Ok(value) => return Ok(value),
                Err(error) => {
                    failures += 1;
                    if !error.is_retryable() || failures >= self.policy.max_attempts {
                        return Err(error);
                    }
                    tokio::time::sleep(wait(&self.policy, &self.noise, failures, &error)).await;
                }
            }
        }
    }
}

/// How long to wait after `failures` failures, the last being `error`.
fn wait(policy: &RetryPolicy, noise: &AtomicU64, failures: u32, error: &Error) -> Duration {
    let backoff = policy.backoff(failures);
    let jitter = policy.jitter.clamp(0.0, 1.0);
    let spread = if jitter > 0.0 {
        // xorshift64: a new number per call, shared by every call on this
        // layer.
        let mut x = noise.load(Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        noise.store(x, Ordering::Relaxed);
        let unit = (x >> 11) as f64 / (1_u64 << 53) as f64;
        backoff.mul_f64(1.0 - jitter * unit)
    } else {
        backoff
    };
    spread.max(error.retry_after().unwrap_or_default())
}

/// Whether a repeated attempt's `NotFound` means an earlier attempt did the
/// work.
fn done_earlier(attempt: u32, error: &Error) -> bool {
    attempt > 1 && error.kind() == ErrorKind::NotFound
}

/// The state of a read that resumes where it broke.
struct Resuming {
    inner: Arc<dyn Store>,
    policy: RetryPolicy,
    noise: Arc<AtomicU64>,
    path: RelPath,
    /// Where the caller's range starts in the file.
    start: u64,
    /// How many bytes the caller asked for, if it said.
    length: Option<u64>,
    /// Bytes handed to the caller so far.
    delivered: u64,
    /// Failures since the last byte arrived.
    failures: u32,
    current: Option<ByteStream>,
    /// Whether the store can start a read in the middle.
    ranged: bool,
}

impl Resuming {
    fn range(&self, whole_file: bool) -> Option<ByteRange> {
        if whole_file && self.delivered == 0 {
            return None;
        }
        Some(ByteRange {
            offset: self.start + self.delivered,
            length: self
                .length
                .map(|length| length.saturating_sub(self.delivered)),
        })
    }
}

#[async_trait]
impl Store for Retry {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.run(|_| self.inner.list(dir)).await
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.run(|_| self.inner.walk(dir)).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.run(|_| self.inner.stat(path)).await
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let first = self.run(|_| self.inner.read(path, range)).await?;
        let whole_file = range.is_none();
        let state = Resuming {
            inner: Arc::clone(&self.inner),
            policy: self.policy.clone(),
            noise: Arc::clone(&self.noise),
            path: path.clone(),
            start: range.map_or(0, |range| range.offset),
            length: range.and_then(|range| range.length),
            delivered: 0,
            failures: 0,
            current: Some(first),
            ranged: self.inner.abilities().has(Ability::RangeReads),
        };
        Ok(Box::pin(stream::unfold(
            Some(state),
            move |state| async move {
                let mut state = state?;
                loop {
                    let failure = match state.current.as_mut() {
                        Some(current) => match current.next().await {
                            Some(Ok(chunk)) => {
                                state.delivered += chunk.len() as u64;
                                state.failures = 0;
                                return Some((Ok(chunk), Some(state)));
                            }
                            None => return None,
                            Some(Err(error)) => error,
                        },
                        None => {
                            match state.inner.read(&state.path, state.range(whole_file)).await {
                                Ok(reopened) => {
                                    state.current = Some(reopened);
                                    continue;
                                }
                                Err(error) => error,
                            }
                        }
                    };
                    state.current = None;
                    state.failures += 1;
                    // Resuming needs a ranged read, unless nothing has been
                    // delivered yet and the whole file can simply be read
                    // again.
                    let resumable = state.ranged || (whole_file && state.delivered == 0);
                    if !failure.is_retryable()
                        || !resumable
                        || state.failures >= state.policy.max_attempts
                    {
                        return Some((Err(failure), None));
                    }
                    tokio::time::sleep(wait(&state.policy, &state.noise, state.failures, &failure))
                        .await;
                }
            },
        )))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        if !body.is_restartable() {
            // Sent once. Whatever happens is the answer.
            return self.inner.write(path, body, options).await;
        }
        self.run(|_| {
            let again = body.try_clone();
            let options = options.clone();
            async move {
                match again {
                    Some(body) => self.inner.write(path, body, options).await,
                    None => Err(not_restartable().with_path(path)),
                }
            }
        })
        .await
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.run(|_| self.inner.create_dir(path)).await
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.run(|attempt| async move {
            match self.inner.delete(path).await {
                Err(error) if done_earlier(attempt, &error) => Ok(()),
                other => other,
            }
        })
        .await
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.run(|attempt| async move {
            match self.inner.rename(from, to).await {
                Err(error) if done_earlier(attempt, &error) => {
                    // The source is gone. If the destination is there, an
                    // earlier attempt moved it; if not, the source really
                    // was missing.
                    match self.inner.stat(to).await {
                        Ok(entry) => Ok(entry),
                        Err(looking) if looking.is_not_found() => Err(error),
                        Err(looking) => Err(looking),
                    }
                }
                other => other,
            }
        })
        .await
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.run(|_| self.inner.copy(from, to)).await
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.run(|_| self.inner.set_modified(path, time)).await
    }

    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.run(|_| self.inner.changes(cursor)).await
    }

    async fn usage(&self) -> Result<Usage> {
        self.run(|_| self.inner.usage()).await
    }

    async fn probe(&self) -> Result<ProbeReport> {
        // A probe is not one request and is not repeated as one. The
        // caller decides whether to probe again.
        self.inner.probe().await
    }

    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        self.run(|_| self.inner.thumbnail(path, pixels)).await
    }

    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        self.run(|_| self.inner.direct_request(path, what)).await
    }
}
