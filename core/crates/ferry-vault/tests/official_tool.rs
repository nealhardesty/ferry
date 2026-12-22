//! The official Cryptomator tool reads vaults that Ferry wrote, writes
//! into them, and Ferry reads the result.
//!
//! This is the half of gate V-10 that a machine can run: `cryptomator-cli`
//! carries the same libraries as the desktop app, so if it opens a vault
//! Ferry created, lists exactly the names Ferry wrote and returns exactly
//! the bytes, then Ferry's master key file, signed settings, names,
//! folder layout, long names and file contents are what Cryptomator
//! expects. The other half, a person opening such a vault in the desktop,
//! iOS and Android apps, stays open (ROADMAP §3, V-10).
//!
//! The tool is not in the repository, so these tests are ignored unless
//! asked for: `make vault-official CRYPTOMATOR_CLI=/path/to/cryptomator-cli`.
//! They start the tool's own WebDAV server on the loopback address (no
//! mount) and talk to it with curl.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{dump, load_dir, path, sha256_hex, shared};
use ferry_store::backend::sim::SimStore;
use ferry_store::{EntryKind, RelPath, Store, StoreExt};
use ferry_vault::{CipherCombo, CreateOptions, VaultOptions, VaultStore};

const PASSWORD: &str = "ferry-test-password";
const CHUNK: usize = 32 * 1024;

fn cli() -> PathBuf {
    let Some(cli) = std::env::var_os("CRYPTOMATOR_CLI") else {
        panic!(
            "CRYPTOMATOR_CLI is not set. This test needs the official cryptomator-cli \
             (github.com/cryptomator/cli), which is not in the repository: \
             make vault-official CRYPTOMATOR_CLI=/path/to/cryptomator-cli"
        );
    };
    let cli = PathBuf::from(cli);
    assert!(
        cli.is_file(),
        "CRYPTOMATOR_CLI is not a file: {}",
        cli.display()
    );
    cli
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i % 251) as u8 ^ (i / 251) as u8 ^ seed)
        .collect()
}

fn long_name(tag: &str) -> String {
    format!("{tag}-{}", "long".repeat(45))
}

/// What Ferry writes: awkward sizes, awkward names, depth, long names.
fn corpus() -> BTreeMap<String, Vec<u8>> {
    let long_folder = long_name("folder");
    [
        ("empty.txt".to_owned(), Vec::new()),
        ("one-byte".to_owned(), vec![7]),
        ("chunk-minus-one.bin".to_owned(), pattern(CHUNK - 1, 1)),
        ("exactly-one-chunk.bin".to_owned(), pattern(CHUNK, 2)),
        ("chunk-plus-one.bin".to_owned(), pattern(CHUNK + 1, 3)),
        ("exactly-two-chunks.bin".to_owned(), pattern(2 * CHUNK, 4)),
        (
            "several-chunks.bin".to_owned(),
            pattern(5 * CHUNK + 4321, 5),
        ),
        (
            "name with spaces & (brackets).txt".to_owned(),
            b"spaces".to_vec(),
        ),
        (".hidden".to_owned(), b"dot".to_vec()),
        ("unicode/café.txt".to_owned(), "é".as_bytes().to_vec()),
        (
            "unicode/日本語のファイル.txt".to_owned(),
            "日本語".as_bytes().to_vec(),
        ),
        (
            "unicode/Ελληνικά.txt".to_owned(),
            "ελληνικά".as_bytes().to_vec(),
        ),
        (
            "unicode/🚢 ferry ⛴.txt".to_owned(),
            "ship".as_bytes().to_vec(),
        ),
        (
            "deep/a/b/c/d/e/f/g/h/i/j/leaf.txt".to_owned(),
            b"at the bottom".to_vec(),
        ),
        (format!("{}.bin", long_name("file")), pattern(40_000, 6)),
        (
            format!("{long_folder}/inside.txt"),
            b"in a long folder".to_vec(),
        ),
        (
            format!("{long_folder}/{}", long_name("nested")),
            b"long in long".to_vec(),
        ),
    ]
    .into_iter()
    .collect()
}

/// A folder under the system's temporary folder, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ferry-official-{}-{tag}", std::process::id()));
        assert!(!dir.exists(), "{} is in the way", dir.display());
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The official tool, serving one unlocked vault over WebDAV.
struct Server {
    child: Child,
    url: String,
}

