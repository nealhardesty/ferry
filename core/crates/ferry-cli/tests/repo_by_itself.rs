//! Repositories in the setup file, and synced with nobody there (SPEC
//! §28.7).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod git;

use std::path::Path;

use common::until;
use git::{Bench, Server, USER, git, read, write};

const WHO: [&str; 4] = ["--author", "Anna", "--email", "anna@example.invalid"];

fn setup(bench: &Bench) -> String {
    std::fs::read_to_string(bench.0.path("data/ferry.toml")).unwrap()
}

#[test]
fn a_repository_is_committed_and_sent_by_itself_and_stops_at_a_conflict() {
    let server = Server::start();
    server.commit("a.txt", "one\n");
    let mut bench = Bench(common::Bench::new());
    let repo = bench.json(&["repo", "clone", &server.url(), "--user", USER]);
    let root = Path::new(repo["path"].as_str().unwrap()).to_owned();
    let written = setup(&bench);
    assert!(written.contains("[repository.notes]"), "{written}");
    assert!(written.contains("\"by hand\""), "{written}");
    assert!(!written.contains("[location"), "{written}");
    bench.0.start_daemon();

    // Until it is given a time it is left alone.
    write(&root, "a.txt", "two\n");
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert_eq!(server.show("main:a.txt"), "one\n");

    // What changed before is found, and then each change once it rests.
    let when = ["--when", "change after 1 seconds, every 15 minutes"];
    bench.ok(&[&["repo", "set", "notes"][..], &when, &WHO].concat());
    let written = setup(&bench);
    assert!(written.contains("change after 1 seconds"), "{written}");
    until("the old change is sent", || {
        server.show("main:a.txt") == "two\n"
    });
    write(&root, "a.txt", "three\n");
    until("the new change is sent", || {
        server.show("main:a.txt") == "three\n"
    });
    let log = git(&server.bare(), &["log", "--format=%s", "main"]);
    assert_eq!(log.lines().count(), 3, "one commit for each: {log}");
    assert!(!log.contains("Ferry"), "it says which computer: {log}");

    // Paused, it waits.
    bench.ok(&["pause"]);
    write(&root, "b.txt", "later\n");
    std::thread::sleep(std::time::Duration::from_secs(4));
    let files = git(&server.bare(), &["ls-tree", "--name-only", "main"]);
    assert!(!files.contains("b.txt"));
    bench.ok(&["resume"]);
    until("it goes on", || {
        git(&server.bare(), &["ls-tree", "--name-only", "main"]).contains("b.txt")
    });

    // The same line changed in both: a person has to look.
    server.commit("a.txt", "theirs\n");
    write(&root, "a.txt", "mine\n");
    until("status says so", || {
        let status = bench.ran(&["status", "--json"]);
        let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
        status["repositories"][0]["name"] == "notes"
    });
    assert_eq!(server.show("main:a.txt"), "theirs\n");
    assert_eq!(read(&root, "a.txt"), "mine\n");
}

