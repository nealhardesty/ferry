//! The same command lines in two new installations, one without a daemon
//! and one with: every byte of both outputs and every exit status must be
//! the same (ARCHITECTURE §15.2). Only what is different by nature is taken
//! out before: the folder each installation is in, and the times.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeSet;

use common::{Bench, Ran};

/// What one step gives to its command, beside its arguments.
#[derive(Clone, Copy)]
enum Given {
    Nothing,
    /// The vault's password in the environment.
    Password,
    /// This on standard input.
    Input(&'static str),
}
use Given::{Input, Nothing, Password};

/// A step that changes the folders themselves, the way a person would.
type Change = (&'static str, Option<&'static str>);

enum Step {
    Run(Given, &'static [&'static str]),
    Write(Change),
}
use Step::{Run, Write};

const STEPS: &[Step] = &[
    Run(Nothing, &[]),
    Run(Nothing, &["--version"]),
    Run(Nothing, &["help", "sync"]),
    Run(Nothing, &["help", "exit-codes"]),
    Run(Nothing, &["teleport", "--json"]),
    Run(Nothing, &["ls"]),
    Run(Nothing, &["errors", "locked"]),
    Run(Nothing, &["completions", "zsh"]),
    Run(Nothing, &["doctor", "--json"]),
    Run(Nothing, &["doctor", "--full"]),
    // Relative paths, from the folder the command is typed in.
    Run(Nothing, &["location", "add", "A", "a", "--create"]),
    Run(
        Nothing,
        &["location", "add", "B", "./plain/../b", "--create", "--json"],
    ),
    Run(Nothing, &["location", "add", "C", "nowhere"]),
    Run(Nothing, &["location", "list"]),
    Run(Nothing, &["location", "list", "--json"]),
    Run(Nothing, &["location", "show", "A"]),
    Run(Nothing, &["location", "probe", "B"]),
    Write(("plain/one.txt", Some("one\n"))),
    Write(("plain/two.txt", Some("two\nlines\n"))),
    Write(("plain/folder/three.txt", Some("three\n"))),
    Run(Nothing, &["put", "plain/one.txt", "plain/two.txt", "A:"]),
    Run(Nothing, &["put", "plain/one.txt", "A:"]),
    Run(Nothing, &["put", "plain/missing.txt", "A:", "--json"]),
    Run(Nothing, &["put", "-r", "plain/folder", "A:"]),
    Run(Nothing, &["import", "plain/folder", "A:in"]),
    Run(Nothing, &["ls", "A:"]),
    Run(Nothing, &["ls", "-l", "A:"]),
    Run(Nothing, &["ls", "A:nothing", "--json"]),
    Run(Nothing, &["stat", "A:one.txt", "--json"]),
    Run(Nothing, &["cat", "A:one.txt", "A:two.txt"]),
    Run(Nothing, &["cat", "A:one.txt", "A:missing"]),
    Run(Input("from a pipe\n"), &["save", "A:piped.txt"]),
    Run(Input(""), &["save", "A:empty.txt", "--json"]),
    Run(Nothing, &["get", "A:two.txt", "got.txt"]),
    Run(Nothing, &["get", "A:two.txt", "got.txt"]),
    Run(Nothing, &["cp", "A:one.txt", "B:copied.txt"]),
    Run(Nothing, &["diff", "A:one.txt", "A:two.txt"]),
    Run(Nothing, &["diff", "A:one.txt", "B:copied.txt"]),
    Run(Nothing, &["mkdir", "B:new/folder"]),
    Run(Nothing, &["mv", "B:copied.txt", "B:new/moved.txt"]),
    Run(Nothing, &["rm", "B:new/moved.txt"]),
    Run(Nothing, &["rm", "B:new"]),
    Run(Nothing, &["play-url", "A:"]),
    Run(Nothing, &["settings", "list"]),
    Run(Nothing, &["settings", "get", "no.such.key"]),
    // Syncs.
    Run(
        Nothing,
        &[
            "sync", "add", "S", "--on", "manual", "--hub", "A", "--to", "B",
        ],
    ),
    Run(Nothing, &["sync", "list"]),
    Run(Nothing, &["sync", "plan", "S"]),
    Run(Nothing, &["sync", "run", "S"]),
    Run(Nothing, &["sync", "run", "S", "--yes"]),
    Run(Nothing, &["sync", "run", "S", "--json"]),
    Write(("a/one.txt", Some("changed here\n"))),
    Write(("b/one.txt", Some("and changed there\n"))),
    Write(("b/two.txt", None)),
    Run(Nothing, &["sync", "run", "S"]),
    Run(Nothing, &["sync", "conflicts", "S"]),
    Run(Nothing, &["sync", "status"]),
    Run(Nothing, &["sync", "history", "S"]),
    Run(Nothing, &["sync", "history"]),
    Run(Nothing, &["sync", "stop", "S"]),
    Run(Nothing, &["sync", "trash", "S"]),
    // Only the first line of `status` says whether a daemon runs.
    Run(Nothing, &["status", "--short"]),
    Run(Nothing, &["why", "a/one.txt"]),
    Run(Nothing, &["why", "B:two.txt"]),
    Run(Nothing, &["why", "plain/one.txt", "--json"]),
    Run(Nothing, &["pause", "S", "for", "2h"]),
    Run(Nothing, &["pause"]),
    Run(Nothing, &["resume", "S"]),
    Run(Nothing, &["resume"]),
    Run(Nothing, &["resume", "S"]),
    Run(Nothing, &["sync", "run", "Nope", "--json"]),
    Run(Nothing, &["sync", "show", "S", "--json"]),
    Run(Nothing, &["due", "list"]),
    Run(Nothing, &["due", "run", "--network", "offline"]),
    Run(Nothing, &["due", "list", "--json"]),
    // A vault: the password from each place it may come from, and from none.
    Run(Nothing, &["vault", "create", "V", "--in", "A:vault"]),
    Run(Password, &["vault", "create", "V", "--in", "A:vault"]),
    Run(Nothing, &["ls", "V:"]),
    Run(Nothing, &["ls", "V:", "--json"]),
    Run(Password, &["put", "plain/one.txt", "V:"]),
    Run(
        Input("correct horse battery staple\n"),
        &["cat", "V:one.txt", "--password-stdin"],
    ),
    // The password is the first line, and the file is the rest.
    Run(
        Input("correct horse battery staple\nthe file\n"),
        &["save", "V:rest.txt", "--password-stdin"],
    ),
    Run(Password, &["cat", "V:rest.txt"]),
    Run(Input("wrong\n"), &["cat", "V:one.txt", "--password-stdin"]),
    Run(Nothing, &["cat", "V:one.txt"]),
    Run(Nothing, &["vault", "list"]),
    Run(Password, &["vault", "unlock", "V", "--keep"]),
    Run(Nothing, &["cat", "V:one.txt"]),
    Run(Nothing, &["vault", "lock", "V"]),
    Run(Nothing, &["cat", "V:one.txt"]),
    Run(Nothing, &["vault", "remove", "V"]),
    // Without a network, as far as each gets.
    Run(Nothing, &["account", "list"]),
    Run(
        Input("token\n"),
        &["account", "add", "Me", "--kind", "webdav"],
    ),
    Run(Nothing, &["connection", "list", "--json"]),
    Run(
        Nothing,
        &[
            "connection",
            "add",
            "N",
            "--kind",
            "smb",
            "--host",
            "127.0.0.1",
            "--port",
            "1",
            "--user",
            "me",
        ],
    ),
    Run(Nothing, &["drive", "login"]),
    Run(Nothing, &["github", "repos"]),
    Run(Nothing, &["repo", "list"]),
    Run(Nothing, &["repo", "find", "A"]),
    Run(Nothing, &["pr", "list", "nothing"]),
    // The setup file, which all of this has been written into.
    Run(Nothing, &["config", "path"]),
    Run(Nothing, &["config", "show"]),
    Run(Nothing, &["config", "show", "--all", "--json"]),
    Run(Nothing, &["config", "check"]),
    Run(
        Nothing,
        &["config", "set", "--check", "sync", "S", "trash=false"],
    ),
    Run(
        Nothing,
        &["config", "set", "sync", "S", "trash=false", "--json"],
    ),
    Run(
        Nothing,
        &["config", "set", "--new", "sync", "S", "trash=true"],
    ),
    Run(Nothing, &["config", "set", "sync", "S", "trash="]),
    Run(Nothing, &["ls", "~/"]),
    Run(Nothing, &["mkdir", "~/new"]),
    Run(Nothing, &["config", "apply", "--json"]),
    Write(("data/ferry.toml", Some("version = 1\n[sinc.A]\n"))),
    Run(Nothing, &["sync", "list"]),
    Run(Nothing, &["config", "check", "--json"]),
    Run(Nothing, &["config", "apply"]),
    Run(Nothing, &["sync", "set", "S", "--disable"]),
    Run(Nothing, &["config", "restore"]),
    Run(Nothing, &["sync", "set", "S", "--disable"]),
    Run(Nothing, &["secrets", "list"]),
    Run(Nothing, &["secrets", "ask"]),
    Run(Nothing, &["sync", "remove", "S"]),
    Run(Nothing, &["location", "remove", "B"]),
    Run(Nothing, &["location", "remove", "A"]),
    Run(Nothing, &["location", "list", "--json"]),
];

