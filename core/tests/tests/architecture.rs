//! The workspace's dependency rules, checked mechanically.
//!
//! ARCHITECTURE §4 says which crate may depend on which. A rule that is only
//! written down erodes one convenient import at a time, so this test reads
//! every crate's manifest and fails when a dependency appears that the
//! table below does not allow. Changing the table is a design change:
//! update ARCHITECTURE §4 in the same commit.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Each crate and the workspace crates it may depend on. Nothing else.
const ALLOWED: &[(&str, &[&str])] = &[
    ("ferry-store", &[]),
    ("ferry-db", &[]),
    ("ferry-mosh", &[]),
    ("ferry-backup", &[]),
    ("ferry-vault", &["ferry-store"]),
    ("ferry-engine", &["ferry-store", "ferry-db"]),
    ("ferry-ops", &["ferry-store", "ferry-db"]),
    ("ferry-git", &["ferry-store"]),
    ("ferry-serve", &["ferry-store", "ferry-db"]),
    (
        "ferry-ffi",
        &[
            "ferry-store",
            "ferry-db",
            "ferry-vault",
            "ferry-engine",
            "ferry-ops",
            "ferry-git",
            "ferry-serve",
            "ferry-mosh",
            "ferry-backup",
        ],
    ),
    ("ferry-wire", &[]),
    ("ferry-daemon", &["ferry-ffi", "ferry-wire"]),
    ("ferry-config", &["ferry-ffi"]),
    ("ferry-tui", &["ferry-wire"]),
    (
        "ferry-cli",
        &[
            "ferry-ffi",
            "ferry-config",
            "ferry-daemon",
            "ferry-tui",
            "ferry-wire",
        ],
    ),
];

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates")
}

/// The `ferry-*` names under `[dependencies]` in a manifest.
///
/// Dev-dependencies are not read: a test may borrow another crate's
/// simulated store without that being a design dependency.
fn workspace_deps(manifest: &str) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_deps = line == "[dependencies]";
            continue;
        }
        if in_deps && line.starts_with("ferry-") {
            let name = line.split(['=', ' ', '.']).next().unwrap_or_default();
            deps.insert(name.to_owned());
        }
    }
    deps
}

fn actual() -> BTreeMap<String, BTreeSet<String>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(crates_dir()).expect("core/crates exists") {
        let dir = entry.unwrap().path();
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        found.insert(name, workspace_deps(&fs::read_to_string(manifest).unwrap()));
    }
    found
}

#[test]
fn every_crate_is_in_the_table_and_the_table_names_only_real_crates() {
    let on_disk: BTreeSet<String> = actual().into_keys().collect();
    let in_table: BTreeSet<String> = ALLOWED.iter().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(
        on_disk, in_table,
        "core/crates and the table in this test disagree. A new crate needs a row here \
         and in ARCHITECTURE §4."
    );
}

#[test]
fn no_crate_depends_on_one_it_may_not() {
    let allowed: BTreeMap<&str, BTreeSet<&str>> = ALLOWED
        .iter()
        .map(|(name, deps)| (*name, deps.iter().copied().collect()))
        .collect();
    let mut problems = Vec::new();
    for (name, deps) in actual() {
        let Some(may) = allowed.get(name.as_str()) else {
            continue;
        };
        for dep in deps {
            if !may.contains(dep.as_str()) {
                problems.push(format!("{name} depends on {dep}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "dependencies that ARCHITECTURE §4 does not allow: {problems:?}"
    );
}

#[test]
fn the_apps_link_exactly_one_crate() {
    // Only the apps and the program for a computer, ferry-cli with its
    // daemon, may depend on ferry-ffi, and ferry-ffi is the only crate that
    // may see everything.
    for (name, deps) in actual() {
        if !["ferry-cli", "ferry-config", "ferry-daemon"].contains(&name.as_str()) {
            assert!(
                !deps.contains("ferry-ffi"),
                "{name} depends on ferry-ffi; only the apps, ferry-cli, ferry-config and ferry-daemon may"
            );
        }
    }
}

#[test]
fn the_storage_layer_knows_nothing_above_it() {
    let deps = actual();
    for leaf in [
        "ferry-store",
        "ferry-db",
        "ferry-mosh",
        "ferry-wire",
        "ferry-backup",
    ] {
        assert!(
            deps[leaf].is_empty(),
            "{leaf} must not depend on any other Ferry crate, but depends on {:?}",
            deps[leaf]
        );
    }
}

#[test]
fn the_build_identity_is_reachable_through_the_boundary() {
    let info = ferry_ffi::BuildInfo::current();
    assert!(!info.version.is_empty());
}
