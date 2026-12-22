//! A small cache of file blocks, for players that ask for many small
//! ranges (SPEC §9.5).
//!
//! A player opening a film does not read it front to back. It asks for two
//! bytes, then the index at the far end, then a few kilobytes here and
//! there, often the same ones twice, and only then settles into reading
//! forwards. Against a store where every request costs a round trip of
//! tens or hundreds of milliseconds, that opening is what makes playback
//! feel slow to start and slow to seek.
//!
//! So the server reads a store in whole *blocks* and keeps the most
//! recently used ones in memory. A small request is answered by fetching
//! the block around it, and its neighbours are then free. Two requests
//! that want the same block at the same moment share one fetch
//! ([`BlockCache::begin`]): a player's second request usually arrives
//! while the first is still on its way to the store.
//!
//! The cache holds file content, which may come from inside a vault. It is
//! memory only, never a file, and a file's blocks are dropped the moment
//! its registration is revoked or expires ([`BlockCache::retire`]).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use bytes::Bytes;
use ferry_store::Result;
use tokio::sync::watch;

/// Which file a block belongs to: one number for each registration and
/// each version of its file. Never reused.
pub(crate) type FileKey = u64;

/// Numbers describing the cache, for the status call and for tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Blocks held now.
    pub blocks: usize,
    /// Bytes held now.
    pub bytes: usize,
    /// Lookups answered from memory.
    pub hits: u64,
    /// Lookups that had to go to the store.
    pub misses: u64,
    /// Blocks dropped to make room.
    pub evictions: u64,
}

/// What a fetch in progress will come to: nothing yet, then the block or
/// the store's error.
pub(crate) type Arrival = watch::Receiver<Option<Result<Bytes>>>;

/// The other end of an [`Arrival`], held by whoever is fetching.
pub(crate) type Delivery = watch::Sender<Option<Result<Bytes>>>;

/// Where a block stands when a request wants it.
pub(crate) enum Begin {
    /// It is in memory.
    Hit(Bytes),
    /// Someone is fetching it. Wait for what they get.
    Join(Arrival),
    /// Nobody has it: the caller fetches it, reports through the
    /// [`Delivery`] with [`BlockCache::finish`], and may wait on the
    /// [`Arrival`] like anyone else.
    Lead(Delivery, Arrival),
}

#[derive(Default)]
struct Inner {
    blocks: HashMap<(FileKey, u64), (Bytes, u64)>,
    fetching: HashMap<(FileKey, u64), Arrival>,
    live: HashSet<FileKey>,
    bytes: usize,
    clock: u64,
    hits: u64,
    misses: u64,
    evictions: u64,
}

/// The cache. One for a server, shared by every file it serves.
pub(crate) struct BlockCache {
    block_size: u64,
    capacity: usize,
    inner: Mutex<Inner>,
}

impl BlockCache {
    /// A cache of blocks of `block_size` bytes holding at most `capacity`
    /// bytes. With a capacity smaller than one block it holds nothing.
    pub(crate) fn new(block_size: usize, capacity: usize) -> Self {
        Self {
            block_size: block_size.max(1) as u64,
            capacity,
            inner: Mutex::new(Inner::default()),
        }
    }

    /// The size of a block. Every block of a file is this long except the
    /// last.
    pub(crate) fn block_size(&self) -> u64 {
        self.block_size
    }

