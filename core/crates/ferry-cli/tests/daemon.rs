//! The daemon as real processes: many commands at once, processes killed in
//! the middle, versions that differ, readers that do not read, and what an
//! attacker or a mistake might send (ARCHITECTURE §15.7).

// What a test skips it says on standard error.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use common::{Bench, until};
use ferry_wire::state::SyncState;
use ferry_wire::{
    CallRequest, ConnectError, Connection, DaemonInfo, FromDaemon, PROTOCOL, ToDaemon,
};
use rustix::process::{Pid, Signal};
use serde_json::Value;

const PASSWORD: &str = "correct horse battery staple";

fn with_a_daemon() -> Bench {
    let mut bench = Bench::new();
    bench.start_daemon();
    bench
}

/// A sync `Pair` from `one` to `two`, with `files` files of 64 KiB to copy.
fn add_a_sync(bench: &Bench, files: usize) {
    let content = vec![7_u8; 64 * 1024];
    for index in 0..files {
        bench.write(&format!("one/{}/{index}.bin", index % 20), &content);
    }
    for (name, folder) in [("One", "one"), ("Two", "two")] {
        bench
            .run(&["location", "add", name, folder, "--create"])
            .ok();
    }
    bench
        .run(&[
            "sync", "add", "Pair", "--hub", "One", "--to", "Two", "--on", "manual",
        ])
        .ok();
}

/// Starts a run of `Pair` and waits until it copies.
fn begin_a_run(bench: &Bench) -> Child {
    let mut run = bench.spawn(&["sync", "run", "Pair"]);
    until("the run has begun", || copied(bench) > 0);
    assert!(run.try_wait().unwrap().is_none(), "too short to overlap");
    run
}

/// How many files of `Pair` have arrived.
fn copied(bench: &Bench) -> usize {
    (0..20)
        .filter_map(|folder| std::fs::read_dir(bench.path(&format!("two/{folder}"))).ok())
        .flatten()
        .filter(|entry| {
            entry
                .as_ref()
                .is_ok_and(|entry| entry.path().extension().is_some_and(|end| end == "bin"))
        })
        .count()
}

fn history(bench: &Bench) -> Vec<Value> {
    let found = bench
        .run(&["sync", "history", "Pair", "--json"])
        .ok()
        .json();
    let runs = if found.is_array() {
        &found
    } else {
        &found["runs"]
    };
    runs.as_array().unwrap().clone()
}

fn signal(process: u32, signal: Signal) {
    let process = Pid::from_raw(i32::try_from(process).unwrap()).unwrap();
    rustix::process::kill_process(process, signal).unwrap();
}

