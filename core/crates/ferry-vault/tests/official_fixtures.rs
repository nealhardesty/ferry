//! Vaults made by the official Cryptomator command-line tool are read and
//! compared with their known contents (ARCHITECTURE §13.3).
//!
//! The fixtures are in `core/fixtures/vaults/`, each with a note saying
//! which tool and version made it, and a manifest of what it holds. This
//! is the test that says Ferry reads what Cryptomator writes; everything
//! else in this crate only says Ferry agrees with itself.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;

use common::{Expected, FIXTURE_PASSWORD, load, manifest, path, sha256_hex, shared};
use ferry_store::{ByteRange, EntryKind, ErrorKind, RelPath, Store, StoreExt};
use ferry_vault::{CipherCombo, Undecryptable, VaultKind, VaultOptions, VaultStore};

const OFFICIAL: [(&str, CipherCombo); 2] = [
    ("official-cli-siv-gcm", CipherCombo::SivGcm),
    ("official-cli-siv-ctrmac", CipherCombo::SivCtrMac),
];

async fn unlock(fixture: &str) -> VaultStore {
    VaultStore::unlock(
        shared(&load(fixture)),
        FIXTURE_PASSWORD,
        VaultOptions::default(),
    )
    .await
    .unwrap_or_else(|e| panic!("{fixture} did not unlock: {e}"))
}

#[tokio::test]
async fn official_vaults_unlock_with_the_published_password_and_state_their_cipher() {
    for (fixture, combo) in OFFICIAL {
        let store = load(fixture);
        assert_eq!(
            VaultStore::detect(&store).await.unwrap(),
            VaultKind::Cryptomator
        );
        let vault = unlock(fixture).await;
        let config = vault.config().unwrap();
        assert_eq!(config.cipher_combo, combo, "{fixture}");
        assert_eq!(config.shortening_threshold, 220, "{fixture}");
        assert_eq!(config.id.len(), 36, "{fixture}");
    }
}

#[tokio::test]
async fn a_wrong_password_is_an_auth_error() {
    for (fixture, _) in OFFICIAL {
        for wrong in [
            "",
            "ferry-test-passwor",
            "Ferry-test-password",
            "ferry-test-password ",
        ] {
            let err = VaultStore::unlock(shared(&load(fixture)), wrong, VaultOptions::default())
                .await
                .unwrap_err();
            assert_eq!(err.kind(), ErrorKind::Auth, "{fixture} {wrong:?}");
        }
    }
}

#[tokio::test]
async fn every_entry_of_an_official_vault_is_found_with_its_true_size_and_content() {
    for (fixture, _) in OFFICIAL {
        let expected = manifest(fixture);
        let vault = unlock(fixture).await;
        let found: BTreeMap<String, _> = vault
            .walk_all(&RelPath::root())
            .await
            .unwrap()
            .into_iter()
            .map(|entry| (entry.path.as_str().to_owned(), entry))
            .collect();
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>(),
            "{fixture}: the set of paths"
        );
        let mut files = 0;
        for (name, want) in &expected {
            let entry = &found[name];
            match want {
                Expected::Dir => {
                    assert_eq!(entry.kind, EntryKind::Folder, "{fixture} {name}");
                    assert_eq!(entry.size, None);
                }
                Expected::File { size, sha256 } => {
                    assert_eq!(entry.kind, EntryKind::File, "{fixture} {name}");
                    // The size comes from the encrypted size alone
                    // (SPEC §10.4); the content confirms it.
                    assert_eq!(entry.size, Some(*size), "{fixture} {name}: size");
                    let content = vault.read_all(&entry.path).await.unwrap();
                    assert_eq!(content.len() as u64, *size, "{fixture} {name}: length");
                    assert_eq!(&sha256_hex(&content), sha256, "{fixture} {name}: content");
                    // `stat` agrees with the listing.
                    let stat = vault.stat(&entry.path).await.unwrap();
                    assert_eq!(stat.size, Some(*size));
                    files += 1;
                }
                Expected::Link { .. } => panic!("the official fixtures hold no links"),
            }
        }
        assert!(files >= 20, "{fixture}: only {files} files were checked");
    }
}

