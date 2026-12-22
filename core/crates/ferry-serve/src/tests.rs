//! Requests made to the server in-process, without a socket: ranges, the
//! cache, slow and failing stores, expiry and revocation. The tests in
//! `tests/` make the same kinds of request over real connections.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../tests/support/store.rs"]
mod store_support;

use std::future::poll_fn;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::sim::{Fault, Op, When};
use ferry_store::{Error, ErrorKind, RelPath, Timestamp};
use http::{HeaderMap, Method, Request, StatusCode};
use http_body::Body as _;
use proptest::prelude::*;

use self::store_support::{Watched, pattern};
use crate::site::Site;
use crate::{Body, LoopbackPlayer, PlayerConfig, RegisterOptions, Registration};

const PEER: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 50_000);

/// A configuration with small blocks, so a few kilobytes exercise what a
/// film exercises with the real one.
fn small() -> PlayerConfig {
    PlayerConfig {
        block_size: 1_000,
        cache_bytes: 16_000,
        resume_backoff: Duration::from_millis(1),
        ..PlayerConfig::default()
    }
}

struct Rig {
    store: Watched,
    player: LoopbackPlayer,
    site: Site,
    port: u16,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
    /// The error the body ended in, if it did.
    error: Option<Error>,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

fn path(text: &str) -> RelPath {
    RelPath::new(text).unwrap()
}

/// The port and path of a registration's address.
fn split(registration: &Registration) -> (u16, String) {
    let rest = registration.url.strip_prefix("http://127.0.0.1:").unwrap();
    let (port, path) = rest.split_once('/').unwrap();
    (port.parse().unwrap(), format!("/{path}"))
}

async fn collect(mut body: Body) -> (Vec<u8>, Option<Error>) {
    let mut bytes = Vec::new();
    loop {
        match poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
            Some(Ok(frame)) => bytes.extend_from_slice(&frame.into_data().unwrap()),
            Some(Err(error)) => return (bytes, Some(error)),
            None => return (bytes, None),
        }
    }
}

impl Rig {
    /// A player over a watched store holding `content` at `films/a.mp4`,
    /// registered. Returns the rig and the address's path.
    async fn with(config: PlayerConfig, content: Vec<u8>) -> (Self, String) {
        let store = Watched::new();
        store.sim.put(&path("films/a.mp4"), content).unwrap();
        let player = LoopbackPlayer::new(config);
        let registration = player
            .register(store.shared(), &path("films/a.mp4"))
            .await
            .unwrap();
        let (port, address) = split(&registration);
        let site = player.site_for_test(port);
        (
            Self {
                store,
                player,
                site,
                port,
            },
            address,
        )
    }

    async fn send(&self, method: Method, path: &str, headers: &[(&str, &str)]) -> Reply {
        let response = self.open(method, path, headers).await;
        let (parts, body) = response.into_parts();
        let (body, error) = collect(body).await;
        Reply {
            status: parts.status,
            headers: parts.headers,
            body,
            error,
        }
    }

    async fn open(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
    ) -> http::Response<Body> {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("host", format!("127.0.0.1:{}", self.port));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.site.handle(request.body(()).unwrap(), PEER).await
    }

    async fn get(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        self.send(Method::GET, path, headers).await
    }

    async fn range(&self, path: &str, range: &str) -> Reply {
        self.get(path, &[("range", range)]).await
    }
}

// ---- ranges ----------------------------------------------------------------

#[tokio::test]
async fn the_whole_file_with_its_headers() {
    let content = pattern(4_321);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    let reply = rig.get(&address, &[]).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, content);
    assert_eq!(reply.header("content-length"), Some("4321"));
    assert_eq!(reply.header("content-type"), Some("video/mp4"));
    assert_eq!(reply.header("accept-ranges"), Some("bytes"));
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    assert_eq!(reply.header("x-content-type-options"), Some("nosniff"));
    assert!(reply.header("etag").unwrap().starts_with('"'));
    assert!(reply.header("last-modified").unwrap().ends_with(" GMT"));
    assert!(reply.header("content-range").is_none());
    assert!(reply.header("access-control-allow-origin").is_none());
}

#[tokio::test]
async fn every_form_of_range() {
    let content = pattern(10_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    // (header, the span expected) for a file of 10,000 bytes.
    let cases: &[(&str, std::ops::Range<usize>)] = &[
        ("bytes=0-0", 0..1),
        ("bytes=0-1", 0..2),
        ("bytes=0-999", 0..1_000),
        ("bytes=1-1000", 1..1_001),
        ("bytes=999-1000", 999..1_001),
        ("bytes=1000-1999", 1_000..2_000),
        ("bytes=2500-7499", 2_500..7_500),
        ("bytes=9999-9999", 9_999..10_000),
        ("bytes=9000-", 9_000..10_000),
        ("bytes=0-", 0..10_000),
        ("bytes=9999-", 9_999..10_000),
        ("bytes=-1", 9_999..10_000),
        ("bytes=-500", 9_500..10_000),
        ("bytes=-10000", 0..10_000),
        ("bytes=-99999", 0..10_000),
        ("bytes=5000-99999", 5_000..10_000),
        ("bytes=0-18446744073709551615", 0..10_000),
    ];
    // Twice: the second pass is answered partly from the cache.
    for pass in 0..2 {
        for (header, span) in cases {
            let reply = rig.range(&address, header).await;
            assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT, "{header}");
            assert_eq!(reply.body, &content[span.clone()], "{header} (pass {pass})");
            assert_eq!(
                reply.header("content-range").unwrap(),
                format!("bytes {}-{}/10000", span.start, span.end - 1),
                "{header}"
            );
            assert_eq!(
                reply.header("content-length").unwrap(),
                span.len().to_string(),
                "{header}"
            );
            assert!(reply.error.is_none());
        }
    }
}

