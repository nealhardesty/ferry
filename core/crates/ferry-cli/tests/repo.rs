//! `ferry repo` end to end, against git's own server on this machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod git;

use std::path::Path;

use git::{Bench, Server, USER, read, write};

#[test]
fn a_repository_from_clone_to_the_way_out_of_a_conflict() {
    let server = Server::start();
    server.commit("a.txt", "one\n");
    let bench = Bench(common::Bench::new());
    assert!(bench.ok(&["repo", "list"]).contains("no repositories"));
    bench.exits(3, &["repo", "clone", &server.url(), "--user", "nobody"]);
    let repo = bench.json(&["repo", "clone", &server.url(), "--user", USER]);
    let root = Path::new(repo["path"].as_str().unwrap()).to_owned();
    write(&root, "a.txt", "two\n");
    // Nobody to commit as yet, and nothing is lost by finding out.
    let refused = bench.ran(&["repo", "sync", "notes"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("needs a name and an email"));
    assert_eq!(read(&root, "a.txt"), "two\n");
    let who = ["--author", "Anna", "--email", "anna@example.invalid"];
    bench.ok(&[
        &["repo", "set", "notes", "--when", "every 60 minutes, 02:00"][..],
        &who,
    ]
    .concat());
    let list = bench.json(&["repo", "list"]);
    assert_eq!(list[0]["when"][1], "02:00");
    assert!(bench.ok(&["repo", "status", "notes"]).contains(" M a.txt"));
    assert!(
        bench
            .ok(&["repo", "diff", "notes", "a.txt"])
            .contains("-one\n+two")
    );
    assert!(
        bench
            .ok(&["repo", "sync", "notes", "-m", "words"])
            .contains("pushed 1 commit")
    );
    assert_eq!(server.show("main:a.txt"), "two\n");
    assert!(bench.ok(&["repo", "log", "notes"]).contains("words"));

    write(&root, "a.txt", "wrong\n");
    assert!(
        bench
            .ok(&["repo", "discard", "notes", "a.txt"])
            .contains("nothing was done")
    );
    assert_eq!(read(&root, "a.txt"), "wrong\n");
    let kept = bench.json(&["repo", "discard", "notes", "a.txt", "--yes"]);
    assert_eq!(read(&root, "a.txt"), "two\n");
    bench.ok(&["repo", "restore", "notes", kept["id"].as_str().unwrap()]);
    assert_eq!(read(&root, "a.txt"), "wrong\n");

    server.commit("a.txt", "theirs\n");
    let conflict = bench.exits(20, &["repo", "sync", "notes"]);
    assert!(conflict.contains("a.txt") && conflict.contains("push-to-new-branch"));
    assert_eq!(server.show("main:a.txt"), "theirs\n");
    bench.ok(&["repo", "push-to-new-branch", "notes", "--name", "mine"]);
    assert_eq!(server.show("mine:a.txt"), "wrong\n");
    bench.ok(&["repo", "switch", "notes", "main"]);
    assert_eq!(read(&root, "a.txt"), "theirs\n");
    bench.exits(2, &["repo", "set", "notes", "--when", "sometimes"]);
    assert!(bench.ok(&["github", "about"]).contains("repo"));
    bench.ok(&["repo", "remove", "notes"]);
    assert_eq!(read(&root, "a.txt"), "theirs\n");
}