    /// Whether anything can be kept at all.
    pub(crate) fn enabled(&self) -> bool {
        self.capacity as u64 >= self.block_size
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets blocks of `file` be kept from now on.
    pub(crate) fn admit(&self, file: FileKey) {
        self.lock().live.insert(file);
    }

    /// Drops every block of `file` and refuses any that arrive later.
    pub(crate) fn retire(&self, file: FileKey) {
        let mut inner = self.lock();
        inner.live.remove(&file);
        let mut freed = 0;
        inner.blocks.retain(|(owner, _), (block, _)| {
            if *owner == file {
                freed += block.len();
                false
            } else {
                true
            }
        });
        inner.bytes -= freed;
    }

    /// One block of a file, if it is held.
    pub(crate) fn get(&self, file: FileKey, index: u64) -> Option<Bytes> {
        if !self.enabled() {
            return None;
        }
        let mut inner = self.lock();
        inner.clock += 1;
        let now = inner.clock;
        match inner.blocks.get_mut(&(file, index)) {
            Some((block, used)) => {
                *used = now;
                let block = block.clone();
                inner.hits += 1;
                Some(block)
            }
            None => {
                inner.misses += 1;
                None
            }
        }
    }

    /// Looks for a block, and if it is neither held nor being fetched,
    /// makes the caller the one who fetches it.
    pub(crate) fn begin(&self, file: FileKey, index: u64) -> Begin {
        let mut inner = self.lock();
        inner.clock += 1;
        let now = inner.clock;
        if let Some((block, used)) = inner.blocks.get_mut(&(file, index)) {
            *used = now;
            let block = block.clone();
            inner.hits += 1;
            return Begin::Hit(block);
        }
        if let Some(arrival) = inner.fetching.get(&(file, index)) {
            // Counted as a hit: this request costs the store nothing.
            let arrival = arrival.clone();
            inner.hits += 1;
            return Begin::Join(arrival);
        }
        inner.misses += 1;
        let (delivery, arrival) = watch::channel(None);
        inner.fetching.insert((file, index), arrival.clone());
        Begin::Lead(delivery, arrival)
    }

    /// Ends a fetch begun as [`Begin::Lead`]: keeps the block if there is
    /// one, and tells everyone who was waiting.
    pub(crate) fn finish(
        &self,
        file: FileKey,
        index: u64,
        delivery: &Delivery,
        result: Result<Bytes>,
    ) {
        self.lock().fetching.remove(&(file, index));
        if let Ok(block) = &result {
            self.insert(file, index, block.clone());
        }
        // Nobody waiting is not a failure.
        let _ = delivery.send(Some(result));
    }

    /// Keeps one block, dropping the least recently used to make room.
    pub(crate) fn insert(&self, file: FileKey, index: u64, block: Bytes) {
        if !self.enabled() || block.is_empty() || block.len() as u64 > self.block_size {
            return;
        }
        let mut inner = self.lock();
        if !inner.live.contains(&file) {
            return;
        }
        inner.clock += 1;
        let now = inner.clock;
        let added = block.len();
        if let Some((old, _)) = inner.blocks.insert((file, index), (block, now)) {
            inner.bytes -= old.len();
        }
        inner.bytes += added;
        while inner.bytes > self.capacity {
            // A few dozen blocks at most: a scan is cheaper than a list.
            let Some(oldest) = inner
                .blocks
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            if let Some((block, _)) = inner.blocks.remove(&oldest) {
                inner.bytes -= block.len();
                inner.evictions += 1;
            }
        }
    }

    /// The numbers.
    pub(crate) fn stats(&self) -> CacheStats {
        let inner = self.lock();
        CacheStats {
            blocks: inner.blocks.len(),
            bytes: inner.bytes,
            hits: inner.hits,
            misses: inner.misses,
            evictions: inner.evictions,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(byte: u8, len: usize) -> Bytes {
        Bytes::from(vec![byte; len])
    }

    #[test]
    fn it_keeps_what_fits_and_drops_the_least_recently_used() {
        let cache = BlockCache::new(10, 30);
        cache.admit(1);
        cache.insert(1, 0, block(0, 10));
        cache.insert(1, 1, block(1, 10));
        cache.insert(1, 2, block(2, 10));
        assert!(cache.get(1, 0).is_some());
        cache.insert(1, 3, block(3, 10));
        assert!(
            cache.get(1, 1).is_none(),
            "block 1 was the least recently used"
        );
        assert_eq!(cache.get(1, 0), Some(block(0, 10)));
        assert_eq!(cache.get(1, 3), Some(block(3, 10)));
        let stats = cache.stats();
        assert_eq!((stats.blocks, stats.bytes, stats.evictions), (3, 30, 1));
        assert_eq!((stats.hits, stats.misses), (3, 1));
    }

    #[test]
    fn a_retired_file_leaves_nothing_and_takes_nothing() {
        let cache = BlockCache::new(10, 100);
        cache.admit(1);
        cache.admit(2);
        cache.insert(1, 0, block(1, 10));
        cache.insert(2, 0, block(2, 4));
        cache.retire(1);
        assert!(cache.get(1, 0).is_none());
        cache.insert(1, 1, block(1, 10));
        assert!(cache.get(1, 1).is_none());
        assert_eq!(cache.get(2, 0), Some(block(2, 4)));
        assert_eq!(cache.stats().bytes, 4);
    }

    #[test]
    fn a_file_never_admitted_is_not_kept() {
        let cache = BlockCache::new(10, 100);
        cache.insert(7, 0, block(1, 10));
        assert_eq!(cache.stats().blocks, 0);
    }

    #[test]
    fn replacing_a_block_does_not_count_it_twice() {
        let cache = BlockCache::new(10, 100);
        cache.admit(1);
        cache.insert(1, 0, block(1, 10));
        cache.insert(1, 0, block(2, 6));
        assert_eq!(cache.stats().bytes, 6);
        assert_eq!(cache.get(1, 0), Some(block(2, 6)));
    }

    #[test]
    fn a_block_being_fetched_is_fetched_once() {
        let cache = BlockCache::new(10, 100);
        cache.admit(1);
        let Begin::Lead(delivery, mut mine) = cache.begin(1, 0) else {
            panic!("the first to ask fetches");
        };
        let Begin::Join(mut theirs) = cache.begin(1, 0) else {
            panic!("the second waits");
        };
        assert!(
            matches!(cache.begin(1, 1), Begin::Lead(..)),
            "another block is another fetch"
        );
        assert!(theirs.borrow().is_none());
        cache.finish(1, 0, &delivery, Ok(block(5, 10)));
        for arrival in [&mut mine, &mut theirs] {
            let got = arrival.borrow_and_update().clone();
            assert_eq!(got.and_then(std::result::Result::ok), Some(block(5, 10)));
        }
        assert!(matches!(cache.begin(1, 0), Begin::Hit(_)));
    }

    #[test]
    fn a_failed_fetch_is_told_to_everyone_and_tried_again_next_time() {
        let cache = BlockCache::new(10, 100);
        cache.admit(1);
        let Begin::Lead(delivery, _mine) = cache.begin(1, 0) else {
            panic!("the first to ask fetches");
        };
        let Begin::Join(theirs) = cache.begin(1, 0) else {
            panic!("the second waits");
        };
        cache.finish(
            1,
            0,
            &delivery,
            Err(ferry_store::Error::unreachable("gone")),
        );
        assert!(matches!(&*theirs.borrow(), Some(Err(_))));
        assert!(
            matches!(cache.begin(1, 0), Begin::Lead(..)),
            "a failure is not remembered"
        );
    }

    #[test]
    fn no_capacity_means_no_cache() {
        let cache = BlockCache::new(10, 9);
        cache.admit(1);
        cache.insert(1, 0, block(1, 10));
        assert!(!cache.enabled());
        assert!(cache.get(1, 0).is_none());
        assert_eq!(cache.stats(), CacheStats::default());
    }

    #[test]
    fn an_oversized_block_is_refused() {
        let cache = BlockCache::new(10, 100);
        cache.admit(1);
        cache.insert(1, 0, block(1, 11));
        assert_eq!(cache.stats().blocks, 0);
    }
}
