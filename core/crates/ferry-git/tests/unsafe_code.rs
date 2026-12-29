//! Rules about this crate itself, checked mechanically (ARCHITECTURE §4.1).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn table(manifest: &str, header: &str) -> BTreeMap<String, String> {
    manifest
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != header)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

#[test]
fn unsafe_code_is_one_block_in_one_file() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for entry in fs::read_dir(source).unwrap() {
        let path = entry.unwrap().path();
        assert!(
            !path.is_dir(),
            "look in folders too, now that there are some"
        );
        let text = fs::read_to_string(&path).unwrap();
        for line in text.lines() {
            let code = line.split("//").next().unwrap_or(line);
            if code
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| word == "unsafe")
            {
                found.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }
    assert_eq!(found, ["setup.rs"]);
}

#[test]
fn the_lints_are_the_workspaces_except_for_unsafe_code() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let own = fs::read_to_string(crate_dir.join("Cargo.toml")).unwrap();
    let workspace = fs::read_to_string(crate_dir.join("../../Cargo.toml")).unwrap();
    let mut rust = table(&workspace, "[workspace.lints.rust]");
    assert_eq!(rust["unsafe_code"], "\"forbid\"");
    rust.insert("unsafe_code".to_owned(), "\"deny\"".to_owned());
    assert_eq!(table(&own, "[lints.rust]"), rust);
    assert_eq!(
        table(&own, "[lints.clippy]"),
        table(&workspace, "[workspace.lints.clippy]")
    );
}
