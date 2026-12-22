//! The Google Drive backend, tested without Google (ARCHITECTURE §13).
//!
//! * `drive/fake.rs`: an in-memory Drive speaking the v3 API over HTTP.
//! * `drive/conformance.rs`: the store conformance suite against it.
//! * `drive/behaviour.rs`: what is particular to Drive: duplicates, Google
//!   documents, trash, resumable uploads and their interruptions, token
//!   refresh, rate limits, the change feed.
//! * `drive/wire.rs`: recorded shapes of Google's answers, replayed.
//! * `drive/live.rs`: the same suite against Google itself. Ignored unless
//!   asked for: `make test-drive`.
//!
//! Everything but `live` proves the client against this project's reading
//! of Google's documentation, not against Google.

#![cfg(feature = "drive")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    missing_docs,
    unreachable_pub,
    dead_code
)]

use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::drive::oauth::{Endpoints, MemoryTokenStore, OAuthConfig};
use ferry_store::backend::drive::{DriveConfig, DriveConnection, DriveStore, UploadSettings};
use ferry_store::{RelPath, Store, layer};
use wiremock::MockServer;

#[path = "drive/fake.rs"]
mod fake;

#[path = "drive/behaviour.rs"]
mod behaviour;
#[path = "drive/conformance.rs"]
mod conformance;
#[path = "drive/live.rs"]
mod live;
#[path = "drive/wire.rs"]
mod wire;

use fake::FakeDrive;

/// A client ID that belongs to nobody. Not of the exact shape Google issues,
/// so `make secrets-check` can tell it from a real one (SPEC §25).
pub const CLIENT_ID: &str = "000000000000-not-a-real-client.apps.googleusercontent.com";

pub fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// A server of this test's own.
///
/// `MockServer::start()` hands out servers from a pool and takes them back
/// when a test ends. A request still in flight from the test before (an
/// abandoned upload session being cancelled in the background) then
/// arrives at the next test's server. Seen as one failure in thirty runs
/// of the suite on a busy machine.
pub async fn own_server() -> MockServer {
    MockServer::builder().start().await
}

/// Small pieces and a low single-request limit, so that a test file of a
/// megabyte exercises the resumable path, and no waiting between resumes.
pub fn test_uploads() -> UploadSettings {
    UploadSettings {
        single_request_limit: 100_000,
        piece_size: 256 * 1024,
        resume_attempts: 3,
        resume_delay: Duration::from_millis(1),
    }
}

pub fn test_config() -> DriveConfig {
    DriveConfig::default().with_upload(test_uploads())
}

/// A connection to the fake, signed in with the fake's refresh token.
pub fn connect(server: &MockServer) -> (DriveConnection, Arc<MemoryTokenStore>) {
    let tokens = Arc::new(MemoryTokenStore::with_token("1//fake-refresh-token"));
    let oauth = OAuthConfig::new(CLIENT_ID).with_endpoints(Endpoints::under(&server.uri()));
    let connection = DriveConnection::builder(oauth, tokens.clone())
        .base_urls(
            format!("{}/drive/v3", server.uri()),
            format!("{}/upload/drive/v3", server.uri()),
        )
        .build()
        .unwrap();
    (connection, tokens)
}

pub struct Rig {
    pub fake: FakeDrive,
    pub server: MockServer,
    pub drive: DriveStore,
    pub tokens: Arc<MemoryTokenStore>,
}

impl Rig {
    pub async fn new() -> Self {
        Self::with(test_config()).await
    }

    pub async fn with(config: DriveConfig) -> Self {
        let (fake, server) = FakeDrive::start().await;
        let (connection, tokens) = connect(&server);
        let drive = DriveStore::new(connection, config);
        Self {
            fake,
            server,
            drive,
            tokens,
        }
    }

    /// The store as the engine gets it: inside the four layers, with
    /// Drive's two requests at a time and quick retries.
    pub fn stacked(&self) -> Arc<dyn Store> {
        let config = layer::LayerConfig::drive().with_retry(layer::RetryPolicy {
            max_attempts: 4,
            base_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(50),
            factor: 2.0,
            jitter: 0.0,
        });
        layer::stack(Arc::new(self.drive.clone()), &config)
    }

    /// Nothing was ever deleted for good (SPEC §8.5).
    pub fn assert_nothing_destroyed(&self) {
        assert_eq!(
            self.fake.lock().permanent_deletes,
            0,
            "files.delete was called: Ferry must only ever trash"
        );
    }
}

/// Bytes that are easy to check and never repeat within a megabyte.
pub fn pattern(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| ((i * 31 + i / 251 + i / 65_521) % 251) as u8)
        .collect()
}
