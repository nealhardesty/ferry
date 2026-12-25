//! What the server tells the rest of the core about each request
//! (SPEC §12.3: every request is logged and sent to the app as an event).

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use ferry_db::{Db, NewServerLogEntry};

/// One request, reported when its response has been sent or abandoned.
///
/// **The path is never the address as it was asked for.** A loopback
/// address and a secret link both carry their token in the path
/// (SPEC §12.2), so the server reports the path with everything from the
/// token on removed, and never reports a query string.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RequestRecord {
    /// When the request arrived, in Unix milliseconds.
    pub at_ms: i64,
    /// Who asked.
    pub remote: SocketAddr,
    /// The method, as sent, cut to 16 characters.
    pub method: String,
    /// The path, with any token removed. See above.
    pub path: String,
    /// The status returned.
    pub status: u16,
    /// The bytes of body actually handed to the connection: less than the
    /// response's length when the client went away part-way.
    pub bytes: u64,
}

/// Receives a [`RequestRecord`] for every request.
///
/// Called from the server's tasks, once for each request, when the
/// response body is finished or dropped. It must return quickly and must
/// not block on the network.
pub trait RequestObserver: Send + Sync + 'static {
    /// One request was served.
    fn served(&self, record: &RequestRecord);
}

impl<F> RequestObserver for F
where
    F: Fn(&RequestRecord) + Send + Sync + 'static,
{
    fn served(&self, record: &RequestRecord) {
        self(record);
    }
}

/// Writes each request to the `server_log` table (ARCHITECTURE §8), which
/// keeps the newest 1,000.
///
/// This is for the web shares of phase 6. The loopback player does not use
/// it by default: a player makes hundreds of requests for one film and
/// would push everything else out of the log.
#[derive(Clone)]
pub struct DbRequestLog {
    db: Db,
}

impl DbRequestLog {
    /// A log that writes to `db`.
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// The same, ready to hand to a server.
    #[must_use]
    pub fn shared(db: Db) -> Arc<dyn RequestObserver> {
        Arc::new(Self::new(db))
    }
}

impl fmt::Debug for DbRequestLog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DbRequestLog")
    }
}

impl RequestObserver for DbRequestLog {
    fn served(&self, record: &RequestRecord) {
        // A full disk must not stop a file being served: the log is a
        // convenience, so a failure to write it is dropped.
        let _ = self.db.log_request(&NewServerLogEntry {
            at: record.at_ms,
            remote_addr: record.remote.ip().to_string(),
            share_id: None,
            share_name: None,
            method: record.method.clone(),
            path: record.path.clone(),
            status: record.status,
            bytes: record.bytes,
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use ferry_db::PageRequest;

    use super::*;

    #[test]
    fn a_record_lands_in_the_request_log() {
        let db = Db::open_in_memory().unwrap();
        let log = DbRequestLog::shared(db.clone());
        log.served(&RequestRecord {
            at_ms: 1_700_000_000_000,
            remote: "127.0.0.1:50000".parse().unwrap(),
            method: "GET".into(),
            path: "/_ferry/play".into(),
            status: 206,
            bytes: 1234,
        });
        let page = db.server_log(PageRequest::first(10)).unwrap();
        assert_eq!(page.items.len(), 1);
        let entry = &page.items[0].entry;
        assert_eq!(entry.remote_addr, "127.0.0.1");
        assert_eq!((entry.status, entry.bytes), (206, 1234));
        assert_eq!(entry.path, "/_ferry/play");
    }
}
