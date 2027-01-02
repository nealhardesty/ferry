//! A backup of the configuration between two computers, and between a phone
//! and a computer (SPEC §13, SPEC §28.4): what stands in `ferry.toml` comes
//! too, nothing starts by itself, and no secret is where nobody asked for it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;
mod git;

use common::Bench;
use git::{Server, USER};
use serde_json::Value;

const SETUP: &str = "\
# hunter2 is what I always use
version = 1

[connection.Pi]
kind = \"ssh\"
address = \"pi.example\"
user = \"sam\"
terminal = \"tmux\"

[location.Papers]
folder = \"~/work\"

[sync.Photos]
folders = [\"~/a\", \"~/b\"]
mode = \"mirror\"
when = [\"by hand\"]
not_on = [\"attic\"]

[sync.Waiting]
folders = [\"~/a\", \"Pi:photos\"]
mode = \"add-only\"

[sync.Elsewhere]
folders = [\"~/a\", \"Papers:x\"]
mode = \"two-way\"
computers = [\"attic\"]
";

fn bench(folders: &[&str]) -> Bench {
    let bench = Bench::new();
    for folder in folders {
        std::fs::create_dir_all(bench.path("home").join(folder)).unwrap();
    }
    bench
}

fn file(bench: &Bench) -> String {
    std::fs::read_to_string(bench.path("data/ferry.toml")).unwrap_or_default()
}

/// A computer with [`SETUP`], and its backup in `setup.json`.
fn old() -> (Bench, String) {
    let old = bench(&["a", "b", "work"]);
    std::fs::write(old.path("home/a/one.txt"), "one").unwrap();
    old.run(&["location", "list"]).ok();
    old.write("data/ferry.toml", SETUP.as_bytes());
    // One of them waits for a password.
    old.run(&["config", "apply", "--yes"]).ok();
    old.run(&["sync", "run", "Photos"]).ok();
    let plain = ["config", "export", "setup.json", "--no-passphrase"];
    let said = old.run(&plain).ok();
    assert_eq!(said.err.lines().count(), 1, "one plain line: {}", said.err);
    let file = old.text("setup.json");
    (old, file)
}

fn enabled(bench: &Bench) -> Vec<(String, bool)> {
    let syncs = bench.run(&["sync", "list", "--json"]).ok().json();
    let of = |sync: &Value| {
        let settings = &sync["sync"]["settings"];
        let name = settings["name"].as_str().unwrap().to_owned();
        (name, settings["enabled"].as_bool().unwrap())
    };
    syncs.as_array().unwrap().iter().map(of).collect()
}

fn from_computer_to_computer(with_daemon: bool) {
    let (_old, backup) = old();
    let text = std::fs::read_to_string(&backup).unwrap();
    assert!(!text.contains("hunter2"), "a comment went along");

    // `b` is there under the same path, with something in it that the old
    // computer never had. `work` is not.
    let mut new = bench(&["a", "b"]);
    std::fs::write(new.path("home/b/mine.txt"), "mine").unwrap();
    if with_daemon {
        new.start_daemon();
    }
    let look = ["config", "import", &backup, "--json"];
    let shown = new.run(&look).ok().json();
    let more: Vec<&str> = shown["setup_file"]
        .as_array()
        .unwrap()
        .iter()
        .map(|extra| extra["name"].as_str().unwrap())
        .collect();
    assert_eq!(more, ["Elsewhere", "Waiting"]);
    assert!(enabled(&new).is_empty(), "looking changes nothing");

    let done = new
        .run(&["config", "import", &backup, "--yes", "--json"])
        .ok();
    let done = done.json();
    assert_eq!(done["picked"].as_array().unwrap().len(), 2, "{done}");
    assert_eq!(done["to_pick"].as_array().unwrap().len(), 1, "{done}");
    assert_eq!(done["left"][0]["name"], "Elsewhere", "{done}");
    assert_eq!(done["waits"][0]["name"], "Waiting", "{done}");
    assert_eq!(enabled(&new), [("Photos".to_owned(), false)]);
    let written = file(&new);
    for lines in [
        "[connection.Pi]\nkind = \"ssh\"\naddress = \"pi.example\"\nuser = \"sam\"\nterminal = \"tmux\"\n",
        "[sync.Photos]\nfolders = [\"~/a\", \"~/b\"]\nmode = \"mirror\"\nwhen = [\"by hand\"]\nenabled = false\nnot_on = [\"attic\"]\n",
        "[sync.Waiting]\nfolders = [\"~/a\", \"Pi:photos\"]\nmode = \"add-only\"\nenabled = false\n",
    ] {
        assert!(written.contains(lines), "{lines}\n{written}");
    }
    assert!(!written.contains("Papers"), "{written}");

    // The folder that is not here is picked, and then the rest can come.
    std::fs::create_dir(new.path("home/papers")).unwrap();
    new.run(&["location", "pick", "Papers", "home/papers"]).ok();
    assert!(file(&new).contains("[location.Papers]\nfolder = \"~/papers\"\n"));
    let again = new.run(&["config", "import", &backup, "--yes"]).ok();
    assert!(again.out.starts_with("1 item added\n"), "{}", again.out);
    assert!(
        file(&new).contains("enabled = false\ncomputers = [\"attic\"]\n"),
        "{}",
        file(&new)
    );
    assert_eq!(enabled(&new).len(), 1, "it is for another computer");
    let none = new.run(&["config", "import", &backup, "--yes"]).ok();
    assert!(none.out.starts_with("0 items added\n"), "{}", none.out);
    new.run(&["config", "check"]).ok();

    // A mirror whose folder has something else in it: the first run deletes
    // nothing, whatever the old computer's had done.
    std::fs::write(new.path("home/a/new.txt"), "new").unwrap();
    new.run(&["sync", "set", "Photos", "--enable"]).ok();
    // It says that there is something the first folder does not have.
    new.run(&["sync", "run", "Photos", "--yes"]).fails(20);
    assert!(new.path("home/b/mine.txt").exists());
    assert!(new.path("home/b/new.txt").exists());
}

#[test]
fn what_stands_in_the_setup_file_comes_too() {
    from_computer_to_computer(false);
}

#[test]
fn and_through_a_daemon() {
    from_computer_to_computer(true);
}

/// A sync that had to wait for its folders keeps the computers it is for.
#[test]
fn a_sync_is_written_down_once_its_folders_are_picked() {
    let (_old, backup) = old();
    let new = bench(&["x", "y"]);
    new.run(&["config", "import", &backup, "--only", "sync:1"])
        .ok();
    assert!(!file(&new).contains("Photos"), "{}", file(&new));
    new.run(&["location", "pick", "~/a", "home/x"]).ok();
    new.run(&["location", "pick", "~/b", "home/y"]).ok();
    assert!(
        file(&new).contains(
            "[sync.Photos]\nfolders = [\"~/x\", \"~/y\"]\nmode = \"mirror\"\nwhen = [\"by hand\"]\nenabled = false\nnot_on = [\"attic\"]\n"
        ),
        "{}",
        file(&new)
    );
    new.run(&["config", "check"]).ok();
}

/// A chosen entry brings what it is built on.
#[test]
fn one_entry_of_the_setup_file_comes_with_its_connection() {
    let (_old, backup) = old();
    let new = bench(&["a"]);
    new.run(&["config", "import", &backup, "--only", "file:2"])
        .ok();
    let written = file(&new);
    assert!(written.contains("[connection.Pi]"), "{written}");
    assert!(written.contains("[sync.Waiting]"), "{written}");
    assert!(!written.contains("Photos"), "{written}");
    new.run(&["config", "import", &backup, "--only", "file:9"])
        .fails(5);
}

/// A password is in the file only when somebody asks for it, and a file
/// without a passphrase says so in one line.
#[test]
fn a_password_is_in_the_file_only_when_asked_for() {
    const SECRET: &str = "correct horse battery";
    let old = bench(&[]);
    let mut command = old.command(&[
        "connection",
        "add",
        "Cloud",
        "--kind",
        "webdav",
        "--url",
        "https://127.0.0.1:9/dav",
        "--user",
        "sam",
        "--no-test",
    ]);
    command.env("FERRY_CONNECTION_SECRET", SECRET);
    Bench::finish(command.output().unwrap()).ok();
    old.run(&["config", "export", "a.json", "--no-passphrase"])
        .ok();
    let without = std::fs::read_to_string(old.path("a.json")).unwrap();
    assert!(!without.contains(SECRET));
    let said = old
        .run(&[
            "config",
            "export",
            "b.json",
            "--no-passphrase",
            "--with-secrets",
        ])
        .ok();
    assert!(said.err.contains("can use the passwords"), "{}", said.err);
    assert_eq!(said.err.lines().count(), 1, "{}", said.err);
    let with = std::fs::read_to_string(old.path("b.json")).unwrap();
    assert_eq!(with.matches(SECRET).count(), 1, "only where it belongs");

    let new = bench(&[]);
    let done = new
        .run(&["config", "import", &old.text("b.json"), "--yes"])
        .ok();
    assert!(!done.out.contains(SECRET));
    assert!(!file(&new).contains(SECRET));
    let has = new
        .run(&["connection", "show", "Cloud", "--json"])
        .ok()
        .json();
    assert_eq!(has["has_secret"], true, "{has}");
}

/// As an iPhone writes it: no setup file, folders that mean nothing here,
/// and a setting that is right for a phone only.
const PHONE: &str = r#"{
  "ferry": "configuration",
  "format": 1,
  "made_at_ms": 1798900000000,
  "made_by": { "version": "0.14.0", "device_name": "A phone", "device_kind": "ios" },
  "with_secrets": false,
  "will_be_asked_for": [],
  "google_client_ids": { "ios": "not-for-a-computer" },
  "settings": { "security.vault_lock_after_secs": 300 },
  "accounts": [],
  "connections": [
    {
      "id": 4, "kind": "ssh", "name": "Pi: attic",
      "settings": {
        "host": "pi.example", "user": "sam", "sign_in": "password", "terminal": "mosh",
        "files": "commands"
      },
      "asks": "password"
    }
  ],
  "locations": [
    { "id": 1, "kind": "device", "name": "On This Phone", "was": "Ferry", "origin": "ab12-1" },
    { "id": 2, "kind": "device", "name": "Notes", "was": "/private/var/mobile/Notes", "origin": "ab12-2" }
  ],
  "vaults": [],
  "syncs": [
    {
      "id": 1, "name": "Notes", "hub": 1, "targets": [ { "location": 2, "enabled": true } ],
      "mode": "two_way", "conflict_rule": "keep_both",
      "triggers": [ "on_open" ],
      "filter": "", "include_git": false, "guard_percent": 25, "trash_days": 30,
      "use_trash": true, "review_first_run": false, "was_on": true, "exclusions": [],
      "something_new": [1, 2]
    }
  ],
  "favorites": [],
  "shares": [],
  "repositories": []
}"#;

#[test]
fn a_backup_from_a_phone_opens_on_a_computer() {
    let new = bench(&["notes", "phone"]);
    new.write("phone.json", PHONE.as_bytes());
    let done = new.run(&["config", "import", "phone.json", "--yes"]).ok();
    assert!(
        done.out.contains("ferry location pick \"Notes\" FOLDER"),
        "{}",
        done.out
    );
    assert!(done.out.contains("switched off"), "{}", done.out);
    let written = file(&new);
    assert!(written.contains("[connection.\"Pi- attic\"]"), "{written}");
    assert!(written.contains("terminal = \"mosh\""), "{written}");
    assert!(!written.contains("sync."), "{written}");
    new.run(&["config", "check"]).ok();
    new.run(&["location", "pick", "On This Phone", "home/phone"])
        .ok();
    new.run(&["location", "pick", "Notes", "home/notes"]).ok();
    let written = file(&new);
    assert!(
        written.contains("[sync.Notes]\nfolders = [\"On This Phone:\", \"Notes:\"]"),
        "{written}"
    );
    assert!(written.contains("enabled = false"), "{written}");
    assert_eq!(enabled(&new), [("Notes".to_owned(), false)]);
    new.run(&["config", "check"]).ok();
}

/// A repository is cloned again where it was, and syncs then as its entry
/// says. Until then it waits, and the list of what to do names it.
#[test]
fn a_repository_is_cloned_again_from_a_backup() {
    let server = Server::start();
    server.commit("a.txt", "one\n");
    let old = git::Bench(bench(&["src"]));
    let src = old.0.path("home/src");
    let there = format!("file://{}", server.bare().display());
    git::git(&src, &["clone", "-q", &there, "notes"]);
    let origin = ["remote", "set-url", "origin", &server.url()];
    git::git(&src.join("notes"), &origin);
    old.ok(&["repo", "add", "./home/src/notes", "--user", USER]);
    let when = ["--when", "change after 30 seconds, every hour, 02:00"];
    old.ok(&[&["repo", "set", "notes"][..], &when].concat());
    let export = [
        "config",
        "export",
        "x.json",
        "--no-passphrase",
        "--with-secrets",
    ];
    old.ok(&export);
    let backup = old.0.text("x.json");

    let new = git::Bench(bench(&[]));
    let done = new.ran(&["config", "import", &backup, "--yes"]);
    let out = String::from_utf8_lossy(&[done.stdout, done.stderr].concat()).into_owned();
    assert!(
        out.contains("ferry repo clone --restored \"notes\""),
        "{out}"
    );
    let status = new.0.run(&["status"]);
    assert!(status.out.contains("no repository in"), "{}", status.out);
    new.ok(&["repo", "clone", "--restored", "notes"]);
    assert!(new.0.path("home/src/notes/a.txt").exists());
    let written = file(&new.0);
    assert!(
        written.contains(
            "[repository.notes]\nfolder = \"~/src/notes\"\nwhen = [\"change after 30 seconds\", \"every 60 minutes\", \"02:00\"]"
        ),
        "{written}"
    );
    let list = new.0.run(&["repo", "list", "--json"]).ok().json();
    assert_eq!(list[0]["when"].as_array().unwrap().len(), 3, "{list}");
    new.0
        .run(&["repo", "clone", "--restored", "notes"])
        .fails(5);
    new.0.run(&["config", "check"]).ok();
}

/// A computer over SSH that had SFTP when its backup was made and has none
/// now. No run says that another way will do, and `ferry status` says what a
/// person has to say. Needs the computers of `make stores-up`.
#[test]
fn another_way_to_the_files_is_accepted_by_a_person_only() {
    let Ok(port) = std::env::var("FERRY_TEST_SSH_GNU_PORT") else {
        eprintln!(
            "skipped: no computer without SFTP: make stores-up, and eval \"$(scripts/stores/env.sh)\""
        );
        return;
    };
    let host = std::env::var("FERRY_TEST_SSH_HOST").unwrap_or_else(|_| "127.0.0.1".to_owned());
    let with_secret = |bench: &Bench, args: &[&str]| {
        let mut command = bench.command(args);
        command.env("FERRY_CONNECTION_SECRET", "ferry-test-secret");
        Bench::finish(command.output().unwrap())
    };
    let old = bench(&["a"]);
    std::fs::write(old.path("home/a/one.txt"), "one").unwrap();
    let add = [
        "connection",
        "add",
        "Pi",
        "--kind",
        "ssh",
        "--host",
        &host,
        "--port",
        &port,
        "--user",
        "ferry",
        "--terminal",
        "tmux",
    ];
    let asks = with_secret(&old, &add).err;
    let key = asks
        .split_whitespace()
        .find(|word| word.starts_with("SHA256:"))
        .unwrap()
        .trim_end_matches(['.', ',', ':']);
    with_secret(&old, &[&add[..], &["--host-key", key]].concat()).ok();
    let there = format!("Pi:another-way-{}", std::process::id());
    let sync = [
        "sync", "add", "Notes", "--hub", "./home/a", "--to", &there, "--on", "manual",
    ];
    old.run(&sync).ok();
    old.run(&["sync", "run", "Notes", "--yes"]).ok();
    let way = old
        .run(&["connection", "files", "Pi", "--json"])
        .ok()
        .json();
    assert_eq!(way["way"], "commands");
    old.run(&[
        "config",
        "export",
        "x.json",
        "--no-passphrase",
        "--with-secrets",
    ])
    .ok();
    let text = std::fs::read_to_string(old.path("x.json")).unwrap();
    assert!(text.contains("\"files\": \"commands\""));
    let text = text.replace("\"files\": \"commands\"", "\"files\": \"sftp\"");

    let new = bench(&["a"]);
    std::fs::write(new.path("home/a/one.txt"), "one").unwrap();
    let there_since = std::fs::metadata(old.path("home/a/one.txt")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(new.path("home/a/one.txt"))
        .and_then(|file| file.set_modified(there_since.modified()?))
        .unwrap();
    std::fs::write(new.path("home/a/two.txt"), "two").unwrap();
    new.write("x.json", text.as_bytes());
    new.run(&["config", "import", "x.json", "--yes"]).ok();
    assert!(file(&new).contains("terminal = \"tmux\""), "{}", file(&new));
    new.run(&["sync", "set", "Notes", "--enable"]).ok();
    // Not even one that says yes to everything else.
    let no = new.run(&["sync", "run", "Notes", "--yes"]);
    assert_ne!(no.status, 0, "{}", no.out);
    assert_eq!(
        new.run(&["ls", &there]).status,
        8,
        "nothing is read over the other way"
    );
    let status = new.run(&["status", "--json"]).json();
    let need = &status["syncs"][0]["needs"][0];
    assert_eq!(need["kind"], "other_way", "{status}");
    assert_eq!(
        need["command"],
        serde_json::json!(["connection", "files", "Pi"])
    );
    let asked = new.run(&["connection", "files", "Pi"]).fails(8);
    assert!(asked.err.contains("--other-way"), "{}", asked.err);

    let yes = new
        .run(&["connection", "files", "Pi", "--other-way", "--json"])
        .ok()
        .json();
    assert_eq!(
        (&yes["way"], &yes["changed"]),
        (&"commands".into(), &true.into())
    );
    let status = new.run(&["status", "--json"]).json();
    assert_ne!(
        status["syncs"][0]["needs"][0]["kind"], "other_way",
        "{status}"
    );
    // This sync never ran here, and only copies: nobody is asked again. One
    // that did is asked about, as ferry-ffi's own tests see to.
    new.run(&["sync", "run", "Notes"]).ok();
    let two = format!("{there}:two.txt");
    assert_eq!(new.run(&["cat", &two]).ok().out, "two");
    for name in ["one.txt", "two.txt"] {
        new.run(&["rm", &format!("{there}:{name}")]).ok();
    }
}
