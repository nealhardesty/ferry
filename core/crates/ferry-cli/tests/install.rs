//! `ferry daemon install` and `uninstall`, and the places for secrets
//! (SPEC §28.3, §28.5), with the built `ferry`.
//!
//! The system's own tools are never called: scripts with their names stand
//! in the only folder of `PATH`, and keep and start what they are told.

#![cfg(unix)]
// What a test skips it says on standard error.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::Command;

use common::{Bench, Ran, until};
use serde_json::Value;

/// What `launchctl` does of what Ferry asks: the agent's own words are
/// started as launchd would, with its environment.
const LAUNCHCTL: &str = r#"#!/bin/sh
PATH=/usr/bin:/bin; cd "$STAND_IN" || exit 9
echo "$*" >> calls
case "$1" in
bootout) [ -f loaded ] || exit 3; p=$(cat pid); rm -f loaded; kill "$p" 2>/dev/null; exit 0;;
bootstrap)
  [ -f loaded ] && { echo "Bootstrap failed: 5: Input/output error" >&2; exit 5; }
  [ -f refuse ] && { echo "Bootstrap failed: 125: not here" >&2; exit 125; }
  f=$3; w() { /usr/bin/plutil -extract "$1" raw -o - "$f"; }
  touch loaded
  env -i HOME="$HOME" FERRY_TEST_TOOLS="$FERRY_TEST_TOOLS" FERRY_DAEMON_STARTED_BY="$(w EnvironmentVariables.FERRY_DAEMON_STARTED_BY)" \
    FERRY_CONFIG="$(w EnvironmentVariables.FERRY_CONFIG)" \
    "$(w ProgramArguments.0)" "$(w ProgramArguments.1)" "$(w ProgramArguments.2)" \
    "$(w ProgramArguments.3)" "$(w ProgramArguments.4)" > started 2>&1 < /dev/null &
  echo $! > pid;;
esac
"#;

/// The same of `systemctl --user`, which also answers as `loginctl`.
const SYSTEMCTL: &str = r#"#!/bin/sh
PATH=/usr/bin:/bin; cd "$STAND_IN" || exit 9
echo "$*" >> calls
case "$*" in
"--user start ferry.service")
  f="$HOME/.config/systemd/user/ferry.service"
  p=$(pid=$(cat pid 2>/dev/null); [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && echo yes)
  [ "$p" = yes ] && exit 0
  # As systemd does: what has only just ended still counts as running.
  [ -f pid ] && [ ! -f noticed ] && { touch noticed; exit 0; }
  rm -f noticed
  eval "set -- $(sed -n 's/^ExecStart=//p' "$f")"
  e=$(sed -n 's/^Environment="FERRY_CONFIG=\(.*\)"$/\1/p' "$f")
  env -i HOME="$HOME" FERRY_TEST_TOOLS="$FERRY_TEST_TOOLS" FERRY_DAEMON_STARTED_BY=systemd FERRY_CONFIG="$e" "$@" > started 2>&1 < /dev/null &
  echo $! > pid;;
"--user disable --now ferry.service") kill "$(cat pid)" 2>/dev/null; exit 0;;
*show-user*) [ -f lingers ] && echo Linger=yes || echo Linger=no;;
*enable-linger) [ -f refuse ] && { echo "Could not enable linger: Access denied" >&2; exit 1; }; touch lingers;;
*disable-linger) rm -f lingers;;
esac
"#;

/// A bench with the stand-ins, whose daemons end with it.
struct Rig {
    bench: Bench,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.run(&["daemon", "stop"]);
    }
}