impl Server {
    fn start(vault: &Path, log: &Path, port: u16) -> Self {
        let out = fs::File::create(log).unwrap();
        let child = Command::new(cli())
            .env("FERRY_FIXTURE_PW", PASSWORD)
            .arg("unlock")
            .arg("--password:env=FERRY_FIXTURE_PW")
            .arg("--mounter=org.cryptomator.frontend.webdav.mount.FallbackMounter")
            .arg(format!("--loopbackPort={port}"))
            .arg(vault)
            .stdin(Stdio::null())
            .stdout(out.try_clone().unwrap())
            .stderr(out)
            .spawn()
            .expect("could not start the official tool");
        let mut server = Self {
            child,
            url: String::new(),
        };
        let started = Instant::now();
        loop {
            let text = fs::read_to_string(log).unwrap_or_default();
            if let Some(at) = text.find("mounted vault successfully to ") {
                let rest = &text[at + "mounted vault successfully to ".len()..];
                let url = rest
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .trim_end_matches('/');
                server.url = url.to_owned();
                return server;
            }
            if let Some(status) = server.child.try_wait().unwrap() {
                panic!("the official tool refused the vault ({status}):\n{text}");
            }
            assert!(
                started.elapsed() < Duration::from_secs(90),
                "the official tool never unlocked:\n{text}"
            );
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn address(&self, clear: &str) -> String {
        let mut url = self.url.clone();
        for segment in clear.split('/').filter(|s| !s.is_empty()) {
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

    fn get(&self, clear: &str) -> Vec<u8> {
        self.curl(&[&self.address(clear)])
    }

    fn put(&self, clear: &str, content: &[u8], scratch: &Path) {
        let file = scratch.join("upload.tmp");
        fs::write(&file, content).unwrap();
        self.curl(&[
            "--upload-file",
            file.to_str().unwrap(),
            &self.address(clear),
        ]);
    }

    fn mkcol(&self, clear: &str) {
        self.curl(&["--request", "MKCOL", &self.address(clear)]);
    }

    fn delete(&self, clear: &str) {
        self.curl(&["--request", "DELETE", &self.address(clear)]);
    }

    /// The names in one folder, as the official tool lists them.
    fn names(&self, clear: &str) -> BTreeSet<String> {
        let address = format!("{}/", self.address(clear));
        let body = self.curl(&["--request", "PROPFIND", "--header", "Depth: 1", &address]);
        let body = String::from_utf8(body).unwrap();
        let own = percent_decode(
            address
                .split_once("://")
                .unwrap()
                .1
                .split_once('/')
                .map_or("", |x| x.1),
        );
        let own = own.trim_matches('/').to_owned();
        let mut names = BTreeSet::new();
        for piece in body.split("href>").skip(1).step_by(2) {
            let href = piece.split('<').next().unwrap();
            let href = href
                .split_once("://")
                .map_or(href, |x| x.1.split_once('/').map_or("", |y| y.1));
            let decoded = percent_decode(href);
            let decoded = decoded.trim_matches('/');
            if decoded == own {
                continue;
            }
            names.insert(decoded.rsplit('/').next().unwrap().to_owned());
        }
        names
    }

    fn stop(mut self) {
        // Ask it to stop, so it locks the vault and finishes its writes.
        let _ = Command::new("kill")
            .arg(self.child.id().to_string())
            .status();
        let started = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            if started.elapsed() > Duration::from_secs(20) {
                let _ = self.child.kill();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && text.is_char_boundary(i + 3)
            && let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap().replace("&amp;", "&")
}

/// Every folder of the corpus with the names it should hold.
fn folders(
    files: &BTreeMap<String, Vec<u8>>,
    extra_dirs: &[&str],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    map.entry(String::new()).or_default();
    let mut add = |full: &str, is_dir: bool| {
        let parts: Vec<&str> = full.split('/').collect();
        let mut parent = String::new();
        for (i, part) in parts.iter().enumerate() {
            map.entry(parent.clone())
                .or_default()
                .insert((*part).to_owned());
            let here = if parent.is_empty() {
                (*part).to_owned()
            } else {
                format!("{parent}/{part}")
            };
            if i + 1 < parts.len() || is_dir {
                map.entry(here.clone()).or_default();
            }
            parent = here;
        }
    };
    for file in files.keys() {
        add(file, false);
    }
    for dir in extra_dirs {
        add(dir, true);
    }
    map
}

async fn check(combo: CipherCombo, port: u16) {
    let tag = format!("{combo:?}").to_lowercase();
    let scratch = Scratch::new(&tag);
    let vault_dir = scratch.0.join("vault");

    // 1. Ferry makes a vault, with the settings it ships with, and fills it.
    let sim = SimStore::new();
    let options = CreateOptions {
        cipher_combo: combo,
        ..CreateOptions::default()
    };
    let vault = VaultStore::create(shared(&sim), PASSWORD, options, VaultOptions::default())
        .await
        .unwrap();
    let mut files = corpus();
    for (name, content) in &files {
        vault
            .write_bytes(&path(name), content.clone().into())
            .await
            .unwrap();
    }
    vault.create_dir(&path("empty-folder")).await.unwrap();
    // Changes after the first write: renames and an overwrite.
    vault
        .write_bytes(&path("to-rename.txt"), b"renamed".to_vec().into())
        .await
        .unwrap();
    vault
        .rename(&path("to-rename.txt"), &path("unicode/was-renamed.txt"))
        .await
        .unwrap();
    files.insert("unicode/was-renamed.txt".to_owned(), b"renamed".to_vec());
    vault
        .write_bytes(&path("old-folder/kept.txt"), b"kept".to_vec().into())
        .await
        .unwrap();
    vault
        .rename(&path("old-folder"), &path("new-folder"))
        .await
        .unwrap();
    files.insert("new-folder/kept.txt".to_owned(), b"kept".to_vec());
    vault
        .write_bytes(&path("shrunk.bin"), pattern(3 * CHUNK, 9).into())
        .await
        .unwrap();
    vault
        .write_bytes(&path("shrunk.bin"), b"now small".to_vec().into())
        .await
        .unwrap();
    files.insert("shrunk.bin".to_owned(), b"now small".to_vec());
    let short_to_long = format!("{}.txt", long_name("renamed-to-long"));
    vault
        .write_bytes(&path("short.txt"), b"was short".to_vec().into())
        .await
        .unwrap();
    vault
        .rename(&path("short.txt"), &path(&short_to_long))
        .await
        .unwrap();
    files.insert(short_to_long, b"was short".to_vec());
    dump(&sim, &vault_dir);

    // 2. The official tool opens it with the password...
    let server = Server::start(&vault_dir, &scratch.0.join("unlock.log"), port);
    println!(
        "{combo:?}: the official tool unlocked Ferry's vault at {}",
        server.url
    );

    // ...lists exactly the names Ferry wrote, in every folder...
    let expected = folders(&files, &["empty-folder"]);
    for (folder, names) in &expected {
        assert_eq!(
            &server.names(folder),
            names,
            "{combo:?}: names the official tool lists in {folder:?}"
        );
    }
    // ...and returns exactly the bytes.
    for (name, content) in &files {
        let got = server.get(name);
        assert_eq!(
            got.len(),
            content.len(),
            "{combo:?}: {name}: length from the official tool"
        );
        assert_eq!(
            sha256_hex(&got),
            sha256_hex(content),
            "{combo:?}: {name}: content"
        );
    }
    println!(
        "{combo:?}: the official tool listed {} folders and returned {} files, all as written",
        expected.len(),
        files.len()
    );

    // 3. The official tool changes the vault Ferry made.
    let added_long = format!("added-by-official/{}", long_name("official"));
    server.put(
        "added-by-official.txt",
        b"from the official tool",
        &scratch.0,
    );
    server.mkcol("added-by-official");
    server.put(
        "added-by-official/two-chunks.bin",
        &pattern(2 * CHUNK + 5, 11),
        &scratch.0,
    );
    server.put(&added_long, b"long, official", &scratch.0);
    server.put(
        "unicode/café.txt",
        b"overwritten by the official tool",
        &scratch.0,
    );
    server.delete("one-byte");
    server.delete("empty-folder");
    server.stop();
    files.insert(
        "added-by-official.txt".to_owned(),
        b"from the official tool".to_vec(),
    );
    files.insert(
        "added-by-official/two-chunks.bin".to_owned(),
        pattern(2 * CHUNK + 5, 11),
    );
    files.insert(added_long, b"long, official".to_vec());
    files.insert(
        "unicode/café.txt".to_owned(),
        b"overwritten by the official tool".to_vec(),
    );
    files.remove("one-byte");

    // 4. Ferry reads the result: its own files and the official tool's.
    let after = load_dir(&vault_dir);
    let vault = VaultStore::unlock(shared(&after), PASSWORD, VaultOptions::default())
        .await
        .unwrap();
    let mut found = BTreeMap::new();
    for entry in vault.walk_all(&RelPath::root()).await.unwrap() {
        if entry.kind == EntryKind::File {
            let content = vault.read_all(&entry.path).await.unwrap();
            assert_eq!(entry.size, Some(content.len() as u64), "{}", entry.path);
            found.insert(entry.path.as_str().to_owned(), sha256_hex(&content));
        }
    }
    let want: BTreeMap<String, String> = files
        .iter()
        .map(|(name, content)| (name.clone(), sha256_hex(content)))
        .collect();
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        want.keys().collect::<Vec<_>>(),
        "{combo:?}"
    );
    assert_eq!(
        found, want,
        "{combo:?}: content after the official tool's changes"
    );
    assert!(
        vault
            .try_stat(&path("empty-folder"))
            .await
            .unwrap()
            .is_none()
    );
    println!(
        "{combo:?}: Ferry read all {} files after the official tool's changes",
        found.len()
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the official cryptomator-cli: make vault-official CRYPTOMATOR_CLI=..."]
async fn the_official_tool_reads_and_changes_a_gcm_vault_that_ferry_made() {
    check(CipherCombo::SivGcm, 42431).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the official cryptomator-cli: make vault-official CRYPTOMATOR_CLI=..."]
async fn the_official_tool_reads_and_changes_a_ctrmac_vault_that_ferry_made() {
    check(CipherCombo::SivCtrMac, 42432).await;
}
