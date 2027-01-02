//! The loopback player over real connections (SPEC §9.5; ARCHITECTURE §13,
//! the Server row): what a player sees, and what anything else on the
//! device that finds the port sees.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use ferry_serve::{LoopbackPlayer, PlayerConfig, Registration};
use ferry_store::backend::sim::{Fault, Op, When};
use ferry_store::{Error, RelPath};

use support::client::{Client, Reply, Target, fetch, get, raw};
use support::store::{Watched, pattern};

fn path(text: &str) -> RelPath {
    RelPath::new(text).unwrap()
}

fn config() -> PlayerConfig {
    let mut config = PlayerConfig::default();
    config.resume_backoff = Duration::from_millis(1);
    config
}

/// A player with one file registered.
async fn playing(
    config: PlayerConfig,
    name: &str,
    content: Vec<u8>,
) -> (Watched, LoopbackPlayer, Registration) {
    let store = Watched::new();
    store.sim.put(&path(name), content).unwrap();
    let player = LoopbackPlayer::new(config);
    let registration = player.register(store.shared(), &path(name)).await.unwrap();
    (store, player, registration)
}

/// Waits until `check` holds, for up to five seconds.
async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// ---- playing ---------------------------------------------------------------

#[tokio::test]
async fn a_file_plays_over_a_real_connection() {
    let content = pattern(300_000);
    let (_store, player, registration) =
        playing(config(), "films/holiday.mp4", content.clone()).await;
    let target = Target::of(&registration.url);
    assert!(registration.url.starts_with("http://127.0.0.1:"));
    assert_eq!(
        player.status().listening.unwrap().to_string(),
        target.authority
    );

    let whole = get(&target, None).await;
    assert_eq!(whole.status, 200);
    assert_eq!(whole.body, content);
    assert_eq!(whole.header("content-type"), Some("video/mp4"));
    assert_eq!(whole.header("accept-ranges"), Some("bytes"));
    assert_eq!(whole.header("cache-control"), Some("no-store"));

    let part = get(&target, Some("bytes=1000-1999")).await;
    assert_eq!(part.status, 206);
    assert_eq!(part.body, &content[1_000..2_000]);
    assert_eq!(part.header("content-range"), Some("bytes 1000-1999/300000"));

    let tail = get(&target, Some("bytes=-4096")).await;
    assert_eq!(tail.body, &content[300_000 - 4_096..]);

    let beyond = get(&target, Some("bytes=300000-")).await;
    assert_eq!(beyond.status, 416);
    assert_eq!(beyond.header("content-range"), Some("bytes */300000"));

    let head = fetch("HEAD", &target, &[]).await;
    assert_eq!(head.status, 200);
    assert_eq!(head.header("content-length"), Some("300000"));

    let etag = whole.header("etag").unwrap().to_owned();
    let unchanged = fetch("GET", &target, &[("If-None-Match", &etag)]).await;
    assert_eq!(unchanged.status, 304);
    assert!(unchanged.body.is_empty());
}

#[tokio::test]
async fn one_connection_serves_many_requests() {
    let content = pattern(100_000);
    let (_store, player, registration) = playing(config(), "song.flac", content.clone()).await;
    let target = Target::of(&registration.url);
    let mut client = Client::connect(&target.authority).await.unwrap();
    for (start, end) in [
        (0, 1),
        (99_000, 99_999),
        (0, 65_535),
        (500, 500),
        (40_000, 80_000),
    ] {
        let range = format!("bytes={start}-{end}");
        client
            .send("GET", &target, &[("Range", &range)])
            .await
            .unwrap();
        let reply = client.read_reply(false).await.unwrap();
        assert_eq!(reply.status, 206, "{range}");
        assert_eq!(reply.body, &content[start..=end], "{range}");
    }
    client.send("HEAD", &target, &[]).await.unwrap();
    assert_eq!(client.read_reply(true).await.unwrap().status, 200);
    client
        .send("GET", &target, &[("Range", "bytes=100000-")])
        .await
        .unwrap();
    assert_eq!(client.read_reply(false).await.unwrap().status, 416);
    client
        .send("GET", &target, &[("Range", "bytes=7-9")])
        .await
        .unwrap();
    assert_eq!(
        client.read_reply(false).await.unwrap().body,
        &content[7..10]
    );
    assert_eq!(player.status().connections, 1);
    assert_eq!(player.status().requests, 8);
}