#[tokio::test]
async fn a_range_outside_the_file_is_416() {
    let (rig, address) = Rig::with(small(), pattern(100)).await;
    for header in ["bytes=100-", "bytes=100-200", "bytes=5000-", "bytes=-0"] {
        let reply = rig.range(&address, header).await;
        assert_eq!(reply.status, StatusCode::RANGE_NOT_SATISFIABLE, "{header}");
        assert_eq!(
            reply.header("content-range"),
            Some("bytes */100"),
            "{header}"
        );
        assert_eq!(reply.header("content-length"), Some("0"));
        assert!(reply.body.is_empty());
    }
    assert_eq!(rig.store.opened(), 0, "a refusal never touches the file");
}

#[tokio::test]
async fn what_is_not_one_range_gets_the_whole_file() {
    let content = pattern(100);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    for header in [
        "bytes=0-1,5-6",
        "bytes=9-2",
        "lines=0-1",
        "bytes=abc",
        "bytes=0-1, 2-3, 4-5",
    ] {
        let reply = rig.range(&address, header).await;
        assert_eq!(reply.status, StatusCode::OK, "{header}");
        assert_eq!(reply.body, content, "{header}");
        assert!(reply.header("content-range").is_none());
    }
}

#[tokio::test]
async fn an_empty_file() {
    let (rig, address) = Rig::with(small(), Vec::new()).await;
    let reply = rig.get(&address, &[]).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-length"), Some("0"));
    assert!(reply.body.is_empty());
    let reply = rig.range(&address, "bytes=0-").await;
    assert_eq!(reply.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(reply.header("content-range"), Some("bytes */0"));
}

#[tokio::test]
async fn head_is_get_without_the_body_or_the_read() {
    let (rig, address) = Rig::with(small(), pattern(5_000)).await;
    let get = rig.get(&address, &[]).await;
    let opened = rig.store.opened();
    let head = rig.send(Method::HEAD, &address, &[]).await;
    assert_eq!(head.status, StatusCode::OK);
    assert!(head.body.is_empty());
    for name in [
        "content-length",
        "content-type",
        "etag",
        "last-modified",
        "accept-ranges",
    ] {
        assert_eq!(head.header(name), get.header(name), "{name}");
    }
    let ranged = rig
        .send(Method::HEAD, &address, &[("range", "bytes=10-19")])
        .await;
    assert_eq!(ranged.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(ranged.header("content-range"), Some("bytes 10-19/5000"));
    assert_eq!(ranged.header("content-length"), Some("10"));
    assert!(ranged.body.is_empty());
    assert_eq!(rig.store.opened(), opened, "HEAD does not read the file");
}

#[tokio::test]
async fn conditional_requests() {
    let content = pattern(3_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    let first = rig.get(&address, &[]).await;
    let etag = first.header("etag").unwrap().to_owned();
    let date = first.header("last-modified").unwrap().to_owned();

    let reply = rig.get(&address, &[("if-none-match", &etag)]).await;
    assert_eq!(reply.status, StatusCode::NOT_MODIFIED);
    assert!(reply.body.is_empty());
    assert_eq!(reply.header("etag"), Some(etag.as_str()));
    assert_eq!(reply.header("cache-control"), Some("no-store"));

    let reply = rig.get(&address, &[("if-modified-since", &date)]).await;
    assert_eq!(reply.status, StatusCode::NOT_MODIFIED);

    let reply = rig
        .get(&address, &[("if-none-match", "\"something-else\"")])
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, content);

    let reply = rig
        .get(&address, &[("if-match", "\"something-else\"")])
        .await;
    assert_eq!(reply.status, StatusCode::PRECONDITION_FAILED);
    assert!(reply.body.is_empty());

    let reply = rig
        .get(&address, &[("range", "bytes=10-19"), ("if-range", &etag)])
        .await;
    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.body, &content[10..20]);

    let reply = rig
        .get(
            &address,
            &[("range", "bytes=10-19"), ("if-range", "\"old\"")],
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, content);
}

#[tokio::test]
async fn the_type_comes_from_the_name_or_the_caller() {
    let store = Watched::new();
    for name in ["a.flac", "b.MKV", "c.bin", "d"] {
        store.sim.put(&path(name), pattern(10)).unwrap();
    }
    let player = LoopbackPlayer::new(small());
    let mut seen = Vec::new();
    for name in ["a.flac", "b.MKV", "c.bin", "d"] {
        let registration = player.register(store.shared(), &path(name)).await.unwrap();
        seen.push(registration.content_type);
    }
    assert_eq!(
        seen,
        [
            "audio/flac",
            "video/x-matroska",
            "application/octet-stream",
            "application/octet-stream"
        ]
    );
    let options = RegisterOptions::new()
        .name("film.mp4")
        .content_type("video/x-custom");
    let registration = player
        .register_with(store.shared(), &path("c.bin"), options)
        .await
        .unwrap();
    assert!(registration.url.ends_with("/film.mp4"));
    let (port, address) = split(&registration);
    let site = player.site_for_test(port);
    let request = Request::get(&address)
        .header("host", format!("127.0.0.1:{port}"))
        .body(())
        .unwrap();
    let response = site.handle(request, PEER).await;
    assert_eq!(response.headers()["content-type"], "video/x-custom");
}

#[tokio::test]
async fn a_file_whose_size_the_store_does_not_know_plays_without_ranges() {
    let content = pattern(2_500);
    let store = Watched::new();
    store.sim.put(&path("live.mp3"), content.clone()).unwrap();
    store
        .seen
        .hide_size
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let player = LoopbackPlayer::new(small());
    let registration = player
        .register(store.shared(), &path("live.mp3"))
        .await
        .unwrap();
    assert_eq!(registration.size, None);
    let (port, address) = split(&registration);
    let rig = Rig {
        site: player.site_for_test(port),
        store,
        player,
        port,
    };
    let reply = rig.range(&address, "bytes=0-9").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, content);
    assert_eq!(reply.header("accept-ranges"), Some("none"));
    assert!(reply.header("content-length").is_none());
}

