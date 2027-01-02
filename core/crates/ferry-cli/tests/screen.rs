//! The screen in a real terminal: the built `ferry` in a pseudo-terminal
//! that the system's own `script` makes (ARCHITECTURE §15.7). What it shows
//! in each place is tested in `ferry-tui`; here is that it opens, starts a
//! daemon only when it is told to, sets up a sync that runs, and leaves the
//! terminal as it was.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::{Arc, Mutex};

use common::{Bench, until};
use ferry_tui::form::{Field, Form, Takes, shown};
use serde_json::Value;

/// `ferry` on a screen of its own.
struct Screen {
    child: Child,
    keys: Option<ChildStdin>,
    drawn: Arc<Mutex<Vec<u8>>>,
}

impl Screen {
    /// `None` where the system has no `script`.
    fn open(bench: &Bench) -> Option<Self> {
        let ferry = env!("CARGO_BIN_EXE_ferry");
        let inside = format!("stty rows 24 cols 80; exec '{ferry}'");
        let usual = bench.command(&[]);
        let mut command = std::process::Command::new("script");
        command.env_clear();
        for (name, value) in usual.get_envs() {
            if let Some(value) = value {
                command.env(name, value);
            }
        }
        command
            .env("PATH", "/usr/bin:/bin")
            .env("TERM", "xterm-256color")
            .env("LANG", "en_US.UTF-8")
            .env("SHELL", "/bin/sh")
            .current_dir(bench.dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if cfg!(target_os = "macos") {
            command.args(["-q", "/dev/null", "/bin/sh", "-c", &inside]);
        } else {
            command.args(["-qec", &inside, "/dev/null"]);
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                eprintln!("SKIPPED: there is no 'script' here to make a terminal: {error}");
                return None;
            }
        };
        let drawn = Arc::new(Mutex::new(Vec::new()));
        let mut out = child.stdout.take().unwrap();
        let keep = Arc::clone(&drawn);
        std::thread::spawn(move || {
            let mut piece = [0; 4096];
            while let Ok(read @ 1..) = out.read(&mut piece) {
                keep.lock().unwrap().extend_from_slice(&piece[..read]);
            }
        });
        let keys = child.stdin.take();
        Some(Self { child, keys, drawn })
    }

    /// Everything that was drawn so far, without what places it.
    fn text(&self) -> String {
        let drawn = self.drawn.lock().unwrap();
        let mut text = String::new();
        let drawn = String::from_utf8_lossy(&drawn).into_owned();
        let mut letters = drawn.chars();
        while let Some(letter) = letters.next() {
            if letter != '\u{1b}' {
                text.push(letter);
                continue;
            }
            // `ESC [ … letter`: a place, a colour. Words that stand apart
            // stay apart.
            if letters.next() == Some('[') {
                for letter in letters.by_ref() {
                    if letter.is_ascii_alphabetic() {
                        if letter == 'H' {
                            text.push(' ');
                        }
                        break;
                    }
                }
            }
        }
        text
    }

    #[track_caller]
    fn shows(&self, what: &str) {
        until(what, || self.text().contains(what));
    }

    fn press(&mut self, keys: &str) {
        // What was drawn before says nothing about what comes now.
        self.drawn.lock().unwrap().clear();
        let to = self.keys.as_mut().unwrap();
        to.write_all(keys.as_bytes()).unwrap();
        to.flush().unwrap();
    }