fn log(bench: &Bench) -> String {
    std::fs::read_to_string(bench.path("data/logs/ferry.log")).unwrap()
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The version that the built `ferry` says it is.
fn version(bench: &Bench) -> String {
    let status = bench.run(&["daemon", "status", "--json"]).ok().json();
    status["version"].as_str().unwrap().to_owned()
}

async fn connect(bench: &Bench) -> Connection {
    let version = version(bench);
    let socket = bench.socket().unwrap();
    ferry_wire::connect(&socket, &version).await.unwrap().1
}

fn call(bench: &Bench, args: &[&str]) -> ToDaemon {
    let variable = |name: &str, value: String| (name.to_owned(), value.into());
    ToDaemon::Run(CallRequest {
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        folder: Some(bench.dir.path().to_string_lossy().into_owned()),
        terminal: false,
        variables: [
            variable("FERRY_DATA_DIR", bench.text("data")),
            variable("HOME", bench.text("home")),
        ]
        .into(),
    })
}

#[test]
fn many_processes_at_once_are_carried_out_by_one_daemon() {
    let bench = with_a_daemon();
    add_a_sync(&bench, 100);
    let mut all = Vec::new();
    for index in 0..20 {
        all.push(bench.spawn(&["location", "add", &format!("L{index}"), "l", "--create"]));
        if index % 4 == 0 {
            all.push(bench.spawn(&["sync", "run", "Pair"]));
        }
        all.push(bench.spawn(&["ls", "One:", "--json"]));
    }
    for child in all {
        Bench::finish(child.wait_with_output().unwrap()).ok();
    }
    assert_eq!(copied(&bench), 100);
    let runs = history(&bench);
    assert_eq!(runs.len(), 5);
    assert!(runs.iter().all(|run| run["result"] == "done"), "{runs:#?}");
    let locations = bench.run(&["location", "list", "--json"]).ok().json();
    assert_eq!(locations.as_array().unwrap().len(), 22);
}

/// Whoever wins, nothing fails: a command that meets the daemon while it
/// starts is carried out by it.
#[test]
fn daemons_and_commands_started_at_the_same_moment_all_succeed() {
    let bench = Bench::new();
    let mut all = Vec::new();
    for index in 0..6 {
        all.push(bench.spawn(&["daemon", "start", "--wait", "60"]));
        for more in 0..3 {
            let name = format!("L{index}-{more}");
            all.push(bench.spawn(&["location", "add", &name, "l", "--create", "--wait", "60"]));
        }
    }
    let ended: Vec<_> = all
        .into_iter()
        .map(|child| Bench::finish(child.wait_with_output().unwrap()))
        .collect();
    let locations = bench.run(&["location", "list", "--json"]).ok().json();
    bench.run(&["daemon", "status"]).ok();
    bench.run(&["daemon", "stop"]).ok();
    for ran in ended {
        ran.ok();
    }
    assert_eq!(locations.as_array().unwrap().len(), 18);
}

#[test]
fn a_daemon_is_started_asked_after_restarted_and_stopped() {
    let bench = Bench::new();
    bench.run(&["daemon", "status"]).fails(25);
    bench.run(&["daemon", "stop"]).ok();
    let first = bench.run(&["daemon", "start", "--json"]).ok().json();
    assert_eq!(first["started_by"], "start");
    let again = bench.run(&["daemon", "start", "--json"]).ok().json();
    assert_eq!(first["pid"], again["pid"]);
    let second = bench.run(&["daemon", "run"]).fails(12);
    assert!(second.err.contains("running already"), "{}", second.err);
    bench.run(&["location", "add", "A", "a", "--create"]).ok();
    let next = bench.run(&["daemon", "restart", "--json"]).ok().json();
    assert_ne!(first["pid"], next["pid"]);
    assert!(bench.run(&["ls", "A:"]).ok().err.is_empty());
    let socket = bench.socket().unwrap();
    bench.run(&["daemon", "stop"]).ok();
    assert!(!socket.exists());
    bench.run(&["daemon", "status", "--json"]).fails(25);
    assert!(
        bench
            .run(&["daemon", "log"])
            .ok()
            .out
            .contains("location add: ended")
    );
    let install = bench.run(&["daemon", "install", "--json"]).fails(8);
    assert_eq!(install.error()["code"], "cli.daemon.not-built");
    // Alone again, with the same data.
    bench.run(&["ls", "A:"]).ok();
}

#[test]
fn a_daemon_killed_during_a_run_leaves_nothing_to_clean_up() {
    let mut bench = with_a_daemon();
    add_a_sync(&bench, 400);
    let run = begin_a_run(&bench);
    let killed = bench.daemon.take().unwrap();
    signal(killed.0.id(), Signal::KILL);
    drop(killed);
    let run = Bench::finish(run.wait_with_output().unwrap()).fails(1);
    assert!(run.err.contains("cli.daemon.lost"), "{}", run.err);
    // Its socket and its name are still there. Neither is believed.
    assert!(bench.socket().is_some_and(|socket| socket.exists()));
    bench.run(&["daemon", "status"]).fails(25);

    bench.start_daemon();
    bench.run(&["sync", "run", "Pair"]).ok();
    assert_eq!(copied(&bench), 400);
    let runs = history(&bench);
    assert_eq!(runs[0]["result"], "done");
    assert_eq!(runs[1]["error_code"], "interrupted", "{runs:#?}");
}

/// P4, at many moments: while the run is compared, copies, and ends.
#[test]
fn a_daemon_killed_again_and_again_still_brings_everything_over() {
    let mut bench = with_a_daemon();
    add_a_sync(&bench, 200);
    for delay in [0, 5, 15, 40, 80, 150, 300, 600] {
        let run = bench.spawn(&["sync", "run", "Pair"]);
        std::thread::sleep(Duration::from_millis(delay));
        drop(bench.daemon.take());
        let run = Bench::finish(run.wait_with_output().unwrap());
        // Done by the daemon, or alone when it had not begun; or cut off.
        assert!(
            run.status == 0 || run.err.contains("cli.daemon.lost"),
            "{}: {}",
            run.status,
            run.err
        );
        bench.start_daemon();
        bench.run(&["daemon", "status"]).ok();
    }
    bench.run(&["sync", "run", "Pair"]).ok();
    assert_eq!(copied(&bench), 200);
    for index in 0..200 {
        let name = format!("{}/{index}.bin", index % 20);
        assert_eq!(
            std::fs::read(bench.path("one").join(&name)).unwrap(),
            std::fs::read(bench.path("two").join(&name)).unwrap(),
        );
    }
    let names = |folder: &str| {
        let list = bench.run(&["ls", &format!("{folder}:0"), "--json"]).ok();
        list.json()["entries"].as_array().unwrap().len()
    };
    assert_eq!(names("One"), names("Two"), "nothing is left lying about");
}

#[test]
fn a_run_goes_on_when_its_terminal_closes_and_stops_at_ctrl_c() {
    let bench = with_a_daemon();
    add_a_sync(&bench, 300);
    let mut run = begin_a_run(&bench);
    run.kill().unwrap();
    run.wait().unwrap();
    until("the run ends by itself", || copied(&bench) == 300);
    until("the run is done", || history(&bench)[0]["result"] == "done");

    // The same work once more, and Ctrl-C this time.
    std::fs::remove_dir_all(bench.path("one")).unwrap();
    let content = vec![8_u8; 64 * 1024];
    for index in 0..400 {
        bench.write(&format!("one/{}/new{index}.bin", index % 20), &content);
    }
    interrupted(&bench, 700);
}

/// Alone, Ctrl-C does the same.
#[test]
fn ctrl_c_stops_a_run_cleanly_without_a_daemon_too() {
    let bench = Bench::new();
    add_a_sync(&bench, 400);
    interrupted(&bench, 400);
}

fn interrupted(bench: &Bench, at_most: usize) {
    let before = copied(bench);
    let run = bench.spawn(&["sync", "run", "Pair", "--yes"]);
    until("it copies", || copied(bench) > before);
    signal(run.id(), Signal::INT);
    let asked = Instant::now();
    let run = Bench::finish(run.wait_with_output().unwrap()).fails(130);
    assert!(asked.elapsed() < Duration::from_secs(20));
    assert!(run.err.is_empty(), "a person knows why: {}", run.err);
    assert!(copied(bench) < at_most, "it was over before it was stopped");
    // It was ended, not left behind for the next start to find.
    until("the run has ended", || {
        history(bench)[0]["ended_ms"].is_number()
    });
    assert_ne!(history(bench)[0]["error_code"], "interrupted");
    bench.run(&["sync", "run", "Pair", "--yes"]).ok();
    assert_eq!(history(bench)[0]["result"], "done");
}

#[test]
fn stopping_the_daemon_ends_a_run_and_says_why() {
    let bench = with_a_daemon();
    add_a_sync(&bench, 400);
    let run = begin_a_run(&bench);
    bench.run(&["daemon", "stop"]).ok();
    bench.run(&["daemon", "status"]).fails(25);
    let run = Bench::finish(run.wait_with_output().unwrap()).fails(130);
    assert!(run.err.contains("cli.daemon.stopped"), "{}", run.err);
    bench.run(&["sync", "run", "Pair"]).ok();
    assert_eq!(copied(&bench), 400);
    let runs = history(&bench);
    assert_ne!(runs[1]["error_code"], "interrupted", "{runs:#?}");
}

#[test]
fn a_signal_stops_the_daemon_as_stop_does() {
    for how in [Signal::TERM, Signal::INT, Signal::HUP] {
        let mut bench = with_a_daemon();
        let socket = bench.socket().unwrap();
        let mut daemon = bench.daemon.take().unwrap();
        signal(daemon.0.id(), how);
        assert!(daemon.0.wait().unwrap().success(), "{how:?}");
        assert!(!socket.exists() && bench.socket().is_none());
    }
}

#[tokio::test]
async fn another_version_may_only_stop_the_daemon() {
    let mut bench = with_a_daemon();
    let socket = bench.socket().unwrap();
    let meet = async || match ferry_wire::connect(&socket, "0.0.1").await {
        Err(ConnectError::OtherVersion(other)) => *other,
        other => panic!("{other:?}"),
    };
    let (info, mut connection) = meet().await;
    assert_eq!(info.protocol, PROTOCOL);
    connection
        .send(&call(&bench, &["location", "add", "X", "x", "--create"]))
        .await
        .unwrap();
    assert!(matches!(
        connection.next().await.unwrap(),
        Some(FromDaemon::Refused { .. })
    ));
    assert!(!bench.path("x").exists());
    meet().await.1.shut_down().await.unwrap();
    assert!(bench.daemon.take().unwrap().0.wait().unwrap().success());
}

/// A daemon that is not this version, as far as this version can see it.
fn pretend(bench: &Bench) -> std::thread::JoinHandle<Vec<String>> {
    let socket = bench.path("s");
    let listener = UnixListener::bind(&socket).unwrap();
    std::fs::create_dir_all(bench.path("data")).unwrap();
    let said = serde_json::json!({
        "pid": 1, "what": "ferry daemon", "since_ms": 0, "version": "9.9.9", "socket": socket,
    });
    std::fs::write(bench.path("data/ferry.lock"), said.to_string()).unwrap();
    std::thread::spawn(move || {
        let mut heard = Vec::new();
        loop {
            let (mut stream, _) = listener.accept().unwrap();
            read_raw(&mut stream);
            let info = DaemonInfo {
                version: "9.9.9".to_owned(),
                protocol: 99,
                pid: 1,
                started_ms: 0,
                started_by: "start".to_owned(),
                data_dir: String::new(),
                secrets: "file".to_owned(),
            };
            let hello = serde_json::to_vec(&FromDaemon::OtherVersion(info)).unwrap();
            write_raw(&mut stream, &hello);
            let next = read_raw(&mut stream);
            heard.push(next.clone());
            if next.contains("shutdown") {
                return heard;
            }
        }
    })
}

fn write_raw(stream: &mut UnixStream, body: &[u8]) {
    let length = u32::try_from(body.len()).unwrap().to_be_bytes();
    stream.write_all(&length).unwrap();
    stream.write_all(body).unwrap();
}

/// A frame, or nothing when the connection ended.
fn read_raw(stream: &mut UnixStream) -> String {
    let mut length = [0; 4];
    if stream.read_exact(&mut length).is_err() {
        return String::new();
    }
    let mut body = vec![0; usize::try_from(u32::from_be_bytes(length)).unwrap()];
    stream.read_exact(&mut body).unwrap();
    String::from_utf8(body).unwrap()
}

#[test]
fn a_command_that_meets_another_version_does_nothing_and_offers_the_way_out() {
    let bench = Bench::new();
    let other = pretend(&bench);
    let refused = bench.run(&["location", "list", "--json"]).fails(12).error();
    assert_eq!(refused["code"], "cli.daemon.other-version");
    let words = refused["message"].as_str().unwrap();
    assert!(words.contains("9.9.9"), "{words}");
    let refused = bench.run(&["location", "list"]).fails(12);
    assert!(
        refused.err.contains("ferry daemon restart"),
        "{}",
        refused.err
    );
    let status = bench.run(&["daemon", "status", "--json"]).ok().json();
    assert_eq!(status["same_version"], false);
    bench.run(&["daemon", "stop"]).ok();
    let heard = other.join().unwrap();
    assert!(!heard.iter().any(|said| said.contains("run")), "{heard:?}");
}

#[tokio::test]
async fn a_watcher_sees_every_sync_what_it_needs_and_how_far_it_is() {
    let bench = with_a_daemon();
    add_a_sync(&bench, 200);
    let mut watching = connect(&bench).await.watch().await.unwrap();
    let pair =
        |state: &ferry_wire::State| -> SyncState { state.syncs.values().next().unwrap().clone() };
    let first = pair(watching.next().await.unwrap().unwrap());
    assert_eq!((first.name.as_str(), first.last_run), ("Pair", None));
    let mut run = bench.spawn(&["sync", "run", "Pair"]);
    let (mut running, mut counted) = (false, false);
    let done = loop {
        let now = tokio::time::timeout(Duration::from_secs(60), watching.next())
            .await
            .unwrap();
        let now = pair(now.unwrap().unwrap());
        running |= now.standing == "running";
        counted |= now
            .progress
            .as_ref()
            .is_some_and(|progress| progress.items_done > 0 && progress.bytes_total > 0);
        if now.last_run.is_some() && now.progress.is_none() {
            break now;
        }
    };
    run.wait().unwrap();
    assert!(running && counted);
    let last = done.last_run.unwrap();
    assert_eq!((last.result.as_deref(), last.files), (Some("done"), 200));
    assert!(done.needs.is_empty(), "{:?}", done.needs);

    // Everything gone from the first folder: a person has to say so.
    std::fs::remove_dir_all(bench.path("one")).unwrap();
    std::fs::create_dir(bench.path("one")).unwrap();
    bench.run(&["sync", "run", "Pair"]).fails(21);
    loop {
        let now = tokio::time::timeout(Duration::from_secs(60), watching.next())
            .await
            .expect("no need was shown");
        let now = pair(now.unwrap().unwrap());
        if let Some(need) = now.needs.first() {
            assert_eq!(need.kind, "approval");
            assert_eq!(need.command, ["sync", "plan", "Pair"]);
            assert_eq!(now.standing, "needs_approval");
            break;
        }
    }
    assert_eq!(copied(&bench), 200, "nothing was removed");
    bench.run(&["daemon", "stop"]).ok();
    while watching.next().await.unwrap().is_some() {}
}

/// Somebody who watches and does not read holds nobody up, and is sent the
/// newest state and not every one before it.
#[tokio::test]
async fn a_slow_reader_holds_nobody_up_and_gets_the_newest() {
    let bench = with_a_daemon();
    for index in 0..60 {
        let name = format!("L{index}{}", "x".repeat(60));
        bench.run(&["location", "add", &name, "l", "--create"]).ok();
    }
    add_a_sync(&bench, 1);
    let mut slow = connect(&bench).await;
    slow.send(&ToDaemon::Watch).await.unwrap();
    let mut changes = 0;
    for round in 0..40 {
        let name = format!("Pair {round}{}", "y".repeat(200));
        let id = "1";
        bench.run(&["sync", "set", id, "--name", &name]).ok();
        changes += 1;
    }
    // A reader of output that stops in the middle, too.
    let large = vec![1_u8; 12 << 20];
    bench.write("one/large", &large);
    let mut stuck = bench
        .command(&["cat", "One:large"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let asked = Instant::now();
    bench.run(&["sync", "run", "1"]).ok();
    assert!(asked.elapsed() < Duration::from_secs(20));
    assert!(stuck.try_wait().unwrap().is_none(), "nobody read it");
    let mut whole = Vec::new();
    stuck
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut whole)
        .unwrap();
    assert!(stuck.wait().unwrap().success() && whole == large);

    let mut state = ferry_wire::State::default();
    let mut messages = 0;
    while let Ok(next) = tokio::time::timeout(Duration::from_secs(1), slow.next()).await {
        let Some(FromDaemon::State(part)) = next.unwrap() else {
            panic!("something else");
        };
        messages += 1;
        state.apply(part);
    }
    let last = state.syncs.values().next().unwrap();
    assert!(last.name.starts_with("Pair 39"), "{}", last.name);
    assert!(last.last_run.is_some());
    assert!(messages <= changes + 20, "{messages}");
}

#[test]
fn what_is_not_a_message_is_refused_and_harms_nobody() {
    let bench = with_a_daemon();
    let socket = bench.socket().unwrap();
    let hello = format!(
        r#"{{"hello":{{"version":"{}","protocol":{PROTOCOL}}}}}"#,
        version(&bench)
    );
    let secret = "a-secret-nobody-may-log";
    // (after a hello, the bytes)
    let wrong: Vec<(bool, Vec<u8>)> = vec![
        (false, b"GET / HTTP/1.1\r\n\r\n".to_vec()),
        (false, vec![0xff; 4096]),
        (false, vec![0; 4]),
        (false, [&100_u32.to_be_bytes()[..], b"cut"].concat()),
        (true, u32::MAX.to_be_bytes().to_vec()),
        (true, (2_u32 << 20).to_be_bytes().to_vec()),
        (true, {
            let body = format!(r#"{{"run":{{"args":"{secret}"}}}}"#);
            let length = u32::try_from(body.len()).unwrap().to_be_bytes();
            [&length[..], body.as_bytes()].concat()
        }),
        (true, {
            let body = "[".repeat(50_000);
            let length = u32::try_from(body.len()).unwrap().to_be_bytes();
            [&length[..], body.as_bytes()].concat()
        }),
    ];
    for (greet, bytes) in &wrong {
        let mut stream = UnixStream::connect(&socket).unwrap();
        if *greet {
            write_raw(&mut stream, hello.as_bytes());
            assert!(read_raw(&mut stream).contains("hello"));
        }
        // It may be refused before all of it has been sent.
        let _ = stream.write_all(bytes);
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
        assert!(!String::from_utf8_lossy(&rest).contains(secret));
    }
    // Connections that say nothing take nothing away.
    let _silent: Vec<UnixStream> = (0..50)
        .map(|_| UnixStream::connect(&socket).unwrap())
        .collect();
    bench.run(&["location", "list"]).ok();
    let log = log(&bench);
    assert!(log.contains("a connection was closed"), "{log}");
    assert!(!log.contains(secret));
}

#[tokio::test]
async fn a_daemon_is_not_asked_about_daemons() {
    let bench = with_a_daemon();
    let mut connection = connect(&bench).await;
    connection
        .send(&call(&bench, &["daemon", "stop"]))
        .await
        .unwrap();
    let status = loop {
        match connection.next().await.unwrap() {
            Some(FromDaemon::Exit { status }) => break status,
            Some(_) => {}
            None => panic!("no end"),
        }
    };
    assert_eq!(status, 2);
    bench.run(&["daemon", "status"]).ok();
}

#[tokio::test]
async fn the_folder_and_the_socket_are_the_owners_alone_and_no_secret_is_shown() {
    let bench = with_a_daemon();
    let socket = bench.socket().unwrap();
    assert_eq!(mode(&socket), 0o600);
    assert_eq!(mode(socket.parent().unwrap()), 0o700);
    assert_eq!(mode(&bench.path("data")), 0o700);
    assert_eq!(mode(&bench.path("data/ferry.lock")), 0o600);

    add_a_sync(&bench, 1);
    let token = "token-nobody-may-see";
    bench
        .with_password(PASSWORD, &["vault", "create", "V", "--in", "One:vault"])
        .ok();
    bench
        .with_stdin(
            &format!("{PASSWORD}\n"),
            &["vault", "unlock", "V", "--keep", "--password-stdin"],
        )
        .ok();
    bench
        .with_password(
            PASSWORD,
            &[
                "sync", "add", "Secret", "--on", "manual", "--hub", "V", "--to", "Two:v",
            ],
        )
        .ok();
    bench.with_password(PASSWORD, &["sync", "run", "Secret"]);
    bench.with_password("the wrong one entirely", &["sync", "run", "Secret"]);
    bench.with_stdin(
        &format!("{token}\n"),
        &[
            "connection",
            "add",
            "nas",
            "--kind",
            "smb",
            "--host",
            "127.0.0.1",
            "--port",
            "1",
            "--user",
            "me",
            "--password-stdin",
            "--force",
        ],
    );
    let mut watching = connect(&bench).await.watch().await.unwrap();
    let state = serde_json::to_string(watching.next().await.unwrap().unwrap()).unwrap();
    assert!(state.contains("Secret"));
    let lock = std::fs::read_to_string(bench.path("data/ferry.lock")).unwrap();
    for shown in [&state, &lock, &log(&bench)] {
        for secret in [PASSWORD, token, "the wrong one entirely"] {
            assert!(!shown.contains(secret), "{secret} in {shown}");
        }
    }
}

/// The password one command was given is not there for the next.
#[test]
fn a_vault_is_locked_again_when_the_last_command_that_uses_it_ends() {
    let bench = with_a_daemon();
    bench.run(&["location", "add", "A", "a", "--create"]).ok();
    bench
        .with_password(PASSWORD, &["vault", "create", "V", "--in", "A:v"])
        .ok();
    let file = bench.write("plain/a.txt", b"inside");
    bench.with_password(PASSWORD, &["put", &file, "V:"]).ok();
    bench.run(&["cat", "V:a.txt"]).fails(11);
    // One that holds it open, and one that comes and goes meanwhile.
    let mut playing = bench
        .command(&["play-url", "V:a.txt"])
        .env("FERRY_VAULT_PASSWORD", PASSWORD)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(playing.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    bench.with_password(PASSWORD, &["cat", "V:a.txt"]).ok();
    let vault = |bench: &Bench| bench.run(&["vault", "info", "V", "--json"]).ok().json();
    assert_eq!(vault(&bench)["unlocked"], true);
    playing.kill().unwrap();
    playing.wait().unwrap();
    until("it locks", || vault(&bench)["unlocked"] == false);
    bench.run(&["cat", "V:a.txt"]).fails(11);
}

/// Standard input belongs to whoever reads it. A command that does not must
/// leave it, or `while read` ends after one line.
#[test]
fn a_command_that_does_not_read_its_input_leaves_it() {
    let bench = with_a_daemon();
    bench.run(&["location", "add", "A", "a", "--create"]).ok();
    let script = bench.write(
        "loop.sh",
        b"while read -r line; do \"$1\" ls A: > /dev/null; echo \"$line\"; done\n",
    );
    let mut shell = std::process::Command::new("bash")
        .args([&script, env!("CARGO_BIN_EXE_ferry")])
        .env("FERRY_DATA_DIR", bench.path("data"))
        .env("FERRY_SECRETS", "file")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    shell
        .stdin
        .take()
        .unwrap()
        .write_all(b"one\ntwo\nthree\n")
        .unwrap();
    let out = shell.wait_with_output().unwrap().stdout;
    assert_eq!(String::from_utf8_lossy(&out), "one\ntwo\nthree\n");
}

/// A whole file through a pipe into a vault, in one command.
#[test]
fn a_large_input_and_a_large_output_arrive_whole() {
    let bench = with_a_daemon();
    bench.run(&["location", "add", "A", "a", "--create"]).ok();
    let content: String = (0..400_000).map(|n| format!("{n:07}\n")).collect();
    bench.with_stdin(&content, &["save", "A:large"]).ok();
    assert!(bench.run(&["cat", "A:large"]).ok().out == content);
}

#[test]
fn a_command_that_names_another_secret_store_is_told_so() {
    let bench = with_a_daemon();
    let other = bench.run(&["location", "list", "--secrets", "memory"]);
    let other = other.fails(2);
    assert!(
        other.err.contains("keeps secrets in 'file'"),
        "{}",
        other.err
    );
    // One that names none uses the daemon's.
    let mut command = bench.command(&["location", "list"]);
    command.env_remove("FERRY_SECRETS");
    Bench::finish(command.output().unwrap()).ok();
}

/// Gives a command at a terminal of its own, answers its question, and
/// returns all that was shown and the exit status. `script` is the system's
/// own tool that gives a command a terminal; `None` where there is none.
fn at_a_terminal(
    bench: &Bench,
    args: &[&str],
    question: &str,
    answer: &str,
) -> Option<(String, i32)> {
    let ferry = env!("CARGO_BIN_EXE_ferry");
    let mut script = std::process::Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null", ferry]).args(args);
    } else {
        script.args([
            "-qec",
            &format!("'{ferry}' {}", args.join(" ")),
            "/dev/null",
        ]);
    }
    let started = script
        .env_remove("FERRY_VAULT_PASSWORD")
        .env("FERRY_DATA_DIR", bench.path("data"))
        .env("FERRY_SECRETS", "file")
        .env("HOME", bench.path("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut script) = started else {
        eprintln!("\n*** SKIPPED the question at a terminal: there is no 'script' here ***\n");
        return None;
    };
    let mut out = script.stdout.take().unwrap();
    let mut shown = Vec::new();
    let mut piece = [0; 1024];
    while !String::from_utf8_lossy(&shown).contains(question) {
        let read = out.read(&mut piece).unwrap();
        assert!(read > 0, "never asked: {}", String::from_utf8_lossy(&shown));
        shown.extend_from_slice(&piece[..read]);
    }
    // Echo is off a moment after a hidden question is written.
    std::thread::sleep(Duration::from_millis(300));
    let mut keys = script.stdin.take().unwrap();
    keys.write_all(format!("{answer}\n").as_bytes()).unwrap();
    keys.flush().unwrap();
    out.read_to_end(&mut shown).unwrap();
    drop(keys);
    let status = script.wait().unwrap().code().unwrap();
    Some((String::from_utf8_lossy(&shown).into_owned(), status))
}

/// The question is asked at the terminal of whoever gave the command, and
/// what they type does not appear.
#[test]
fn a_hidden_question_is_asked_at_the_callers_terminal() {
    for daemon in [false, true] {
        let mut bench = Bench::new();
        bench.run(&["location", "add", "A", "a", "--create"]).ok();
        bench
            .with_password(PASSWORD, &["vault", "create", "V", "--in", "A:v"])
            .ok();
        let file = bench.write("plain/a.txt", b"what is inside\n");
        bench.with_password(PASSWORD, &["put", &file, "V:"]).ok();
        if daemon {
            bench.start_daemon();
        }
        let Some((shown, _)) = at_a_terminal(&bench, &["cat", "V:a.txt"], "assword", PASSWORD)
        else {
            return;
        };
        assert!(shown.contains("what is inside"), "{daemon}: {shown}");
        assert!(!shown.contains(PASSWORD), "{daemon}: {shown}");
    }
}

/// At a terminal the daemon of another version is not the end: one yes
/// restarts it, and the command goes on. Anything else does nothing.
#[test]
fn a_yes_restarts_a_daemon_of_another_version_and_the_command_goes_on() {
    let bench = Bench::new();
    bench
        .run(&["location", "add", "Here", "a", "--create"])
        .ok();
    let other = pretend(&bench);
    for answer in ["", "n", "what?"] {
        let list = ["location", "list"];
        let Some((shown, status)) = at_a_terminal(&bench, &list, "[y/N]", answer) else {
            bench.run(&["daemon", "stop"]).ok();
            other.join().unwrap();
            return;
        };
        assert_eq!(status, 12, "{shown}");
        assert!(
            shown.contains("9.9.9") && !shown.contains("Here"),
            "{shown}"
        );
    }
    let (shown, status) = at_a_terminal(&bench, &["location", "list"], "[y/N]", "y").unwrap();
    assert_eq!(status, 0, "{shown}");
    assert!(shown.contains("Here"), "{shown}");
    other.join().unwrap();
    let now = bench.run(&["daemon", "status", "--json"]).ok().json();
    assert_eq!(now["same_version"], true);
    assert_eq!(now["started_by"], "start");
    bench.run(&["daemon", "stop"]).ok();
}

/// `log --follow` shows whole lines as they come, also after the log has
/// begun a new file, until it is interrupted.
#[test]
fn the_log_is_followed_line_by_line_and_into_a_new_file() {
    let bench = Bench::new();
    bench.run(&["location", "list"]).ok();
    let file = bench.path("data/logs/ferry.log");
    std::fs::write(&file, "one\ntwo\nthree\nhal").unwrap();
    let args = ["daemon", "log", "--follow", "--lines", "3"];
    let mut follow = common::Daemon(bench.spawn(&args));
    let mut lines = BufReader::new(follow.0.stdout.take().unwrap()).lines();
    let mut next = || lines.next().unwrap().unwrap();
    assert_eq!([next(), next(), next()], ["one", "two", "three"]);
    // Half a line is shown when it is whole, and once.
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .unwrap();
    std::thread::sleep(Duration::from_millis(700));
    log.write_all(b"f a line\nmore\n").unwrap();
    assert_eq!((next(), next()), ("half a line".into(), "more".into()));
    std::fs::rename(&file, bench.path("data/logs/ferry.1.log")).unwrap();
    std::fs::write(&file, "new\n").unwrap();
    assert_eq!(next(), "new");
    signal(follow.0.id(), Signal::INT);
    assert!(!follow.0.wait().unwrap().success());
}