// ---- the property ----------------------------------------------------------

#[derive(Clone, Debug)]
enum Ask {
    Whole,
    FromTo(u64, u64),
    From(u64),
    Suffix(u64),
}

impl Ask {
    fn header(&self) -> Option<String> {
        match self {
            Self::Whole => None,
            Self::FromTo(a, b) => Some(format!("bytes={a}-{b}")),
            Self::From(a) => Some(format!("bytes={a}-")),
            Self::Suffix(n) => Some(format!("bytes=-{n}")),
        }
    }

    /// What RFC 9110 says the answer is, written without reference to the
    /// server's own parser: `Ok(None)` the whole file, `Ok(Some(span))` a
    /// part, `Err(())` unsatisfiable.
    fn expected(&self, size: u64) -> Result<Option<(u64, u64)>, ()> {
        match *self {
            Self::Whole => Ok(None),
            Self::FromTo(a, b) if a > b => Ok(None),
            Self::FromTo(a, _) | Self::From(a) if a >= size => Err(()),
            Self::FromTo(a, b) => Ok(Some((a, b.min(size - 1) + 1))),
            Self::From(a) => Ok(Some((a, size))),
            Self::Suffix(n) if n == 0 || size == 0 => Err(()),
            Self::Suffix(n) => Ok(Some((size.saturating_sub(n), size))),
        }
    }
}

fn asks(size: u64) -> impl Strategy<Value = Vec<Ask>> {
    let reach = size + size / 4 + 2;
    let ask = prop_oneof![
        1 => Just(Ask::Whole),
        6 => (0..reach, 0..reach).prop_map(|(a, b)| Ask::FromTo(a, b)),
        3 => (0..reach, 0..64_u64).prop_map(|(a, n)| Ask::FromTo(a, a + n)),
        2 => (0..reach).prop_map(Ask::From),
        2 => (0..reach).prop_map(Ask::Suffix),
    ];
    proptest::collection::vec(ask, 1..14)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(192))]

    /// Any range request returns exactly those bytes of the file, whatever
    /// the block size, the cache size, the size of the store's chunks, and
    /// whatever was asked before it.
    #[test]
    fn any_range_request_returns_exactly_those_bytes(
        (size, requests) in (0..6_000_u64).prop_flat_map(|size| (Just(size), asks(size))),
        block_size in prop_oneof![Just(1_usize), Just(7), Just(64), Just(1_000), Just(4_096)],
        cache_blocks in 0..9_usize,
        chunk_size in prop_oneof![Just(1_usize), Just(3), Just(100), Just(999), Just(5_000)],
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async move {
            let content = pattern(size as usize);
            let config = PlayerConfig {
                block_size,
                cache_bytes: block_size * cache_blocks,
                ..small()
            };
            let (rig, address) = Rig::with(config, content.clone()).await;
            rig.store.sim.set_chunk_size(chunk_size);
            for ask in &requests {
                let header = ask.header();
                let headers: Vec<(&str, &str)> =
                    header.iter().map(|h| ("range", h.as_str())).collect();
                let reply = rig.get(&address, &headers).await;
                prop_assert!(reply.error.is_none(), "{ask:?}: {:?}", reply.error);
                match ask.expected(size) {
                    Err(()) => {
                        prop_assert_eq!(reply.status, StatusCode::RANGE_NOT_SATISFIABLE, "{:?}", ask);
                        prop_assert!(reply.body.is_empty());
                        prop_assert_eq!(reply.header("content-range").unwrap(), format!("bytes */{size}"));
                    }
                    Ok(None) => {
                        prop_assert_eq!(reply.status, StatusCode::OK, "{:?}", ask);
                        prop_assert_eq!(&reply.body, &content, "{:?}", ask);
                        prop_assert_eq!(reply.header("content-length").unwrap(), size.to_string());
                    }
                    Ok(Some((start, end))) => {
                        prop_assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT, "{:?}", ask);
                        prop_assert_eq!(&reply.body, &content[start as usize..end as usize], "{:?}", ask);
                        prop_assert_eq!(
                            reply.header("content-range").unwrap(),
                            format!("bytes {start}-{}/{size}", end - 1)
                        );
                        prop_assert_eq!(reply.header("content-length").unwrap(), (end - start).to_string());
                    }
                }
                let cache = rig.player.status().cache;
                prop_assert!(cache.bytes <= block_size * cache_blocks, "the cache kept to its size");
            }
            Ok(())
        })?;
    }
}

// ---- the cache -------------------------------------------------------------

