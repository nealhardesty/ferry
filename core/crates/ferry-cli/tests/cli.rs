//! The built `ferry` binary, end to end, in a temporary data directory.
//!
//! Every test starts real processes: what is checked is what a person or
//! a script at a shell would see, exit statuses included. A new process
//! for each command is also what proves that nothing a vault needs is
//! kept in memory between them.

// A test may unwrap: a panic is how it fails.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

const PASSWORD: &str = "correct horse battery staple";

/// One installation: a data directory, a folder to be a location, and a
/// folder of ordinary files.
struct Bench {
    dir: tempfile::TempDir,
}

/// What one command did.
struct Ran {
    status: i32,
    out: String,
    err: String,
    raw: Vec<u8>,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|error| panic!("not JSON ({error}):\n{}\n{}", self.out, self.err))
    }

    fn error(&self) -> Value {
        let value: Value = serde_json::from_str(&self.err)
            .unwrap_or_else(|error| panic!("the failure is not JSON ({error}):\n{}", self.err));
        value["error"].clone()
    }

    #[track_caller]
    fn ok(self) -> Self {
        assert_eq!(self.status, 0, "failed:\n{}\n{}", self.out, self.err);
        self
    }

    #[track_caller]
    fn fails(self, status: i32) -> Self {
        assert_eq!(
            self.status, status,
            "stdout:\n{}\nstderr:\n{}",
            self.out, self.err
        );
        self
    }
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("plain")).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn text(&self, name: &str) -> String {
        self.path(name).to_string_lossy().into_owned()
    }

    /// A command with a clean environment: only what the test gives.
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ferry"));
        command
            .args(args)
            .env_clear()
            .env("FERRY_DATA_DIR", self.path("data"))
            .env("FERRY_SECRETS", "file")
            .env("HOME", self.path("home"))
            .current_dir(self.dir.path())
            .stdin(Stdio::null());
        command
    }

    fn finish(output: Output) -> Ran {
        Ran {
            status: output.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&output.stdout).into_owned(),
            err: String::from_utf8_lossy(&output.stderr).into_owned(),
            raw: output.stdout,
        }
    }

    /// Runs with no password available from anywhere.
    fn run(&self, args: &[&str]) -> Ran {
        Self::finish(self.command(args).output().unwrap())
    }

    /// Runs with the password in the environment.
    fn with_password(&self, password: &str, args: &[&str]) -> Ran {
        let mut command = self.command(args);
        command.env("FERRY_VAULT_PASSWORD", password);
        Self::finish(command.output().unwrap())
    }

    /// Runs with `text` on standard input.
    fn with_stdin(&self, text: &str, args: &[&str]) -> Ran {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        Self::finish(child.wait_with_output().unwrap())
    }

    fn write(&self, name: &str, content: &[u8]) -> String {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path.to_string_lossy().into_owned()
    }

    /// A device location called `Disk`, and a vault `Papers` inside it.
    fn with_vault(extra: &[&str]) -> Self {
        let bench = Self::new();
        bench
            .run(&["location", "add", "Disk", &bench.text("disk"), "--create"])
            .ok();
        let mut args = vec!["vault", "create", "Papers", "--in", "Disk:vaults/papers"];
        args.extend_from_slice(extra);
        bench.with_password(PASSWORD, &args).ok();
        bench
    }
}

