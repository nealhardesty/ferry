//! What waits to be written to one connection.
//!
//! A command runs on a thread of its own and writes like any program: when
//! the reader is slow it waits ([`Outbox::put`]). The core's threads never
//! wait for a reader: what they offer is dropped when it cannot go at once
//! ([`Outbox::offer`]), which is right for a line of progress that the next
//! one replaces.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use ferry_wire::FromDaemon;
use tokio::sync::Notify;

/// The bytes of output that may wait before a command waits too.
const FULL: usize = 1 << 20;

#[derive(Debug, Default)]
struct Waiting {
    queue: VecDeque<(FromDaemon, usize)>,
    bytes: usize,
    /// Nobody reads any more.
    closed: bool,
    /// Nobody waits for room any more.
    hurried: bool,
    /// Nothing more will come.
    finished: bool,
}

/// The queue between a command and its connection.
#[derive(Debug, Default)]
pub(crate) struct Outbox {
    waiting: Mutex<Waiting>,
    space: Condvar,
    ready: Notify,
}

impl Outbox {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues a message that takes `bytes`, waiting for room. False when
    /// nobody reads any more.
    pub(crate) fn put(&self, message: FromDaemon, bytes: usize) -> bool {
        let mut waiting = self
            .space
            .wait_while(self.lock(), |waiting| {
                !waiting.closed && !waiting.hurried && waiting.bytes >= FULL
            })
            .unwrap_or_else(PoisonError::into_inner);
        if waiting.closed {
            return false;
        }
        waiting.bytes += bytes;
        waiting.queue.push_back((message, bytes));
        drop(waiting);
        self.ready.notify_one();
        true
    }

    /// Queues a message if nothing waits before it; otherwise drops it.
    pub(crate) fn offer(&self, message: FromDaemon) {
        let mut waiting = self.lock();
        if waiting.closed || waiting.finished || !waiting.queue.is_empty() {
            return;
        }
        waiting.queue.push_back((message, 0));
        drop(waiting);
        self.ready.notify_one();
    }

    /// The command is to stop: it must not wait for a slow reader first.
    pub(crate) fn hurry(&self) {
        self.lock().hurried = true;
        self.space.notify_all();
    }

    /// Queues the last message. Never waits for room: who calls this is who
    /// makes it.
    pub(crate) fn finish(&self, last: FromDaemon) {
        let mut waiting = self.lock();
        if !waiting.closed {
            waiting.queue.push_back((last, 0));
        }
        waiting.finished = true;
        drop(waiting);
        self.ready.notify_one();
    }

    /// Nobody reads any more: what waits is dropped, and whoever waits for
    /// room goes on.
    pub(crate) fn close(&self) {
        let mut waiting = self.lock();
        waiting.closed = true;
        waiting.queue.clear();
        waiting.bytes = 0;
        drop(waiting);
        self.space.notify_all();
        self.ready.notify_one();
    }

    /// The next message to write. `None` at the end.
    pub(crate) async fn next(&self) -> Option<FromDaemon> {
        loop {
            {
                let mut waiting = self.lock();
                if let Some((message, bytes)) = waiting.queue.pop_front() {
                    waiting.bytes -= bytes;
                    drop(waiting);
                    self.space.notify_all();
                    return Some(message);
                }
                if waiting.closed || waiting.finished {
                    return None;
                }
            }
            self.ready.notified().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn a_writer_waits_for_room_and_progress_does_not() {
        let outbox = Arc::new(Outbox::default());
        assert!(outbox.put(FromDaemon::Started, FULL));
        outbox.offer(FromDaemon::Stopping);
        let writer = {
            let outbox = Arc::clone(&outbox);
            std::thread::spawn(move || outbox.put(FromDaemon::Exit { status: 3 }, 1))
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!writer.is_finished(), "there was no room");
        assert!(matches!(outbox.next().await, Some(FromDaemon::Started)));
        assert!(matches!(
            outbox.next().await,
            Some(FromDaemon::Exit { status: 3 })
        ));
        assert!(writer.join().unwrap());
        outbox.finish(FromDaemon::Started);
        assert!(matches!(outbox.next().await, Some(FromDaemon::Started)));
        assert!(outbox.next().await.is_none());
    }

    /// It is called where the queue is emptied: waiting there is for ever.
    #[test]
    fn the_last_message_never_waits_for_room() {
        let outbox = Outbox::default();
        assert!(outbox.put(FromDaemon::Started, FULL));
        outbox.finish(FromDaemon::Exit { status: 0 });
    }

    #[tokio::test]
    async fn a_writer_is_let_go_when_the_reader_leaves() {
        let outbox = Arc::new(Outbox::default());
        assert!(outbox.put(FromDaemon::Started, FULL));
        let writer = {
            let outbox = Arc::clone(&outbox);
            std::thread::spawn(move || outbox.put(FromDaemon::Started, 1))
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        outbox.close();
        assert!(!writer.join().unwrap());
        assert!(outbox.next().await.is_none());
    }
}