#[tokio::test]
async fn a_large_file_opens_and_seeks_like_a_film() {
    const SIZE: usize = 48 * 1024 * 1024;
    let content = pattern(SIZE);
    let (store, player, registration) = playing(config(), "film.mkv", content.clone()).await;
    let target = Target::of(&registration.url);
    let mut client = Client::connect(&target.authority).await.unwrap();
    // What a player does: probe, read the index at the end, read the head
    // in small pieces, then play from a few places, abandoning each.
    let mut asks: Vec<(usize, usize)> = vec![
        (0, 2),
        (SIZE - 70_000, SIZE),
        (0, 32_768),
        (32_768, 300_000),
    ];
    asks.extend([
        (0, 9_000_000),
        (30_000_001, 36_000_000),
        (SIZE - 5_000_000, SIZE),
    ]);
    asks.extend([(0, 2), (SIZE - 70_000, SIZE), (1_000, 5_000)]);
    for (start, end) in asks {
        let range = format!("bytes={start}-{}", end - 1);
        client
            .send("GET", &target, &[("Range", &range)])
            .await
            .unwrap();
        let reply = client.read_reply(false).await.unwrap();
        assert_eq!(reply.status, 206, "{range}");
        assert!(reply.body == content[start..end], "{range}: wrong bytes");
    }
    let status = player.status();
    assert!(
        status.cache.bytes <= PlayerConfig::default().cache_bytes,
        "{status:?}"
    );
    assert!(status.cache.hits > 0);
    assert!(
        store.opened() < 10,
        "the repeated small requests came from the cache ({} reads)",
        store.opened()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_players_at_once_each_get_their_own_bytes() {
    let store = Watched::new();
    store.sim.set_latency(Duration::from_millis(2));
    let player = LoopbackPlayer::new(config());
    let mut files = Vec::new();
    for index in 0..6_usize {
        let name = path(&format!("album/track {index}.m4a"));
        let mut content = pattern(700_000 + index * 13_337);
        content.iter_mut().for_each(|byte| *byte ^= index as u8);
        store.sim.put(&name, content.clone()).unwrap();
        let registration = player.register(store.shared(), &name).await.unwrap();
        files.push((Target::of(&registration.url), Arc::new(content)));
    }
    let mut tasks = Vec::new();
    for worker in 0..18_u64 {
        let (target, content) = files[worker as usize % files.len()].clone();
        tasks.push(tokio::spawn(async move {
            let mut seed = 0x1234_5678_9ABC_DEF0_u64 ^ (worker << 32);
            let mut next = move |below: usize| {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (seed >> 33) as usize % below
            };
            let mut client = Client::connect(&target.authority).await.unwrap();
            for round in 0..25 {
                let start = next(content.len());
                let length = 1 + if round % 3 == 0 {
                    next(300_000)
                } else {
                    next(4_000)
                };
                let end = (start + length).min(content.len());
                let range = format!("bytes={start}-{}", end - 1);
                client
                    .send("GET", &target, &[("Range", &range)])
                    .await
                    .unwrap();
                let reply = client.read_reply(false).await.unwrap();
                assert_eq!(reply.status, 206);
                assert!(reply.body == content[start..end], "worker {worker} {range}");
            }
        }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    assert_eq!(player.status().requests, 18 * 25);
}

#[tokio::test]
async fn a_file_of_unknown_size_arrives_whole() {
    let content = pattern(150_000);
    let store = Watched::new();
    store.sim.put(&path("stream.mp3"), content.clone()).unwrap();
    store
        .seen
        .hide_size
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let player = LoopbackPlayer::new(config());
    let registration = player
        .register(store.shared(), &path("stream.mp3"))
        .await
        .unwrap();
    let reply = get(&Target::of(&registration.url), Some("bytes=5-10")).await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("accept-ranges"), Some("none"));
    assert!(reply.complete);
    assert_eq!(reply.body, content);
}

// ---- going away, and failing -------------------------------------------------

#[tokio::test]
async fn a_player_that_disconnects_cancels_the_store_read() {
    const SIZE: usize = 64 * 1024 * 1024;
    let (store, player, registration) = playing(config(), "film.mp4", vec![7_u8; SIZE]).await;
    let target = Target::of(&registration.url);
    let mut client = Client::connect(&target.authority).await.unwrap();
    client.send("GET", &target, &[]).await.unwrap();
    let head = client.read_head().await.unwrap();
    assert_eq!(head.status, 200);
    let some = client.read_some(100_000).await.unwrap();
    assert_eq!(some.len(), 100_000);
    eventually("the store stream is open", || store.open_streams() == 1).await;

    // The server is now held back by a client that has stopped reading.
    // It must not have read the whole file into memory in the meantime.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let pulled = store.pulled();
    assert!(
        pulled < (SIZE / 2) as u64,
        "read {pulled} bytes of {SIZE} for a client that took 100,000"
    );

    drop(client);
    eventually("the store stream is dropped", || store.open_streams() == 0).await;
    eventually("the connection is gone", || {
        player.status().connections == 0
    })
    .await;
    assert!(store.pulled() < SIZE as u64);
}

#[tokio::test]
async fn a_store_that_fails_part_way_closes_the_connection_short() {
    let content = pattern(2_000_000);
    let (store, _player, registration) = playing(config(), "film.mp4", content.clone()).await;
    let failure = Error::corrupt("a vault chunk failed to authenticate");
    store
        .sim
        .inject(Fault::fail(failure).on(Op::Read).when(When::Mid(1_200_000)));
    let reply = get(&Target::of(&registration.url), None).await;
    assert_eq!(reply.status, 200);
    assert!(!reply.complete, "the client can tell the body is short");
    // What did arrive is right, and nothing past the failure was made up.
    // Not all of it need arrive: closing drops what was not yet sent, which
    // on a busy computer was the last 12,836 bytes (2026-12-28).
    let arrived = reply.body.len();
    assert!(
        arrived > 0 && arrived <= 1_200_000,
        "{arrived} bytes arrived"
    );
    assert!(reply.body == content[..arrived], "the bytes differ");
}

#[tokio::test]
async fn a_store_that_fails_part_way_and_recovers_is_not_noticed() {
    let content = pattern(2_000_000);
    let (store, _player, registration) = playing(config(), "film.mp4", content.clone()).await;
    store.sim.inject(
        Fault::transient()
            .on(Op::Read)
            .once()
            .when(When::Mid(700_000)),
    );
    let reply = get(&Target::of(&registration.url), None).await;
    assert!(reply.complete);
    assert!(reply.body == content);
    assert_eq!(store.opened(), 2);
}

// ---- access ----------------------------------------------------------------

async fn not_found_everywhere(replies: &[(String, Reply)]) {
    let reference = &replies[0].1;
    assert_eq!(reference.status, 404);
    for (what, reply) in replies {
        assert_eq!(reply.status, 404, "{what}");
        assert_eq!(reply.body, reference.body, "{what}");
        let names = |reply: &Reply| {
            let mut headers: Vec<_> = reply
                .headers
                .iter()
                .filter(|(name, _)| !name.eq_ignore_ascii_case("date"))
                .cloned()
                .collect();
            headers.sort();
            headers
        };
        assert_eq!(names(reply), names(reference), "{what}");
    }
}

#[tokio::test]
async fn forged_expired_and_revoked_tokens_all_get_the_same_404() {
    let mut config = config();
    config.idle_lifetime = Duration::from_secs(60);
    let store = Watched::new();
    for name in ["a.mp4", "b.mp4", "c.mp4"] {
        store.sim.put(&path(name), pattern(1_000)).unwrap();
    }
    let player = LoopbackPlayer::new(config);
    let keeper = player
        .register(store.shared(), &path("c.mp4"))
        .await
        .unwrap();
    let expiring = player
        .register(store.shared(), &path("a.mp4"))
        .await
        .unwrap();
    let revoked = player
        .register(store.shared(), &path("b.mp4"))
        .await
        .unwrap();
    let expiring = Target::of(&expiring.url);
    assert_eq!(get(&expiring, None).await.status, 200);
    assert_eq!(get(&Target::of(&revoked.url), None).await.status, 200);
    assert!(player.revoke(revoked.id));

    // Keep one registration alive so the listener stays up while the
    // other expires. The test moves the clock itself, so that no delay of
    // the computer's counts.
    tokio::time::pause();
    for _ in 0..2 {
        tokio::time::advance(Duration::from_secs(40)).await;
        player.renew(keeper.id).unwrap();
    }
    tokio::time::resume();
    let live = Target::of(&keeper.url);
    let mut forged = live.clone();
    let mut token: Vec<char> = live.token().chars().collect();
    token[10] = if token[10] == 'A' { 'B' } else { 'A' };
    let token: String = token.into_iter().collect();
    forged.path = live.path.replace(live.token(), &token);
    let mut short = live.clone();
    short.path = live.path.replace(live.token(), &live.token()[..42]);
    let mut wrong_name = live.clone();
    wrong_name.path = live.path.replace("c.mp4", "a.mp4");

    let mut replies = Vec::new();
    for (what, target) in [
        ("forged", &forged),
        ("expired", &expiring),
        ("revoked", &Target::of(&revoked.url)),
        ("one character short", &short),
        ("another file's name", &wrong_name),
    ] {
        replies.push((what.to_owned(), get(target, None).await));
    }
    not_found_everywhere(&replies).await;
    assert_eq!(
        get(&live, None).await.status,
        200,
        "the live one still plays"
    );
}

#[tokio::test]
async fn no_address_reaches_any_other_file() {
    let secret = b"TOP SECRET CONTENT".to_vec();
    let store = Watched::new();
    store.sim.put(&path("films/a.mp4"), pattern(1_000)).unwrap();
    store
        .sim
        .put(&path("films/secret.txt"), secret.clone())
        .unwrap();
    store.sim.put(&path("secret.txt"), secret.clone()).unwrap();
    let player = LoopbackPlayer::new(config());
    let registration = player
        .register(store.shared(), &path("films/a.mp4"))
        .await
        .unwrap();
    let target = Target::of(&registration.url);
    let token = target.token().to_owned();
    assert_eq!(get(&target, None).await.status, 200);
    store.sim.take_log();

    let attempts = [
        format!("/_ferry/play/{token}/../secret.txt"),
        format!("/_ferry/play/{token}/a.mp4/../secret.txt"),
        format!("/_ferry/play/{token}/a.mp4/../../secret.txt"),
        format!("/_ferry/play/{token}/%2e%2e/secret.txt"),
        format!("/_ferry/play/{token}/%2e%2e%2fsecret.txt"),
        format!("/_ferry/play/{token}/..%2fsecret.txt"),
        format!("/_ferry/play/{token}/secret.txt"),
        format!("/_ferry/play/{token}/films%2Fsecret.txt"),
        format!("/_ferry/play/{token}/films/secret.txt"),
        format!("/_ferry/play/{token}/a.mp4/"),
        format!("/_ferry/play/{token}/a.mp4/secret.txt"),
        format!("/_ferry/play/{token}/a.mp4%00.txt"),
        format!("/_ferry/play/{token}/a.mp4%2f"),
        format!("/_ferry/play/{token}/"),
        format!("/_ferry/play/{token}"),
        format!("/_ferry/play/{token}//a.mp4"),
        format!("/_ferry/play//{token}/a.mp4"),
        format!("/_ferry/play/../play/{token}/secret.txt"),
        format!("/_ferry/play/{token}/a.mp4?path=../secret.txt"),
        format!("/_ferry/play/{token}/a.mp4?"),
        format!("/_ferry/play/{token}/a.mp4;secret.txt"),
        format!("/_ferry/play/{token}/A.MP4"),
        format!("/_FERRY/PLAY/{token}/a.mp4"),
        format!("//_ferry/play/{token}/a.mp4"),
        format!("/_ferry//play/{token}/a.mp4"),
        format!("/./_ferry/play/{token}/a.mp4"),
        format!("/x/../_ferry/play/{token}/a.mp4"),
        format!("/{token}/a.mp4"),
        "/".to_owned(),
        "/_ferry/".to_owned(),
        "/_ferry/play/".to_owned(),
        "/_ferry/shares.json".to_owned(),
        "/films/secret.txt".to_owned(),
        "/secret.txt".to_owned(),
        "/films/".to_owned(),
        "*".to_owned(),
        format!("\\_ferry\\play\\{token}\\..\\secret.txt"),
    ];
    for attempt in &attempts {
        let request = format!(
            "GET {attempt} HTTP/1.1\r\nHost: {}\r\n\r\n",
            target.authority
        );
        let reply = raw(&target.authority, request.as_bytes()).await.unwrap();
        assert!(
            matches!(reply.status, 400 | 404 | 421),
            "{attempt}: {}",
            reply.status
        );
        let body = String::from_utf8_lossy(&reply.body);
        assert!(!body.contains("SECRET"), "{attempt}");
        assert!(
            !body.contains("secret.txt") && !body.contains("a.mp4"),
            "{attempt}: no listing, no echo"
        );
    }
    // Not one of those requests made the server touch the store at all.
    let log = store.sim.take_log();
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(get(&target, None).await.status, 200);
}

#[tokio::test]
async fn a_host_that_is_not_the_listener_is_refused() {
    let (store, _player, registration) = playing(config(), "a.mp4", pattern(1_000)).await;
    let target = Target::of(&registration.url);
    let port = target.port();
    store.sim.take_log();

    let rebinding = [
        "attacker.example".to_owned(),
        format!("attacker.example:{port}"),
        format!("127.0.0.1.attacker.example:{port}"),
        format!("localhost.attacker.example:{port}"),
        "127.0.0.1".to_owned(),
        "localhost".to_owned(),
        "127.0.0.1:80".to_owned(),
        format!("127.0.0.1:{}", port.wrapping_add(1)),
        format!("0.0.0.0:{port}"),
        format!("[::1]:{port}"),
        format!("127.1:{port}"),
        format!("2130706433:{port}"),
        format!("0x7f.0.0.1:{port}"),
        format!("127.0.0.1:0{port}"),
        format!("user@127.0.0.1:{port}"),
        format!("127.0.0.1:{port}@attacker.example"),
        String::new(),
    ];
    for host in &rebinding {
        let request = format!("GET {} HTTP/1.1\r\nHost: {host}\r\n\r\n", target.path);
        let reply = raw(&target.authority, request.as_bytes()).await.unwrap();
        assert!(
            matches!(reply.status, 400 | 421),
            "Host {host:?}: {}",
            reply.status
        );
        assert!(reply.body.len() < 100, "Host {host:?}");
    }
    let own = &target.authority;
    let path = &target.path;
    let odd = [
        ("no Host at all", format!("GET {path} HTTP/1.1\r\n\r\n")),
        (
            "HTTP/1.0 without Host",
            format!("GET {path} HTTP/1.0\r\n\r\n"),
        ),
        (
            "two Hosts",
            format!("GET {path} HTTP/1.1\r\nHost: {own}\r\nHost: attacker.example\r\n\r\n"),
        ),
        (
            "two Hosts, ours last",
            format!("GET {path} HTTP/1.1\r\nHost: attacker.example\r\nHost: {own}\r\n\r\n"),
        ),
        (
            "an absolute address elsewhere",
            format!("GET http://attacker.example{path} HTTP/1.1\r\nHost: {own}\r\n\r\n"),
        ),
        (
            "an absolute address, wrong Host",
            format!("GET http://{own}{path} HTTP/1.1\r\nHost: attacker.example\r\n\r\n"),
        ),
        (
            "an https address",
            format!("GET https://{own}{path} HTTP/1.1\r\nHost: {own}\r\n\r\n"),
        ),
    ];
    for (what, request) in &odd {
        let reply = raw(own, request.as_bytes()).await.unwrap();
        assert!(
            matches!(reply.status, 400 | 421),
            "{what}: {}",
            reply.status
        );
    }
    assert!(
        store.sim.take_log().is_empty(),
        "none of them reached the store"
    );

    // The listener's own names work, in either spelling.
    for request in [
        format!("GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"),
        format!("GET {path} HTTP/1.1\r\nHost: LocalHost:{port}\r\nConnection: close\r\n\r\n"),
        format!("GET http://{own}{path} HTTP/1.1\r\nHost: {own}\r\nConnection: close\r\n\r\n"),
    ] {
        let reply = raw(own, request.as_bytes()).await.unwrap();
        assert_eq!(reply.status, 200, "{request}");
    }
}

#[tokio::test]
async fn only_get_and_head_are_allowed() {
    let content = pattern(1_000);
    let (store, _player, registration) = playing(config(), "a.mp4", content.clone()).await;
    let target = Target::of(&registration.url);
    store.sim.take_log();
    for method in [
        "POST", "PUT", "DELETE", "PATCH", "OPTIONS", "TRACE", "PROPFIND", "MKCOL", "MOVE", "LOCK",
        "get", "BREW",
    ] {
        let request = format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
            target.path, target.authority
        );
        let reply = raw(&target.authority, request.as_bytes()).await.unwrap();
        assert_eq!(reply.status, 405, "{method}");
        assert_eq!(reply.header("allow"), Some("GET, HEAD"), "{method}");
        assert!(reply.header("access-control-allow-origin").is_none());
        assert!(reply.header("access-control-allow-methods").is_none());
    }
    for request in [
        format!(
            "OPTIONS * HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            target.authority
        ),
        format!(
            "CONNECT {0} HTTP/1.1\r\nHost: {0}\r\nConnection: close\r\n\r\n",
            target.authority
        ),
    ] {
        let reply = raw(&target.authority, request.as_bytes()).await.unwrap();
        assert!(
            matches!(reply.status, 400 | 405 | 421),
            "{request}: {}",
            reply.status
        );
    }
    let log = store.sim.take_log();
    assert!(
        log.is_empty(),
        "nothing was read, and nothing was changed: {log:?}"
    );
    assert_eq!(store.sim.get(&path("a.mp4")).unwrap(), content);
}

#[tokio::test]
async fn nonsense_and_oversized_requests_are_turned_away() {
    let (_store, player, registration) = playing(config(), "a.mp4", pattern(1_000)).await;
    let target = Target::of(&registration.url);

    let huge = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nX-Padding: {}\r\n\r\n",
        target.path,
        target.authority,
        "x".repeat(40_000)
    );
    let reply = raw(&target.authority, huge.as_bytes()).await;
    assert!(
        reply
            .as_ref()
            .map_or(true, |reply| reply.status == 431 || reply.status == 400),
        "{reply:?}"
    );

    let many: String = (0..200).map(|n| format!("X-{n}: y\r\n")).collect();
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\n{many}\r\n",
        target.path, target.authority
    );
    let reply = raw(&target.authority, request.as_bytes()).await;
    assert!(
        reply
            .as_ref()
            .map_or(true, |reply| reply.status == 431 || reply.status == 400),
        "{reply:?}"
    );

    for garbage in [
        &b"\x16\x03\x01\x02\x00\x01\x00\x01\xfc\x03\x03"[..],
        b"hello\r\n\r\n",
        b"GET\r\n\r\n",
        b"GET / HTTP/9.9\r\n\r\n",
    ] {
        let reply = raw(&target.authority, garbage).await;
        assert!(
            reply.as_ref().map_or(true, |reply| reply.status == 400),
            "{reply:?}"
        );
    }
    // The server is still fine.
    assert_eq!(get(&target, None).await.status, 200);
    eventually("every connection is closed", || {
        player.status().connections == 0
    })
    .await;
}

#[tokio::test]
async fn a_connection_that_says_nothing_is_closed() {
    let mut config = config();
    config.header_read_timeout = Duration::from_millis(200);
    let (_store, player, registration) = playing(config, "a.mp4", pattern(1_000)).await;
    let target = Target::of(&registration.url);

    let mut silent = Client::connect(&target.authority).await.unwrap();
    let mut slow = Client::connect(&target.authority).await.unwrap();
    slow.send_raw(b"GET /_ferry/play/x HTTP/1.1\r\nHost: ")
        .await
        .unwrap();
    let started = Instant::now();
    assert!(silent.closed_within(Duration::from_secs(3)).await);
    assert!(slow.closed_within(Duration::from_secs(3)).await);
    assert!(started.elapsed() >= Duration::from_millis(150));
    eventually("both are gone", || player.status().connections == 0).await;
}

#[tokio::test]
async fn past_the_connection_limit_clients_wait_their_turn() {
    let mut config = config();
    config.max_connections = 2;
    config.header_read_timeout = Duration::from_millis(400);
    let (_store, player, registration) = playing(config, "a.mp4", pattern(1_000)).await;
    let target = Target::of(&registration.url);

    let _first = Client::connect(&target.authority).await.unwrap();
    let _second = Client::connect(&target.authority).await.unwrap();
    eventually("both are being served", || player.status().connections == 2).await;

    let started = Instant::now();
    let reply = get(&target, None).await;
    assert_eq!(reply.status, 200);
    assert!(
        started.elapsed() >= Duration::from_millis(200),
        "the third waited for a place ({:?})",
        started.elapsed()
    );
    assert!(player.status().connections <= 2);
}

// ---- the listener ------------------------------------------------------------

#[tokio::test]
async fn the_listener_starts_on_demand_and_stops_when_idle() {
    let mut config = config();
    config.stop_after_idle = Duration::from_millis(150);
    let store = Watched::new();
    store.sim.put(&path("a.mp4"), pattern(1_000)).unwrap();
    let player = LoopbackPlayer::new(config);
    assert_eq!(
        player.status().listening,
        None,
        "nothing listens before the first file"
    );

    let first = player
        .register(store.shared(), &path("a.mp4"))
        .await
        .unwrap();
    let target = Target::of(&first.url);
    let address = player.status().listening.unwrap();
    assert!(address.ip().is_loopback());
    assert_ne!(address.port(), 0);
    assert_eq!(get(&target, None).await.status, 200);

    // While something is registered the listener stays, however long.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(player.status().listening, Some(address));

    assert!(player.revoke(first.id));
    eventually("the listener stops", || player.status().listening.is_none()).await;
    eventually("the port is closed", || {
        std::net::TcpStream::connect(address).is_err()
    })
    .await;

    // And it comes back for the next file.
    let second = player
        .register(store.shared(), &path("a.mp4"))
        .await
        .unwrap();
    assert!(player.status().listening.is_some());
    assert_eq!(get(&Target::of(&second.url), None).await.status, 200);
    assert_ne!(first.url, second.url);
}

#[tokio::test]
async fn stop_closes_the_port_before_it_returns() {
    let (_store, player, registration) = playing(config(), "a.mp4", pattern(1_000)).await;
    let address = player.status().listening.unwrap();
    let mut idle = Client::connect(&Target::of(&registration.url).authority)
        .await
        .unwrap();
    player.stop().await;
    assert!(
        std::net::TcpStream::connect(address).is_err(),
        "the port is closed"
    );
    assert_eq!(player.status().registrations, 0);
    assert!(
        idle.closed_within(Duration::from_secs(3)).await,
        "open connections are closed"
    );
}

#[tokio::test]
async fn dropping_the_player_closes_the_port() {
    let (_store, player, _registration) = playing(config(), "a.mp4", pattern(1_000)).await;
    let address = player.status().listening.unwrap();
    let clone = player.clone();
    drop(player);
    assert!(
        std::net::TcpStream::connect(address).is_ok(),
        "a clone keeps it alive"
    );
    drop(clone);
    eventually("the port is closed", || {
        std::net::TcpStream::connect(address).is_err()
    })
    .await;
}

#[tokio::test]
async fn the_port_is_not_reachable_from_another_address_of_this_machine() {
    let (_store, player, _registration) = playing(config(), "a.mp4", pattern(1_000)).await;
    let port = player.status().listening.unwrap().port();
    // The address this machine would use to reach the outside. Connecting
    // a UDP socket sends nothing; it only asks the system for a route.
    let outward = std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket
                .connect("192.0.2.1:9")
                .and_then(|()| socket.local_addr())
        })
        .map(|address| address.ip());
    let Ok(outward) = outward.map_err(|_| ()).and_then(|ip| {
        if ip.is_loopback() || ip.is_unspecified() {
            Err(())
        } else {
            Ok(ip)
        }
    }) else {
        eprintln!(
            "SKIPPED: this machine has no address but loopback, so there is nothing to try from"
        );
        return;
    };
    let reached = tokio::time::timeout(
        Duration::from_secs(2),
        tokio::net::TcpStream::connect((outward, port)),
    )
    .await;
    assert!(
        !matches!(reached, Ok(Ok(_))),
        "the player answered on {outward}:{port}"
    );
}
