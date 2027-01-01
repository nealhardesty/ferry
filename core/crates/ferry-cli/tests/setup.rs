//! The setup file with the built `ferry`: what a person does with an editor
//! and with commands, alone and with a daemon (SPEC §28.4).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Bench, until};

const FILE: &str = "data/ferry.toml";

fn file(bench: &Bench) -> String {
    std::fs::read_to_string(bench.path(FILE)).unwrap()
}

/// Folders with a file in each first one.
fn bench() -> Bench {
    let bench = Bench::new();
    for folder in ["a", "b", "c", "d"] {
        std::fs::create_dir_all(bench.path("home").join(folder)).unwrap();
    }
    std::fs::write(bench.path("home/a/one.txt"), "one").unwrap();
    std::fs::write(bench.path("home/c/two.txt"), "two").unwrap();
    bench
}

const SETUP: &str = "\
# Mine.
version = 1

[sync.Pictures]   # the ones from the camera
folders = [\"~/a\", \"~/b\"]
mode = \"two-way\"
when = [\"by hand\"]
";

fn names(bench: &Bench) -> Vec<String> {
    let syncs = bench.run(&["sync", "list", "--json"]).ok().json();
    let syncs = syncs.as_array().unwrap();
    let name =
        |sync: &serde_json::Value| sync["sync"]["settings"]["name"].as_str().map(str::to_owned);
    let mut names: Vec<String> = syncs.iter().filter_map(name).collect();
    names.sort();
    names
}

#[test]
fn commands_write_what_they_do_into_the_file_and_leave_the_rest() {
    let bench = bench();
    let home = bench.path("home");
    let at = |name: &str| home.join(name).to_string_lossy().into_owned();
    bench
        .run(&["sync", "add", "Photos", "--hub", &at("a"), "--to", &at("b")])
        .ok();
    let text = file(&bench);
    assert!(
        text.ends_with("[sync.Photos]\nfolders = [\"~/a\", \"~/b\"]\nmode = \"two-way\"\n"),
        "{text}"
    );
    std::fs::write(
        bench.path(FILE),
        text.replace("mode = \"two-way\"", "mode = \"two-way\" # both"),
    )
    .unwrap();
    bench.run(&["location", "add", "Papers", "home/c"]).ok();
    bench
        .run(&[
            "sync",
            "set",
            "Photos",
            "--on",
            "daily:03:30",
            "--name",
            "Pictures",
            "--add-target",
            "Papers",
        ])
        .ok();
    let text = file(&bench);
    for line in [
        "[sync.Pictures]\n",
        "mode = \"two-way\" # both\nwhen = [\"03:30\"]\n",
        "folders = [\"~/a\", \"~/b\", \"Papers:\"]\n",
        "[location.Papers]\nfolder = \"~/c\"\n",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
    assert!(bench.path("data/ferry.toml.before").exists());
    // What another entry uses is not taken from under it.
    bench.run(&["location", "remove", "Papers"]).fails(7);
    bench.run(&["location", "rename", "Papers", "Letters"]).ok();
    assert!(file(&bench).contains("\"Letters:\""), "{}", file(&bench));
    bench.run(&["sync", "remove", "Pictures"]).ok();
    bench.run(&["location", "remove", "Letters"]).ok();
    let text = file(&bench);
    assert!(text.starts_with("# Ferry's setup."), "{text}");
    assert!(!text.contains('['), "{text}");
    assert_eq!(
        std::fs::read_to_string(home.join("a/one.txt")).unwrap(),
        "one"
    );
    bench.run(&["config", "check"]).ok();
}

#[test]
fn a_file_from_elsewhere_waits_for_one_yes() {
    let bench = bench();
    bench.run(&["location", "list"]).ok();
    let more = format!("{SETUP}\n[sync.Other]\nfolders = [\"~/c\", \"~/d\"]\nmode = \"mirror\"\n");
    bench.write(FILE, more.as_bytes());
    let listed = bench.run(&["sync", "list"]).ok();
    assert!(listed.err.contains("not used yet"), "{}", listed.err);
    assert!(names(&bench).is_empty());
    // Nor does a command change a file nobody has said yes to.
    bench.run(&["location", "add", "X", "home/c"]).fails(7);
    let asked = bench.run(&["config", "apply"]).fails(7);
    assert!(asked.err.contains("  Other\n  Pictures\n"), "{}", asked.err);
    bench.run(&["config", "apply", "--only", "Nope"]).fails(2);
    bench.run(&["config", "apply", "--only", "Pictures"]).ok();
    assert_eq!(names(&bench), ["Pictures"]);
    let path = bench.run(&["config", "path", "--json"]).ok().json();
    let computer = path["computer"].as_str().unwrap();
    assert_eq!(file(&bench), format!("{more}not_on = [\"{computer}\"]\n"));
    // One that ran here, and then the file says it does not.
    let elsewhere = SETUP.replace("when =", "computers = [\"another\"]\nwhen =");
    bench.write(FILE, elsewhere.as_bytes());
    let refused = bench.run(&["sync", "set", "Pictures", "--enable"]).fails(7);
    assert!(
        refused.err.contains("does not run on this"),
        "{}",
        refused.err
    );
    bench.write(
        FILE,
        format!("{more}not_on = [\"{computer}\"]\n").as_bytes(),
    );
    bench.run(&["sync", "run", "Pictures"]).ok();
    assert!(bench.path("home/b/one.txt").exists());
    assert!(!bench.path("home/d/two.txt").exists());
}

#[test]
fn a_mistake_is_said_and_changes_nothing() {
    let bench = bench();
    bench.write(FILE, SETUP.as_bytes());
    bench.run(&["config", "apply", "--yes"]).ok();
    bench.write(FILE, SETUP.replace("two-way", "tow-way").as_bytes());
    let checked = bench.run(&["config", "check", "--json"]).fails(9).json();
    assert_eq!(checked["mistakes"][0]["line"], 6);
    assert_eq!(checked["mistakes"][0]["column"], 8);
    let run = bench.run(&["sync", "run", "Pictures"]).ok();
    assert!(run.err.contains("line 6, column 8"), "{}", run.err);
    let refused = bench.run(&["sync", "remove", "Pictures"]).fails(9);
    assert!(
        refused.err.contains("ferry config restore"),
        "{}",
        refused.err
    );
    assert_eq!(names(&bench), ["Pictures"]);
    std::fs::remove_file(bench.path(FILE)).unwrap();
    let run = bench.run(&["sync", "run", "Pictures"]).ok();
    assert!(run.err.contains("the setup file is gone"), "{}", run.err);
    bench.run(&["config", "restore"]).ok();
    assert_eq!(file(&bench), SETUP);

    // Taken out by hand it stops, and the files stay.
    bench.write(FILE, b"[location.L]\nfolder = \"~/c\"\n");
    bench.run(&["sync", "run", "Pictures"]).fails(8);
    assert!(bench.path("home/b/one.txt").exists() && bench.path("home/a/one.txt").exists());
    bench.write(FILE, SETUP.as_bytes());
    bench.run(&["sync", "run", "Pictures"]).ok();

    // A command that switches it on again puts it back into the file.
    bench.write(FILE, b"[location.L]\nfolder = \"~/c\"\n");
    bench.run(&["sync", "list"]).ok();
    bench.run(&["sync", "set", "Pictures", "--enable"]).ok();
    assert!(file(&bench).contains("[sync.Pictures]\nfolders = [\"~/a\", \"~/b\"]\n"));
    bench.run(&["sync", "run", "Pictures"]).ok();
}

#[test]
fn a_password_is_asked_for_and_never_in_the_file() {
    let bench = bench();
    let text = "[connection.Dav]\nkind = \"webdav\"\naddress = \"http://127.0.0.1:1/\"\nuser = \"sam\"\n\
                [sync.Far]\nfolders = [\"~/a\", \"Dav:x\"]\nmode = \"mirror\"\n";
    bench.write(FILE, text.as_bytes());
    let applied = bench.run(&["config", "apply", "--yes"]).ok();
    assert!(
        applied.out.contains("ferry secrets ask \"Dav\""),
        "{}",
        applied.out
    );
    let listed = bench.run(&["secrets", "list", "--json"]).ok().json();
    assert_eq!(listed["stored_in"], "file");
    assert_eq!(listed["secrets"][0]["stored"], false);
    bench
        .with_stdin("hunter2\n", &["secrets", "ask", "--password-stdin"])
        .ok();
    let listed = bench.run(&["secrets", "list", "--json"]).ok().json();
    assert_eq!(listed["secrets"][0]["stored"], true);
    assert_eq!(file(&bench), text);
    // What waits is known by its name.
    let waits = bench.run(&["sync", "run", "Far"]).fails(5);
    assert!(waits.err.contains("(line 5) waits:"), "{}", waits.err);
    assert!(waits.err.contains("ferry config apply"), "{}", waits.err);

    let wrong = format!("{text}password = \"hunter2\"\n");
    bench.write(FILE, wrong.as_bytes());
    let checked = bench.run(&["config", "check"]).fails(9);
    assert!(checked.out.contains("line 8"), "{}", checked.out);
    assert!(!checked.out.contains("hunter2"), "{}", checked.out);
    bench
        .run(&[
            "connection",
            "add",
            "B",
            "--kind",
            "webdav",
            "--url",
            "https://sam:hunter2@x.example/",
            "--no-test",
            "--no-secret",
        ])
        .fails(2);
    for name in std::fs::read_dir(bench.path("data/logs")).unwrap() {
        let log = std::fs::read_to_string(name.unwrap().path()).unwrap();
        assert!(!log.contains("hunter2"));
    }
}

#[test]
fn a_vault_from_the_file_is_opened_for_its_folder() {
    let bench = bench();
    let password = "correct horse battery staple";
    let vault = bench.path("home/d/v").to_string_lossy().into_owned();
    bench.run(&["location", "add", "D", "home/d"]).ok();
    bench
        .with_password(password, &["vault", "create", "V", "--in", &vault])
        .ok();
    let text = file(&bench);
    assert!(text.contains("[vault.V]\nin = \"~/d/v\"\n"), "{text}");
    assert!(std::path::Path::new(&vault).exists());
    let text = format!("{text}\n[sync.Safe]\nfolders = [\"~/a\", \"V:deep\"]\nmode = \"mirror\"\n");
    bench.write(FILE, text.as_bytes());
    let waits = bench.run(&["sync", "run", "Safe"]).fails(5);
    assert!(waits.err.contains("has to be open once"), "{}", waits.err);
    bench.with_password(password, &["config", "apply"]).ok();
    bench.with_password(password, &["sync", "run", "Safe"]).ok();
    let listed = bench.with_password(password, &["ls", "V:deep"]).ok();
    assert!(listed.out.contains("one.txt"), "{}", listed.out);

    // `unlock` says whether the password is stored.
    bench
        .with_password(password, &["vault", "unlock", "V", "--keep"])
        .ok();
    assert!(file(&bench).contains("unlock = \"stored\"\n"));
    bench.write(
        FILE,
        file(&bench).replace("\"stored\"", "\"ask\"").as_bytes(),
    );
    bench.run(&["ls", "V:"]).fails(11);
}

/// A daemon uses a change by itself within two seconds, and a mistake never.
#[test]
fn a_daemon_follows_the_file() {
    let mut bench = bench();
    bench.start_daemon();
    bench.write(FILE, SETUP.as_bytes());
    bench.run(&["config", "apply", "--yes"]).ok();
    // Looked at from beside, without a command that would use the file.
    let state = || std::fs::read_to_string(bench.path("data/setup.json")).unwrap();
    let begun = std::time::Instant::now();
    bench.write(FILE, SETUP.replace("Pictures", "Photos").as_bytes());
    until("the new name is used", || state().contains("sync.Photos"));
    assert!(begun.elapsed().as_secs() < 5, "{:?}", begun.elapsed());
    bench.write(FILE, SETUP.replace("two-way", "both").as_bytes());
    let log = || std::fs::read_to_string(bench.path("data/logs/ferry.log")).unwrap();
    until("the mistake is in the log", || {
        log().contains("config.mistake, line 6, column 8")
    });
    assert!(state().contains("sync.Photos"));
    let status = bench.run(&["daemon", "status", "--json"]).ok().json();
    let problem = status["setup"]["problem"].as_str().unwrap();
    assert!(problem.contains("line 6, column 8"), "{problem}");
    assert_eq!(names(&bench), ["Photos"]);
    assert!(!log().contains("Photos") && !log().contains("Pictures"));
}

/// A daemon that finds what commands set up before there was a file writes
/// it down.
#[test]
fn what_was_there_before_the_file_is_written_into_one() {
    let mut bench = bench();
    bench.run(&["location", "add", "L", "home/c"]).ok();
    std::fs::remove_file(bench.path(FILE)).unwrap();
    std::fs::remove_file(bench.path("data/setup.json")).unwrap();
    bench.start_daemon();
    until("the file is there", || bench.path(FILE).exists());
    assert!(file(&bench).contains("[location.L]\nfolder = \"~/c\"\n"));
}

/// Without a data folder of its own the file is where SPEC §28.4 says.
#[test]
fn the_file_is_in_the_config_folder_unless_told_otherwise() {
    let bench = Bench::new();
    let path = |set: &[(&str, &str)]| {
        let mut command = bench.command(&["config", "path"]);
        command.env_remove("FERRY_DATA_DIR");
        for (name, value) in set {
            command.env(name, value);
        }
        Bench::finish(command.output().unwrap())
            .ok()
            .out
            .trim()
            .to_owned()
    };
    assert_eq!(path(&[]), bench.text("home/.config/ferry/ferry.toml"));
    assert_eq!(
        path(&[("XDG_CONFIG_HOME", "/x/y")]),
        "/x/y/ferry/ferry.toml"
    );
    assert_eq!(path(&[("FERRY_CONFIG", "/z.toml")]), "/z.toml");
    assert_eq!(path(&[("FERRY_DATA_DIR", "/data")]), "/data/ferry.toml");
}
