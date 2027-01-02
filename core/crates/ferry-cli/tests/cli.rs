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

/// SPEC §10.4, §24.6. A vault's keys last for one command, so the choice
/// to skip what cannot be decrypted belongs to the commands that read:
/// `ls`, `cat` and `get`. Without it a folder with an unreadable entry
/// fails, whole; with it the rest of the folder is there to be saved.
#[test]
fn a_damaged_vault_is_read_with_skip_unreadable_on_the_commands_that_read() {
    let bench = Bench::with_vault(&[]);
    let good = bench.write("plain/good.txt", b"still readable");
    let lost = bench.write("plain/lost.bin", &[7_u8; 1000]);
    for source in [&good, &lost] {
        bench
            .with_password(PASSWORD, &["put", source, "Papers:"])
            .ok();
    }
    // One encrypted name stops decrypting: a character of it changed, as
    // a sync service's conflict copy would leave it. (An encrypted file
    // is its content, a header of 68 bytes and 28 for the one chunk.)
    let storage = bench.path("disk/vaults/papers");
    let victim = files_under(&storage)
        .into_iter()
        .find(|(_, bytes)| bytes.len() == 1000 + 68 + 28)
        .map(|(path, _)| storage.join(path))
        .expect("the encrypted lost.bin");
    let name = victim.file_name().unwrap().to_string_lossy().into_owned();
    let flipped = format!(
        "{}{}",
        if name.starts_with('A') { "B" } else { "A" },
        &name[1..]
    );
    std::fs::rename(&victim, victim.with_file_name(flipped)).unwrap();
    let before = files_under(&storage);

    // Read the ordinary way, the folder is not listed at all.
    let failed = bench.with_password(PASSWORD, &["ls", "Papers:", "--json"]);
    assert_ne!(failed.status, 0, "{}", failed.out);
    assert_eq!(failed.error()["kind"], "corrupt", "{}", failed.err);

    // Asked to skip, each command that reads gets at what is left.
    let listing = bench
        .with_password(PASSWORD, &["ls", "Papers:", "--skip-unreadable", "--json"])
        .ok()
        .json();
    assert_eq!(names(&listing), ["good.txt"]);
    let read = bench
        .with_password(PASSWORD, &["cat", "--skip-unreadable", "Papers:good.txt"])
        .ok();
    assert_eq!(read.raw, b"still readable");
    let saved = bench.text("saved");
    bench
        .with_password(
            PASSWORD,
            &["get", "-r", "--skip-unreadable", "Papers:", &saved],
        )
        .ok();
    let brought: Vec<Vec<u8>> = files_under(&bench.path("saved")).into_values().collect();
    assert_eq!(brought, [b"still readable".to_vec()]);
    // Reading changed nothing in the vault, and the flag did not outlast
    // its command: the next one fails as before.
    assert_eq!(files_under(&storage), before);
    assert_ne!(
        bench
            .with_password(PASSWORD, &["ls", "Papers:", "--json"])
            .status,
        0
    );
    // It is not a flag of `vault unlock`, where it could do nothing.
    let usage = bench.with_password(
        PASSWORD,
        &["vault", "unlock", "Papers", "--skip-unreadable"],
    );
    assert_ne!(usage.status, 0);
    let help = bench.run(&["ls", "--help"]).ok();
    assert!(help.out.contains("--skip-unreadable"), "{}", help.out);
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

/// SPEC §8.11: with no share named, an SMB connection is to all of the
/// server's shares, and says so.
#[test]
fn an_smb_connection_without_a_share_is_to_all_of_the_servers_shares() {
    let bench = Bench::new();
    let add = |name: &str, extra: &[&str]| {
        let mut args = vec![
            "connection",
            "add",
            name,
            "--kind",
            "smb",
            "--host",
            "nas.invalid",
            "--user",
            "me",
            "--no-test",
            "--json",
        ];
        args.extend(extra);
        let mut command = bench.command(&args);
        command.env("FERRY_CONNECTION_SECRET", "s3cr3t-for-the-nas");
        Bench::finish(command.output().unwrap()).ok().json()
    };
    let all = add("nas", &[]);
    assert_eq!(all["settings"]["smb"]["share"], "");
    let one = add("films", &["--share", "media"]);
    assert_eq!(one["settings"]["smb"]["share"], "media");
    let shown = |name: &str| bench.run(&["connection", "show", name]).ok().out;
    assert!(
        shown("nas").contains("smb://me@nas.invalid (all shares)"),
        "{}",
        shown("nas")
    );
    assert!(shown("films").contains("smb://me@nas.invalid/media"));
    let help = bench.run(&["connection", "add", "--help"]).ok().out;
    assert!(
        help.contains("one share only; without it, all the shares you can open"),
        "{help}"
    );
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
    let sync = bench.run(&["sync", "run", "x", "--json"]).fails(5);
    assert_eq!(sync.error()["code"], "cli.sync.not-found");
    for shell in ["bash", "zsh", "fish"] {
        let script = bench.run(&["completions", shell]).ok().out;
        for word in ["vault", "unlock", "password-stdin", "connection", "cipher"] {
            assert!(script.contains(word), "{shell}: {word}");
        }
    }
    bench.run(&["completions", "powershell"]).fails(2);
    // Google Drive without a client of your own: said, and nothing done.
    let fresh = Bench::new();
    let drive = fresh.run(&["drive", "login", "--json"]).fails(3);
    assert_eq!(drive.error()["code"], "cli.drive.client-id.missing");
    assert!(!fresh.path("data").exists(), "nothing was created");
    assert_eq!(
        bench.run(&["drive", "status", "--json"]).ok().json(),
        serde_json::json!([])
    );
    let backends = bench.run(&["doctor", "--json"]).ok().out;
    assert!(backends.contains("google_drive"), "{backends}");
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

/// SPEC §6.10, D-19: `sync add` and `sync run` are the whole of setting a
/// sync up when its first run only copies and matches. A file that
/// differs brings the question back, and so does `--review-first-run`.
#[test]
fn a_new_sync_runs_without_asking_unless_its_first_run_is_risky_or_reviewed() {
    let bench = two_folders();
    bench.write("a/docs/one.txt", b"one");
    bench.write("a/same.txt", b"same");
    bench.write("b/same.txt", b"same");

    let made = bench
        .run(&["sync", "add", "Pair", "--hub", "A", "--to", "B", "--json"])
        .ok()
        .json();
    assert_eq!(made["sync"]["settings"]["review_first_run"], false);
    assert_eq!(made["sync"]["needs_preview"], false);
    let shown = bench.run(&["sync", "show", "Pair"]).ok().out;
    assert!(
        shown.contains("first run     goes ahead unless a file is different"),
        "{shown}"
    );
    let plan = bench.run(&["sync", "plan", "Pair", "--json"]).ok().json();
    assert_eq!(plan["targets"][0]["guards"], serde_json::json!([]));
    let done = bench.run(&["sync", "run", "Pair", "--json"]).ok().json();
    assert_eq!(done["run"]["result"], "done");
    assert_eq!(done["needs_approval"], false);
    assert_eq!(std::fs::read(bench.path("b/docs/one.txt")).unwrap(), b"one");
    let shown = bench.run(&["sync", "show", "Pair"]).ok().out;
    assert!(!shown.contains("first run"), "it has run: {shown}");

    // A file that differs on the two sides: stopped (21), with the guard
    // named in code and in words, and nothing changed.
    bench
        .run(&["location", "add", "C", &bench.text("c"), "--create"])
        .ok();
    bench.write("c/same.txt", b"not the same at all");
    bench
        .run(&["sync", "add", "Other", "--hub", "A", "--to", "C"])
        .ok();
    let stopped = bench.run(&["sync", "run", "Other", "--json"]).fails(21);
    let stopped = stopped.json();
    assert_eq!(stopped["run"]["detail"], "first_run_conflicts");
    assert_eq!(
        stopped["pairs"][0]["guards"][0]["code"],
        "first_run_conflicts"
    );
    assert_eq!(stopped["pairs"][0]["guards"][0]["conflicts"], 1);
    assert!(!bench.path("c/docs/one.txt").exists());
    let shown = bench.run(&["sync", "show", "Other"]).ok().out;
    assert!(shown.contains("different versions of 1 file:"), "{shown}");
    let words = bench.run(&["errors", "first_run_conflicts"]).ok().out;
    assert!(words.contains("different in the two folders"), "{words}");

    // Made to review its first run, a sync into an empty folder waits
    // too; told not to, it goes ahead.
    bench
        .run(&["location", "add", "D", &bench.text("d"), "--create"])
        .ok();
    let made = bench
        .run(&[
            "sync",
            "add",
            "Careful",
            "--hub",
            "A",
            "--to",
            "D",
            "--mode",
            "add-only",
            "--review-first-run",
            "--json",
        ])
        .ok()
        .json();
    assert_eq!(made["sync"]["settings"]["review_first_run"], true);
    let shown = bench.run(&["sync", "show", "Careful"]).ok().out;
    assert!(
        shown.contains("shows its changes and waits for approval"),
        "{shown}"
    );
    let stopped = bench.run(&["sync", "run", "Careful", "--json"]).fails(21);
    assert_eq!(stopped.json()["pairs"][0]["guards"][0]["code"], "first_run");
    assert!(!bench.path("d/same.txt").exists());
    bench
        .run(&[
            "sync",
            "set",
            "Careful",
            "--review-first-run",
            "--no-review-first-run",
        ])
        .fails(2);
    let set = bench
        .run(&["sync", "set", "Careful", "--no-review-first-run", "--json"])
        .ok()
        .json();
    assert_eq!(set["sync"]["settings"]["review_first_run"], false);
    bench.run(&["sync", "run", "Careful"]).ok();
    assert!(bench.path("d/same.txt").exists());
}

/// Two device locations, `A` and `B`, in folders `a` and `b`.
fn two_folders() -> Bench {
    let bench = Bench::new();
    for (name, folder) in [("A", "a"), ("B", "b")] {
        bench
            .run(&["location", "add", name, &bench.text(folder), "--create"])
            .ok();
    }
    bench
}

#[test]
fn a_two_way_sync_plans_stops_on_its_first_run_is_approved_and_converges() {
    let bench = two_folders();
    bench.write("a/docs/one.txt", b"one");
    bench.write("a/two.txt", b"two");
    bench.write("b/three.txt", b"three");

    // The same folder on both sides is refused, and nothing is made.
    let same = bench
        .run(&["sync", "add", "Bad", "--hub", "A", "--to", "A", "--json"])
        .fails(7);
    assert_eq!(same.error()["code"], "sync.overlap");
    bench.run(&["sync", "add", "Bad", "--hub", "A"]).fails(2);

    let made = bench
        .run(&["sync", "add", "Pair", "--hub", "A", "--to", "B", "--json"])
        .ok()
        .json();
    assert_eq!(made["sync"]["settings"]["mode"], "two_way");
    assert_eq!(made["hub"], "A");
    assert_eq!(made["targets"][0]["first_run"], true);

    // The plan says what and why, and changes nothing.
    let plan = bench.run(&["sync", "plan", "Pair", "--json"]).ok().json();
    let target = &plan["targets"][0];
    assert_eq!(target["summary"]["copy_to_target"], 2);
    assert_eq!(target["summary"]["copy_to_hub"], 1);
    // Two folders with no file in common: that is why it will ask.
    assert_eq!(target["guards"][0]["code"], "unrelated_folders");
    assert_eq!(target["guards"][0]["to_hub"], 1);
    assert_eq!(target["guards"][0]["to_target"], 2);
    assert!(
        target["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| !item["reason"].as_str().unwrap().is_empty())
    );
    assert!(!bench.path("b/two.txt").exists());
    let words = bench.run(&["sync", "plan", "Pair"]).ok().out;
    assert!(
        words.contains("two.txt") && words.contains("WHY"),
        "{words}"
    );

    // The first run stops to ask (21) and has changed nothing.
    let stopped = bench.run(&["sync", "run", "Pair", "--json"]).fails(21);
    let stopped = stopped.json();
    assert_eq!(stopped["run"]["result"], "stopped_by_guard");
    assert_eq!(stopped["run"]["detail"], "unrelated_folders");
    assert_eq!(stopped["needs_approval"], true);
    assert_eq!(stopped["exit"], 21);
    assert!(!bench.path("b/two.txt").exists());
    let listed = bench.run(&["sync", "list"]).ok().out;
    assert!(listed.contains("needs approval"), "{listed}");

    // Approved, in another process, it does the plan.
    let done = bench
        .run(&["sync", "approve", "Pair", "--json"])
        .ok()
        .json();
    assert_eq!(done["run"]["result"], "done");
    assert_eq!(std::fs::read(bench.path("b/docs/one.txt")).unwrap(), b"one");
    assert_eq!(std::fs::read(bench.path("a/three.txt")).unwrap(), b"three");
    let again = bench.run(&["sync", "approve", "Pair", "--json"]).fails(7);
    assert_eq!(again.error()["code"], "sync.not_stopped");

    // A delete on one side goes to trash on the other, and comes back.
    std::fs::remove_file(bench.path("a/two.txt")).unwrap();
    bench.run(&["sync", "run", "Pair"]).ok();
    assert!(!bench.path("b/two.txt").exists());
    let trash = bench.run(&["sync", "trash", "Pair", "--json"]).ok().json();
    assert_eq!(trash[0]["original_path"], "two.txt");
    let id = trash[0]["id"].to_string();
    bench.run(&["sync", "trash", "Pair", "--restore", &id]).ok();
    assert_eq!(std::fs::read(bench.path("b/two.txt")).unwrap(), b"two");

    let history = bench
        .run(&["sync", "history", "Pair", "--json"])
        .ok()
        .json();
    assert_eq!(history.as_array().unwrap().len(), 3);
    let run = history[0]["id"].to_string();
    let items = bench
        .run(&["sync", "history", "Pair", "--run", &run, "--json"])
        .ok()
        .json();
    assert!(
        items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["action"] == "trash" && item["path"] == "two.txt")
    );
    let status = bench.run(&["sync", "status", "--json"]).ok().json();
    assert_eq!(status[0]["last_run"]["result"], "done");

    // Reset: the next run is a first run again. Removed: no file goes.
    bench.run(&["sync", "reset", "Pair"]).ok();
    bench.run(&["sync", "run", "Pair"]).fails(21);
    bench.run(&["sync", "run", "Pair", "--yes"]).ok();
    bench.run(&["sync", "remove", "Pair"]).ok();
    assert!(bench.path("a/three.txt").exists() && bench.path("b/three.txt").exists());
    assert_eq!(
        bench.run(&["sync", "list", "--json"]).ok().json(),
        serde_json::json!([])
    );
}

#[test]
fn a_mirror_deletes_nothing_on_its_first_run_asks_about_a_stray_file_and_stops_before_deleting_a_lot()
 {
    let bench = two_folders();
    for n in 0..12 {
        bench.write(&format!("a/keep/{n}.txt"), b"x");
    }
    bench.write("b/only-on-the-target.txt", b"mine");
    bench
        .run(&[
            "sync", "add", "M", "--hub", "A", "--to", "B", "--mode", "mirror",
        ])
        .ok();
    // A mirror would remove what only the target has. Not the first time.
    // It is left where it is and put to the user instead (20).
    bench.run(&["sync", "run", "M"]).fails(21);
    let first = bench
        .run(&["sync", "approve", "M", "--json"])
        .fails(20)
        .json();
    assert_eq!(first["run"]["result"], "done_with_issues");
    assert_eq!(first["run"]["counts"]["trashed"], 0);
    assert_eq!(
        std::fs::read(bench.path("b/only-on-the-target.txt")).unwrap(),
        b"mine"
    );
    assert!(bench.path("b/keep/11.txt").exists());
    let open = bench.run(&["sync", "conflicts", "M", "--json"]).ok().json();
    assert_eq!(open.as_array().unwrap().len(), 1);
    assert_eq!(open[0]["path"], "only-on-the-target.txt");
    assert_eq!(open[0]["kind"], "unknown_in_mirror");
    assert_eq!(open[0]["open"], true);
    let listed = bench.run(&["sync", "conflicts"]).ok().out;
    assert!(listed.contains("unknown in mirror"), "{listed}");
    // Settled for the hub, which has no such file: it goes to trash.
    let id = open[0]["id"].to_string();
    bench.run(&["sync", "resolve", &id]).fails(2);
    bench
        .run(&["sync", "resolve", &id, "--keep", "neither"])
        .fails(2);
    let settled = bench
        .run(&["sync", "resolve", &id, "--keep", "hub", "--json"])
        .ok()
        .json();
    assert_eq!(settled["open"], false);
    assert!(!bench.path("b/only-on-the-target.txt").exists());
    let kept = files_under(&bench.path("b/.sync-trash"));
    assert!(
        kept.values().any(|bytes| bytes == b"mine"),
        "it is in trash"
    );
    let twice = bench
        .run(&["sync", "resolve", &id, "--keep", "hub", "--json"])
        .fails(7);
    assert_eq!(twice.error()["code"], "sync.conflict_resolved");
    assert_eq!(
        bench.run(&["sync", "conflicts", "--json"]).ok().json(),
        serde_json::json!([])
    );

    // Most of the hub goes: the run stops, and says how much.
    std::fs::remove_dir_all(bench.path("a/keep")).unwrap();
    let stopped = bench.run(&["sync", "run", "M", "--json"]).fails(21).json();
    let guards = stopped["pairs"][0]["guards"].as_array().unwrap();
    assert!(
        guards
            .iter()
            .any(|guard| guard["code"] == "too_many_deletes"
                && guard["removes"].as_u64() >= Some(12)),
        "{guards:?}"
    );
    assert!(bench.path("b/keep/3.txt").exists());
    let words = bench.run(&["sync", "run", "M"]).fails(21);
    assert!(words.out.contains("Nothing was changed"), "{}", words.out);
    bench.run(&["sync", "approve", "M"]).ok();
    assert!(!bench.path("b/keep/3.txt").exists());

    // Left out, a folder stays on the hub and stops going to the target.
    bench.write("a/films/long.mkv", &[1_u8; 4000]);
    bench.run(&["sync", "run", "M"]).ok();
    assert!(bench.path("b/films/long.mkv").exists());
    let out = bench
        .run(&[
            "sync",
            "exclude",
            "M",
            "films/",
            "--remove-copies",
            "--json",
        ])
        .ok()
        .json();
    assert_eq!(out["removed"], 1);
    assert!(!bench.path("b/films/long.mkv").exists());
    assert!(bench.path("a/films/long.mkv").exists());
    bench.run(&["sync", "run", "M"]).ok();
    assert!(!bench.path("b/films/long.mkv").exists());
    bench.run(&["sync", "include", "M", "nothing"]).fails(5);
    bench.run(&["sync", "include", "M", "films"]).ok();
    bench.run(&["sync", "run", "M"]).ok();
    assert!(bench.path("b/films/long.mkv").exists());
}

#[test]
fn an_add_only_sync_never_removes_and_never_writes_to_its_hub() {
    let bench = two_folders();
    bench.write("a/one.txt", b"one");
    bench.write("a/stays.txt", b"stays");
    bench.write("b/extra.txt", b"extra");
    bench
        .run(&[
            "sync",
            "add",
            "Add",
            "--hub",
            "A",
            "--to",
            "B",
            "--mode",
            "add-only",
            "--on",
            "manual,daily:03:30",
        ])
        .ok();
    let shown = bench.run(&["sync", "show", "Add"]).ok().out;
    assert!(
        shown.contains("add-only") && shown.contains("daily:03:30"),
        "{shown}"
    );
    bench.run(&["sync", "run", "Add", "--yes"]).ok();
    assert!(bench.path("b/one.txt").exists());
    assert!(!bench.path("a/extra.txt").exists());
    std::fs::remove_file(bench.path("a/one.txt")).unwrap();
    bench.run(&["sync", "run", "Add"]).ok();
    assert!(bench.path("b/one.txt").exists(), "add-only never removes");
    bench
        .run(&["sync", "set", "Add", "--on", "every:5"])
        .fails(8);
    let off = bench
        .run(&["sync", "set", "Add", "--disable", "--name", "Off", "--json"])
        .ok()
        .json();
    assert_eq!(off["sync"]["settings"]["enabled"], false);
    let refused = bench.run(&["sync", "run", "Off", "--json"]).fails(8);
    assert_eq!(refused.error()["code"], "sync.sync_disabled");
}

#[test]
fn a_file_changed_on_both_sides_is_kept_twice_and_the_run_says_to_look() {
    let bench = two_folders();
    bench.write("a/note.txt", b"first");
    bench
        .run(&["sync", "add", "Pair", "--hub", "A", "--to", "B"])
        .ok();
    bench.run(&["sync", "run", "Pair", "--yes"]).ok();
    bench.write("a/note.txt", b"changed at the hub");
    bench.write("b/note.txt", b"changed at the target, differently");

    // Done, with something to look at: 20.
    let ran = bench
        .run(&["sync", "run", "Pair", "--json"])
        .fails(20)
        .json();
    assert_eq!(ran["run"]["result"], "done_with_issues");
    assert_eq!(ran["run"]["counts"]["conflicts"], 1);
    // Nothing was lost: both versions are still somewhere.
    let all: Vec<Vec<u8>> = files_under(&bench.path("a"))
        .into_values()
        .chain(files_under(&bench.path("b")).into_values())
        .collect();
    assert!(all.iter().any(|bytes| bytes == b"changed at the hub"));
    assert!(
        all.iter()
            .any(|bytes| bytes == b"changed at the target, differently")
    );

    // "Keep both" settled it by itself: nothing waits, and it is on record.
    assert_eq!(
        bench
            .run(&["sync", "conflicts", "Pair", "--json"])
            .ok()
            .json(),
        serde_json::json!([])
    );
    let all = bench
        .run(&["sync", "conflicts", "Pair", "--all", "--json"])
        .ok()
        .json();
    assert_eq!(all[0]["path"], "note.txt");
    assert_eq!(all[0]["kind"], "both_changed");
    assert_eq!(all[0]["resolution"], "keep_both");
    assert!(all[0]["kept_copy"].as_str().unwrap().contains("conflict"));
    // The next run has nothing left to do, and both sides hold both.
    bench.run(&["sync", "run", "Pair"]).ok();
    assert_eq!(
        files_under(&bench.path("a")).len(),
        files_under(&bench.path("b")).len()
    );
}

#[test]
fn a_sync_into_a_vault_ferry_created_reads_back_decrypted_and_waits_when_locked() {
    let bench = Bench::with_vault(&[]);
    bench
        .run(&["location", "add", "Plain", &bench.text("plain"), "--create"])
        .ok();
    bench.write("plain/letters/a.txt", b"a letter, clear at the hub");
    bench.write("plain/big.bin", &vec![9_u8; 80_000]);
    bench
        .run(&["sync", "add", "Safe", "--hub", "Plain", "--to", "Papers"])
        .ok();

    // With no password to be had, the run does not start: locked (11).
    let locked = bench.run(&["sync", "run", "Safe", "--json"]);
    assert_ne!(locked.status, 0);
    assert!(
        matches!(locked.status, 3 | 11),
        "{} {}",
        locked.status,
        locked.err
    );

    // A first run into an empty vault only copies: nobody is asked.
    let done = bench
        .with_password(PASSWORD, &["sync", "run", "Safe", "--json"])
        .ok()
        .json();
    assert_eq!(done["run"]["result"], "done");
    assert_eq!(done["run"]["counts"]["files_to_target"], 2);

    // Read back through the vault, in a new process: decrypted.
    let read = bench
        .with_password(PASSWORD, &["cat", "Papers:letters/a.txt"])
        .ok();
    assert_eq!(read.raw, b"a letter, clear at the hub");
    let big = bench
        .with_password(PASSWORD, &["cat", "Papers:big.bin"])
        .ok();
    assert_eq!(big.raw, vec![9_u8; 80_000]);
    // And where the vault is stored, neither the names nor the words.
    for (name, bytes) in files_under(&bench.path("disk")) {
        assert!(
            !name.contains("letters") && !name.contains("a.txt"),
            "{name}"
        );
        assert!(!contains(&bytes, b"a letter"), "{name}");
    }

    // What was written through the vault compares equal: nothing to do.
    let idle = bench
        .with_password(PASSWORD, &["sync", "plan", "Safe", "--json"])
        .ok()
        .json();
    assert_eq!(idle["nothing_to_do"], true, "{idle}");

    // And back: a file put into the vault reaches the hub.
    let reply = bench.write("reply.txt", b"written into the vault");
    bench
        .with_password(PASSWORD, &["put", &reply, "Papers:letters/"])
        .ok();
    bench.with_password(PASSWORD, &["sync", "run", "Safe"]).ok();
    assert_eq!(
        std::fs::read(bench.path("plain/letters/reply.txt")).unwrap(),
        b"written into the vault"
    );
}

// ------------------------------------------------- what the apps asked for

#[test]
fn a_sync_between_folders_inside_locations_adds_no_place_and_says_why_it_stopped() {
    let bench = two_folders();
    bench.write("a/Photos/2024/x.jpg", b"x");
    bench.write("a/Photos/2024/trip/y.jpg", b"y");
    bench.write("a/Notes/private.txt", b"not in the sync");
    bench.write("a/Photos/file.txt", b"a file");

    // A hub must be a folder that is there; a file is not one. Nothing is
    // made by a refusal.
    let missing = bench
        .run(&["sync", "add", "P", "--hub", "A:Nope", "--to", "B", "--json"])
        .fails(5);
    assert_eq!(missing.error()["kind"], "not_found", "{}", missing.err);
    let a_file = bench
        .run(&[
            "sync",
            "add",
            "P",
            "--hub",
            "A:Photos/file.txt",
            "--to",
            "B",
            "--json",
        ])
        .fails(7);
    assert_eq!(a_file.error()["code"], "location.path.not-a-folder");
    assert_eq!(
        bench
            .run(&["location", "list", "--all", "--json"])
            .ok()
            .json()
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let made = bench
        .run(&[
            "sync",
            "add",
            "P",
            "--hub",
            "A:Photos/2024",
            "--to",
            "B:Backups/Phone photos",
            "--on",
            "every:30",
            "--review-first-run",
            "--json",
        ])
        .ok()
        .json();
    assert_eq!(made["sync"]["settings"]["review_first_run"], true);
    assert_eq!(made["hub"], "A:Photos/2024");
    assert_eq!(made["targets_named"][0], "B:Backups/Phone photos");
    // The target's folder was made; the places are still two.
    assert!(bench.path("b/Backups/Phone photos").is_dir());
    let places = bench.run(&["location", "list", "--json"]).ok().json();
    let named: Vec<&str> = places
        .as_array()
        .unwrap()
        .iter()
        .map(|place| place["name"].as_str().unwrap())
        .collect();
    assert_eq!(named, ["A", "B"]);
    let all = bench
        .run(&["location", "list", "--all", "--json"])
        .ok()
        .json();
    let hidden: Vec<&Value> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|place| place["hidden"] == true)
        .collect();
    assert_eq!(hidden.len(), 2, "{all}");
    assert_eq!(hidden[0]["parent_path"], "Photos/2024");

    // The first run of a sync made to review it stops; the sync then says
    // which guard stopped it, in another process, without planning again.
    bench.run(&["sync", "run", "P"]).fails(21);
    let shown = bench.run(&["sync", "show", "P", "--json"]).ok().json();
    assert_eq!(
        shown["stopped_by"][0]["guard"]["code"], "first_run",
        "{shown}"
    );
    assert!(shown["stopped_by"][0]["pair_id"].is_i64());
    assert!(shown["next_run_ms"].is_i64(), "a schedule: {shown}");
    let words = bench.run(&["sync", "show", "P"]).ok().out;
    assert!(
        words.contains("  ! ") && words.contains("next run"),
        "{words}"
    );

    let done = bench.run(&["sync", "approve", "P", "--json"]).ok().json();
    assert_eq!(done["run"]["result"], "done");
    assert_eq!(
        std::fs::read(bench.path("b/Backups/Phone photos/trip/y.jpg")).unwrap(),
        b"y"
    );
    assert!(!bench.path("b/Notes").exists() && !bench.path("b/Photos").exists());
    assert!(!bench.path("b/Backups/Phone photos/Notes").exists());

    // How the run ended for each target is kept with the run.
    let run = done["run"]["id"].to_string();
    let targets = bench
        .run(&["sync", "history", "P", "--run", &run, "--targets", "--json"])
        .ok()
        .json();
    assert_eq!(targets.as_array().unwrap().len(), 1);
    assert_eq!(targets[0]["result"], "done");
    assert_eq!(targets[0]["done"], 3, "two files and a folder: {targets}");
    let table = bench
        .run(&["sync", "history", "P", "--run", &run, "--targets"])
        .ok()
        .out;
    assert!(table.contains("B:Backups/Phone photos"), "{table}");
    bench.run(&["sync", "history", "P", "--targets"]).fails(2);

    // A second target that is a folder too, named the way it is shown.
    bench
        .run(&["sync", "set", "P", "--add-target", "B:Second"])
        .ok();
    bench.run(&["sync", "run", "P", "--yes"]).ok();
    assert!(bench.path("b/Second/x.jpg").exists());
    bench
        .run(&["sync", "set", "P", "--remove-target", "B:Second"])
        .ok();
    bench
        .run(&["sync", "set", "P", "--remove-target", "B:Nowhere", "--json"])
        .fails(5);

    // The place cannot be taken away from under the sync.
    let held = bench.run(&["location", "remove", "A", "--json"]).fails(7);
    assert_eq!(held.error()["code"], "location.in-use");
    // The sync gone, its folders are nobody's, and go by themselves; the
    // files stay.
    bench.run(&["sync", "remove", "P"]).ok();
    let left = bench
        .run(&["location", "list", "--all", "--json"])
        .ok()
        .json();
    assert_eq!(left.as_array().unwrap().len(), 2, "{left}");
    assert!(bench.path("b/Backups/Phone photos/x.jpg").exists());
    bench.run(&["location", "remove", "A"]).ok();
}

#[test]
fn a_folder_inside_a_vault_is_a_side_of_a_sync() {
    let bench = Bench::with_vault(&["--keep"]);
    bench
        .run(&["location", "add", "Plain", &bench.text("plain"), "--create"])
        .ok();
    bench.write("plain/a.txt", b"into a folder of the vault");
    bench
        .run(&[
            "sync",
            "add",
            "Safe",
            "--hub",
            "Plain",
            "--to",
            "Papers:Backups/Plain",
            "--mode",
            "mirror",
        ])
        .ok();
    bench.run(&["sync", "run", "Safe", "--yes"]).ok();
    let read = bench.run(&["cat", "Papers:Backups/Plain/a.txt"]).ok();
    assert_eq!(read.raw, b"into a folder of the vault");
    // Not at the vault's root, and not in the clear where it is stored.
    bench.run(&["stat", "Papers:a.txt"]).fails(5);
    for (name, bytes) in files_under(&bench.path("disk")) {
        assert!(
            !name.contains("Backups") && !contains(&bytes, b"into a folder"),
            "{name}"
        );
    }
    let vaults = bench.run(&["vault", "list", "--json"]).ok().json();
    assert_eq!(vaults.as_array().unwrap().len(), 1);
}

#[test]
fn standard_input_is_saved_as_a_file_of_any_size_and_never_over_a_change() {
    let bench = two_folders();
    bench
        .with_stdin("first words", &["save", "A:note.txt"])
        .ok();
    assert_eq!(
        std::fs::read(bench.path("a/note.txt")).unwrap(),
        b"first words"
    );
    bench.with_stdin("x", &["save", "A"]).fails(2);
    bench
        .with_stdin("x", &["save", "A:note.txt", "--keep-both"])
        .fails(2);

    // Saved again, checked against what was read: it has not changed.
    let read = bench.run(&["stat", "A:note.txt", "--json"]).ok().json();
    let since = read["modified_ms"].to_string();
    let saved = bench
        .with_stdin(
            "second words",
            &[
                "save",
                "A:note.txt",
                "--since",
                &since,
                "--size",
                "11",
                "--json",
            ],
        )
        .ok()
        .json();
    assert_eq!(
        (&saved["saved"], &saved["as_copy"]),
        (&Value::Bool(true), &Value::Bool(false))
    );
    assert_eq!(
        std::fs::read(bench.path("a/note.txt")).unwrap(),
        b"second words"
    );

    // Someone else changes it. The old version is now refused: status 7,
    // and their change is whole.
    bench.write("a/note.txt", b"someone else's, and longer");
    let refused = bench
        .with_stdin(
            "mine",
            &[
                "save",
                "A:note.txt",
                "--since",
                &since,
                "--size",
                "11",
                "--json",
            ],
        )
        .fails(7);
    assert_eq!(refused.error()["code"], "files.changed");
    assert_eq!(
        std::fs::read(bench.path("a/note.txt")).unwrap(),
        b"someone else's, and longer"
    );
    // Or kept beside it.
    let copy = bench
        .with_stdin(
            "mine",
            &[
                "save",
                "A:note.txt",
                "--since",
                &since,
                "--size",
                "11",
                "--keep-both",
                "--json",
            ],
        )
        .ok()
        .json();
    assert_eq!(copy["as_copy"], true);
    let files = files_under(&bench.path("a"));
    assert_eq!(files.len(), 2, "{:?}", files.keys());
    assert_eq!(files["note.txt"], b"someone else's, and longer");
    assert!(files.values().any(|bytes| bytes == b"mine"));
}

#[test]
fn a_large_save_into_a_vault_leaves_nothing_decrypted_on_disk() {
    let bench = Bench::with_vault(&["--keep"]);
    // Three megabytes: more than one piece, and far past `save_small`.
    let line = "the quick brown fox keeps a diary nobody else may read\n";
    let text = line.repeat(3 * 1024 * 1024 / line.len());
    let saved = bench
        .with_stdin(&text, &["save", "Papers:diary.txt", "--json"])
        .ok()
        .json();
    assert_eq!(saved["item"]["size"], text.len());
    let read = bench.run(&["cat", "Papers:diary.txt"]).ok();
    assert_eq!(read.raw.len(), text.len());
    assert!(read.raw == text.as_bytes());
    // Everything ferry has on this machine: its data, and the vault.
    for (name, bytes) in files_under(bench.dir.path()) {
        assert!(!contains(&bytes, b"quick brown fox"), "{name}");
    }
    // A locked vault takes nothing.
    bench.run(&["vault", "lock", "Papers"]).ok();
    let locked = bench.with_stdin("x", &["save", "Papers:diary.txt"]);
    assert!(
        matches!(locked.status, 3 | 11),
        "{} {}",
        locked.status,
        locked.err
    );
}

#[test]
fn files_and_folders_are_imported_through_the_queue() {
    let bench = two_folders();
    let folder = bench.write("src/album/one.jpg", b"one");
    bench.write("src/album/deep/two.jpg", b"two");
    let single = bench.write("src/single.txt", b"single");
    let album = Path::new(&folder)
        .parent()
        .unwrap()
        .to_string_lossy()
        .into_owned();

    bench.run(&["import", &album]).fails(2);
    bench
        .run(&["import", &album, "B:", "--clash", "sometimes"])
        .fails(2);
    let absent = bench
        .run(&["import", &bench.text("src/nothing"), "B:", "--json"])
        .fails(5);
    assert_eq!(absent.error()["code"], "cli.import.source");
    assert!(files_under(&bench.path("b")).is_empty());

    let imported = bench
        .run(&["import", &album, &single, "B:", "--json"])
        .ok()
        .json();
    assert_eq!(imported["transfer"]["kind"], "upload");
    assert_eq!(imported["transfer"]["state"], "done");
    let there = files_under(&bench.path("b"));
    assert_eq!(
        there.keys().map(String::as_str).collect::<Vec<_>>(),
        ["album/deep/two.jpg", "album/one.jpg", "single.txt"]
    );
    // The sources are as they were.
    assert_eq!(std::fs::read(&single).unwrap(), b"single");

    // A name that is taken is left alone unless told otherwise.
    bench.write("src/single.txt", b"changed since");
    bench.run(&["import", &single, "B:"]).ok();
    assert_eq!(
        std::fs::read(bench.path("b/single.txt")).unwrap(),
        b"single"
    );
    bench
        .run(&["import", &single, "B:", "--clash", "replace"])
        .ok();
    assert_eq!(
        std::fs::read(bench.path("b/single.txt")).unwrap(),
        b"changed since"
    );
    bench
        .run(&["import", &single, "B:", "--clash", "keep-both"])
        .ok();
    assert_eq!(files_under(&bench.path("b")).len(), 4);
}

#[test]
fn error_codes_are_listed_with_words() {
    let bench = Bench::new();
    let all = bench.run(&["errors", "--json"]).ok().json();
    let codes: Vec<&str> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|code| code["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"store.tls.untrusted"), "{codes:?}");
    assert!(
        all.as_array()
            .unwrap()
            .iter()
            .all(|code| !code["words"].as_str().unwrap().is_empty())
    );
    let one = bench.run(&["errors", "store.tls.untrusted"]).ok().out;
    assert!(one.to_lowercase().contains("certificate"), "{one}");
    let unknown = bench.run(&["errors", "no.such.code", "--json"]).fails(5);
    assert_eq!(unknown.error()["code"], "cli.errors.unknown");
}

/// The setup of one installation, written to a file and brought into
/// another, with real processes (SPEC §13).
#[test]
fn a_setup_goes_from_one_installation_to_another() {
    let old = Bench::new();
    old.run(&["location", "add", "Here", "plain"]).ok();
    old.run(&["location", "add", "There", "there", "--create"])
        .ok();
    old.run(&["sync", "add", "Both", "--hub", "Here", "--to", "There"])
        .ok();
    let with_passphrase = |bench: &Bench, passphrase: &str, args: &[&str]| {
        let mut command = bench.command(args);
        command.env("FERRY_BACKUP_PASSPHRASE", passphrase);
        Bench::finish(command.output().unwrap())
    };
    // Without a passphrase from anywhere there is nothing to encrypt with.
    old.run(&["config", "export", "setup.age"]).fails(11);
    assert!(!old.path("setup.age").exists());
    with_passphrase(&old, PASSWORD, &["config", "export", "setup.age"]).ok();
    let bytes = std::fs::read(old.path("setup.age")).unwrap();
    assert!(bytes.starts_with(b"age-encryption.org/v1"));
    let plain = old
        .run(&["config", "export", "setup.json", "--no-passphrase"])
        .ok();
    assert!(plain.err.contains("not encrypted"), "{}", plain.err);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(old.path("setup.json")).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }

    let new = Bench::new();
    let file = old.text("setup.age");
    new.run(&["config", "import", &file]).fails(11);
    with_passphrase(&new, "another", &["config", "import", &file]).fails(3);
    // Looking changes nothing.
    let shown = with_passphrase(&new, PASSWORD, &["config", "import", &file, "--json"])
        .ok()
        .json();
    assert_eq!(shown["items"].as_array().unwrap().len(), 3);
    let none = new.run(&["sync", "list", "--json"]).ok().json();
    assert_eq!(none.as_array().unwrap().len(), 0);

    let file = old.text("setup.json");
    let done = new.run(&["config", "import", &file, "--yes"]).ok();
    assert!(done.out.contains("location pick"), "{}", done.out);
    assert!(done.out.contains("switched off"), "{}", done.out);
    // Switched on, it waits until both folders are picked.
    new.run(&["sync", "run", "Both"]).fails(8);
    new.run(&["sync", "set", "Both", "--enable"]).ok();
    new.run(&["sync", "run", "Both"]).fails(22);
    std::fs::write(new.path("plain/a.txt"), "mine").unwrap();
    std::fs::create_dir(new.path("other")).unwrap();
    std::fs::write(new.path("other/b.txt"), "theirs").unwrap();
    new.run(&["location", "pick", "Here", "plain"]).ok();
    new.run(&["location", "pick", "There", "other"]).ok();
    new.run(&["location", "pick", "There", "other"]).fails(7);
    new.run(&["sync", "run", "Both", "--yes"]).ok();
    for name in ["plain/a.txt", "other/a.txt", "other/b.txt"] {
        assert!(new.path(name).exists(), "{name}");
    }
    // A second time there is nothing left to add.
    let again = new
        .run(&["config", "import", &file, "--yes", "--json"])
        .ok()
        .json();
    assert_eq!(again["added"].as_array().unwrap().len(), 0);
    new.run(&["config", "import", &file, "--only", "sync:99"])
        .fails(5);
}
