//! Search by name under a folder (SPEC §9.4).
//!
//! Results stream. Folders already in the listing cache answer first, at
//! once and without the network; then the store is walked and its matches
//! follow as they are found. A cached match the walk does not confirm was
//! stale and is taken back at the end. Matching ignores case and accents.
//! Searching file contents, and a persistent index, are later work.

use std::collections::HashSet;

use ferry_db::LocationId;
use ferry_store::{CancelToken, Entry, RelPath};
use futures_util::StreamExt;
use tokio::sync::mpsc;

use crate::error::{OpsError, rel};
use crate::names::{NameQuery, is_temporary};
use crate::ops::Ops;
use crate::types::Item;

/// What to look for, and where.
#[derive(Clone, Debug)]
pub struct SearchRequest {
    /// The location.
    pub location: LocationId,
    /// The folder to search under. Empty for the whole location.
    pub path: String,
    /// Words that must all be in the name, or a pattern with `*` and `?`.
    pub query: String,
    /// Whether hidden files, and what is inside hidden folders, may match.
    pub include_hidden: bool,
    /// Stop after this many matches. Zero for no limit.
    pub limit: u32,
}

impl SearchRequest {
    /// A search for `query` below a folder, hidden files left out.
    #[must_use]
    pub fn new(location: LocationId, path: impl Into<String>, query: impl Into<String>) -> Self {
        Self {
            location,
            path: path.into(),
            query: query.into(),
            include_hidden: false,
            limit: 0,
        }
    }
}

/// One match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    /// The item.
    pub item: Item,
    /// It was found in the listing cache and the store has not confirmed
    /// it yet.
    pub from_cache: bool,
}

/// Some matches, as they are found.
#[derive(Clone, Debug, Default)]
pub struct SearchBatch {
    /// New matches.
    pub hits: Vec<SearchHit>,
    /// Paths reported earlier from the cache that turned out to be gone.
    /// Only in the last batch.
    pub retracted: Vec<String>,
    /// This is the last batch.
    pub done: bool,
    /// The store could not be searched, or the walk broke off. The matches
    /// from the cache stand; this says why there are no more.
    pub error: Option<OpsError>,
}

/// A search in progress ([`Ops::search`]).
#[derive(Debug)]
pub struct SearchStream {
    receiver: mpsc::Receiver<SearchBatch>,
    token: CancelToken,
}

impl SearchStream {
    /// The next matches. `None` after the batch marked `done`, or once the
    /// search is cancelled.
    pub async fn next_batch(&mut self) -> Option<SearchBatch> {
        self.receiver.recv().await
    }

    /// Stops the search. Dropping the stream does the same.
    pub fn cancel(&self) {
        self.token.cancel();
    }
}

impl Drop for SearchStream {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

const BATCH: usize = 100;

/// Whether anything on the way from `dir` down to the entry is hidden.
fn in_hidden(dir: &RelPath, entry: &Entry) -> bool {
    entry.hidden
        || entry
            .path
            .strip_prefix(dir)
            .is_some_and(|tail| tail.segments().any(|segment| segment.starts_with('.')))
}

/// Search (ARCHITECTURE §9.2: Browse, search).
impl Ops {
    /// Starts a search and returns its stream of matches. Typing another
    /// letter drops the stream and starts a new one.
    #[must_use]
    pub fn search(&self, request: SearchRequest) -> SearchStream {
        let token = CancelToken::new();
        let (sender, receiver) = mpsc::channel(8);
        let (ops, task_token) = (self.clone(), token.clone());
        tokio::spawn(async move {
            let last = ops.run_search(&request, &task_token, &sender).await;
            if !task_token.is_cancelled() {
                let _ = sender.send(last).await;
            }
        });
        SearchStream { receiver, token }
    }

    async fn run_search(
        &self,
        request: &SearchRequest,
        token: &CancelToken,
        sender: &mpsc::Sender<SearchBatch>,
    ) -> SearchBatch {
        let done = |error: Option<ferry_store::Error>| SearchBatch {
            done: true,
            error: error.map(|error| OpsError::from(error).in_location(request.location)),
            ..SearchBatch::default()
        };
        let query = NameQuery::new(&request.query);
        if query.is_empty() {
            return done(None);
        }
        let dir = match rel(&request.path) {
            Ok(dir) => dir,
            Err(error) => return done(Some(error)),
        };
        let wanted = |entry: &Entry| {
            !is_temporary(entry.name())
                && (request.include_hidden || !in_hidden(&dir, entry))
                && query.matches(entry.name())
        };
        let limit = if request.limit == 0 {
            usize::MAX
        } else {
            request.limit as usize
        };
        let mut found = 0usize;

        // First, what the cache already knows (SPEC §9.4).
        let mut unconfirmed: HashSet<RelPath> = HashSet::new();
        let mut batch = Vec::new();
        for (_, entries) in self
            .cached_below(request.location, &dir)
            .unwrap_or_default()
        {
            for entry in entries.iter().filter(|entry| wanted(entry)) {
                if found >= limit || !unconfirmed.insert(entry.path.clone()) {
                    continue;
                }
                found += 1;
                batch.push(SearchHit {
                    item: Item::from_entry(request.location, entry),
                    from_cache: true,
                });
            }
        }
        for hits in batch.chunks(BATCH) {
            let sent = sender
                .send(SearchBatch {
                    hits: hits.to_vec(),
                    ..SearchBatch::default()
                })
                .await;
            if sent.is_err() {
                return done(None);
            }
        }

        // Then the store itself.
        let walk = async {
            let store = self.store(request.location).await?;
            store.walk(&dir).await
        };
        let mut walk = match token.run(walk).await {
            Ok(walk) => token.guard_entries(walk),
            Err(error) => return done(Some(error)),
        };
        let mut batch: Vec<SearchHit> = Vec::new();
        let mut broke = None;
        loop {
            // Send what there is whenever the store makes us wait, so the
            // first matches are on screen while the walk goes on.
            let next = if batch.is_empty() {
                walk.next().await
            } else {
                match futures_util::future::poll_immediate(walk.next()).await {
                    Some(next) => next,
                    None => {
                        let hits = std::mem::take(&mut batch);
                        if sender
                            .send(SearchBatch {
                                hits,
                                ..SearchBatch::default()
                            })
                            .await
                            .is_err()
                        {
                            return done(None);
                        }
                        continue;
                    }
                }
            };
            match next {
                Some(Ok(entry)) => {
                    if !wanted(&entry) {
                        continue;
                    }
                    if unconfirmed.remove(&entry.path) {
                        // Already shown from the cache; now it is certain.
                        continue;
                    }
                    if found >= limit {
                        break;
                    }
                    found += 1;
                    batch.push(SearchHit {
                        item: Item::from_entry(request.location, &entry),
                        from_cache: false,
                    });
                    if batch.len() >= BATCH {
                        let hits = std::mem::take(&mut batch);
                        if sender
                            .send(SearchBatch {
                                hits,
                                ..SearchBatch::default()
                            })
                            .await
                            .is_err()
                        {
                            return done(None);
                        }
                    }
                }
                Some(Err(error)) => {
                    broke = Some(error);
                    break;
                }
                None => break,
            }
        }
        let complete = broke.is_none() && found < limit;
        SearchBatch {
            hits: batch,
            // Only a walk that saw everything can say a cached match is gone.
            retracted: if complete {
                unconfirmed
                    .into_iter()
                    .map(|path| path.as_str().to_owned())
                    .collect()
            } else {
                Vec::new()
            },
            done: true,
            error: broke.map(|error| OpsError::from(error).in_location(request.location)),
        }
    }
}