    fn has_left(mut self) -> String {
        until("the screen has closed", || {
            self.child.try_wait().unwrap().is_some()
        });
        drop(self.keys.take());
        String::from_utf8_lossy(&self.drawn.lock().unwrap()).into_owned()
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_new_person_has_a_running_sync_without_leaving_the_screen() {
    let bench = Bench::new();
    std::fs::create_dir_all(bench.path("home/Photos")).unwrap();
    std::fs::write(bench.path("home/Photos/one.txt"), "one").unwrap();
    let Some(mut screen) = Screen::open(&bench) else {
        return;
    };
    // Nothing is started behind anybody's back.
    screen.shows("The daemon is not running");
    assert_eq!(bench.run(&["daemon", "status"]).status, 25);
    screen.press("\r");
    screen.shows("Nothing is set up yet");
    screen.press("N");
    screen.shows("First folder");
    screen.press("Photos\t~/Photos\t~/Copy");
    // What it says by then is drawn letter by letter, and is tested in
    // `ferry-tui`. Keys are taken in their order.
    // Ctrl-S.
    screen.press("\u{13}");
    until("the file is in the other folder", || {
        bench.path("home/Copy/one.txt").is_file()
    });
    // `q` leaves, the daemon stays, and the terminal is as it was.
    screen.press("q");
    let drawn = screen.has_left();
    assert!(drawn.contains("\u{1b}[?1049l"), "{drawn:?}");
    bench.run(&["daemon", "status"]).ok();
    bench.run(&["daemon", "stop"]).ok();
}

#[test]
fn without_a_terminal_there_is_help_and_status_2() {
    let bench = Bench::new();
    let ran = bench.run(&[]).fails(2);
    assert!(ran.out.contains("Usage: ferry"));
}

/// The fields of a form that are lines of the setup file, each with what
/// the file says of it. Fails for one that the file does not know.
fn compare(form: &Form, kind: Option<&str>, settings: &Value) {
    let own = ["name", "identity", "folder.first", "folder.other"];
    let for_it = |field: &&Field| {
        field.only.is_empty() || kind.is_some_and(|kind| field.only.contains(&kind))
    };
    for field in form.fields.iter().filter(for_it) {
        if own.contains(&field.key) {
            continue;
        }
        let setting = settings
            .as_array()
            .unwrap()
            .iter()
            .find(|setting| setting["key"] == field.key)
            .unwrap_or_else(|| panic!("the setup file has no {} ({kind:?})", field.key));
        // What is usual there is what the form has in it, or the form leaves
        // it empty and its help says so.
        if setting["is_default"] == true && !field.usual.is_empty() {
            assert_eq!(shown(&setting["value"]), field.usual, "{}", field.key);
        }
    }
}

#[test]
fn the_forms_say_what_the_setup_file_means() {
    let bench = Bench::new();
    std::fs::create_dir_all(bench.path("home/a")).unwrap();
    std::fs::create_dir_all(bench.path("home/b")).unwrap();
    let set = |words: &[&str]| {
        let mut args = vec!["config", "set", "--json", "--new"];
        args.extend_from_slice(words);
        bench.run(&args).ok()
    };
    set(&["sync", "S", "folders=~/a,~/b", "mode=two-way"]);
    let connections: [(&str, &[&str]); 5] = [
        ("smb", &["address=127.0.0.1", "user=sam"]),
        ("ssh", &["address=127.0.0.1", "user=sam"]),
        (
            "s3",
            &[
                "bucket=b",
                "key_id=i",
                "address=http://127.0.0.1:9",
                "region=r",
            ],
        ),
        ("webdav", &["address=http://127.0.0.1:9/"]),
        ("drive", &["account=sam@example.com"]),
    ];
    for (kind, lines) in &connections {
        let kind_line = format!("kind={kind}");
        let mut words = vec!["connection", *kind, kind_line.as_str()];
        words.extend_from_slice(lines);
        let mut args = vec!["config", "set", "--json", "--new"];
        args.extend_from_slice(&words);
        // One may wait for its account: it is in the file all the same.
        let status = bench.run(&args).status;
        assert!(status == 0 || status == 22, "{kind}: {status}");
    }
    let all = bench
        .run(&["config", "show", "--all", "--json"])
        .ok()
        .json();
    let of = |kind: &str, name: &str| {
        let mut tables = all.as_array().unwrap().iter();
        let table = tables.find(|table| table["kind"] == kind && table["name"] == name);
        table.unwrap_or_else(|| panic!("no {name}"))["settings"].clone()
    };
    compare(&Form::new_sync(), None, &of("sync", "S"));
    for (kind, _) in &connections {
        compare(
            &Form::new_connection(),
            Some(*kind),
            &of("connection", kind),
        );
    }
    // Every choice is one that the file takes.
    for (form, table, name) in [
        (Form::new_sync(), "sync", "S"),
        (Form::new_connection(), "connection", ""),
    ] {
        for field in &form.fields {
            let Takes::Choice(choices) = field.takes else {
                continue;
            };
            if field.key == "kind" {
                continue;
            }
            for (word, _) in choices {
                let name = field.only.first().copied().unwrap_or(name);
                let line = format!("{}={word}", field.key);
                let ran = bench.run(&["config", "set", "--check", table, name, &line]);
                assert!(!ran.out.contains(&format!("\"{word}\" is")), "{}", ran.out);
                // A key file, say, asks for more than the one line.
                if table == "sync" {
                    ran.ok();
                }
            }
        }
    }
}

#[test]
fn lines_are_put_into_the_file_and_used() {
    let bench = Bench::new();
    std::fs::create_dir_all(bench.path("home/a")).unwrap();
    let file = bench.path("data/ferry.toml");
    let set = |words: &[&str]| {
        let mut args = vec!["config", "set"];
        args.extend_from_slice(words);
        bench.run(&args)
    };
    // Only looked at: nothing is there afterwards.
    let ran = set(&["--check", "sync", "S", "folders=~/a,~/b", "mode=mirror"]).ok();
    assert!(
        ran.out.contains("folders = [\"~/a\", \"~/b\"]"),
        "{}",
        ran.out
    );
    assert!(!file.exists());
    set(&["--new", "sync", "S", "folders=~/a,~/b", "mode=mirror"]).ok();
    bench.run(&["sync", "show", "S"]).ok();
    // A name that is taken, and a mistake: nothing changes.
    let before = std::fs::read_to_string(&file).unwrap();
    set(&["--new", "sync", "S", "mode=two-way"]).fails(7);
    let ran = set(&["sync", "S", "mode=sideways"]).fails(2);
    assert!(
        ran.err.contains("nothing was changed: mode is \"two-way\""),
        "{}",
        ran.err
    );
    assert!(!ran.err.contains("Correct that line"), "{}", ran.err);
    let ran = set(&["--check", "connection", "N", "password=hunter2"]);
    assert!(!ran.out.contains("hunter2"), "{}", ran.out);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    // A comment stays, a line comes and goes.
    std::fs::write(&file, format!("# mine\n{before}")).unwrap();
    set(&["sync", "S", "trash=false", "mode=two-way"]).ok();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("# mine\n") && text.contains("trash = false"),
        "{text}"
    );
    set(&["sync", "S", "trash="]).ok();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("trash"));
    let shown = bench.run(&["sync", "show", "S", "--json"]).ok().json();
    assert_eq!(
        shown["sync"]["settings"]["mode"], "two_way",
        "{shown}"
    );
}