#[tokio::test]
async fn small_requests_near_each_other_cost_one_read() {
    let content = pattern(50_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    // What a player does on opening a file: two bytes, then little pieces
    // of the head, some of them twice.
    for header in [
        "bytes=0-1",
        "bytes=0-7",
        "bytes=8-200",
        "bytes=0-999",
        "bytes=300-650",
        "bytes=0-1",
    ] {
        let reply = rig.range(&address, header).await;
        assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    }
    assert_eq!(rig.store.opened(), 1, "one block was read, once");
    assert_eq!(rig.store.pulled(), 1_000);
    let cache = rig.player.status().cache;
    assert_eq!(cache.blocks, 1);
    assert!(cache.hits >= 5);
}

#[tokio::test]
async fn a_small_request_reads_the_block_around_it() {
    let content = pattern(50_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    let reply = rig.range(&address, "bytes=20500-20510").await;
    assert_eq!(reply.body, &content[20_500..20_511]);
    let ranges = rig.store.seen.ranges.lock().unwrap().clone();
    assert_eq!(ranges, [Some(ferry_store::ByteRange::new(20_000, 1_000))]);
    // Its neighbours in the block are now free.
    let reply = rig.range(&address, "bytes=20000-20999").await;
    assert_eq!(reply.body, &content[20_000..21_000]);
    assert_eq!(rig.store.opened(), 1);
}

#[tokio::test]
async fn a_long_request_starts_at_the_byte_asked_for() {
    let content = pattern(50_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    let reply = rig.range(&address, "bytes=20500-40499").await;
    assert_eq!(reply.body, &content[20_500..40_500]);
    let ranges = rig.store.seen.ranges.lock().unwrap().clone();
    assert_eq!(
        ranges,
        [Some(ferry_store::ByteRange::new(20_500, 20_000))],
        "a seek does not wait for bytes before it"
    );
    assert_eq!(rig.store.opened(), 1, "one stream for the whole response");
}

#[tokio::test(start_paused = true)]
async fn requests_for_the_same_block_at_once_share_one_read() {
    let content = pattern(50_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store.sim.set_latency(Duration::from_secs(2));
    // A player's second and third requests arrive while the first is
    // still on its way to the store.
    let (a, b, c, d) = tokio::join!(
        rig.range(&address, "bytes=0-1"),
        rig.range(&address, "bytes=0-799"),
        rig.range(&address, "bytes=200-999"),
        rig.range(&address, "bytes=30000-30009"),
    );
    assert_eq!(a.body, &content[..2]);
    assert_eq!(b.body, &content[..800]);
    assert_eq!(c.body, &content[200..1_000]);
    assert_eq!(d.body, &content[30_000..30_010]);
    assert_eq!(
        rig.store.opened(),
        2,
        "one read for each block, not one for each request"
    );
}

#[tokio::test(start_paused = true)]
async fn a_small_request_across_two_blocks_fetches_both_at_once() {
    let content = pattern(50_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store.sim.set_latency(Duration::from_secs(2));
    let started = tokio::time::Instant::now();
    let reply = rig.range(&address, "bytes=4600-5399").await;
    assert_eq!(reply.body, &content[4_600..5_400]);
    assert_eq!(rig.store.opened(), 2);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the two reads overlapped"
    );
}

#[tokio::test]
async fn a_block_whose_request_went_away_is_still_kept() {
    let content = pattern(50_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store.sim.set_latency(Duration::from_millis(30));
    {
        // The player asks, then gives up before the store has answered.
        let asking = rig.range(&address, "bytes=7000-7001");
        let gave_up = tokio::time::timeout(Duration::from_millis(5), asking).await;
        assert!(gave_up.is_err());
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    rig.store.sim.set_latency(Duration::ZERO);
    let reply = rig.range(&address, "bytes=7000-7999").await;
    assert_eq!(reply.body, &content[7_000..8_000]);
    assert_eq!(
        rig.store.opened(),
        1,
        "the fetch finished without its request"
    );
}

#[tokio::test]
async fn a_small_request_that_the_store_fails_gets_a_status() {
    let content = pattern(50_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store.sim.set_chunk_size(100);
    // Breaks part-way, once: picked up again, and the player never knows.
    rig.store
        .sim
        .inject(Fault::transient().on(Op::Read).once().when(When::Mid(300)));
    let reply = rig.range(&address, "bytes=2000-2999").await;
    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.body, &content[2_000..3_000]);
    assert_eq!(rig.store.opened(), 2);

    // Breaks for good: because a small request is fetched before it is
    // answered, the player gets a status, not a broken body.
    let corrupt = Error::corrupt("a chunk failed to authenticate");
    rig.store.sim.inject(
        Fault::fail(corrupt)
            .on(Op::Read)
            .once()
            .when(When::Mid(300)),
    );
    let reply = rig.range(&address, "bytes=9000-9999").await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY);
    assert!(reply.error.is_none());
    // Nothing of the failed block was kept, and the next try works.
    let reply = rig.range(&address, "bytes=9000-9999").await;
    assert_eq!(reply.body, &content[9_000..10_000]);
}

#[tokio::test]
async fn the_cache_never_holds_more_than_it_may() {
    let content = pattern(200_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    let reply = rig.get(&address, &[]).await;
    assert_eq!(reply.body, content);
    let cache = rig.player.status().cache;
    assert!(cache.bytes <= 16_000, "{cache:?}");
    assert!(cache.evictions > 0);
}

#[tokio::test]
async fn with_the_cache_off_every_request_reads_exactly_its_range() {
    let content = pattern(10_000);
    let config = PlayerConfig {
        cache_bytes: 0,
        ..small()
    };
    let (rig, address) = Rig::with(config, content.clone()).await;
    for _ in 0..2 {
        let reply = rig.range(&address, "bytes=1500-1509").await;
        assert_eq!(reply.body, &content[1_500..1_510]);
    }
    let ranges = rig.store.seen.ranges.lock().unwrap().clone();
    assert_eq!(ranges, [Some(ferry_store::ByteRange::new(1_500, 10)); 2]);
    assert_eq!(rig.store.pulled(), 20);
}

#[tokio::test]
async fn a_store_without_ranged_reads_is_read_from_the_start() {
    let content = pattern(9_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store
        .sim
        .set_ability(ferry_store::Ability::RangeReads, false);
    let reply = rig.range(&address, "bytes=4500-4599").await;
    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.body, &content[4_500..4_600]);
    assert_eq!(rig.store.seen.ranges.lock().unwrap().clone(), [None]);
    // The blocks that passed on the way were kept, so going back is free.
    let reply = rig.range(&address, "bytes=1000-3999").await;
    assert_eq!(reply.body, &content[1_000..4_000]);
    assert_eq!(rig.store.opened(), 1);
    let reply = rig.get(&address, &[]).await;
    assert_eq!(reply.body, content);
}

#[tokio::test(start_paused = true)]
async fn a_changed_file_is_never_spliced_with_the_old_one() {
    let old = pattern(8_000);
    let (rig, address) = Rig::with(small(), old.clone()).await;
    let first = rig.range(&address, "bytes=0-999").await;
    assert_eq!(first.body, &old[..1_000]);
    let etag = first.header("etag").unwrap().to_owned();

    // Someone replaces the file. Same size, different bytes.
    let mut new = old.clone();
    new.reverse();
    rig.store
        .sim
        .put_at(
            &path("films/a.mp4"),
            new.clone(),
            Timestamp::from_secs(2_000_000_000),
        )
        .unwrap();
    tokio::time::sleep(PlayerConfig::default().stat_ttl + Duration::from_secs(1)).await;

    // The block cached from the old file must not answer for the new one.
    let after = rig.range(&address, "bytes=0-999").await;
    assert_eq!(after.body, &new[..1_000]);
    assert_ne!(after.header("etag").unwrap(), etag);
    // A player resuming with the old validator gets the whole new file.
    let resumed = rig
        .get(&address, &[("range", "bytes=4000-"), ("if-range", &etag)])
        .await;
    assert_eq!(resumed.status, StatusCode::OK);
    assert_eq!(resumed.body, new);
}

// ---- slow and failing stores -----------------------------------------------

#[tokio::test]
async fn the_store_is_read_only_as_fast_as_the_response_is_taken() {
    let content = pattern(4_000_000);
    let config = PlayerConfig {
        block_size: 64 * 1024,
        cache_bytes: 256 * 1024,
        ..PlayerConfig::default()
    };
    let (rig, address) = Rig::with(config, content.clone()).await;
    rig.store.sim.set_chunk_size(16 * 1024);
    let response = rig.open(Method::GET, &address, &[]).await;
    let mut body = response.into_body();
    // Take three chunks and stop, as a stalled player would.
    let mut taken = 0;
    for _ in 0..3 {
        let frame = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx))
            .await
            .unwrap()
            .unwrap();
        taken += frame.into_data().unwrap().len();
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(taken, 48 * 1024);
    assert!(
        rig.store.pulled() <= 64 * 1024,
        "pulled {} bytes of 4,000,000 for a client that took {taken}",
        rig.store.pulled()
    );
    assert_eq!(rig.store.open_streams(), 1);
    // The player goes away: the store's stream goes with it.
    drop(body);
    assert_eq!(
        rig.store.open_streams(),
        0,
        "dropping the response cancels the read"
    );
    assert!(rig.player.status().cache.bytes <= 256 * 1024);
}

#[tokio::test(start_paused = true)]
async fn a_slow_store_is_waited_for() {
    let content = pattern(5_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store.sim.set_latency(Duration::from_secs(3));
    let started = tokio::time::Instant::now();
    let reply = rig.range(&address, "bytes=100-4099").await;
    assert_eq!(reply.body, &content[100..4_100]);
    assert!(started.elapsed() >= Duration::from_secs(3));
}

#[tokio::test]
async fn a_store_that_cannot_open_the_file_gives_a_status_not_a_broken_200() {
    let (rig, address) = Rig::with(small(), pattern(5_000)).await;
    let cases = [
        (ErrorKind::Unreachable, StatusCode::SERVICE_UNAVAILABLE),
        (ErrorKind::Locked, StatusCode::SERVICE_UNAVAILABLE),
        (ErrorKind::NotFound, StatusCode::NOT_FOUND),
        (ErrorKind::Permission, StatusCode::BAD_GATEWAY),
        (ErrorKind::Internal, StatusCode::INTERNAL_SERVER_ERROR),
    ];
    for (kind, status) in cases {
        let error = Error::new(kind, "smb://nas.local/films: secret detail").with_retryable(false);
        rig.store.sim.inject(Fault::fail(error).on(Op::Read).once());
        let reply = rig.get(&address, &[]).await;
        assert_eq!(reply.status, status, "{kind:?}");
        let text = String::from_utf8(reply.body.clone()).unwrap();
        assert!(
            !text.contains("nas.local") && !text.contains("secret"),
            "{text}"
        );
        assert_eq!(reply.header("cache-control"), Some("no-store"));
    }
    // And the file still plays afterwards.
    assert_eq!(rig.get(&address, &[]).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_read_that_fails_part_way_is_resumed_where_it_stopped() {
    let content = pattern(20_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store.sim.set_chunk_size(700);
    // The first read dies after 4,100 bytes, the second after 3,300 more.
    rig.store.sim.inject(
        Fault::transient()
            .on(Op::Read)
            .times(2)
            .when(When::Mid(4_100)),
    );
    let reply = rig.get(&address, &[]).await;
    assert!(reply.error.is_none(), "{:?}", reply.error);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, content, "no byte lost, none repeated");
    assert_eq!(rig.store.opened(), 3);
}

#[tokio::test]
async fn a_read_that_keeps_failing_ends_the_response_short() {
    let content = pattern(20_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    rig.store
        .sim
        .inject(Fault::transient().on(Op::Read).when(When::Mid(2_500)));
    let reply = rig.get(&address, &[]).await;
    // The status was already sent, so the failure is a short body: the
    // connection is closed before Content-Length is reached.
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-length"), Some("20000"));
    let error = reply.error.expect("the body ends in an error");
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert!(reply.body.len() < content.len());
    assert_eq!(
        reply.body,
        &content[..reply.body.len()],
        "what was sent was right"
    );
    assert_eq!(rig.store.opened(), 3, "the first try and two resumptions");
    assert_eq!(rig.store.open_streams(), 0);
}

#[tokio::test]
async fn a_failure_that_is_not_retryable_is_not_retried() {
    let content = pattern(20_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    let corrupt = Error::corrupt("a chunk failed to authenticate");
    rig.store
        .sim
        .inject(Fault::fail(corrupt).on(Op::Read).when(When::Mid(2_500)));
    let reply = rig.get(&address, &[]).await;
    assert_eq!(reply.error.unwrap().kind(), ErrorKind::Corrupt);
    assert_eq!(reply.body, &content[..2_500]);
    assert_eq!(rig.store.opened(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_file_that_shrank_ends_the_response_short_instead_of_padding_it() {
    let content = pattern(9_000);
    let (rig, address) = Rig::with(small(), content.clone()).await;
    // Shorter now, but the server looked a moment ago and trusts that.
    rig.store
        .sim
        .put(&path("films/a.mp4"), content[..3_500].to_vec())
        .unwrap();
    let reply = rig.get(&address, &[]).await;
    assert_eq!(reply.header("content-length"), Some("9000"));
    assert_eq!(reply.body, &content[..3_500]);
    assert_eq!(reply.error.unwrap().kind(), ErrorKind::Corrupt);
}

// ---- lifetime --------------------------------------------------------------

/// Everything about a response that a client could tell two apart by.
fn fingerprint(reply: &Reply) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    let mut headers: Vec<_> = reply
        .headers
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
        .collect();
    headers.sort();
    (reply.status, headers, reply.body.clone())
}

#[tokio::test(start_paused = true)]
async fn every_kind_of_miss_gets_the_same_answer() {
    let (rig, live) = Rig::with(small(), pattern(100)).await;
    let store = rig.store.shared();
    let film = path("films/a.mp4");

    let revoked = rig
        .player
        .register(Arc::clone(&store), &film)
        .await
        .unwrap();
    assert!(rig.player.revoke(revoked.id));
    let (_, revoked) = split(&revoked);

    let forged = {
        // A token of the right shape that was never issued.
        let token = crate::token::Token::generate().unwrap().to_text();
        format!("/_ferry/play/{token}/a.mp4")
    };
    let wrong_name = live.replace("a.mp4", "b.mp4");
    let extra_segment = format!("{live}/x");
    let malformed = "/_ferry/play/not-a-token/a.mp4".to_owned();

    let reference = fingerprint(&rig.get(&forged, &[]).await);
    assert_eq!(reference.0, StatusCode::NOT_FOUND);
    for (what, address) in [
        ("revoked", &revoked),
        ("wrong name", &wrong_name),
        ("extra segment", &extra_segment),
        ("malformed", &malformed),
    ] {
        assert_eq!(
            fingerprint(&rig.get(address, &[]).await),
            reference,
            "{what}"
        );
    }

    // And the live one, once it has expired.
    assert_eq!(rig.get(&live, &[]).await.status, StatusCode::OK);
    tokio::time::sleep(PlayerConfig::default().idle_lifetime + Duration::from_secs(1)).await;
    assert_eq!(
        fingerprint(&rig.get(&live, &[]).await),
        reference,
        "expired"
    );
    assert_eq!(
        rig.store.sim.count(Op::Read),
        1,
        "no miss ever reached the store"
    );
}

#[tokio::test(start_paused = true)]
async fn use_and_renewal_keep_a_registration_and_the_cap_ends_it() {
    let config = PlayerConfig {
        idle_lifetime: Duration::from_secs(60),
        max_lifetime: Duration::from_secs(300),
        ..small()
    };
    let store = Watched::new();
    store.sim.put(&path("a.mp3"), pattern(10)).unwrap();
    let player = LoopbackPlayer::new(config);
    let registration = player
        .register(store.shared(), &path("a.mp3"))
        .await
        .unwrap();
    let (port, address) = split(&registration);
    let rig = Rig {
        site: player.site_for_test(port),
        store,
        player,
        port,
    };
    // Used every 45 seconds, by request or by renewal: stays alive past
    // several idle lifetimes.
    for round in 0..5 {
        tokio::time::sleep(Duration::from_secs(45)).await;
        if round % 2 == 0 {
            assert_eq!(
                rig.get(&address, &[]).await.status,
                StatusCode::OK,
                "round {round}"
            );
        } else {
            rig.player.renew(registration.id).unwrap();
        }
    }
    // 225 seconds in. The cap is 300, used or not.
    tokio::time::sleep(Duration::from_secs(45)).await;
    rig.player.renew(registration.id).unwrap();
    tokio::time::sleep(Duration::from_secs(45)).await;
    assert_eq!(rig.get(&address, &[]).await.status, StatusCode::NOT_FOUND);
    assert!(matches!(
        rig.player.renew(registration.id),
        Err(crate::ServeError::UnknownRegistration)
    ));
    assert_eq!(rig.player.status().registrations, 0);
}

#[tokio::test(start_paused = true)]
async fn a_registration_ends_at_its_time_not_at_the_next_tidy_up() {
    let (rig, address) = Rig::with(small(), pattern(100)).await;
    // Move the clock without letting any other task run: the task that
    // tidies up expired registrations has not had its turn.
    tokio::time::advance(PlayerConfig::default().idle_lifetime - Duration::from_millis(5)).await;
    let request = |rig: &Rig| {
        Request::head(&address)
            .header("host", format!("127.0.0.1:{}", rig.port))
            .body(())
            .unwrap()
    };
    let before = std::pin::pin!(rig.site.handle(request(&rig), PEER));
    let before = futures_util::FutureExt::now_or_never(before).expect("a HEAD waits for nothing");
    assert_eq!(before.status(), StatusCode::OK);
    drop(before);
    tokio::time::advance(PlayerConfig::default().idle_lifetime).await;
    let after = std::pin::pin!(rig.site.handle(request(&rig), PEER));
    let after = futures_util::FutureExt::now_or_never(after).expect("a refusal waits for nothing");
    assert_eq!(after.status(), StatusCode::NOT_FOUND);
}

#[tokio::test(start_paused = true)]
async fn a_long_response_keeps_its_registration_alive() {
    let config = PlayerConfig {
        idle_lifetime: Duration::from_secs(60),
        ..small()
    };
    let content = pattern(30_000);
    let (rig, address) = Rig::with(config, content.clone()).await;
    rig.store.sim.set_chunk_size(1_000);
    let mut body = rig.open(Method::GET, &address, &[]).await.into_body();
    let mut got = Vec::new();
    // One chunk every 40 seconds: twenty minutes for the file, far past
    // the idle lifetime, on a single request.
    while let Some(frame) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        got.extend_from_slice(&frame.unwrap().into_data().unwrap());
        tokio::time::sleep(Duration::from_secs(40)).await;
    }
    assert_eq!(got, content);
}

#[tokio::test]
async fn revoking_stops_a_response_in_progress_and_empties_the_cache() {
    let content = pattern(40_000);
    let store = Watched::new();
    store
        .sim
        .put(&path("vault/film.mp4"), content.clone())
        .unwrap();
    store.sim.set_chunk_size(1_000);
    let player = LoopbackPlayer::new(small());
    let options = RegisterOptions::new().group(7);
    let registration = player
        .register_with(store.shared(), &path("vault/film.mp4"), options)
        .await
        .unwrap();
    let (port, address) = split(&registration);
    let rig = Rig {
        site: player.site_for_test(port),
        store,
        player,
        port,
    };
    let mut body = rig.open(Method::GET, &address, &[]).await.into_body();
    for _ in 0..5 {
        poll_fn(|cx| Pin::new(&mut body).poll_frame(cx))
            .await
            .unwrap()
            .unwrap();
    }
    assert!(rig.player.status().cache.bytes > 0);

    // The vault locks.
    assert_eq!(rig.player.revoke_group(8), 0);
    assert_eq!(rig.player.revoke_group(7), 1);

    let next = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await;
    assert_eq!(next.unwrap().unwrap_err().kind(), ErrorKind::Cancelled);
    assert_eq!(rig.store.open_streams(), 0);
    let cache = rig.player.status().cache;
    assert_eq!(
        (cache.blocks, cache.bytes),
        (0, 0),
        "nothing of the file stays in memory"
    );
    assert_eq!(rig.get(&address, &[]).await.status, StatusCode::NOT_FOUND);
    assert!(!rig.player.revoke(registration.id), "already gone");
}

#[tokio::test]
async fn one_more_registration_than_allowed_drops_the_one_unused_longest() {
    let config = PlayerConfig {
        max_registrations: 3,
        ..small()
    };
    let store = Watched::new();
    let player = LoopbackPlayer::new(config);
    let mut addresses = Vec::new();
    for index in 0..4 {
        let file = path(&format!("{index}.mp3"));
        store.sim.put(&file, pattern(10)).unwrap();
        let registration = player.register(store.shared(), &file).await.unwrap();
        addresses.push(split(&registration));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(player.status().registrations, 3);
    let site = player.site_for_test(addresses[0].0);
    let mut statuses = Vec::new();
    for (port, address) in &addresses {
        let request = Request::get(address)
            .header("host", format!("127.0.0.1:{port}"))
            .body(())
            .unwrap();
        statuses.push(site.handle(request, PEER).await.status().as_u16());
    }
    assert_eq!(statuses, [404, 200, 200, 200]);
}

#[tokio::test]
async fn only_files_can_be_registered() {
    let store = Watched::new();
    store.sim.mkdir(&path("films")).unwrap();
    store.sim.add_link(&path("link.mp4")).unwrap();
    let player = LoopbackPlayer::new(small());
    let shared = store.shared();
    assert!(matches!(
        player.register(Arc::clone(&shared), &path("films")).await,
        Err(crate::ServeError::NotAFile)
    ));
    assert!(matches!(
        player
            .register(Arc::clone(&shared), &path("link.mp4"))
            .await,
        Err(crate::ServeError::NotAFile)
    ));
    assert!(matches!(
        player.register(Arc::clone(&shared), &RelPath::root()).await,
        Err(crate::ServeError::NotAFile)
    ));
    let missing = player
        .register(shared, &path("nothing.mp4"))
        .await
        .unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    let status = player.status();
    assert_eq!(status.registrations, 0);
    assert_eq!(
        status.listening, None,
        "nothing was registered, so nothing listens"
    );
}

#[test]
fn outside_the_runtime_a_call_fails_instead_of_panicking() {
    let store = Watched::new();
    store.sim.put(&path("a.mp3"), pattern(10)).unwrap();
    let player = LoopbackPlayer::new(small());
    let file = path("a.mp3");
    let registering = std::pin::pin!(player.register(store.shared(), &file));
    let outcome = futures_util::FutureExt::now_or_never(registering).expect("it does not wait");
    assert!(matches!(outcome, Err(crate::ServeError::NoRuntime)));
    let recovering = std::pin::pin!(player.recover());
    let outcome = futures_util::FutureExt::now_or_never(recovering).expect("it does not wait");
    assert!(matches!(outcome, Err(crate::ServeError::NoRuntime)));
    // What needs no runtime still works there.
    assert_eq!(player.revoke_all(), 0);
    assert_eq!(player.status().listening, None);
}

#[tokio::test]
async fn a_file_that_becomes_a_folder_is_just_gone() {
    let config = PlayerConfig {
        stat_ttl: Duration::ZERO,
        ..small()
    };
    let (rig, address) = Rig::with(config, pattern(100)).await;
    assert!(rig.store.sim.remove(&path("films/a.mp4")));
    assert_eq!(rig.get(&address, &[]).await.status, StatusCode::NOT_FOUND);
    rig.store.sim.mkdir(&path("films/a.mp4")).unwrap();
    rig.store
        .sim
        .put(&path("films/a.mp4/inner.txt"), pattern(5))
        .unwrap();
    let reply = rig.get(&address, &[]).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "no listing, ever");
}

// ---- the checks in front of every route --------------------------------------

#[tokio::test]
async fn a_peer_that_is_not_loopback_is_refused() {
    let (rig, address) = Rig::with(small(), pattern(100)).await;
    let request = Request::get(&address)
        .header("host", format!("127.0.0.1:{}", rig.port))
        .body(())
        .unwrap();
    let lan: SocketAddr = "192.168.1.50:40000".parse().unwrap();
    let response = rig.site.handle(request, lan).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn reports_never_hold_the_token_or_the_name() {
    let records = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::clone(&records);
    let observer: Arc<dyn crate::RequestObserver> =
        Arc::new(move |record: &crate::RequestRecord| sink.lock().unwrap().push(record.clone()));
    let store = Watched::new();
    store
        .sim
        .put(&path("private diary.m4a"), pattern(3_000))
        .unwrap();
    let player = LoopbackPlayer::with_observer(small(), observer);
    let registration = player
        .register(store.shared(), &path("private diary.m4a"))
        .await
        .unwrap();
    let (port, address) = split(&registration);
    let token = address.split('/').nth(3).unwrap().to_owned();
    let rig = Rig {
        site: player.site_for_test(port),
        store,
        player,
        port,
    };
    rig.range(&address, "bytes=0-99").await;
    rig.get(&format!("/somewhere/{token}"), &[]).await;
    rig.send(Method::DELETE, &address, &[]).await;

    let records = records.lock().unwrap().clone();
    assert_eq!(records.len(), 3);
    assert_eq!((records[0].status, records[0].bytes), (206, 100));
    assert_eq!(records[0].path, "/_ferry/play");
    assert_eq!((records[1].status, records[1].path.as_str()), (404, "*"));
    assert_eq!(
        (records[2].status, records[2].method.as_str()),
        (405, "DELETE")
    );
    let printed = format!(
        "{records:?} {registration:?} {:?} {:?}",
        rig.player,
        rig.player.status()
    );
    assert!(!printed.contains(&token), "{printed}");
    assert!(!printed.contains("diary"), "{printed}");
    let status = rig.player.status();
    assert_eq!(status.requests, 3);
    assert_eq!(status.bytes_sent, 100 + records[1].bytes + records[2].bytes);
}

// ---- the listener's life ---------------------------------------------------

#[tokio::test]
async fn recover_reopens_a_dead_listener_on_the_same_port() {
    use crate::Recovery;
    let store = Watched::new();
    store.sim.put(&path("a.mp3"), pattern(10)).unwrap();
    let player = LoopbackPlayer::new(small());
    assert_eq!(player.recover().await.unwrap(), Recovery::Idle);
    let registration = player
        .register(store.shared(), &path("a.mp3"))
        .await
        .unwrap();
    let address = player.status().listening.unwrap();
    assert_eq!(player.recover().await.unwrap(), Recovery::Healthy);

    player.kill_listener_for_test().await;
    assert_eq!(player.status().listening, None);
    assert!(tokio::net::TcpStream::connect(address).await.is_err());

    assert_eq!(player.recover().await.unwrap(), Recovery::Reopened);
    assert_eq!(player.status().listening, Some(address), "the same port");
    assert_eq!(player.status().registrations, 1, "the address still works");
    assert!(tokio::net::TcpStream::connect(address).await.is_ok());
    player.renew(registration.id).unwrap();
}

#[tokio::test]
async fn registering_after_the_listener_died_starts_a_new_one_and_drops_dead_addresses() {
    let store = Watched::new();
    store.sim.put(&path("a.mp3"), pattern(10)).unwrap();
    let player = LoopbackPlayer::new(small());
    let old = player
        .register(store.shared(), &path("a.mp3"))
        .await
        .unwrap();
    player.kill_listener_for_test().await;
    let new = player
        .register(store.shared(), &path("a.mp3"))
        .await
        .unwrap();
    assert!(player.status().listening.is_some());
    assert_eq!(player.status().registrations, 1);
    assert!(matches!(
        player.renew(old.id),
        Err(crate::ServeError::UnknownRegistration)
    ));
    player.renew(new.id).unwrap();
}
