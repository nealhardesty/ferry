//! The official Cryptomator tool reads what `ferry vault create` and
//! `ferry put` wrote, and `ferry` reads what the official tool wrote into
//! the same vault (SPEC §10.6).
//!
//! The official command-line tool (github.com/cryptomator/cli) is never
//! in the repository and is never linked: it is run as a program, the way
//! a user would run it. Point `CRYPTOMATOR_CLI` at its executable (see
//! `docs/handoff/vault.md` for how to get and verify one):
//!
//! ```sh
//! make cli-official CRYPTOMATOR_CLI=/path/to/cryptomator-cli
//! ```
//!
//! Without it the test **skips, loudly**: it prints that it did not run
//! and why, and passes. It proves nothing on a machine without the tool.

// A test may unwrap: a panic is how it fails.
// It prints when it skips, so that a skip is seen.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const PASSWORD: &str = "ferry-cli-official-test";

fn ferry(data: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new(env!("CARGO_BIN_EXE_ferry"))
        .args(args)
        .env("FERRY_DATA_DIR", data)
        .env("FERRY_SECRETS", "memory")
        .env("FERRY_TEST_TOOLS", data)
        .env("FERRY_VAULT_PASSWORD", PASSWORD)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "ferry {args:?} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// The official tool, serving one unlocked vault over WebDAV on loopback.
struct Official {
    child: Child,
    url: String,
}

impl Official {
    fn unlock(cli: &Path, vault: &Path, log: &Path, port: u16) -> Self {
        let out = std::fs::File::create(log).unwrap();
        let mut child = Command::new(cli)
            .env("FERRY_OFFICIAL_PW", PASSWORD)
            .arg("unlock")
            .arg("--password:env=FERRY_OFFICIAL_PW")
            .arg("--mounter=org.cryptomator.frontend.webdav.mount.FallbackMounter")
            .arg(format!("--loopbackPort={port}"))
            .arg(vault)
            .stdin(Stdio::null())
            .stdout(out.try_clone().unwrap())
            .stderr(out)
            .spawn()
            .expect("could not start the official tool");
        let started = Instant::now();
        loop {
            let text = std::fs::read_to_string(log).unwrap_or_default();
            if let Some(at) = text.find("mounted vault successfully to ") {
                let rest = &text[at + "mounted vault successfully to ".len()..];
                let url = rest
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .trim_end_matches('/');
                return Self {
                    child,
                    url: url.to_owned(),
                };
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("the official tool refused the vault ferry made ({status}):\n{text}");
            }
            assert!(
                started.elapsed() < Duration::from_secs(90),
                "the official tool never unlocked:\n{text}"
            );
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn address(&self, path: &str) -> String {
        let mut url = self.url.clone();
        for segment in path.split('/').filter(|segment| !segment.is_empty()) {
            url.push('/');
            for byte in segment.bytes() {
                if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                    url.push(byte as char);
                } else {
                    url.push_str(&format!("%{byte:02X}"));
                }
            }
        }
        url
    }

    fn curl(&self, args: &[&str]) -> Vec<u8> {
        let output = Command::new("curl")
            .args(["--silent", "--show-error", "--fail", "--max-time", "120"])
            .args(args)
            .output()
            .expect("curl is needed");
        assert!(
            output.status.success(),
            "curl {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }
}

impl Drop for Official {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i % 251) as u8 ^ (i / 251) as u8 ^ seed)
        .collect()
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn the_official_tool_reads_what_ferry_wrote_and_ferry_reads_what_it_wrote() {
    let Some(cli) = std::env::var_os("CRYPTOMATOR_CLI").map(PathBuf::from) else {
        // Written straight to the terminal: the test harness hides what a
        // passing test prints, and a skip must not be hidden.
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr().lock(),
            "\n*** SKIPPED the_official_tool_reads_what_ferry_wrote_and_ferry_reads_what_it_wrote: \
             CRYPTOMATOR_CLI is not set. This test needs the official cryptomator-cli \
             (github.com/cryptomator/cli), which is not in the repository: \
             make cli-official CRYPTOMATOR_CLI=/path/to/cryptomator-cli ***\n"
        );
        return;
    };
    assert!(
        cli.is_file(),
        "CRYPTOMATOR_CLI is not a file: {}",
        cli.display()
    );

    for cipher in ["gcm", "ctr-hmac"] {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let disk = dir.path().join("disk");
        let plain = dir.path().join("plain");
        // Awkward sizes around the 32 KiB chunk, awkward names, depth,
        // and a name long enough to be shortened (SPEC §10.1).
        let long = format!("{}.bin", "long".repeat(50));
        let corpus: Vec<(String, Vec<u8>)> = vec![
            ("empty.txt".into(), Vec::new()),
            ("one-chunk.bin".into(), pattern(32 * 1024, 1)),
            ("chunk-plus-one.bin".into(), pattern(32 * 1024 + 1, 2)),
            ("several.bin".into(), pattern(5 * 32 * 1024 + 4321, 3)),
            (
                "name with spaces & (brackets).txt".into(),
                b"spaces".to_vec(),
            ),
            (
                "unicode/café 日本語 🚢.txt".into(),
                "ship".as_bytes().to_vec(),
            ),
            ("deep/a/b/c/d/leaf.txt".into(), b"at the bottom".to_vec()),
            (long, pattern(40_000, 4)),
        ];
        for (name, content) in &corpus {
            let path = plain.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }

        ferry(
            &data,
            &[
                "location",
                "add",
                "Disk",
                disk.to_str().unwrap(),
                "--create",
            ],
        );
        ferry(
            &data,
            &[
                "vault",
                "create",
                "V",
                "--in",
                "Disk:vault",
                "--cipher",
                cipher,
            ],
        );
        ferry(&data, &["put", "-r", plain.to_str().unwrap(), "V:"]);
        ferry(
            &data,
            &["mv", "V:plain/one-chunk.bin", "V:plain/renamed.bin"],
        );

        let official = Official::unlock(
            &cli,
            &disk.join("vault"),
            &dir.path().join("official.log"),
            free_port(),
        );
        for (name, content) in &corpus {
            let name = name.replace("one-chunk.bin", "renamed.bin");
            let read = official.curl(&[&official.address(&format!("plain/{name}"))]);
            assert_eq!(
                &read, content,
                "{cipher}: the official tool read {name} differently"
            );
        }
        // The other direction, in the same vault: the official tool
        // writes, ferry reads.
        let theirs = pattern(100_000, 9);
        let upload = dir.path().join("upload.tmp");
        std::fs::write(&upload, &theirs).unwrap();
        official.curl(&["--request", "MKCOL", &official.address("from-official")]);
        official.curl(&[
            "--upload-file",
            upload.to_str().unwrap(),
            &official.address("from-official/theirs.bin"),
        ]);
        drop(official);

        let read = ferry(&data, &["cat", "V:from-official/theirs.bin"]);
        assert_eq!(
            read, theirs,
            "{cipher}: ferry read the official tool's file differently"
        );
        eprintln!(
            "official tool: {cipher}: {} files read both ways",
            corpus.len() + 1
        );
    }
}
