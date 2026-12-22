//! Shared by the integration tests: loading a fixture vault from disk and
//! reading its manifest.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_store::backend::sim::SimStore;
use ferry_store::{RelPath, Store};
use sha2::{Digest as _, Sha256};

/// The password of every fixture vault. Public on purpose
/// (core/fixtures/README.md).
pub(crate) const FIXTURE_PASSWORD: &str = "ferry-test-password";

/// Files beside a fixture vault that are about it, not part of it.
const NOT_VAULT: [&str; 2] = ["README.md", "MANIFEST.tsv"];

pub(crate) fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/vaults")
}

/// What a fixture's manifest says one path is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Expected {
    Dir,
    File { size: u64, sha256: String },
    Link { target: String },
}

/// `MANIFEST.tsv`: kind, size, SHA-256 (or a link's target), path.
pub(crate) fn manifest(fixture: &str) -> BTreeMap<String, Expected> {
    let path = fixtures_dir().join(fixture).join("MANIFEST.tsv");
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("fixture manifest {} is missing: {e}", path.display()));
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let fields: Vec<&str> = line.splitn(4, '\t').collect();
            assert_eq!(fields.len(), 4, "bad manifest line: {line:?}");
            let expected = match fields[0] {
                "dir" => Expected::Dir,
                "file" => Expected::File {
                    size: fields[1].parse().unwrap(),
                    sha256: fields[2].to_owned(),
                },
                "link" => Expected::Link {
                    target: fields[2].to_owned(),
                },
                other => panic!("unknown manifest kind {other:?}"),
            };
            (fields[3].to_owned(), expected)
        })
        .collect()
}

/// Copies a fixture vault from disk into a simulated store, so the tests
/// read it through the same interface a real location has.
pub(crate) fn load(fixture: &str) -> SimStore {
    let root = fixtures_dir().join(fixture);
    assert!(
        root.join("vault.cryptomator").is_file(),
        "fixture vault {} is missing; it is checked in under core/fixtures/vaults",
        root.display()
    );
    load_dir(&root)
}

/// Copies a vault folder on disk into a simulated store, empty folders
/// included.
pub(crate) fn load_dir(root: &Path) -> SimStore {
    let store = SimStore::new();
    let mut pending = vec![root.to_path_buf()];
    let mut files = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            if path.is_dir() {
                store.mkdir(&RelPath::new(&relative).unwrap()).unwrap();
                pending.push(path);
            } else if !NOT_VAULT.contains(&relative.as_str()) {
                store
                    .put(&RelPath::new(&relative).unwrap(), fs::read(&path).unwrap())
                    .unwrap();
                files += 1;
            }
        }
    }
    assert!(files > 2, "the vault at {} is empty", root.display());
    store
}

/// Writes everything in a simulated store into a folder on disk.
pub(crate) fn dump(store: &SimStore, root: &Path) {
    for (path, item) in store.tree() {
        let target = root.join(path.as_str());
        if item.kind == ferry_store::EntryKind::Folder {
            fs::create_dir_all(&target).unwrap();
        } else {
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(&target, store.get(&path).unwrap()).unwrap();
        }
    }
}

pub(crate) fn shared(store: &SimStore) -> Arc<dyn Store> {
    Arc::new(store.clone())
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn path(text: &str) -> RelPath {
    RelPath::new(text).unwrap()
}