#[tokio::test]
async fn the_cases_the_fixtures_exist_for_are_all_there() {
    for (fixture, combo) in OFFICIAL {
        let expected = manifest(fixture);
        let size = |name: &str| match &expected[name] {
            Expected::File { size, .. } => *size,
            other => panic!("{name} is {other:?}"),
        };
        assert_eq!(size("empty.txt"), 0);
        assert_eq!(size("exactly-one-chunk.bin"), 32 * 1024);
        assert_eq!(size("chunk-minus-one.bin"), 32 * 1024 - 1);
        assert_eq!(size("chunk-plus-one.bin"), 32 * 1024 + 1);
        assert_eq!(size("exactly-two-chunks.bin"), 64 * 1024);
        assert!(size("several-chunks.bin") > 3 * 32 * 1024);
        assert!(
            expected.keys().any(|p| p.matches('/').count() >= 10),
            "a deep tree"
        );
        assert!(expected.keys().any(|p| !p.is_ascii()), "unicode names");
        assert_eq!(expected["empty-folder"], Expected::Dir);

        // Long names really are stored shortened, and the cipher really is
        // the one the fixture is named for: look at the raw files.
        let raw = load(fixture);
        let stored: Vec<String> = raw.files().into_keys().collect();
        let shortened = stored.iter().filter(|p| p.ends_with("/name.c9s")).count();
        assert_eq!(
            shortened, 4,
            "{fixture}: three long file names and one long folder name"
        );
        assert!(stored.iter().any(|p| p.contains(".c9s/contents.c9r")));
        assert!(stored.iter().any(|p| p.contains(".c9s/dir.c9r")));
        let header = combo.header_len() as u64;
        let empty_files = raw
            .files()
            .iter()
            .filter(|(p, bytes)| p.ends_with(".c9r") && bytes.len() as u64 == header)
            .count();
        assert_eq!(empty_files, 1, "{fixture}: the empty file is a bare header");
    }
}

