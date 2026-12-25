//! Rules about this crate itself, checked mechanically (ARCHITECTURE §4.1).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_files(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("a readable directory") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            rust_files(&path, into);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            into.push(path);
        }
    }
}

/// The keys of one `[table]` in a manifest, with their values as written.
fn table(manifest: &str, header: &str) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut inside = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == header;
            continue;
        }
        if !inside || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            let value = value.split(" #").next().unwrap_or(value);
            found.insert(key.trim().to_owned(), value.trim().to_owned());
        }
    }
    found
}

#[test]
fn no_unsafe_is_written_by_hand() {
    // The crate allows `unsafe_code` so that UniFFI's generated scaffolding
    // compiles. That allowance is for generated code only.
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);
    assert!(!files.is_empty());
    let mut offenders = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or(line);
            let word = code
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|token| token == "unsafe");
            if word {
                offenders.push(format!("{}:{}", file.display(), number + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "hand-written `unsafe` in ferry-ffi (ARCHITECTURE §4.1): {offenders:?}"
    );
}

#[test]
fn the_lints_are_the_workspaces_except_for_unsafe_code() {
    let own = fs::read_to_string(crate_dir().join("Cargo.toml")).unwrap();
    let workspace = fs::read_to_string(crate_dir().join("../../Cargo.toml")).unwrap();

    let mut expected_rust = table(&workspace, "[workspace.lints.rust]");
    assert_eq!(
        expected_rust.get("unsafe_code").map(String::as_str),
        Some("\"forbid\""),
        "the workspace forbids unsafe code"
    );
    expected_rust.insert("unsafe_code".to_owned(), "\"deny\"".to_owned());
    assert_eq!(table(&own, "[lints.rust]"), expected_rust);

    assert_eq!(
        table(&own, "[lints.clippy]"),
        table(&workspace, "[workspace.lints.clippy]")
    );
}