impl Rig {
    fn new() -> Option<Self> {
        if !cfg!(target_os = "macos") && !std::path::Path::new("/run/systemd/system").is_dir() {
            eprintln!("SKIPPED: this Linux runs without systemd, and 'install' says so");
            return None;
        }
        let bench = Bench::new();
        for folder in ["tools", "home", "state", "bin"] {
            std::fs::create_dir_all(bench.path(folder)).unwrap();
        }
        for (name, text) in [
            ("launchctl", LAUNCHCTL),
            ("systemctl", SYSTEMCTL),
            ("loginctl", SYSTEMCTL),
        ] {
            let tool = bench.path(&format!("tools/{name}"));
            std::fs::write(&tool, text).unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // As a package manager puts it: a name that stays, and behind it a
        // file in a folder of this version.
        symlink(env!("CARGO_BIN_EXE_ferry"), bench.path("bin/ferry")).unwrap();
        Some(Self { bench })
    }

    fn command(&self, args: &[&str]) -> Command {
        let command = self.bench.command(args);
        let program = command.get_program().to_owned();
        assert_eq!(program, env!("CARGO_BIN_EXE_ferry"));
        let mut command = Command::new(self.bench.path("bin/ferry"));
        command
            .args(args)
            .env_clear()
            .env("FERRY_DATA_DIR", self.bench.path("data"))
            .env("HOME", self.bench.path("home"))
            .env("PATH", self.bench.path("tools"))
            .env("FERRY_TEST_TOOLS", self.bench.path("tools"))
            .env("STAND_IN", self.bench.path("state"))
            .current_dir(self.bench.dir.path())
            .stdin(std::process::Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Ran {
        Bench::finish(self.command(args).output().unwrap())
    }

    /// What makes the place of secrets a file, as somebody chose before.
    fn with_secrets_in_a_file(self) -> Self {
        let chosen = self
            .command(&["secrets", "list"])
            .env("FERRY_SECRETS", "file")
            .output();
        Bench::finish(chosen.unwrap()).ok();
        self
    }

    fn file(&self) -> PathBuf {
        self.bench.path(if cfg!(target_os = "macos") {
            "home/Library/LaunchAgents/com.roadwaffle.ferry.daemon.plist"
        } else {
            "home/.config/systemd/user/ferry.service"
        })
    }

    fn status(&self) -> Value {
        self.run(&["daemon", "status", "--json"]).json()
    }
}

const BY: &str = if cfg!(target_os = "macos") {
    "launchd"
} else {
    "systemd"
};

#[test]
fn install_starts_it_says_so_first_and_can_be_repeated() {
    let Some(rig) = Rig::new().map(Rig::with_secrets_in_a_file) else {
        return;
    };
    let first = rig.run(&["daemon", "install"]).ok();
    assert!(first.err.contains("whenever you log in"), "{}", first.err);
    assert!(
        first.err.contains("'ferry daemon uninstall' undoes it"),
        "{}",
        first.err
    );
    assert!(first.out.contains("secrets   file"), "{}", first.out);
    let text = std::fs::read_to_string(rig.file()).unwrap();
    assert!(
        text.contains(&*rig.bench.path("bin/ferry").to_string_lossy()),
        "the name that an update keeps, not the file behind it: {text}"
    );
    let status = rig.status();
    assert_eq!(status["started_by"], BY);
    let pid = status["pid"].as_u64().unwrap();

    // Again: nothing to mend, and the daemon is left alone.
    rig.run(&["daemon", "install"]).ok();
    assert_eq!(rig.status()["pid"], pid);
    // Somebody lost the file, and the daemon still runs.
    std::fs::remove_file(rig.file()).unwrap();
    rig.run(&["daemon", "install"]).ok();
    assert_eq!(std::fs::read_to_string(rig.file()).unwrap(), text);
    assert_eq!(rig.status()["started_by"], BY);

    // Stopped, started and restarted it is the system's all the same.
    rig.run(&["daemon", "stop"]).ok();
    rig.run(&["daemon", "status"]).fails(25);
    rig.run(&["daemon", "start"]).ok();
    let started = rig.status();
    assert_eq!(started["started_by"], BY);
    rig.run(&["daemon", "restart"]).ok();
    let again = rig.status();
    assert_eq!(again["started_by"], BY);
    assert_ne!(again["pid"], started["pid"]);

    rig.bench.write("home/papers/a.txt", b"a");
    let away = rig.run(&["daemon", "uninstall"]).ok();
    assert!(away.out.contains("all files stay"), "{}", away.out);
    assert!(!rig.file().exists());
    rig.run(&["daemon", "status"]).fails(25);
    assert!(rig.bench.path("data/secrets.place").exists());
    assert!(rig.bench.path("home/papers/a.txt").exists());
    let none = rig.run(&["daemon", "uninstall"]).ok();
    assert!(none.out.contains("was not installed"), "{}", none.out);
}

#[test]
fn install_takes_over_from_a_daemon_that_somebody_started() {
    let Some(rig) = Rig::new().map(Rig::with_secrets_in_a_file) else {
        return;
    };
    rig.run(&["daemon", "start"]).ok();
    assert_eq!(rig.status()["started_by"], "start");
    rig.run(&["daemon", "install"]).ok();
    assert_eq!(rig.status()["started_by"], BY);
    // For one data folder only.
    let other = rig
        .command(&["daemon", "install", "--data-dir", "other"])
        .output();
    let other = Bench::finish(other.unwrap()).fails(7);
    assert!(
        other.err.contains("for another data folder"),
        "{}",
        other.err
    );
    assert_eq!(rig.status()["started_by"], BY);
}

#[test]
fn what_the_system_refuses_is_said() {
    let Some(rig) = Rig::new().map(Rig::with_secrets_in_a_file) else {
        return;
    };
    rig.bench.write("state/refuse", b"");
    if cfg!(target_os = "macos") {
        let refused = rig.run(&["daemon", "install"]);
        assert_ne!(refused.status, 0);
        assert!(refused.err.contains("125: not here"), "{}", refused.err);
        return;
    }
    let said = rig.run(&["daemon", "install", "--linger"]).ok().err;
    assert!(said.contains("sudo loginctl enable-linger"), "{said}");
    std::fs::remove_file(rig.bench.path("state/refuse")).unwrap();
    let shown = rig.run(&["daemon", "install", "--linger", "--json"]).ok();
    assert_eq!(shown.json()["lingers"], true);
    // Again without the word: it stays, and is still ours to undo.
    rig.run(&["daemon", "install"]).ok();
    rig.run(&["daemon", "uninstall"]).ok();
    assert!(!rig.bench.path("state/lingers").exists());
    // What was on before is not ours to switch off.
    rig.bench.write("state/lingers", b"");
    rig.run(&["daemon", "install"]).ok();
    rig.run(&["daemon", "uninstall"]).ok();
    assert!(rig.bench.path("state/lingers").exists());
}

/// A folder that the daemon may not read is named, with what to do.
#[test]
fn a_folder_the_daemon_may_not_see_is_named() {
    let Some(rig) = Rig::new().map(Rig::with_secrets_in_a_file) else {
        return;
    };
    for folder in ["a", "b"] {
        std::fs::create_dir_all(rig.bench.path(&format!("home/{folder}"))).unwrap();
    }
    rig.bench.write(
        "data/ferry.toml",
        b"version = 1\n[sync.Papers]\nfolders = [\"~/a\", \"~/b\"]\nmode = \"two-way\"\nwhen = [\"by hand\"]\n",
    );
    rig.run(&["config", "apply", "--yes"]).ok();
    let closed = rig.bench.path("home/a");
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&closed).is_ok() {
        eprintln!("SKIPPED: this user may read everything (root)");
        return;
    }
    let shown = rig.run(&["daemon", "install", "--json"]).ok().json();
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
    let refused = shown["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{shown}");
    assert!(refused[0]["folder"].as_str().unwrap().ends_with("home/a"));
}

/// A stand-in for `systemd-creds`: what it writes is not what it was given.
const CREDS: &str = r#"#!/bin/sh
PATH=/usr/bin:/bin
[ "$1 $3 $4 $5" = "--user --name=ferry-secrets - -" ] || { echo "unknown: $*" >&2; exit 1; }
case "$2" in encrypt) echo sealed; base64;; decrypt) sed 1d | base64 -d;; *) exit 1;; esac
"#;