/// Of a file that is new to this computer, only what was chosen runs.
#[test]
fn a_new_file_starts_only_the_repositories_that_were_chosen() {
    let server = Server::start();
    server.commit("a.txt", "one\n");
    let bench = Bench(common::Bench::new());
    let home = bench.0.path("home");
    std::fs::create_dir_all(&home).unwrap();
    let there = format!("file://{}", server.bare().display());
    for name in ["one", "two"] {
        git(&home, &["clone", "-q", &there, name]);
        let config = ["remote", "set-url", "origin", &server.url()];
        git(&home.join(name), &config);
    }
    let file = "[repository.One]\nfolder = \"~/one\"\n\n[repository.Two]\nfolder = \"~/two\"\n";
    bench.0.write("data/ferry.toml", file.as_bytes());
    let asks = bench.ran(&["config", "apply"]);
    let asks = String::from_utf8_lossy(&asks.stderr).into_owned();
    assert!(asks.contains("  One\n  Two\n"), "{asks}");
    bench.ok(&["config", "apply", "--only", "Two"]);
    let list = bench.json(&["repo", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["name"], "Two");
    assert!(setup(&bench).contains("not_on"), "{}", setup(&bench));
}

#[test]
fn a_repository_follows_the_setup_file() {
    let server = Server::start();
    server.commit("a.txt", "one\n");
    let bench = Bench(common::Bench::new());
    let work = bench.0.path("home/work");
    std::fs::create_dir_all(&work).unwrap();
    let there = format!("file://{}", server.bare().display());
    git(&work, &["clone", "-q", &there, "notes"]);
    let config = ["remote", "set-url", "origin", &server.url()];
    git(&work.join("notes"), &config);

    // One that is there is taken up, and one that is not says how to get it.
    let file = "[repository.Notes]\nfolder = \"~/work/notes\"\n\n\
                [repository.Other]\nfolder = \"~/work/other\"\n";
    bench.0.write("data/ferry.toml", file.as_bytes());
    let said = bench.ran(&["config", "apply", "--yes"]);
    let said = String::from_utf8_lossy(&[said.stdout, said.stderr].concat()).into_owned();
    assert!(said.contains("ferry repo clone"), "{said}");
    let list = bench.json(&["repo", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["name"], "Notes");
    assert_eq!(list[0]["when"][0], "change after 30 seconds");
    assert_eq!(list[0]["when"][1], "every 15 minutes");

    // A new name in the file and another time.
    let file = "[repository.Diary]\nfolder = \"~/work/notes\"\nwhen = [\"02:00\"]\n";
    bench.0.write("data/ferry.toml", file.as_bytes());
    bench.ok(&["config", "apply", "--yes"]);
    let list = bench.json(&["repo", "list"]);
    assert_eq!(list[0]["name"], "Diary");
    assert_eq!(list[0]["when"].as_array().unwrap().len(), 1);
    assert_eq!(list[0]["when"][0], "02:00");

    // A command writes the same file, and keeps what it does not change.
    bench.ok(&["repo", "set", "Diary", "--name", "Journal"]);
    let written = setup(&bench);
    assert!(written.contains("[repository.Journal]"), "{written}");
    assert!(written.contains("when = [\"02:00\"]"), "{written}");
    bench.ok(&["config", "set", "repository", "Journal", "when=by hand"]);
    assert_eq!(bench.json(&["repo", "list"])[0]["when"][0], "by hand");

    // Out of the file it no longer syncs, and nothing of it is touched.
    bench.ok(&["config", "set", "repository", "Journal", "when=02:00"]);
    let other = b"[location.Work]\nfolder = \"~/work\"\n";
    bench.0.write("data/ferry.toml", other);
    bench.ok(&["config", "apply", "--yes"]);
    assert_eq!(bench.json(&["repo", "list"])[0]["when"][0], "by hand");
    assert_eq!(read(&work.join("notes"), "a.txt"), "one\n");
    // Given a time by a command, it is meant again.
    bench.ok(&["repo", "set", "Journal", "--when", "03:00"]);
    assert!(setup(&bench).contains("03:00"), "{}", setup(&bench));
    bench.0.write("data/ferry.toml", file.as_bytes());
    bench.ok(&["config", "apply", "--yes"]);
    assert_eq!(bench.json(&["repo", "list"])[0]["when"][0], "02:00");

    // For another computer, it does nothing here, whoever says so.
    let elsewhere = format!("{file}computers = [\"some-other\"]\n");
    bench.0.write("data/ferry.toml", elsewhere.as_bytes());
    bench.ok(&["config", "apply", "--yes"]);
    assert_eq!(bench.json(&["repo", "list"])[0]["when"][0], "by hand");
    let no = bench.ran(&["repo", "set", "Diary", "--when", "change"]);
    assert!(!no.status.success());
    bench.0.write("data/ferry.toml", file.as_bytes());
    bench.ok(&["config", "apply", "--yes"]);

    bench.ok(&["repo", "remove", "Diary"]);
    assert!(!setup(&bench).contains("repository"), "{}", setup(&bench));
    assert_eq!(read(&work.join("notes"), "a.txt"), "one\n");
}

/// The folder it was cloned into has no name of its own, and nothing but the
/// repository uses it. Changing the setup file once let go of both.
#[test]
fn a_repository_stays_when_the_setup_file_changes() {
    let server = Server::start();
    server.commit("a.txt", "one\n");
    let bench = Bench(common::Bench::new());
    std::fs::create_dir_all(bench.0.path("home/src")).unwrap();
    std::fs::create_dir_all(bench.0.path("home/work")).unwrap();
    let into = ["--into", "./home/src", "--user", USER];
    bench.ok(&[&["repo", "clone", &server.url()][..], &into].concat());
    let text = format!("{}\n[location.Work]\nfolder = \"~/work\"\n", setup(&bench));
    bench.0.write("data/ferry.toml", text.as_bytes());
    bench.ok(&["config", "apply"]);
    let list = bench.json(&["repo", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
}