fn run(bench: &Bench, given: Given, args: &[&str]) -> Ran {
    match given {
        Nothing => bench.run(args),
        Password => bench.with_password("correct horse battery staple", args),
        Input(text) => bench.with_stdin(text, args),
    }
}

/// Takes out every long random name: a vault's ID, a probe's folder.
fn without_ids(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while !rest.is_empty() {
        // `overdue.sync:1:owed:1798833674099`
        if let Some(moment) = rest.strip_prefix("owed:") {
            out.push_str("owed:<moment>");
            rest = moment.trim_start_matches(|c: char| c.is_ascii_digit());
            continue;
        }
        let is_id = |c: char| c.is_ascii_hexdigit() || c == '-';
        let end = rest.find(|c| !is_id(c)).unwrap_or(rest.len());
        let id = &rest[..end];
        if id.len() >= 16 && id.contains(|c: char| c.is_ascii_digit()) {
            out.push_str("<id>");
        } else {
            out.push_str(id);
        }
        let next = rest[end..].chars().next().map_or(0, char::len_utf8);
        out.push_str(&rest[end..end + next]);
        rest = &rest[end + next..];
    }
    out
}

/// Takes out what differs by nature: the folder, moments in both forms, how
/// long things took, and numbers the system hands out.
fn without_times(bench: &Bench, text: &str) -> String {
    let real = bench.dir.path().canonicalize().unwrap();
    let text = text
        .replace(&*real.to_string_lossy(), "<here>")
        .replace(&*bench.dir.path().to_string_lossy(), "<here>");
    let mut out = String::new();
    for line in text.lines() {
        // How large the database is depends on what was written back.
        if line.starts_with("database ") {
            out.push_str("database\n");
            continue;
        }
        let line = &without_ids(line);
        // `"started_ms": 1798826563163,` and a duration like it.
        if let Some((key, value)) = line.split_once("\": ")
            && [
                "_ms",
                "millis",
                "_bytes",
                "_id",
                "\"etag",
                "\"revision",
                "\"micros",
            ]
            .iter()
            .any(|end| key.contains(end))
            // A file's number in the file system is not a number for JSON.
            && (key.contains("store_id")
                || value
                    .trim_start_matches('"')
                    .starts_with(|c: char| c.is_ascii_digit()))
        {
            out.push_str(key);
            out.push_str("\": <number>\n");
            continue;
        }
        let words: Vec<&str> = line
            .split(' ')
            .map(|word| {
                let digits = word.bytes().filter(u8::is_ascii_digit).count();
                let marks = word.bytes().filter(|b| b"-:".contains(b)).count();
                let time = digits + marks == word.len() && digits >= 4 && marks >= 1;
                if time { "<time>" } else { word }
            })
            .collect();
        out.push_str(&words.join(" "));
        out.push('\n');
    }
    out
}

