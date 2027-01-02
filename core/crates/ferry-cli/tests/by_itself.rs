//! Syncs that run with nobody there, with the built `ferry` and its daemon
//! (SPEC §28.6, §28.8, §28.9): watching, pauses, `status` and `why`.

// What a test skips it says on standard error.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;
#[path = "../../ferry-config/tests/dav/mod.rs"]
mod dav;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{Bench, until};
use serde_json::Value;

/// A new installation with folders in its home and this setup in use.
fn bench(folders: &[&str], setup: &str) -> Bench {
    let bench = Bench::new();
    for folder in folders {
        std::fs::create_dir_all(bench.path("home").join(folder)).unwrap();
    }
    bench.write("data/ferry.toml", setup.as_bytes());
    bench.run(&["config", "apply", "--yes"]).ok();
    bench
}

fn two(folders: &str, when: &str) -> String {
    format!("[sync.Papers]\nfolders = [{folders}]\nmode = \"two-way\"\nwhen = [{when}]\n")
}

/// Every file under a folder, with what is in it. Ferry's own are left out.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(at).unwrap().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(folder).unwrap();
                let content = std::fs::read(&path).unwrap();
                found.insert(name.to_string_lossy().into_owned(), content);
            }
        }
    }
    found
}

/// How the only sync is, by `ferry status`.
fn sync_now(bench: &Bench) -> Value {
    bench.run(&["status", "--json"]).json()["syncs"][0].clone()
}

fn runs(bench: &Bench) -> usize {
    let all = bench.run(&["sync", "history", "Papers", "--json"]).ok();
    let all = all.json();
    let list = all["runs"].as_array().or(all.as_array()).unwrap();
    list.len()
}

#[test]
fn a_change_reaches_a_server_in_under_ten_seconds_and_starts_one_run() {
    let server = tempfile::tempdir().unwrap();
    std::fs::create_dir(server.path().join("papers")).unwrap();
    let dav = dav::Dav::new(server.path());
    let setup = format!(
        "[connection.NAS]\nkind = \"webdav\"\naddress = \"{}\"\n\n{}",
        dav.url("papers"),
        two("\"~/a\", \"NAS:\"", "\"change\", \"every 15 minutes\"")
    );
    let mut bench = bench(&["a/deep/er"], &setup);
    bench.start_daemon();
    until("its first run", || {
        sync_now(&bench)["last_run"]["result"] == "done"
    });
    until("rest", || sync_now(&bench)["standing"] != "running");
    std::thread::sleep(Duration::from_secs(2));
    let before = runs(&bench);

    let saved = Instant::now();
    bench.write("home/a/deep/er/letter.txt", b"Dear Sam");
    let there = server.path().join("papers/deep/er/letter.txt");
    until("the server has it", || there.exists());
    let took = saved.elapsed();
    assert!(took < Duration::from_secs(10), "{took:?}");

    // What the run wrote, on either side, starts no other.
    std::thread::sleep(Duration::from_secs(9));
    assert_eq!(runs(&bench), before + 1);

    // The server goes away: the sync waits, needs nobody, loses nothing,
    // and the change goes there once it answers.
    dav.set_away(true);
    bench.write("home/a/second.txt", b"2");
    until("it waits", || sync_now(&bench)["standing"] == "waiting");
    let status = bench.run(&["status"]).ok();
    assert!(status.out.starts_with("1 waiting "), "{}", status.out);
    assert_eq!(bench.run(&["status", "--short"]).ok().out, "");
    assert_eq!(files(&bench.path("home/a")).len(), 2);
    dav.set_away(false);
    bench.run(&["sync", "run", "Papers"]).ok();
    assert!(server.path().join("papers/second.txt").exists());
}

/// What a first run writes is told as hundreds of changes at once. They are
/// its own, and start no second run.
#[test]
fn a_first_run_of_many_files_is_the_only_one() {
    let mut bench = bench(&["a", "b"], &two("\"~/a\", \"~/b\"", "\"change\""));
    for index in 0..700 {
        bench.write(&format!("home/a/{index}/deep/file.txt"), b"words");
    }
    bench.start_daemon();
    until("its first run", || {
        sync_now(&bench)["last_run"]["result"] == "done"
    });
    assert_eq!(files(&bench.path("home/b")).len(), 700);
    std::thread::sleep(Duration::from_secs(12));
    assert_eq!(runs(&bench), 1);
    // And a change of somebody's own still does.
    bench.write("home/b/9/deep/file.txt", b"other words");
    until("the other folder has it", || {
        // Between the old one's way to the trash and the new one there is
        // none for a moment.
        std::fs::read(bench.path("home/a/9/deep/file.txt")).is_ok_and(|is| is == b"other words")
    });
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(runs(&bench), 2);
}