#[test]
fn secrets_move_with_the_daemon_running_and_the_place_is_always_said() {
    let mut bench = Bench::new();
    std::fs::create_dir_all(bench.path("tools")).unwrap();
    let tool = bench.path("tools/systemd-creds");
    std::fs::write(&tool, CREDS).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let daemon = bench
        .command(&["daemon", "run"])
        .env("PATH", bench.path("tools"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    bench.daemon = Some(common::Daemon(daemon));
    let run = |args: &[&str]| {
        let mut command = bench.command(args);
        command.env_remove("FERRY_SECRETS");
        Bench::finish(command.output().unwrap())
    };
    until("the daemon answers", || {
        run(&["daemon", "status"]).status == 0
    });
    bench.write(
        "data/ferry.toml",
        b"version = 1\n[connection.Cloud]\nkind = \"webdav\"\naddress = \"http://127.0.0.1:9\"\n\
          user = \"sam\"\n",
    );
    run(&["config", "apply", "--yes"]).ok();
    let ask = bench
        .command(&["secrets", "ask", "Cloud"])
        .env_remove("FERRY_SECRETS")
        .env("FERRY_CONNECTION_SECRET", "hunter2")
        .output();
    Bench::finish(ask.unwrap()).ok();
    let clear = std::fs::read_to_string(bench.path("data/secrets.json")).unwrap();
    assert!(clear.contains("hunter2"));

    run(&["secrets", "move", "nowhere"]).fails(2);
    run(&["secrets", "move", "memory"]).fails(2);
    let moved = run(&["secrets", "move", "systemd", "--json"]).ok().json();
    assert_eq!((&moved["moved"], &moved["left"]), (&1.into(), &0.into()));
    let sealed = std::fs::read_to_string(bench.path("data/secrets.cred")).unwrap();
    assert!(sealed.starts_with("sealed\n") && !sealed.contains("hunter2"));
    let clear = std::fs::read_to_string(bench.path("data/secrets.json")).unwrap();
    assert!(!clear.contains("hunter2"), "{clear}");
    assert_eq!(
        run(&["daemon", "status", "--json"]).json()["secrets"],
        "systemd"
    );
    let list = run(&["secrets", "list", "--json"]).json();
    assert_eq!(list["stored_in"], "systemd");
    assert_eq!(list["secrets"][0]["stored"], true);
    // There already.
    assert_eq!(
        run(&["secrets", "move", "systemd", "--json"]).json()["moved"],
        0
    );
    run(&["secrets", "move", "file"]).ok();
    let clear = std::fs::read_to_string(bench.path("data/secrets.json")).unwrap();
    assert!(clear.contains("hunter2"));
}

/// Nothing a test starts may reach the account of whoever runs it: the real
/// tools are in `PATH` here, and one of them Ferry names by its whole path.
#[test]
fn no_tool_of_the_system_is_reached_from_a_test() {
    if !cfg!(debug_assertions) {
        eprintln!("\n*** SKIPPED: a release build knows no stand-ins for the system's tools ***\n");
        return;
    }
    let bench = Bench::new();
    let asked = |args: &[&str], secrets: &str| {
        let mut command = bench.command(args);
        command.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        command.env("FERRY_SECRETS", secrets);
        Bench::finish(command.output().unwrap())
    };
    let installed = asked(&["daemon", "install"], "file");
    assert_ne!(installed.status, 0, "{}", installed.out);
    let places: &[&str] = if cfg!(target_os = "macos") {
        &["keychain"]
    } else {
        &["keyring", "systemd"]
    };
    bench.write(
        "data/ferry.toml",
        b"version = 1\n[connection.Cloud]\nkind = \"webdav\"\naddress = \"http://127.0.0.1:9\"\n\
          user = \"sam\"\n",
    );
    asked(&["config", "apply", "--yes"], "file").ok();
    for place in places {
        let mut ask = bench.command(&["secrets", "ask", "Cloud"]);
        ask.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("FERRY_SECRETS", place)
            .env("FERRY_CONNECTION_SECRET", "hunter2");
        let ran = Bench::finish(ask.output().unwrap());
        assert_ne!(ran.status, 0, "{place}: {}", ran.out);
    }
    // And no other door: each of these is started in one place only.
    for source in ["src", "../ferry-daemon/src"] {
        let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source);
        let mut folders = vec![here];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for line in text.lines().filter(|line| line.contains("Command::new(")) {
                    for tool in [
                        "launchctl",
                        "systemctl",
                        "loginctl",
                        "systemd-creds",
                        "secret-tool",
                        "security",
                        "SECURITY",
                    ] {
                        assert!(!line.contains(tool), "{}: {line}", path.display());
                    }
                }
            }
        }
    }
}