#[tokio::test]
async fn ranged_reads_of_official_files_equal_slices_of_the_whole() {
    const CHUNK: u64 = 32 * 1024;
    for (fixture, _) in OFFICIAL {
        let vault = unlock(fixture).await;
        for name in [
            "several-chunks.bin",
            "exactly-two-chunks.bin",
            "chunk-plus-one.bin",
            "hello.txt",
        ] {
            let file = path(name);
            let whole = vault.read_all(&file).await.unwrap();
            let n = whole.len() as u64;
            let ranges = [
                (0, Some(1)),
                (0, Some(n)),
                (1, Some(10)),
                (CHUNK - 1, Some(2)),
                (CHUNK, Some(CHUNK)),
                (CHUNK + 5, None),
                (n.saturating_sub(1), Some(1)),
                (n.saturating_sub(1), Some(1000)),
                (n, Some(10)),
                (n + 100, None),
                (7, Some(0)),
                (0, None),
            ];
            for (offset, length) in ranges {
                let range = ByteRange { offset, length };
                let got = vault.read_range(&file, range).await.unwrap();
                let (start, end) = range.clamp(n);
                assert_eq!(
                    got[..],
                    whole[start as usize..end as usize],
                    "{fixture} {name} {offset}+{length:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_ranged_read_fetches_only_the_chunks_it_needs() {
    for (fixture, combo) in OFFICIAL {
        let raw = load(fixture);
        let vault = VaultStore::unlock(shared(&raw), FIXTURE_PASSWORD, VaultOptions::default())
            .await
            .unwrap();
        let file = path("several-chunks.bin");
        vault.stat(&file).await.unwrap();
        raw.take_log();
        // Ten bytes from the middle of the second chunk.
        let got = vault
            .read_range(&file, ByteRange::new(40_000, 10))
            .await
            .unwrap();
        assert_eq!(got.len(), 10);
        let read: u64 = raw
            .log()
            .iter()
            .filter(|record| record.op == ferry_store::backend::sim::Op::Read)
            .map(|record| record.bytes)
            .sum();
        let one_chunk = combo.header_len() as u64 + combo.ciphertext_chunk_len() as u64;
        assert!(
            read <= one_chunk + 64,
            "{fixture}: {read} encrypted bytes were read for ten bytes of cleartext"
        );
    }
}

#[tokio::test]
async fn official_vaults_can_be_listed_folder_by_folder() {
    for (fixture, _) in OFFICIAL {
        let vault = unlock(fixture).await;
        let mut names: Vec<String> = vault
            .list_all(&path("unicode"))
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.name().to_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "café.txt",
                "Übergröße",
                "Ελληνικά.txt",
                "日本語のファイル.txt",
                "🚢 ferry ⛴.txt"
            ]
        );
        assert!(
            vault
                .list_all(&path("empty-folder"))
                .await
                .unwrap()
                .is_empty()
        );
        let bottom = path("deep/a/b/c/d/e/f/g/h/i/j");
        let leaf = vault.list_all(&bottom).await.unwrap();
        assert_eq!(leaf.len(), 1);
        assert_eq!(leaf[0].path.as_str(), "deep/a/b/c/d/e/f/g/h/i/j/leaf.txt");
        assert_eq!(
            vault.read_all(&leaf[0].path).await.unwrap(),
            "at the bottom".as_bytes()
        );
        // Errors of the right kind for what is not there.
        assert_eq!(
            vault.stat(&path("nope")).await.unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert_eq!(
            vault.list_all(&path("hello.txt")).await.unwrap_err().kind(),
            ErrorKind::Conflict
        );
        assert_eq!(
            vault.read_all(&path("unicode")).await.unwrap_err().kind(),
            ErrorKind::Conflict
        );
    }
}

#[tokio::test]
async fn ferry_writes_into_an_official_vault_and_reads_it_all_back() {
    // Not the V-10 gate (that needs the official app to read what Ferry
    // wrote, and a person). This checks the half that can run here: that
    // adding to a vault made by the official tool leaves all of it
    // readable.
    for (fixture, _) in OFFICIAL {
        let expected = manifest(fixture);
        let vault = unlock(fixture).await;
        let long = format!("{}.txt", "ferry-long-name-".repeat(12));
        vault
            .write_bytes(&path("added by ferry.txt"), "new".into())
            .await
            .unwrap();
        vault
            .write_bytes(&path(&format!("long-names/{long}")), "long".into())
            .await
            .unwrap();
        vault
            .create_dir(&path("deep/a/new-folder/inner"))
            .await
            .unwrap();
        vault
            .rename(&path("hello.txt"), &path("unicode/renamed-🚢.txt"))
            .await
            .unwrap();
        vault.delete(&path("empty.txt")).await.unwrap();

        let after = vault.walk_all(&RelPath::root()).await.unwrap();
        let names: Vec<&str> = after.iter().map(|e| e.path.as_str()).collect();
        assert!(names.contains(&"added by ferry.txt"));
        assert!(names.contains(&"deep/a/new-folder/inner"));
        assert!(names.contains(&"unicode/renamed-🚢.txt"));
        assert!(!names.contains(&"hello.txt"));
        assert!(!names.contains(&"empty.txt"));
        assert_eq!(after.len(), expected.len() + 4 - 1);
        assert_eq!(
            vault
                .read_all(&path("unicode/renamed-🚢.txt"))
                .await
                .unwrap(),
            "Hello, Ferry!\n".as_bytes()
        );
        assert_eq!(
            vault
                .read_all(&path(&format!("long-names/{long}")))
                .await
                .unwrap(),
            "long".as_bytes()
        );
        // Everything the official tool wrote and Ferry did not touch.
        for (name, want) in &expected {
            if let Expected::File { sha256, .. } = want
                && name != "hello.txt"
                && name != "empty.txt"
            {
                let content = vault.read_all(&path(name)).await.unwrap();
                assert_eq!(&sha256_hex(&content), sha256, "{fixture} {name}");
            }
        }
    }
}

#[tokio::test]
async fn skipping_unreadable_entries_changes_nothing_in_a_healthy_vault() {
    for (fixture, _) in OFFICIAL {
        let lenient = VaultOptions {
            undecryptable: Undecryptable::Skip,
        };
        let vault = VaultStore::unlock(shared(&load(fixture)), FIXTURE_PASSWORD, lenient)
            .await
            .unwrap();
        assert_eq!(
            vault.walk_all(&RelPath::root()).await.unwrap().len(),
            manifest(fixture).len()
        );
    }
}