/// The first folder, and then the second, becomes another one that is
/// empty. However often the daemon tries, nobody loses a file.
#[test]
fn a_folder_changed_in_the_file_is_never_taken_for_deletions_by_the_daemon() {
    for first in [true, false] {
        let mut bench = bench(&["a", "b", "new"], &two("\"~/a\", \"~/b\"", "\"change\""));
        for index in 0..40 {
            bench.write(&format!("home/a/{index}.txt"), index.to_string().as_bytes());
        }
        bench.run(&["sync", "run", "Papers"]).ok();
        bench.run(&["sync", "run", "Papers"]).ok();
        let (a, b) = (files(&bench.path("home/a")), files(&bench.path("home/b")));
        assert_eq!((a.len(), &a), (40, &b));

        bench.start_daemon();
        let folders = if first {
            "\"~/new\", \"~/b\""
        } else {
            "\"~/a\", \"~/new\""
        };
        bench.write("data/ferry.toml", two(folders, "\"change\"").as_bytes());
        let uses_it = || {
            bench
                .run(&["sync", "show", "Papers", "--json"])
                .out
                .contains("new")
        };
        until("the file is used", uses_it);
        // Something changes every time, and the daemon starts anew.
        for round in 0..3 {
            let (side, new) = if first { ("b", "new") } else { ("a", "new") };
            bench.write(&format!("home/{side}/more{round}.txt"), b"more");
            bench.write(&format!("home/{new}/other{round}.txt"), b"other");
            std::thread::sleep(Duration::from_secs(7));
            bench.daemon = None;
            bench.start_daemon();
        }
        for (side, before) in [("a", &a), ("b", &b)] {
            let now = files(&bench.path("home").join(side));
            for (name, content) in before {
                assert_eq!(now.get(name), Some(content), "{side}/{name}, {first}");
            }
        }
        // It went on, or it asks: it is not simply stuck.
        let now = sync_now(&bench);
        let done = files(&bench.path("home/new")).len() > 40;
        assert!(done || now["standing"] == "needs_approval", "{now:#}");
    }
}

#[test]
fn a_pause_holds_over_a_restart_and_is_always_shown() {
    let mut bench = bench(&["a", "b"], &two("\"~/a\", \"~/b\"", "\"change\""));
    bench.start_daemon();
    bench.write("home/a/one.txt", b"1");
    until("the first file", || bench.path("home/b/one.txt").exists());

    let said = bench.run(&["pause", "Papers", "for", "2h"]).ok().out;
    assert!(said.contains("paused for 2 hours"), "{said}");
    bench.write("home/a/two.txt", b"2");
    std::thread::sleep(Duration::from_secs(7));
    assert!(!bench.path("home/b/two.txt").exists());
    let status = bench.run(&["status"]).ok().out;
    assert!(status.contains("Paused"), "{status}");
    assert!(status.contains("paused for another"), "{status}");

    bench.daemon = None;
    let alone = bench.run(&["status"]).fails(25).out;
    assert!(alone.contains("no daemon is running"), "{alone}");
    assert!(alone.contains("Paused"), "{alone}");
    assert_eq!(
        bench.run(&["status", "--short"]).fails(25).out,
        "ferry: no daemon\n"
    );
    bench.start_daemon();
    std::thread::sleep(Duration::from_secs(7));
    assert!(!bench.path("home/b/two.txt").exists());

    // All of them, and then one alone cannot go on.
    bench.run(&["pause"]).ok();
    bench.run(&["resume", "Papers"]).fails(2);
    bench.run(&["resume"]).ok();
    until("what was missed", || bench.path("home/b/two.txt").exists());
    bench.run(&["pause", "Papers", "for", "ever"]).fails(2);
    bench.run(&["pause", "Nothing"]).fails(5);
}