#[test]
fn every_command_does_and_says_the_same_with_a_daemon() {
    let alone = Bench::new();
    let mut daemon = Bench::new();
    daemon.start_daemon();
    let mut differ = Vec::new();
    let mut used = BTreeSet::new();
    for step in STEPS {
        match step {
            Write((name, Some(text))) => {
                alone.write(name, text.as_bytes());
                daemon.write(name, text.as_bytes());
            }
            Write((name, None)) => {
                std::fs::remove_file(alone.path(name)).unwrap();
                std::fs::remove_file(daemon.path(name)).unwrap();
            }
            Run(given, args) => {
                used.extend(args.first().copied());
                let (one, two) = std::thread::scope(|threads| {
                    let one = threads.spawn(|| run(&alone, *given, args));
                    let two = run(&daemon, *given, args);
                    (one.join().unwrap(), two)
                });
                let shown = |bench, ran: &Ran| {
                    format!(
                        "[{}]\n{}--\n{}",
                        ran.status,
                        without_times(bench, &ran.out),
                        without_times(bench, &ran.err)
                    )
                };
                let (one, two) = (shown(&alone, &one), shown(&daemon, &two));
                if one != two {
                    differ.push(format!("== {args:?}\nalone {one}\ndaemon {two}"));
                }
            }
        }
    }
    assert!(differ.is_empty(), "{}", differ.join("\n"));

    // A new command is added here too.
    let help = alone.run(&["help"]).ok().out;
    let commands = help.split("Commands:\n").nth(1).unwrap();
    for line in commands.lines().take_while(|line| !line.is_empty()) {
        let name = line.split_whitespace().next().unwrap();
        assert!(
            used.contains(name) || name == "daemon",
            "'{name}' is not among the steps"
        );
    }
}