/// Every file under `root`, by its path relative to it.
fn files_under(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                found.insert(relative, std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn names(listing: &Value) -> Vec<String> {
    listing["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn version_help_and_a_wrong_command() {
    let bench = Bench::new();
    let version = bench.run(&["--version"]).ok();
    assert!(
        version
            .out
            .starts_with(&format!("ferry {}", env!("CARGO_PKG_VERSION")))
    );
    let help = bench.run(&[]).ok();
    for word in [
        "vault",
        "ls",
        "put",
        "connection",
        "location",
        "doctor",
        "sync",
    ] {
        assert!(
            help.out.contains(&format!("\n  {word} ")),
            "{word} is missing from help"
        );
    }
    assert!(
        bench
            .run(&["help", "vault"])
            .ok()
            .out
            .contains("ferry vault create")
    );
    assert!(
        bench
            .run(&["vault", "create", "--help"])
            .ok()
            .out
            .contains("--cipher")
    );
    assert!(
        bench
            .run(&["help", "exit-codes"])
            .ok()
            .out
            .contains("11  locked")
    );

    let wrong = bench.run(&["teleport"]).fails(2);
    assert!(wrong.err.contains("not a ferry command"));
    assert!(wrong.out.is_empty());
    let wrong = bench.run(&["--json", "ls"]).fails(2);
    assert_eq!(wrong.error()["code"], "cli.usage");
    bench.run(&["ls", "--no-such-flag", "x"]).fails(2);
    bench.run(&["--secrets", "nonsense", "doctor"]).fails(2);
    bench.run(&["--secrets=nonsense", "doctor"]).fails(2);
    // Nothing above needed the core, so no data directory was made.
    assert!(!bench.path("data").exists());
}

#[test]
fn doctor_finds_a_new_installation_sound() {
    let bench = Bench::new();
    let report = bench.run(&["doctor", "--json", "--full"]).ok().json();
    assert_eq!(report["sound"], true);
    assert_eq!(report["secret_store"], "file");
    assert_eq!(report["start"]["database_created"], true);
    assert_eq!(report["database"]["full_check"], true);
    assert_eq!(report["self_test"]["passed"], true);
    assert!(report["backends"].as_array().unwrap().len() >= 4);
    let again = bench.run(&["doctor"]).ok();
    assert!(again.out.contains("all sound"));
    assert!(!again.out.contains("created just now"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(bench.path("data"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "the data directory is the owner's alone");
    }
}

#[test]
fn files_go_in_and_out_of_a_plain_location() {
    let bench = Bench::new();
    bench.write("plain/a.txt", b"alpha");
    bench.write("plain/sub/b.bin", &vec![9_u8; 300_000]);
    bench.write("plain/sub/deep/c.txt", b"");
    let added = bench
        .run(&[
            "location",
            "add",
            "Disk",
            &bench.text("disk"),
            "--create",
            "--json",
        ])
        .ok()
        .json();
    assert_eq!(added["kind"], "device");
    assert!(
        added["abilities"]["abilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "write")
    );

    // One file to a new name; then a whole folder.
    let sent = bench
        .run(&[
            "put",
            &bench.text("plain/a.txt"),
            "Disk:letters/first.txt",
            "--json",
        ])
        .ok()
        .json();
    assert_eq!(
        (sent["files"].as_u64(), sent["bytes"].as_u64()),
        (Some(1), Some(5))
    );
    let sent = bench
        .run(&["put", "-r", &bench.text("plain"), "Disk:", "--json"])
        .ok()
        .json();
    assert_eq!(sent["files"], 3);
    assert_eq!(sent["bytes"], 300_005);

    let listing = bench.run(&["ls", "Disk:", "--json"]).ok().json();
    assert_eq!(names(&listing), ["letters", "plain"]);
    let long = bench.run(&["ls", "-l", "Disk:plain/sub"]).ok();
    assert!(long.out.contains("300.0 kB") && long.out.contains("b.bin"));
    assert_eq!(bench.run(&["ls", "Disk:plain"]).ok().out, "sub/\na.txt\n");

    let stat = bench
        .run(&["stat", "Disk:plain/sub/b.bin", "--json"])
        .ok()
        .json();
    assert_eq!(stat["size"], 300_000);
    assert_eq!(stat["kind"], "file");
    assert_eq!(
        bench.run(&["cat", "Disk:letters/first.txt"]).ok().out,
        "alpha"
    );
    assert_eq!(
        bench.run(&["cat", "Disk:plain/sub/b.bin"]).ok().raw,
        vec![9_u8; 300_000]
    );

    // Nothing is replaced without --force.
    let clash = bench
        .run(&[
            "put",
            &bench.text("plain/a.txt"),
            "Disk:letters/first.txt",
            "--json",
        ])
        .fails(7);
    assert_eq!(clash.error()["code"], "files.exists");
    bench
        .run(&[
            "put",
            "-f",
            &bench.text("plain/sub/deep/c.txt"),
            "Disk:letters/first.txt",
        ])
        .ok();
    assert_eq!(bench.run(&["cat", "Disk:letters/first.txt"]).ok().out, "");
    // In a folder, what is there is left alone and listed.
    let again = bench
        .run(&["put", "-r", &bench.text("plain"), "Disk:", "--json"])
        .ok()
        .json();
    assert_eq!(again["files"], 0);
    assert_eq!(again["skipped"].as_array().unwrap().len(), 3);

    bench.run(&["mkdir", "Disk:made/here"]).ok();
    bench
        .run(&["mv", "Disk:plain/a.txt", "Disk:made/here"])
        .ok();
    bench
        .run(&["mv", "Disk:made/here/a.txt", "Disk:made/renamed.txt"])
        .ok();
    assert_eq!(
        bench.run(&["cat", "Disk:made/renamed.txt"]).ok().out,
        "alpha"
    );
    bench
        .run(&["mv", "Disk:made/renamed.txt", "Disk:letters/first.txt"])
        .fails(7);

    let fetched = bench
        .run(&["get", "-r", "Disk:plain", &bench.text("back"), "--json"])
        .ok()
        .json();
    assert_eq!(fetched["files"], 2);
    assert_eq!(
        std::fs::read(bench.path("back/sub/b.bin")).unwrap(),
        vec![9_u8; 300_000]
    );
    assert_eq!(
        std::fs::read(bench.path("back/sub/deep/c.txt")).unwrap(),
        b""
    );
    bench.run(&["get", "Disk:made/renamed.txt"]).ok();
    assert_eq!(std::fs::read(bench.path("renamed.txt")).unwrap(), b"alpha");
    bench.run(&["get", "Disk:made/renamed.txt"]).fails(7);
    bench
        .run(&["get", "Disk:plain", &bench.text("nope")])
        .fails(2);

    bench.run(&["rm", "Disk:plain"]).fails(7);
    let removed = bench.run(&["rm", "-r", "Disk:plain", "--json"]).ok().json();
    assert_eq!(removed["files"], 2);
    bench.run(&["rm", "Disk:plain"]).fails(5);
    bench.run(&["rm", "-f", "Disk:plain"]).ok();
    bench.run(&["rm", "-r", "Disk:"]).fails(2);
    bench.run(&["ls", "Disk:plain"]).fails(5);
    bench.run(&["ls", "Nowhere:"]).fails(5);
    bench.run(&["cat", "Disk:made"]).fails(7);
    assert!(
        bench.path("disk/made/renamed.txt").is_file(),
        "the folder on disk is the location"
    );
}

#[test]
fn a_vault_is_created_written_read_renamed_and_deleted_across_processes() {
    let bench = Bench::with_vault(&[]);
    let secret = b"the quick brown fox jumps over the lazy dog";
    let source = bench.write("plain/return.txt", secret);
    bench.write(
        "plain/big.bin",
        &(0..200_000_u32)
            .map(|n| (n % 251) as u8)
            .collect::<Vec<_>>(),
    );

    // The vault is a location under its own name, locked in every new
    // process: without a password there is nothing to see.
    let locked = bench.run(&["ls", "Papers:", "--json"]).fails(11);
    assert_eq!(locked.error()["kind"], "locked");
    assert_eq!(locked.error()["waiting"], true);

    let sent = bench
        .with_password(PASSWORD, &["put", &source, "Papers:taxes/2026/", "--json"])
        .ok()
        .json();
    assert_eq!(sent["bytes"], secret.len());
    bench
        .with_password(
            PASSWORD,
            &["put", &bench.text("plain/big.bin"), "Papers:big.bin"],
        )
        .ok();

    // Read back in another process, the password from standard input.
    let read = bench
        .with_stdin(
            &format!("{PASSWORD}\n"),
            &["cat", "Papers:taxes/2026/return.txt", "--password-stdin"],
        )
        .ok();
    assert_eq!(read.raw, secret);
    let big = bench
        .with_password(PASSWORD, &["cat", "Papers:big.bin"])
        .ok();
    assert_eq!(big.raw, std::fs::read(bench.path("plain/big.bin")).unwrap());
    let listing = bench
        .with_password(PASSWORD, &["ls", "Papers:", "--json"])
        .ok()
        .json();
    assert_eq!(names(&listing), ["taxes", "big.bin"]);
    let stat = bench
        .with_password(
            PASSWORD,
            &["stat", "Papers:taxes/2026/return.txt", "--json"],
        )
        .ok()
        .json();
    assert_eq!(
        stat["size"],
        secret.len(),
        "the real size, not the encrypted one"
    );

    bench
        .with_password(
            PASSWORD,
            &[
                "mv",
                "Papers:taxes/2026/return.txt",
                "Papers:taxes/filed.txt",
            ],
        )
        .ok();
    bench
        .with_password(PASSWORD, &["mkdir", "Papers:empty/folder"])
        .ok();
    bench
        .with_password(PASSWORD, &["rm", "-r", "Papers:taxes/2026"])
        .ok();
    bench
        .with_password(PASSWORD, &["rm", "Papers:big.bin"])
        .ok();
    let listing = bench
        .with_password(PASSWORD, &["ls", "Papers:taxes", "--json"])
        .ok()
        .json();
    assert_eq!(names(&listing), ["filed.txt"]);
    let fetched = bench.path("fetched.txt");
    bench
        .with_password(
            PASSWORD,
            &["get", "Papers:taxes/filed.txt", &fetched.to_string_lossy()],
        )
        .ok();
    assert_eq!(std::fs::read(&fetched).unwrap(), secret);

    // A wrong password is its own exit status, and changes nothing.
    let wrong = bench
        .with_password("not the password", &["ls", "Papers:", "--json"])
        .fails(3);
    assert_eq!(wrong.error()["code"], "vault.password.wrong");
    assert_eq!(wrong.error()["kind"], "auth");
    bench
        .with_stdin(
            "also wrong\n",
            &["vault", "unlock", "Papers", "--password-stdin"],
        )
        .fails(3);

    // Nothing on disk is in the clear: not a name, not a byte of content.
    let stored = files_under(&bench.path("disk"));
    assert!(stored.contains_key("vaults/papers/vault.cryptomator"));
    assert!(stored.contains_key("vaults/papers/masterkey.cryptomator"));
    for (path, bytes) in &stored {
        assert!(!path.contains("taxes") && !path.contains("filed"), "{path}");
        assert!(!contains(bytes, b"quick brown"), "{path} holds cleartext");
    }
    // And the password is nowhere ferry writes.
    for (path, bytes) in files_under(&bench.path("data")) {
        assert!(
            !contains(&bytes, PASSWORD.as_bytes()),
            "{path} holds the password"
        );
    }
}

#[test]
fn a_kept_password_unlocks_later_commands_until_the_vault_is_locked() {
    let bench = Bench::with_vault(&[]);
    bench
        .with_password(PASSWORD, &["mkdir", "Papers:inside"])
        .ok();
    bench.run(&["ls", "Papers:"]).fails(11);

    let kept = bench
        .with_password(PASSWORD, &["vault", "unlock", "Papers", "--keep", "--json"])
        .ok()
        .json();
    assert_eq!(kept["vault"]["keep_password"], true);
    assert_eq!(kept["vault"]["unattended"], false);
    // Now no command asks.
    assert_eq!(bench.run(&["ls", "Papers:"]).ok().out, "inside/\n");
    bench.run(&["vault", "unlock", "Papers"]).ok();
    let info = bench
        .run(&["vault", "info", "Papers", "--json"])
        .ok()
        .json();
    assert_eq!(info["unlocked"], false, "info does not unlock");
    assert_eq!(info["storage"]["name"], "Papers (encrypted)");

    // The password is in the secret store, and only there.
    let secrets = std::fs::read(bench.path("data/secrets.json")).unwrap();
    assert!(contains(&secrets, PASSWORD.as_bytes()));
    for (path, bytes) in files_under(&bench.path("data")) {
        if path != "secrets.json" {
            assert!(
                !contains(&bytes, PASSWORD.as_bytes()),
                "{path} holds the password"
            );
        }
    }

    let locked = bench
        .run(&["vault", "lock", "Papers", "--json"])
        .ok()
        .json();
    assert_eq!(locked["forgotten"][0], "Papers");
    let secrets = std::fs::read(bench.path("data/secrets.json")).unwrap();
    assert!(
        !contains(&secrets, PASSWORD.as_bytes()),
        "locking forgets the password"
    );
    bench.run(&["ls", "Papers:"]).fails(11);
    assert_eq!(
        bench.with_password(PASSWORD, &["ls", "Papers:"]).ok().out,
        "inside/\n"
    );

    // Keeping checks the password first.
    bench
        .with_password("wrong", &["vault", "unlock", "Papers", "--keep"])
        .fails(3);
    bench.run(&["ls", "Papers:"]).fails(11);
    bench
        .run(&["vault", "unlock", "Papers", "--unattended"])
        .fails(2);
    bench
        .with_password(
            PASSWORD,
            &["vault", "set", "Papers", "--keep", "--unattended"],
        )
        .ok();
    assert_eq!(bench.run(&["ls", "Papers:"]).ok().out, "inside/\n");
    let all = bench.run(&["vault", "lock", "--all", "--json"]).ok().json();
    assert_eq!(all["forgotten"].as_array().unwrap().len(), 1);
}

#[test]
fn vaults_are_detected_added_described_and_removed() {
    let bench = Bench::with_vault(&["--cipher", "ctr-hmac", "--lock-after", "90"]);
    let list = bench.run(&["vault", "list", "--json"]).ok().json();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["vault"]["name"], "Papers");
    assert_eq!(list[0]["lock_after_secs"], 90);
    assert_eq!(list[0]["unaudited"], true);
    assert!(
        bench
            .run(&["vault", "list"])
            .ok()
            .out
            .contains("after 90 s idle")
    );

    let found = bench
        .run(&["vault", "detect", "Disk:vaults/papers", "--json"])
        .ok()
        .json();
    assert_eq!(found["holds"], "cryptomator");
    assert_eq!(found["supported"], true);
    assert_eq!(
        bench
            .run(&["vault", "detect", "Disk:", "--json"])
            .ok()
            .json()["holds"],
        "not_a_vault"
    );

    // A second vault in the same folder is refused before a password is
    // asked for; a second name for the same vault is refused too.
    let again = bench
        .run(&[
            "vault",
            "create",
            "Twice",
            "--in",
            "Disk:vaults/papers",
            "--json",
        ])
        .fails(7);
    assert_eq!(again.error()["code"], "vault.exists");
    let twice = bench
        .run(&[
            "vault",
            "add",
            "Twice",
            "--in",
            "Disk:vaults/papers",
            "--json",
        ])
        .fails(7);
    assert_eq!(twice.error()["code"], "vault.already-added");
    bench
        .run(&["vault", "add", "Nothing", "--in", "Disk:"])
        .fails(5);
    bench
        .run(&["vault", "create", "Nested", "--in", "Papers:x"])
        .fails(11);

    bench
        .with_password(
            PASSWORD,
            &["put", &bench.write("plain/kept.txt", b"kept"), "Papers:"],
        )
        .ok();
    let before = files_under(&bench.path("disk"));
    let renamed = bench
        .run(&[
            "vault",
            "set",
            "Papers",
            "--name",
            "Archive",
            "--lock-after",
            "0",
            "--json",
        ])
        .ok()
        .json();
    assert_eq!(renamed["vault"]["name"], "Archive");
    assert_eq!(renamed["lock_after_secs"], 0);
    assert_eq!(
        bench
            .with_password(PASSWORD, &["cat", "Archive:kept.txt"])
            .ok()
            .out,
        "kept"
    );

    // The locations under a vault cannot be pulled out from under it.
    bench.run(&["location", "remove", "Archive"]).fails(7);
    bench
        .run(&["location", "remove", "Papers (encrypted)"])
        .fails(7);
    let removed = bench.run(&["vault", "remove", "Archive"]).ok();
    assert!(removed.out.contains("not touched"));
    assert_eq!(
        files_under(&bench.path("disk")),
        before,
        "removing a vault touches no file"
    );
    bench.run(&["ls", "Archive:"]).fails(5);

    // Added again, as a vault made elsewhere would be; the cipher is read
    // from the vault itself.
    let added = bench
        .run(&[
            "vault",
            "add",
            "Back",
            "--in",
            "Papers (encrypted)",
            "--json",
        ])
        .ok()
        .json();
    assert_eq!(added["unlocked"], false);
    assert_eq!(
        bench
            .with_password(PASSWORD, &["cat", "Back:kept.txt"])
            .ok()
            .out,
        "kept"
    );
    let notices = bench.run(&["vault", "notices", "--json"]).ok().json();
    assert_eq!(notices[0]["code"], "vault.unaudited");
    assert!(
        bench
            .run(&["vault", "notices"])
            .ok()
            .out
            .starts_with("CAUTION")
    );
}

#[test]
fn creating_a_vault_says_it_is_unaudited_and_asks_for_a_real_password() {
    let bench = Bench::new();
    bench
        .run(&["location", "add", "Disk", &bench.text("disk"), "--create"])
        .ok();
    bench
        .with_password("", &["vault", "create", "Empty", "--in", "Disk:e"])
        .fails(2);
    bench
        .run(&["vault", "create", "NoPassword", "--in", "Disk:n"])
        .fails(11);
    bench
        .with_password(
            PASSWORD,
            &[
                "vault", "create", "Bad", "--in", "Disk:b", "--cipher", "rot13",
            ],
        )
        .fails(2);
    bench
        .with_password(
            PASSWORD,
            &["vault", "create", "Bad", "--in", "Disk:b", "--unattended"],
        )
        .fails(2);
    bench
        .with_password(PASSWORD, &["vault", "create", "Bad"])
        .fails(2);
    assert!(
        bench
            .run(&["vault", "list", "--json"])
            .ok()
            .json()
            .as_array()
            .unwrap()
            .is_empty()
    );

    let made = bench
        .with_stdin(
            &format!("{PASSWORD}\n"),
            &[
                "vault",
                "create",
                "Good",
                "--in",
                "Disk:g",
                "--password-stdin",
                "--keep",
            ],
        )
        .ok();
    assert!(
        made.out.contains("Unaudited"),
        "the notice is shown:\n{}",
        made.out
    );
    assert!(made.out.contains("second copy"));
    assert_eq!(bench.run(&["ls", "Good:"]).ok().out, "");
    let json = bench
        .with_password(
            PASSWORD,
            &["vault", "create", "Other", "--in", "Disk:o", "--json"],
        )
        .ok()
        .json();
    assert_eq!(json["notices"][0]["code"], "vault.unaudited");
    assert_eq!(json["cipher"], "aes_gcm");
    assert_eq!(json["unlocked"], true);
}

#[test]
fn files_copy_between_a_plain_location_and_a_vault() {
    let bench = Bench::with_vault(&["--keep"]);
    bench.write("disk/photos/2026/a.jpg", &vec![3_u8; 70_000]);
    bench.write("disk/photos/note.txt", b"hello");

    let into = bench
        .run(&["cp", "-r", "Disk:photos", "Papers:", "--json"])
        .ok()
        .json();
    assert_eq!(into["files"], 2);
    assert_eq!(into["bytes"], 70_005);
    bench.run(&["cp", "Disk:photos", "Papers:again"]).fails(2);
    assert_eq!(
        bench.run(&["ls", "Papers:photos"]).ok().out,
        "2026/\nnote.txt\n"
    );

    bench
        .run(&[
            "location",
            "add",
            "Restore",
            &bench.text("restore"),
            "--create",
        ])
        .ok();
    let out = bench
        .run(&["cp", "-r", "Papers:photos", "Restore:", "--json"])
        .ok()
        .json();
    assert_eq!(out["files"], 2);
    let restored = files_under(&bench.path("restore"));
    assert_eq!(restored["photos/2026/a.jpg"], vec![3_u8; 70_000]);
    assert_eq!(restored["photos/note.txt"], b"hello");
    bench
        .run(&["cp", "Papers:photos/note.txt", "Restore:photos/note.txt"])
        .fails(7);
    bench
        .run(&[
            "cp",
            "-f",
            "Papers:photos/note.txt",
            "Restore:photos/note.txt",
        ])
        .ok();
    bench
        .run(&["mv", "Papers:photos/note.txt", "Restore:elsewhere.txt"])
        .fails(8);
}

#[test]
fn locations_are_listed_shown_renamed_probed_and_removed() {
    let bench = Bench::new();
    bench
        .run(&["location", "add", "Missing", &bench.text("nowhere")])
        .fails(5);
    bench
        .run(&["location", "add", "A", &bench.text("a"), "--create"])
        .ok();
    bench
        .run(&["location", "add", "a", &bench.text("a2"), "--create"])
        .ok();
    // By exact name, by number, and not by a guess between two.
    assert_eq!(
        bench.run(&["location", "show", "A", "--json"]).ok().json()["id"],
        1
    );
    assert_eq!(
        bench.run(&["location", "show", "#2", "--json"]).ok().json()["name"],
        "a"
    );
    bench.run(&["location", "rename", "a", "Second"]).ok();
    let list = bench.run(&["location", "list", "--json"]).ok().json();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(bench.run(&["location", "list"]).ok().out.contains("Second"));

    let probe = bench
        .run(&["location", "probe", "Second", "--json"])
        .ok()
        .json();
    assert!(probe["lines"].as_array().unwrap().len() >= 10);
    assert!(
        bench
            .run(&["location", "probe", "Second"])
            .ok()
            .out
            .contains("ABILITY")
    );
    assert!(
        files_under(&bench.path("a2")).is_empty(),
        "the probe cleans up after itself"
    );
    let usage = bench.run(&["location", "usage", "A", "--json"]).ok().json();
    assert!(usage["available"].as_u64().unwrap() > 0);

    bench.run(&["location", "remove", "Second"]).ok();
    bench.run(&["location", "show", "Second"]).fails(5);
    assert!(
        bench.path("a2").is_dir(),
        "removing a location deletes nothing"
    );
    bench
        .run(&["location", "add", "Both", "x", "--connection", "y"])
        .fails(2);
}

#[test]
fn a_connection_keeps_its_secret_in_the_secret_store_and_a_dead_server_is_unreachable() {
    let bench = Bench::new();
    let smb = [
        "connection",
        "add",
        "nas",
        "--kind",
        "smb",
        "--host",
        "127.0.0.1",
        "--port",
        "1",
        "--share",
        "media",
        "--user",
        "me",
    ];
    let secret = "s3cr3t-for-the-nas";
    let with_secret = |args: &[&str]| {
        let mut command = bench.command(args);
        command.env("FERRY_CONNECTION_SECRET", secret);
        Bench::finish(command.output().unwrap())
    };
    // Nothing listens on port 1: the connection is tried, fails, and is
    // not saved.
    if cfg!(feature = "smb") {
        let refused = with_secret(&smb).fails(4);
        assert!(refused.err.contains("not saved"), "{}", refused.err);
        assert!(
            bench
                .run(&["connection", "list", "--json"])
                .ok()
                .json()
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    let mut saved: Vec<&str> = smb.to_vec();
    saved.extend(["--no-test", "--json"]);
    let added = with_secret(&saved).ok().json();
    assert_eq!(added["kind"], "smb");
    assert_eq!(added["has_secret"], true);
    assert_eq!(added["settings"]["smb"]["host"], "127.0.0.1");
    assert!(!added.to_string().contains(secret));

    for (path, bytes) in files_under(&bench.path("data")) {
        let holds = contains(&bytes, secret.as_bytes());
        assert_eq!(
            holds,
            path == "secrets.json",
            "{path}: the secret is in the secret store only"
        );
    }
    assert!(
        bench
            .run(&["connection", "show", "nas"])
            .ok()
            .out
            .contains("smb://me@127.0.0.1/media")
    );
    if cfg!(feature = "smb") {
        let test = bench.run(&["connection", "test", "nas", "--json"]).fails(4);
        let report = test.json();
        assert_eq!(report["ok"], false);
        assert_eq!(report["state"], "unreachable");
        assert!(!test.out.contains(secret) && !test.err.contains(secret));
    }
    bench
        .run(&["connection", "add", "bad", "--kind", "gopher"])
        .fails(2);
    bench
        .run(&["connection", "add", "bad", "--kind", "smb", "--host", "h"])
        .fails(2);
    bench.run(&["connection", "remove", "nas"]).ok();
    let secrets = std::fs::read(bench.path("data/secrets.json")).unwrap();
    assert!(
        !contains(&secrets, secret.as_bytes()),
        "removing a connection removes its secret"
    );
}

#[test]
fn settings_and_accounts_are_read_and_changed() {
    let bench = Bench::new();
    let all = bench.run(&["settings", "list", "--json"]).ok().json();
    assert!(all.as_array().unwrap().len() >= 40);
    let key = all[0]["key"].as_str().unwrap().to_owned();
    assert!(
        bench
            .run(&["settings", "list", "--changed", "--json"])
            .ok()
            .json()
            .as_array()
            .unwrap()
            .is_empty()
    );
    bench
        .run(&["settings", "set", "app.example", "plain text"])
        .ok();
    assert_eq!(
        bench.run(&["settings", "get", "app.example"]).ok().out,
        "\"plain text\"\n"
    );
    bench
        .run(&["settings", "set", "app.example", "[1, 2]"])
        .ok();
    assert_eq!(
        bench
            .run(&["settings", "get", "app.example", "--json"])
            .ok()
            .json()["value_json"],
        "[1,2]"
    );
    bench.run(&["settings", "reset", "app.example"]).ok();
    bench.run(&["settings", "get", "no.such.key"]).fails(5);
    bench.run(&["settings", "reset", &key]).ok();

    let mut command = bench.command(&[
        "account", "add", "Me", "--kind", "github", "--login", "me", "--json",
    ]);
    command.env("FERRY_ACCOUNT_TOKEN", "ghp_not_a_real_token");
    let added = Bench::finish(command.output().unwrap()).ok().json();
    assert_eq!(added["has_token"], true);
    assert!(!added.to_string().contains("ghp_not_a_real_token"));
    assert!(
        bench
            .run(&["account", "list"])
            .ok()
            .out
            .contains("signed in")
    );
    bench.run(&["account", "remove", "Me"]).ok();
    assert!(
        bench
            .run(&["account", "list", "--json"])
            .ok()
            .json()
            .as_array()
            .unwrap()
            .is_empty()
    );
    bench.run(&["account", "remove", "Me"]).fails(5);
}

#[test]
fn a_file_in_a_vault_is_served_on_loopback_while_the_command_runs() {
    use std::io::{BufRead, BufReader, Read};
    let bench = Bench::with_vault(&["--keep"]);
    let song: Vec<u8> = (0..90_000_u32).map(|n| (n % 251) as u8).collect();
    bench
        .run(&["put", &bench.write("plain/song.mp3", &song), "Papers:"])
        .ok();
    bench.run(&["play-url", "Papers:"]).fails(8);
    bench.run(&["play-url", "Papers:missing.mp3"]).fails(5);

    let mut child = bench
        .command(&["play-url", "Papers:song.mp3", "--for", "20"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = line.trim().to_owned();
    assert!(
        url.starts_with("http://127.0.0.1:") && url.ends_with("/song.mp3"),
        "{url}"
    );

    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    write!(
        stream,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nRange: bytes=40000-40099\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    assert!(String::from_utf8_lossy(&answer[..split]).starts_with("HTTP/1.1 206"));
    assert_eq!(
        &answer[split + 4..],
        &song[40_000..40_100],
        "decrypted, and the right bytes"
    );

    child.kill().unwrap();
    child.wait().unwrap();
    assert!(
        std::net::TcpStream::connect(host).is_err(),
        "the address dies with the command"
    );
}

#[test]
fn what_is_not_built_says_so_and_completions_cover_every_command() {
    let bench = Bench::new();
    let sync = bench.run(&["sync", "run", "x", "--json"]).fails(8);
    assert_eq!(sync.error()["code"], "cli.sync.not-built");
    for shell in ["bash", "zsh", "fish"] {
        let script = bench.run(&["completions", shell]).ok().out;
        for word in ["vault", "unlock", "password-stdin", "connection", "cipher"] {
            assert!(script.contains(word), "{shell}: {word}");
        }
    }
    bench.run(&["completions", "powershell"]).fails(2);
    // The bash script is real bash.
    let script = bench.run(&["completions", "bash"]).ok().out;
    let path = bench.write("ferry.bash", script.as_bytes());
    let check = Command::new("bash").args(["-n", &path]).output().unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
}