#[test]
fn status_puts_what_needs_somebody_first_with_its_exit_status() {
    let setup = two("\"~/a\", \"~/b\"", "\"by hand\"").replace("two-way", "mirror");
    let bench = bench(&["a", "b"], &setup);
    // Nothing that a daemon would have to do.
    bench.run(&["status"]).ok();
    bench.write("home/a/one.txt", b"1");
    bench.write("home/b/only here.txt", b"mine");
    bench.run(&["sync", "run", "Papers"]).fails(21);
    let status = bench.run(&["status"]).fails(21).out;
    assert!(status.contains("Needs approval"), "{status}");
    assert!(status.contains("ferry sync plan Papers"), "{status}");
    bench.run(&["sync", "approve", "Papers"]).fails(20);
    let status = bench.run(&["status"]).fails(20).out;
    assert!(status.starts_with("1 needs you "), "{status}");
    assert!(status.contains("1 conflict"), "{status}");
    assert!(status.contains("ferry sync conflicts Papers"), "{status}");
    assert_eq!(
        bench.run(&["status", "--short"]).fails(20).out,
        "ferry: 1 needs you\n"
    );
    let why = bench.run(&["why", "home/b/only here.txt"]).ok().out;
    assert!(why.contains("in conflict"), "{why}");

    // A mistake in the file: what was set up goes on, and it is said.
    bench.write("data/ferry.toml", b"[sinc.A]\n");
    let status = bench.run(&["status"]).fails(20).out;
    assert!(status.starts_with("2 need you "), "{status}");
    assert!(status.contains("Setup file"), "{status}");
}

