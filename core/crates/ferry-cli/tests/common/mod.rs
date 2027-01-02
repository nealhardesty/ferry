//! What the tests of the built `ferry` share: an installation of its own
//! in a temporary folder, and what one command did.

// Each test file uses a part of this.
#![allow(dead_code, unreachable_pub, clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Whether the tests run with a daemon that carries their commands out:
/// those that `through_daemon.rs` takes from other files.
pub const THROUGH_A_DAEMON: bool = matches!(module_path!().as_bytes(), [b't', b'h', b'r', ..]);

/// One installation: a data directory, a folder to be a location, and a
/// folder of ordinary files.
pub struct Bench {
    // Before the folder, so that it has ended when the folder goes.
    pub daemon: Option<Daemon>,
    pub dir: tempfile::TempDir,
}

/// A daemon of a test, which ends with it however the test ends.
pub struct Daemon(pub Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What one command did.
pub struct Ran {
    pub status: i32,
    pub out: String,
    pub err: String,
    pub raw: Vec<u8>,
}

impl Ran {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|error| panic!("not JSON ({error}):\n{}\n{}", self.out, self.err))
    }

    pub fn error(&self) -> Value {
        let value: Value = serde_json::from_str(&self.err)
            .unwrap_or_else(|error| panic!("the failure is not JSON ({error}):\n{}", self.err));
        value["error"].clone()
    }

    #[track_caller]
    pub fn ok(self) -> Self {
        assert_eq!(self.status, 0, "failed:\n{}\n{}", self.out, self.err);
        self
    }

    #[track_caller]
    pub fn fails(self, status: i32) -> Self {
        assert_eq!(
            self.status, status,
            "stdout:\n{}\nstderr:\n{}",
            self.out, self.err
        );
        self
    }
}

impl Bench {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("plain")).unwrap();
        let mut bench = Self { daemon: None, dir };
        if THROUGH_A_DAEMON {
            bench.start_daemon();
        }
        bench
    }

    /// Runs a daemon until the end of the test. While it runs no command
    /// can work by itself: the daemon has the data folder.
    pub fn start_daemon(&mut self) {
        let daemon = self
            .command(&["daemon", "run"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.daemon = Some(Daemon(daemon));
        // The first start of a newly built program can take a Mac a minute
        // or more, while it checks it: not part of what `until` measures.
        self.run(&["--version"]).ok();
        // Answered, and not only named: a killed daemon's name stays.
        until("the daemon answers", || {
            self.run(&["daemon", "status"]).status == 0
        });
    }

    /// Where the daemon listens, as it says beside the lock.
    pub fn socket(&self) -> Option<PathBuf> {
        let said = std::fs::read(self.path("data/ferry.lock")).ok()?;
        let said: Value = serde_json::from_slice(&said).ok()?;
        said["socket"].as_str().map(PathBuf::from)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn text(&self, name: &str) -> String {
        self.path(name).to_string_lossy().into_owned()
    }

    /// A command with a clean environment: only what the test gives.
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ferry"));
        command
            .args(args)
            .env_clear()
            .env("FERRY_DATA_DIR", self.path("data"))
            .env("FERRY_SECRETS", "file")
            .env("HOME", self.path("home"))
            // Without one the system's usual folders are searched, and
            // `ferry daemon install` would find the real `launchctl`.
            .env("PATH", self.path("tools"))
            // Nor one that Ferry names by its whole path, nor the keyring.
            .env("FERRY_TEST_TOOLS", self.path("tools"))
            .current_dir(self.dir.path())
            .stdin(Stdio::null());
        command
    }

    pub fn finish(output: Output) -> Ran {
        Ran {
            status: output.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&output.stdout).into_owned(),
            err: String::from_utf8_lossy(&output.stderr).into_owned(),
            raw: output.stdout,
        }
    }

    /// Starts a command and leaves it running.
    pub fn spawn(&self, args: &[&str]) -> Child {
        self.command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    /// Runs with no password available from anywhere.
    pub fn run(&self, args: &[&str]) -> Ran {
        Self::finish(self.command(args).output().unwrap())
    }

    /// Runs with the password in the environment.
    pub fn with_password(&self, password: &str, args: &[&str]) -> Ran {
        let mut command = self.command(args);
        command.env("FERRY_VAULT_PASSWORD", password);
        Self::finish(command.output().unwrap())
    }

    /// Runs with `text` on standard input.
    pub fn with_stdin(&self, text: &str, args: &[&str]) -> Ran {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A command that does not read it may be gone before it is written.
        let _ = child.stdin.take().unwrap().write_all(text.as_bytes());
        Self::finish(child.wait_with_output().unwrap())
    }

    pub fn write(&self, name: &str, content: &[u8]) -> String {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path.to_string_lossy().into_owned()
    }
}

/// Waits until `done`, for up to a minute.
#[track_caller]
pub fn until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(60), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