#[test]
fn a_folder_is_looked_into_without_being_a_location() {
    let bench = Bench::new();
    std::fs::create_dir_all(bench.path("home/a/b")).unwrap();
    std::fs::write(bench.path("home/a/c.txt"), "c").unwrap();
    assert_eq!(bench.run(&["ls", "~/a"]).ok().out, "b/\nc.txt\n");
    bench.run(&["mkdir", "~/a/new/deep"]).ok();
    assert!(bench.path("home/a/new/deep").is_dir());
    bench.run(&["ls", "~/nothing"]).fails(5);
    // And nothing was made of it.
    assert_eq!(
        bench.run(&["location", "list", "--json"]).ok().json(),
        serde_json::json!([])
    );
}

#[test]
fn a_sync_that_waits_is_taken_out_by_its_command() {
    let bench = Bench::new();
    std::fs::create_dir_all(bench.path("home/a")).unwrap();
    // The first folder is not made: it may be a disk that is away.
    let set = [
        "config",
        "set",
        "sync",
        "S",
        "folders=~/gone,~/a",
        "mode=two-way",
    ];
    let ran = bench.run(&set).fails(22);
    assert!(ran.out.contains("waits"), "{}", ran.out);
    assert!(!bench.path("home/gone").exists());
    bench.run(&["sync", "remove", "S"]).ok();
    let text = std::fs::read_to_string(bench.path("data/ferry.toml")).unwrap();
    assert!(!text.contains("sync"), "{text}");
    bench.run(&["config", "check"]).ok();
    bench.run(&["sync", "remove", "S"]).fails(5);
}

#[test]
fn stopping_says_whether_it_ran_and_history_is_of_all() {
    let bench = Bench::new();
    for name in ["a", "b"] {
        std::fs::create_dir_all(bench.path("home").join(name)).unwrap();
    }
    for (name, folders) in [("S", "folders=~/a,~/a2"), ("T", "folders=~/b,~/b2")] {
        bench
            .run(&[
                "config",
                "set",
                "--new",
                "sync",
                name,
                folders,
                "mode=two-way",
            ])
            .ok();
        bench.run(&["sync", "run", name]).ok();
    }
    let ran = bench.run(&["sync", "stop", "S", "--json"]).ok().json();
    assert_eq!(ran["was_running"], false);
    let all = bench.run(&["sync", "history", "--json"]).ok().json();
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
    bench.run(&["sync", "history", "--run", "1"]).fails(2);
}