/// SPEC §28.8: a file that fails once is taken by the next run; the same one
/// twice is somebody's to look at.
#[cfg(unix)]
#[test]
fn a_file_that_fails_in_two_runs_is_told_and_one_that_failed_once_is_not() {
    use std::os::unix::fs::PermissionsExt as _;
    let bench = bench(&["a", "b"], &two("\"~/a\", \"~/b\"", "\"by hand\""));
    let allow = |name: &str, mode: u32| {
        let file = bench.path(&format!("home/a/{name}"));
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    bench.write("home/a/first.txt", b"1");
    allow("first.txt", 0);
    if std::fs::read(bench.path("home/a/first.txt")).is_ok() {
        eprintln!("SKIPPED: this user may read everything (root)");
        return;
    }
    bench.run(&["sync", "run", "Papers"]).fails(20);
    bench.run(&["status"]).ok();
    assert_eq!(sync_now(&bench)["problems"], 1);

    // Another one the next time: each of them failed once.
    allow("first.txt", 0o600);
    bench.write("home/a/second.txt", b"1");
    allow("second.txt", 0);
    bench.run(&["sync", "run", "Papers"]).fails(20);
    bench.run(&["status"]).ok();

    bench.run(&["sync", "run", "Papers"]).fails(20);
    let status = bench.run(&["status"]).fails(20).out;
    assert!(status.starts_with("1 needs you "), "{status}");
    assert!(status.contains("1 file could not be copied"), "{status}");
    allow("second.txt", 0o600);
    bench.run(&["sync", "run", "Papers"]).ok();
    bench.run(&["status"]).ok();
}

#[test]
fn status_says_what_a_new_file_would_start() {
    let bench = Bench::new();
    for folder in ["home/a", "home/b"] {
        std::fs::create_dir_all(bench.path(folder)).unwrap();
    }
    let setup = two("\"~/a\", \"~/b\"", "\"change\"");
    bench.write("data/ferry.toml", setup.as_bytes());
    let status = bench.run(&["status"]).fails(20).out;
    assert!(status.contains("would start Papers"), "{status}");
    assert!(status.contains("ferry config apply --yes"), "{status}");
}

#[test]
fn why_names_the_rule_and_the_file_it_is_in() {
    let setup = format!(
        "{}skip = [\"*.tmp\"]\n",
        two("\"~/a\", \"~/b\"", "\"by hand\"")
    );
    let bench = bench(&["a/sub", "b"], &setup);
    bench.write("home/a/one.txt", b"1");
    bench.write("home/a/x.tmp", b"1");
    bench.write("home/a/sub/.syncignore", b"# mine\nsecret*\n");
    bench.write("home/a/sub/secret.txt", b"1");
    bench.run(&["sync", "run", "Papers"]).ok();
    let why = |path: &str| bench.run(&["why", path]).ok().out;

    let synced = why("home/a/one.txt");
    assert!(synced.starts_with("Synced by \"Papers\""), "{synced}");
    assert!(synced.contains("copied to"), "{synced}");
    let pattern = why("home/a/x.tmp");
    assert!(
        pattern.contains("pattern 1 of the sync, \"*.tmp\""),
        "{pattern}"
    );
    assert!(pattern.contains("ferry.toml"), "{pattern}");
    let line = why("home/a/sub/secret.txt");
    assert!(line.contains("line 2 of "), "{line}");
    assert!(
        line.contains("/home/a/sub/.syncignore, \"secret*\""),
        "{line}"
    );
    let none = why("plain");
    assert!(none.starts_with("No sync has plain"), "{none}");
}

const PASSWORD: &str = "correct horse battery staple";

/// A vault whose password is not kept: its sync waits after every start,
/// goes on as soon as somebody opens the vault, and the vault stays open.
#[test]
fn a_sync_into_a_vault_waits_for_the_person_who_opens_it() {
    let mut bench = bench(&["a", "disk"], "");
    let disk = bench.path("home/disk/v").to_string_lossy().into_owned();
    bench
        .with_password(PASSWORD, &["vault", "create", "V", "--in", &disk])
        .ok();
    let setup = std::fs::read_to_string(bench.path("data/ferry.toml")).unwrap();
    let setup = format!("{setup}\n{}", two("\"~/a\", \"V:\"", "\"change\""));
    bench.write("data/ferry.toml", setup.as_bytes());
    bench.run(&["config", "apply", "--yes"]).ok();
    bench.write("home/a/one.txt", b"1");
    bench.start_daemon();
    let waits = |bench: &Bench| sync_now(bench)["needs"][0]["kind"] == "vault";
    until("it waits for the vault", || waits(&bench));
    let status = bench.run(&["status"]);
    assert!(
        status.out.contains("ferry vault unlock V"),
        "{}",
        status.out
    );

    // A command that looks inside opens it for itself alone.
    bench.with_password(PASSWORD, &["ls", "V:"]).ok();
    bench.run(&["ls", "V:"]).fails(11);
    bench
        .with_password("wrong", &["vault", "unlock", "V"])
        .fails(3);
    bench.run(&["ls", "V:"]).fails(11);

    let said = bench
        .with_password(PASSWORD, &["vault", "unlock", "V"])
        .ok();
    assert!(said.out.contains("stays open"), "{}", said.out);
    let there = |bench: &Bench, name: &str| {
        let ran = bench.run(&["cat", &format!("V:{name}")]);
        ran.status == 0
    };
    until("its sync has run", || there(&bench, "one.txt"));
    // And again, with nobody there.
    bench.write("home/a/two.txt", b"2");
    until("the next one too", || there(&bench, "two.txt"));
    // A command that skips damaged files leaves it as it was.
    bench.run(&["ls", "V:", "--skip-unreadable"]).ok();
    bench.write("home/a/three.txt", b"3");
    until("and after that", || there(&bench, "three.txt"));
    // Nor is a run lost that came while such commands had the vault.
    bench.write("home/a/while.txt", b"w");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        bench.run(&["ls", "V:", "--skip-unreadable"]).ok();
    }
    until("what was held up", || there(&bench, "while.txt"));
    assert!(!files(&bench.path("home/disk")).is_empty());

    bench.run(&["vault", "lock", "V"]).ok();
    bench.run(&["ls", "V:"]).fails(11);
    bench
        .with_password(PASSWORD, &["vault", "unlock", "V"])
        .ok();
    bench.run(&["ls", "V:"]).ok();
    bench.run(&["daemon", "restart"]).ok();
    bench.run(&["ls", "V:"]).fails(11);

    // Kept, it is open after every start.
    bench.write("home/a/four.txt", b"4");
    until("it waits again", || waits(&bench));
    bench
        .with_password(PASSWORD, &["vault", "unlock", "V", "--keep"])
        .ok();
    until("what waited has run", || there(&bench, "four.txt"));
    bench.run(&["daemon", "restart"]).ok();
    bench.write("home/a/five.txt", b"5");
    until("after a restart", || there(&bench, "five.txt"));
    let setup = std::fs::read_to_string(bench.path("data/ferry.toml")).unwrap();
    assert!(setup.contains("unlock = \"stored\""), "{setup}");
    bench.run(&["daemon", "stop"]).ok();
}
