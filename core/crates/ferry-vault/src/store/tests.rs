//! Tests of the vault as a store, over the simulated store.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ferry_store::backend::sim::SimStore;
use ferry_store::testing::conformance;
use ferry_store::{
    Abilities, Ability, Body, ByteRange, Bytes, EntryKind, ErrorKind, Reason, RelPath, Store,
    StoreExt, Timestamp, WriteOptions,
};

use super::*;
use crate::format::{CipherCombo, CreateOptions, ScryptParams};

const COMBOS: [CipherCombo; 2] = [CipherCombo::SivGcm, CipherCombo::SivCtrMac];
const PASSWORD: &str = "correct horse battery staple";

/// Quick to derive, so the tests spend their time on the vault.
fn fast(cipher_combo: CipherCombo) -> CreateOptions {
    CreateOptions {
        cipher_combo,
        scrypt: ScryptParams {
            cost: 2,
            block_size: 1,
        },
    }
}

fn p(text: &str) -> RelPath {
    RelPath::new(text).unwrap()
}

async fn new_vault_over(sim: &SimStore, combo: CipherCombo) -> VaultStore {
    VaultStore::create(
        Arc::new(sim.clone()),
        PASSWORD,
        fast(combo),
        VaultOptions::default(),
    )
    .await
    .unwrap()
}

async fn new_vault(combo: CipherCombo) -> (SimStore, VaultStore) {
    let sim = SimStore::new();
    let vault = new_vault_over(&sim, combo).await;
    (sim, vault)
}

async fn reopen(sim: &SimStore, options: VaultOptions) -> VaultStore {
    VaultStore::unlock(Arc::new(sim.clone()), PASSWORD, options)
        .await
        .unwrap()
}

/// A name whose encrypted form is longer than the shortening threshold.
fn long_name(tag: &str) -> String {
    format!("{tag}-{}", "long".repeat(45))
}

/// Every cleartext path with its kind, sorted.
async fn tree(vault: &VaultStore) -> BTreeMap<String, EntryKind> {
    vault
        .walk_all(&RelPath::root())
        .await
        .unwrap()
        .into_iter()
        .map(|entry| (entry.path.as_str().to_owned(), entry.kind))
        .collect()
}

fn pattern(len: usize) -> Bytes {
    Bytes::from(
        (0..len)
            .map(|i| (i % 251) as u8 ^ (i / 251) as u8)
            .collect::<Vec<u8>>(),
    )
}

#[tokio::test]
async fn the_vault_passes_the_store_conformance_suite() {
    for combo in COMBOS {
        let (_, vault) = new_vault(combo).await;
        let report = conformance::run(&vault).await;
        report.assert_passed();
        assert!(
            report.passed() > 20,
            "{combo:?}: only {} checks ran",
            report.passed()
        );
    }
}

// ---- helpers that look under the vault --------------------------------

/// Where a cleartext file's encrypted bytes are in the inner store.
async fn content_path(vault: &VaultStore, clear: &str) -> RelPath {
    let session = vault.session().unwrap();
    match vault.find(&session, &p(clear)).await.unwrap().1 {
        Found::File { content, .. } => content,
        other => panic!("{clear} is {other:?}"),
    }
}

/// Where a cleartext entry's node is in the inner store.
async fn node_path(vault: &VaultStore, clear: &str) -> RelPath {
    let session = vault.session().unwrap();
    vault.find(&session, &p(clear)).await.unwrap().0.path
}

/// The inner folder that holds a cleartext folder's entries.
async fn storage_path(vault: &VaultStore, clear: &str) -> RelPath {
    let session = vault.session().unwrap();
    let id = vault.resolve_dir(&session, &p(clear)).await.unwrap();
    VaultStore::storage(&session, &id).unwrap()
}

fn edit(sim: &SimStore, path: &RelPath, change: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = sim
        .get(path)
        .unwrap_or_else(|| panic!("no file at {path}"))
        .to_vec();
    change(&mut bytes);
    sim.put(path, bytes).unwrap();
}

async fn kind_of<T: std::fmt::Debug>(result: Result<T>) -> ErrorKind {
    result.unwrap_err().kind()
}

/// A token signed the way a vault's is, with any header and payload.
fn forge(sim: &SimStore, header: &str, payload: &str) -> String {
    use data_encoding::BASE64URL_NOPAD;
    use hmac::{Hmac, KeyInit as _, Mac as _};
    let masterkey = sim.get(&p(MASTERKEY_FILE_NAME)).unwrap();
    let keys = crate::format::unlock_masterkey(&masterkey, PASSWORD, b"").unwrap();
    let mut token = BASE64URL_NOPAD.encode(header.as_bytes());
    token.push('.');
    token.push_str(&BASE64URL_NOPAD.encode(payload.as_bytes()));
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&keys.to_raw()).unwrap();
    mac.update(token.as_bytes());
    token.push('.');
    token.push_str(&BASE64URL_NOPAD.encode(&mac.finalize().into_bytes()));
    token
}

const HEADER: &str = r#"{"kid":"masterkeyfile:masterkey.cryptomator","typ":"JWT","alg":"HS256"}"#;

// ---- creating and unlocking -------------------------------------------

#[tokio::test]
async fn a_new_vault_has_the_documented_files_and_nothing_else() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let files = sim.files();
        let names: Vec<&String> = files.keys().collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(files.contains_key("masterkey.cryptomator"));
        assert!(files.contains_key("vault.cryptomator"));
        let backup = names.iter().find(|n| n.ends_with("/dirid.c9r")).unwrap();
        // d/XX/<30 characters>/dirid.c9r
        let parts: Vec<&str> = backup.split('/').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!((parts[0], parts[1].len(), parts[2].len()), ("d", 2, 30));
        // The root's backup holds the empty ID, as header plus one empty
        // chunk: what the official tool writes.
        assert_eq!(
            files[*backup].len(),
            combo.header_len() + combo.chunk_overhead()
        );
        assert!(tree(&vault).await.is_empty());
        assert_eq!(vault.config().unwrap().cipher_combo, combo);
        assert_eq!(
            VaultStore::detect(&sim).await.unwrap(),
            VaultKind::Cryptomator
        );
    }
}

#[tokio::test]
async fn a_vault_reopens_with_its_password_and_no_other() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault
            .write_bytes(&p("a/b.txt"), "kept".into())
            .await
            .unwrap();
        let again = reopen(&sim, VaultOptions::default()).await;
        assert_eq!(
            again.read_all(&p("a/b.txt")).await.unwrap(),
            "kept".as_bytes()
        );
        let err = VaultStore::unlock(Arc::new(sim.clone()), "wrong", VaultOptions::default())
            .await
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Auth);
        assert!(
            !format!("{err:?}").contains("wrong"),
            "a password must not reach an error"
        );
    }
}

#[tokio::test]
async fn a_password_unlocks_in_either_unicode_form() {
    let sim = SimStore::new();
    let composed = "pässwörd";
    let decomposed = "pa\u{308}sswo\u{308}rd";
    VaultStore::create(
        Arc::new(sim.clone()),
        composed,
        fast(CipherCombo::SivGcm),
        VaultOptions::default(),
    )
    .await
    .unwrap();
    VaultStore::unlock(Arc::new(sim.clone()), decomposed, VaultOptions::default())
        .await
        .unwrap();
}

#[tokio::test]
async fn creating_refuses_a_location_that_already_holds_a_vault() {
    let (sim, _) = new_vault(CipherCombo::SivGcm).await;
    let before = sim.files();
    let err = VaultStore::create(
        Arc::new(sim.clone()),
        "another",
        fast(CipherCombo::SivGcm),
        VaultOptions::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Conflict);
    assert_eq!(err.reason(), Some(Reason::AlreadyExists));
    assert_eq!(
        sim.files(),
        before,
        "nothing of the existing vault was touched"
    );

    // The same for a location that holds only one of a vault's files.
    for lone in ["masterkey.cryptomator", "vault.uvf"] {
        let sim = SimStore::new();
        sim.put(&p(lone), "x").unwrap();
        let err = VaultStore::create(
            Arc::new(sim.clone()),
            PASSWORD,
            fast(CipherCombo::SivGcm),
            VaultOptions::default(),
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Conflict, "{lone}");
    }
}

#[tokio::test]
async fn a_vault_can_be_created_beside_other_files_and_leaves_them_alone() {
    let sim = SimStore::new();
    sim.put(&p("notes.txt"), "not part of the vault").unwrap();
    sim.put(&p("d/stray.txt"), "nor this").unwrap();
    let vault = new_vault_over(&sim, CipherCombo::SivGcm).await;
    vault.write_bytes(&p("x"), "y".into()).await.unwrap();
    assert_eq!(tree(&vault).await.len(), 1);
    assert_eq!(
        sim.get(&p("notes.txt")).unwrap(),
        "not part of the vault".as_bytes()
    );
    assert_eq!(sim.get(&p("d/stray.txt")).unwrap(), "nor this".as_bytes());
}

#[tokio::test]
async fn an_interrupted_create_leaves_nothing_that_looks_like_a_vault() {
    let sim = SimStore::new();
    sim.inject(
        ferry_store::backend::sim::Fault::fail(Error::unreachable("gone"))
            .on(ferry_store::backend::sim::Op::Write)
            .at(&p(VAULT_CONFIG_FILE_NAME)),
    );
    let err = VaultStore::create(
        Arc::new(sim.clone()),
        PASSWORD,
        fast(CipherCombo::SivGcm),
        VaultOptions::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Unreachable);
    sim.clear_faults();
    // vault.cryptomator is what makes a vault, and it is written last.
    assert!(sim.get(&p(VAULT_CONFIG_FILE_NAME)).is_none());
    assert_ne!(
        VaultStore::detect(&sim).await.unwrap(),
        VaultKind::Cryptomator
    );
}

#[tokio::test]
async fn what_is_not_a_format_8_vault_is_refused_by_name() {
    // Nothing at all.
    let empty = SimStore::new();
    assert_eq!(
        VaultStore::detect(&empty).await.unwrap(),
        VaultKind::NotAVault
    );
    let err = VaultStore::unlock(Arc::new(empty), PASSWORD, VaultOptions::default()).await;
    assert_eq!(kind_of(err).await, ErrorKind::NotFound);

    // Only a master key: a vault from before format 8.
    let legacy = SimStore::new();
    legacy.put(&p("masterkey.cryptomator"), "{}").unwrap();
    assert_eq!(
        VaultStore::detect(&legacy).await.unwrap(),
        VaultKind::Legacy
    );
    let err = VaultStore::unlock(Arc::new(legacy), PASSWORD, VaultOptions::default())
        .await
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Unsupported);
    assert!(err.to_string().contains("older than 8"), "{err}");

    // The Unified Vault Format.
    let uvf = SimStore::new();
    uvf.put(&p("vault.uvf"), "{}").unwrap();
    assert_eq!(VaultStore::detect(&uvf).await.unwrap(), VaultKind::Uvf);
    let err = VaultStore::unlock(Arc::new(uvf), PASSWORD, VaultOptions::default())
        .await
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Unsupported);
    assert!(err.to_string().contains("Unified Vault Format"), "{err}");
}

#[tokio::test]
async fn vault_settings_that_are_wrong_are_refused_with_the_right_kind() {
    let (sim, _) = new_vault(CipherCombo::SivGcm).await;
    let good = sim.get(&p(VAULT_CONFIG_FILE_NAME)).unwrap();
    let config = p(VAULT_CONFIG_FILE_NAME);
    let attempt = |token: String| {
        sim.put(&config, token).unwrap();
        let sim = sim.clone();
        async move {
            VaultStore::unlock(Arc::new(sim), PASSWORD, VaultOptions::default())
                .await
                .unwrap_err()
                .kind()
        }
    };
    let payload = |format: u32, combo: &str| {
        format!(
            r#"{{"jti":"00000000-0000-4000-8000-000000000000","format":{format},"cipherCombo":"{combo}","shorteningThreshold":220}}"#
        )
    };

    // Correctly signed, and a format Ferry does not read.
    for format in [6, 7, 9] {
        let token = forge(&sim, HEADER, &payload(format, "SIV_GCM"));
        assert_eq!(
            attempt(token).await,
            ErrorKind::Unsupported,
            "format {format}"
        );
    }
    // Correctly signed, and a cipher Ferry does not know.
    let token = forge(&sim, HEADER, &payload(8, "SIV_XCHACHA"));
    assert_eq!(attempt(token).await, ErrorKind::Unsupported);
    // Keys held by Cryptomator Hub, or somewhere unknown.
    for kid in ["hub+https://hub.example/api/vaults/1", "ipfs:whatever"] {
        let header = format!(r#"{{"kid":"{kid}","typ":"JWT","alg":"HS256"}}"#);
        let token = forge(&sim, &header, &payload(8, "SIV_GCM"));
        assert_eq!(attempt(token).await, ErrorKind::Unsupported, "{kid}");
    }
    // No signature algorithm: never accepted.
    let none = forge(
        &sim,
        r#"{"kid":"masterkeyfile:masterkey.cryptomator","alg":"none"}"#,
        &payload(8, "SIV_GCM"),
    );
    assert_ne!(attempt(none).await, ErrorKind::Auth);

    // Signed with another vault's keys: the password is right, and the
    // settings are not this vault's.
    let (other, _) = new_vault(CipherCombo::SivGcm).await;
    let foreign = String::from_utf8(other.get(&config).unwrap().to_vec()).unwrap();
    assert_eq!(attempt(foreign).await, ErrorKind::Corrupt);

    // Changed after signing: SIV_GCM swapped for SIV_CTRMAC in the payload.
    let text = String::from_utf8(good.to_vec()).unwrap();
    let parts: Vec<&str> = text.split('.').collect();
    let body = data_encoding::BASE64URL_NOPAD
        .decode(parts[1].as_bytes())
        .unwrap();
    let body = String::from_utf8(body)
        .unwrap()
        .replace("SIV_GCM", "SIV_CTRMAC");
    let tampered = format!(
        "{}.{}.{}",
        parts[0],
        data_encoding::BASE64URL_NOPAD.encode(body.as_bytes()),
        parts[2]
    );
    assert_eq!(attempt(tampered).await, ErrorKind::Corrupt);

    // Not a token at all, and absurdly large.
    assert_eq!(attempt("not a token".to_owned()).await, ErrorKind::Corrupt);
    assert_eq!(attempt("A".repeat(100_000)).await, ErrorKind::Corrupt);

    // And the untouched one still opens.
    sim.put(&config, good).unwrap();
    reopen(&sim, VaultOptions::default()).await;

    // The master key file missing or damaged.
    let masterkey = p(MASTERKEY_FILE_NAME);
    let saved = sim.get(&masterkey).unwrap();
    sim.put(&masterkey, "{ not json").unwrap();
    let err = VaultStore::unlock(Arc::new(sim.clone()), PASSWORD, VaultOptions::default()).await;
    assert_eq!(kind_of(err).await, ErrorKind::Corrupt);
    sim.remove(&masterkey);
    let err = VaultStore::unlock(Arc::new(sim.clone()), PASSWORD, VaultOptions::default()).await;
    assert_eq!(kind_of(err).await, ErrorKind::Corrupt);
    sim.put(&masterkey, saved).unwrap();
    reopen(&sim, VaultOptions::default()).await;
}

// ---- contents ----------------------------------------------------------

#[tokio::test]
async fn files_of_every_awkward_size_round_trip_with_true_sizes() {
    const CHUNK: usize = 32 * 1024;
    let sizes = [
        0,
        1,
        2,
        CHUNK - 1,
        CHUNK,
        CHUNK + 1,
        2 * CHUNK - 1,
        2 * CHUNK,
        3 * CHUNK + 17,
    ];
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        for size in sizes {
            let file = p(&format!("sizes/{size}.bin"));
            let written = vault.write_bytes(&file, pattern(size)).await.unwrap();
            assert_eq!(
                written.size,
                Some(size as u64),
                "{combo:?} {size}: the entry write returns"
            );
        }
        // Read back through a second handle, so nothing is remembered.
        let again = reopen(&sim, VaultOptions::default()).await;
        let listed = again.list_all(&p("sizes")).await.unwrap();
        assert_eq!(listed.len(), sizes.len());
        for size in sizes {
            let file = p(&format!("sizes/{size}.bin"));
            let entry = listed.iter().find(|e| e.path == file).unwrap();
            assert_eq!(
                entry.size,
                Some(size as u64),
                "{combo:?} {size}: listed size"
            );
            assert_eq!(again.stat(&file).await.unwrap().size, Some(size as u64));
            assert_eq!(
                again.read_all(&file).await.unwrap(),
                pattern(size),
                "{combo:?} {size}"
            );
            // The encrypted file is exactly as long as the format says.
            let inner = sim.get(&content_path(&again, file.as_str()).await).unwrap();
            assert_eq!(Some(inner.len() as u64), combo.ciphertext_size(size as u64));
        }
        // An empty file is a bare header, as the official tool writes it.
        let empty = sim.get(&content_path(&again, "sizes/0.bin").await).unwrap();
        assert_eq!(empty.len(), combo.header_len());
    }
}

#[tokio::test]
async fn ranged_reads_equal_slices_and_read_only_what_they_need() {
    const CHUNK: u64 = 32 * 1024;
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let whole = pattern(5 * CHUNK as usize + 123);
        let n = whole.len() as u64;
        vault
            .write_bytes(&p("big.bin"), whole.clone())
            .await
            .unwrap();
        let cases = [
            (0, Some(0)),
            (0, Some(1)),
            (CHUNK - 1, Some(1)),
            (CHUNK - 1, Some(2)),
            (CHUNK, Some(CHUNK)),
            (2 * CHUNK + 5, Some(2 * CHUNK)),
            (n - 1, Some(1)),
            (n - 1, Some(99)),
            (n, Some(1)),
            (n + 5, None),
            (3 * CHUNK, None),
            (0, None),
        ];
        for (offset, length) in cases {
            let range = ByteRange { offset, length };
            sim.take_log();
            let got = vault.read_range(&p("big.bin"), range).await.unwrap();
            let (start, end) = range.clamp(n);
            assert_eq!(
                got[..],
                whole[start as usize..end as usize],
                "{combo:?} {offset}+{length:?}"
            );
            let read: u64 = sim
                .take_log()
                .iter()
                .filter(|r| r.op == ferry_store::backend::sim::Op::Read)
                .map(|r| r.bytes)
                .sum();
            let chunks = if end > start {
                (end - 1) / CHUNK - start / CHUNK + 1
            } else {
                0
            };
            let most = combo.header_len() as u64
                + chunks * combo.ciphertext_chunk_len() as u64
                + 2 * MAX_DIR_ID_LEN as u64;
            assert!(
                read <= most,
                "{combo:?} {offset}+{length:?}: read {read}, at most {most}"
            );
        }
    }
}

#[tokio::test]
async fn the_store_under_a_vault_never_sees_a_name_or_a_byte_of_content() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let secret = "TOP-SECRET-MARKER-".repeat(4000);
        vault
            .write_bytes(&p("payroll-2026/salaries.csv"), secret.clone().into())
            .await
            .unwrap();
        vault
            .create_link(&p("payroll-2026/shortcut"), "salaries.csv")
            .await
            .unwrap();
        vault
            .write_bytes(&p(&long_name("payroll")), "x".into())
            .await
            .unwrap();
        for (path, bytes) in sim.files() {
            assert!(
                !path.contains("payroll") && !path.contains("salaries"),
                "{path}"
            );
            let haystack = String::from_utf8_lossy(&bytes);
            for needle in ["TOP-SECRET", "salaries", "payroll"] {
                assert!(!haystack.contains(needle), "{needle} is readable in {path}");
            }
        }
    }
}

#[tokio::test]
async fn the_same_content_written_twice_is_stored_differently() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    vault.write_bytes(&p("a"), pattern(1000)).await.unwrap();
    vault.write_bytes(&p("b"), pattern(1000)).await.unwrap();
    let a = sim.get(&content_path(&vault, "a").await).unwrap();
    let first = a.clone();
    let b = sim.get(&content_path(&vault, "b").await).unwrap();
    assert_ne!(a, b);
    // Overwriting makes a new header and new nonces too.
    vault.write_bytes(&p("a"), pattern(1000)).await.unwrap();
    assert_ne!(sim.get(&content_path(&vault, "a").await).unwrap(), first);
}

#[tokio::test]
async fn a_body_that_arrives_in_odd_pieces_or_is_sent_twice_is_written_whole() {
    use futures_util::stream;
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let whole = pattern(70_001);
        for piece in [1usize, 7, 32 * 1024 - 1, 32 * 1024, 50_000] {
            let chunks: Vec<Result<Bytes>> = whole
                .chunks(piece.max(997))
                .map(|c| Ok(Bytes::copy_from_slice(c)))
                .collect();
            let body = Body::from_stream(stream::iter(chunks)).with_size(whole.len() as u64);
            vault
                .write(&p("f"), body, WriteOptions::new())
                .await
                .unwrap();
            assert_eq!(
                vault.read_all(&p("f")).await.unwrap(),
                whole,
                "{combo:?} {piece}"
            );
        }
        // The inner store drops the first attempt part-way; a restartable
        // body is encrypted again from the start, with a fresh header.
        let again = whole.clone();
        let body = Body::restartable(move || {
            let again = again.clone();
            Box::pin(stream::iter(
                again
                    .chunks(10_000)
                    .map(|c| Ok(Bytes::copy_from_slice(c)))
                    .collect::<Vec<_>>(),
            ))
        })
        .with_size(whole.len() as u64);
        assert!(body.is_restartable());
        let first = body.try_clone().unwrap();
        vault
            .write(&p("g"), first, WriteOptions::new())
            .await
            .unwrap();
        let one = sim.get(&content_path(&vault, "g").await).unwrap();
        vault
            .write(&p("g"), body, WriteOptions::new())
            .await
            .unwrap();
        let two = sim.get(&content_path(&vault, "g").await).unwrap();
        assert_ne!(one, two);
        assert_eq!(vault.read_all(&p("g")).await.unwrap(), whole);
    }
}

#[tokio::test]
async fn a_body_of_the_wrong_length_is_refused_and_nothing_is_left() {
    for combo in COMBOS {
        let (_, vault) = new_vault(combo).await;
        for (promised, sent) in [(10u64, 9usize), (10, 11), (0, 1), (40_000, 32_768)] {
            let err = vault
                .write(
                    &p("f"),
                    Body::from_bytes(pattern(sent)),
                    WriteOptions::new().expect_size(promised),
                )
                .await
                .unwrap_err();
            assert_eq!(
                err.kind(),
                ErrorKind::Corrupt,
                "{combo:?} {promised} {sent}"
            );
            assert_eq!(err.reason(), Some(Reason::SizeMismatch));
            assert!(vault.try_stat(&p("f")).await.unwrap().is_none());
        }
    }
}

// ---- names and folders -------------------------------------------------

#[tokio::test]
async fn names_of_every_kind_survive() {
    let names = [
        "plain.txt",
        " leading and trailing spaces ",
        ".hidden",
        "trailing.dot.",
        "CON",
        "a:b*c?d\"e<f>g|h\\i",
        "日本語のファイル.txt",
        "🚢⛴️ ferry",
        "e\u{301}toile",
        "x",
    ];
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        for name in names {
            vault
                .write_bytes(&p("names").join(name).unwrap(), name.to_owned().into())
                .await
                .unwrap();
        }
        let again = reopen(&sim, VaultOptions::default()).await;
        let mut listed: Vec<String> = again
            .list_all(&p("names"))
            .await
            .unwrap()
            .iter()
            .map(|e| e.name().to_owned())
            .collect();
        listed.sort();
        // Names are stored in Unicode Form C, as the format requires.
        let mut expected: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        expected.retain(|n| n != "e\u{301}toile");
        expected.push("étoile".to_owned());
        expected.sort();
        assert_eq!(listed, expected);
        // Either form of a name finds the one file.
        assert_eq!(
            again.read_all(&p("names/e\u{301}toile")).await.unwrap(),
            "e\u{301}toile".as_bytes()
        );
        assert_eq!(
            again.read_all(&p("names/étoile")).await.unwrap(),
            "e\u{301}toile".as_bytes()
        );
        // Hidden means "starts with a dot" inside a vault.
        assert!(again.stat(&p("names/.hidden")).await.unwrap().hidden);
        assert!(!again.stat(&p("names/plain.txt")).await.unwrap().hidden);
    }
}

#[tokio::test]
async fn names_that_differ_only_in_case_are_different_entries() {
    let (_, vault) = new_vault(CipherCombo::SivGcm).await;
    vault
        .write_bytes(&p("Readme"), "upper".into())
        .await
        .unwrap();
    vault
        .write_bytes(&p("readme"), "lower".into())
        .await
        .unwrap();
    assert_eq!(
        vault.read_all(&p("Readme")).await.unwrap(),
        "upper".as_bytes()
    );
    assert_eq!(
        vault.read_all(&p("readme")).await.unwrap(),
        "lower".as_bytes()
    );
    assert!(vault.abilities().has(Ability::CaseSensitive));
}

#[tokio::test]
async fn a_name_longer_than_a_file_system_holds_is_refused() {
    let (_, vault) = new_vault(CipherCombo::SivGcm).await;
    let fits = "n".repeat(255);
    let too_long = "n".repeat(256);
    vault.write_bytes(&p(&fits), "ok".into()).await.unwrap();
    for result in [
        vault
            .write_bytes(&p(&too_long), "no".into())
            .await
            .map(|_| ()),
        vault.create_dir(&p(&too_long)).await,
        vault.create_dir(&p(&format!("{too_long}/below"))).await,
        vault.rename(&p(&fits), &p(&too_long)).await.map(|_| ()),
    ] {
        let err = result.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported);
        assert!(matches!(err.reason(), Some(Reason::Name(_))), "{err:?}");
    }
    assert_eq!(vault.abilities().names.max_name_bytes, MAX_NAME_BYTES);
}

#[tokio::test]
async fn long_names_are_stored_shortened_and_work_like_any_other() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let file = long_name("file");
        let folder = long_name("folder");
        let link = long_name("link");
        vault.write_bytes(&p(&file), pattern(40_000)).await.unwrap();
        vault
            .write_bytes(&p(&format!("{folder}/{file}")), "inner".into())
            .await
            .unwrap();
        vault.create_link(&p(&link), "target").await.unwrap();

        // The layout the format describes.
        let stored: Vec<String> = sim.files().into_keys().collect();
        let in_c9s = |suffix: &str| stored.iter().filter(|s| s.ends_with(suffix)).count();
        assert_eq!(in_c9s(".c9s/name.c9s"), 4, "{stored:#?}");
        assert_eq!(in_c9s(".c9s/contents.c9r"), 2);
        assert_eq!(in_c9s(".c9s/dir.c9r"), 1);
        assert_eq!(in_c9s(".c9s/symlink.c9r"), 1);
        // name.c9s holds the full encrypted name, and the folder's name
        // is its hash.
        let node = node_path(&vault, &file).await;
        assert_eq!(
            node.name().len(),
            28 + 4,
            "padded base64url of a SHA-1, plus .c9s"
        );
        let full = sim.get(&node.join(NAME_FILE).unwrap()).unwrap();
        let full = String::from_utf8(full.to_vec()).unwrap();
        assert!(full.len() > 220 && full.ends_with(".c9r"));
        assert_eq!(shorten_name(&full), node.name());

        let again = reopen(&sim, VaultOptions::default()).await;
        let found = tree(&again).await;
        assert_eq!(found.len(), 4);
        assert_eq!(found[&file], EntryKind::File);
        assert_eq!(found[&folder], EntryKind::Folder);
        assert_eq!(found[&link], EntryKind::Link);
        assert_eq!(again.stat(&p(&file)).await.unwrap().size, Some(40_000));
        assert_eq!(again.read_all(&p(&file)).await.unwrap(), pattern(40_000));
        assert_eq!(
            again
                .read_range(&p(&file), ByteRange::new(32_760, 20))
                .await
                .unwrap()[..],
            pattern(40_000)[32_760..32_780]
        );
        assert_eq!(again.read_link(&p(&link)).await.unwrap(), "target");

        // Overwrite, then delete each; nothing of them is left behind.
        again
            .write_bytes(&p(&file), "smaller".into())
            .await
            .unwrap();
        assert_eq!(
            again.read_all(&p(&file)).await.unwrap(),
            "smaller".as_bytes()
        );
        again.delete(&p(&file)).await.unwrap();
        again.delete(&p(&link)).await.unwrap();
        again.delete(&p(&format!("{folder}/{file}"))).await.unwrap();
        again.delete(&p(&folder)).await.unwrap();
        assert!(tree(&again).await.is_empty());
        let left: Vec<String> = sim.files().into_keys().collect();
        assert_eq!(
            left.len(),
            3,
            "only the vault's own three files remain: {left:#?}"
        );
        assert!(
            sim.tree()
                .keys()
                .all(|path| !path.as_str().contains(".c9s"))
        );
    }
}

#[tokio::test]
async fn the_shortening_threshold_is_exactly_where_the_format_puts_it() {
    // A name of n bytes encrypts to n + 16 bytes, written as padded
    // base64url, plus ".c9r". 146 bytes give 216 + 4 = 220 characters,
    // which is not shortened; 147 give 224, which is.
    let (_, vault) = new_vault(CipherCombo::SivGcm).await;
    let at = "a".repeat(146);
    let over = "a".repeat(147);
    vault.write_bytes(&p(&at), "1".into()).await.unwrap();
    vault.write_bytes(&p(&over), "2".into()).await.unwrap();
    let at_node = node_path(&vault, &at).await;
    let over_node = node_path(&vault, &over).await;
    assert_eq!(at_node.name().len(), 220);
    assert!(at_node.name().ends_with(".c9r"));
    assert!(over_node.name().ends_with(".c9s"));
}

#[tokio::test]
async fn folders_nest_list_and_delete_only_when_empty() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault.create_dir(&p("a/b/c")).await.unwrap();
        vault.create_dir(&p("a/b/c")).await.unwrap(); // already there: fine
        vault
            .write_bytes(&p("a/b/file.txt"), "x".into())
            .await
            .unwrap();
        let found = tree(&vault).await;
        assert_eq!(
            found.keys().map(String::as_str).collect::<Vec<_>>(),
            ["a", "a/b", "a/b/c", "a/b/file.txt"]
        );
        assert!(vault.list_all(&p("a/b/c")).await.unwrap().is_empty());
        // Every folder has the backup of its own ID, as the format asks.
        for folder in ["a", "a/b", "a/b/c"] {
            let storage = storage_path(&vault, folder).await;
            let backup = sim.get(&storage.join(DIR_ID_BACKUP_FILE).unwrap()).unwrap();
            let session = vault.session().unwrap();
            let id = vault.resolve_dir(&session, &p(folder)).await.unwrap();
            let clear = session.cryptor.decrypt_content(&backup).unwrap();
            assert_eq!(DirId::from_backup(&clear).unwrap(), id);
            assert_eq!(id.as_str().len(), 36, "a random UUID");
        }

        let err = vault.delete(&p("a/b")).await.unwrap_err();
        assert_eq!(
            (err.kind(), err.reason()),
            (ErrorKind::Conflict, Some(Reason::FolderNotEmpty))
        );
        let err = vault.create_dir(&p("a/b/file.txt")).await.unwrap_err();
        assert_eq!(
            (err.kind(), err.reason()),
            (ErrorKind::Conflict, Some(Reason::NotAFolder))
        );
        let err = vault
            .write_bytes(&p("a/b/c"), "x".into())
            .await
            .unwrap_err();
        assert_eq!(
            (err.kind(), err.reason()),
            (ErrorKind::Conflict, Some(Reason::IsAFolder))
        );
        let err = vault
            .write_bytes(&p("a/b/file.txt/below"), "x".into())
            .await
            .unwrap_err();
        assert_eq!(
            (err.kind(), err.reason()),
            (ErrorKind::Conflict, Some(Reason::NotAFolder))
        );
        assert_eq!(
            kind_of(vault.delete(&RelPath::root()).await).await,
            ErrorKind::Unsupported
        );

        let storage_c = storage_path(&vault, "a/b/c").await;
        vault.delete(&p("a/b/c")).await.unwrap();
        assert!(
            !sim.tree().contains_key(&storage_c),
            "the folder's storage went with it"
        );
        vault.delete(&p("a/b/file.txt")).await.unwrap();
        vault.delete(&p("a/b")).await.unwrap();
        vault.delete(&p("a")).await.unwrap();
        assert!(tree(&vault).await.is_empty());
        assert_eq!(sim.files().len(), 3);
    }
}

#[tokio::test]
async fn a_folder_in_a_store_without_empty_folders_still_exists_when_empty() {
    // Object storage and Dropbox-like stores drop empty folders. A vault
    // folder is a pointer file and an ID backup, so it survives.
    let sim = SimStore::with_abilities(Abilities::all().without(Ability::EmptyFolders).coherent());
    let vault = new_vault_over(&sim, CipherCombo::SivGcm).await;
    assert!(vault.abilities().has(Ability::EmptyFolders));
    vault.create_dir(&p("empty/inner")).await.unwrap();
    let again = reopen(&sim, VaultOptions::default()).await;
    assert_eq!(tree(&again).await.len(), 2);
    assert!(again.list_all(&p("empty/inner")).await.unwrap().is_empty());
    again.delete(&p("empty/inner")).await.unwrap();
    again.delete(&p("empty")).await.unwrap();
    assert!(tree(&again).await.is_empty());
    conformance::run(&again).await.assert_passed();
}

#[tokio::test]
async fn renaming_keeps_content_and_moves_a_folder_in_one_step() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault
            .write_bytes(&p("docs/a.txt"), "A".into())
            .await
            .unwrap();
        vault
            .write_bytes(&p("docs/sub/b.txt"), "B".into())
            .await
            .unwrap();
        vault.create_link(&p("docs/link"), "a.txt").await.unwrap();
        let id_before = vault.stat(&p("docs")).await.unwrap().store_id;
        let storage_before = storage_path(&vault, "docs").await;

        // A file, within a folder and across folders.
        vault
            .rename(&p("docs/a.txt"), &p("docs/a2.txt"))
            .await
            .unwrap();
        vault
            .rename(&p("docs/a2.txt"), &p("elsewhere/deep/a3.txt"))
            .await
            .unwrap();
        assert_eq!(
            vault.read_all(&p("elsewhere/deep/a3.txt")).await.unwrap(),
            "A".as_bytes()
        );
        assert_eq!(
            kind_of(vault.stat(&p("docs/a.txt")).await).await,
            ErrorKind::NotFound
        );

        // A folder: one rename underneath, however much is in it, and it
        // keeps its ID, so its contents never move.
        sim.take_log();
        let moved = vault.rename(&p("docs"), &p("papers")).await.unwrap();
        assert_eq!(sim.count(ferry_store::backend::sim::Op::Rename), 1);
        assert_eq!(moved.kind, EntryKind::Folder);
        assert_eq!(moved.store_id, id_before);
        assert!(id_before.is_some(), "a folder's ID is its stable ID");
        assert_eq!(storage_path(&vault, "papers").await, storage_before);
        assert_eq!(
            vault.read_all(&p("papers/sub/b.txt")).await.unwrap(),
            "B".as_bytes()
        );
        assert_eq!(vault.read_link(&p("papers/link")).await.unwrap(), "a.txt");
        assert_eq!(
            kind_of(vault.list_all(&p("docs")).await).await,
            ErrorKind::NotFound
        );
        assert_eq!(
            kind_of(vault.stat(&p("docs/sub/b.txt")).await).await,
            ErrorKind::NotFound
        );

        // A link.
        vault
            .rename(&p("papers/link"), &p("link-moved"))
            .await
            .unwrap();
        assert_eq!(vault.read_link(&p("link-moved")).await.unwrap(), "a.txt");

        // Refusals.
        let err = vault
            .rename(&p("papers"), &p("elsewhere"))
            .await
            .unwrap_err();
        assert_eq!(
            (err.kind(), err.reason()),
            (ErrorKind::Conflict, Some(Reason::AlreadyExists))
        );
        let err = vault
            .rename(&p("papers"), &p("papers/sub/inside"))
            .await
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported);
        assert_eq!(
            kind_of(vault.rename(&p("nope"), &p("x")).await).await,
            ErrorKind::NotFound
        );
        // Onto itself: nothing happens.
        vault.rename(&p("papers"), &p("papers")).await.unwrap();

        let again = reopen(&sim, VaultOptions::default()).await;
        assert_eq!(
            tree(&again)
                .await
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [
                "elsewhere",
                "elsewhere/deep",
                "elsewhere/deep/a3.txt",
                "link-moved",
                "papers",
                "papers/sub",
                "papers/sub/b.txt"
            ]
        );
    }
}

#[tokio::test]
async fn renaming_between_short_and_long_names_works_for_every_kind() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let long_a = long_name("a");
        let long_b = long_name("b");
        // Each kind goes short -> long -> long -> short.
        vault
            .write_bytes(&p("file"), pattern(33_000))
            .await
            .unwrap();
        vault
            .write_bytes(&p("folder/inside.txt"), "in".into())
            .await
            .unwrap();
        vault.create_link(&p("link"), "to").await.unwrap();
        for kind in ["file", "folder", "link"] {
            let a = format!("{long_a}-{kind}");
            let b = format!("moved/{long_b}-{kind}");
            vault.rename(&p(kind), &p(&a)).await.unwrap();
            vault.rename(&p(&a), &p(&b)).await.unwrap();
            let short = format!("{kind}-back");
            vault.rename(&p(&b), &p(&short)).await.unwrap();
        }
        let again = reopen(&sim, VaultOptions::default()).await;
        assert_eq!(
            tree(&again)
                .await
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [
                "file-back",
                "folder-back",
                "folder-back/inside.txt",
                "link-back",
                "moved"
            ]
        );
        assert_eq!(
            again.read_all(&p("file-back")).await.unwrap(),
            pattern(33_000)
        );
        assert_eq!(
            again.read_all(&p("folder-back/inside.txt")).await.unwrap(),
            "in".as_bytes()
        );
        assert_eq!(again.read_link(&p("link-back")).await.unwrap(), "to");
        // No shortened node is left over from the names passed through.
        assert!(
            sim.tree()
                .keys()
                .all(|path| !path.as_str().contains(".c9s")),
            "{combo:?}"
        );
    }
}

// ---- links -------------------------------------------------------------

#[tokio::test]
async fn links_are_listed_and_never_followed() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault
            .write_bytes(&p("real.txt"), "real".into())
            .await
            .unwrap();
        vault.create_link(&p("to-file"), "real.txt").await.unwrap();
        vault
            .create_link(&p("to-nowhere"), "../../outside/the/vault")
            .await
            .unwrap();
        let again = reopen(&sim, VaultOptions::default()).await;
        let found = tree(&again).await;
        assert_eq!(found["to-file"], EntryKind::Link);
        assert_eq!(found["to-nowhere"], EntryKind::Link);
        assert_eq!(again.stat(&p("to-file")).await.unwrap().size, None);
        assert_eq!(
            again.read_link(&p("to-nowhere")).await.unwrap(),
            "../../outside/the/vault"
        );
        // Reading or listing through one is refused, not followed.
        assert_eq!(
            kind_of(again.read_all(&p("to-file")).await).await,
            ErrorKind::Unsupported
        );
        assert_eq!(
            kind_of(again.list_all(&p("to-file")).await).await,
            ErrorKind::Conflict
        );
        assert_eq!(
            kind_of(again.read_link(&p("real.txt")).await).await,
            ErrorKind::Conflict
        );
        let err = again.create_link(&p("real.txt"), "x").await.unwrap_err();
        assert_eq!(err.reason(), Some(Reason::AlreadyExists));
        again.delete(&p("to-file")).await.unwrap();
        again.delete(&p("to-nowhere")).await.unwrap();
        assert_eq!(tree(&again).await.len(), 1);
        assert_eq!(sim.files().len(), 4);
    }
}

// ---- locking -----------------------------------------------------------

#[tokio::test]
async fn a_locked_vault_answers_locked_to_everything() {
    let (_, vault) = new_vault(CipherCombo::SivGcm).await;
    vault.write_bytes(&p("dir/file"), "x".into()).await.unwrap();
    let twin = vault.clone();
    assert!(!vault.is_locked());
    vault.lock();
    vault.lock(); // twice is fine
    assert!(
        vault.is_locked() && twin.is_locked(),
        "a clone is the same vault"
    );

    let file = p("dir/file");
    let dir = p("dir");
    let results = vec![
        twin.list(&dir).await.map(|_| ()),
        twin.walk(&dir).await.map(|_| ()),
        twin.stat(&file).await.map(|_| ()),
        twin.stat(&RelPath::root()).await.map(|_| ()),
        twin.read(&file, None).await.map(|_| ()),
        twin.write(&file, Body::from_bytes("y"), WriteOptions::new())
            .await
            .map(|_| ()),
        twin.create_dir(&p("new")).await,
        twin.delete(&file).await,
        twin.rename(&file, &p("other")).await.map(|_| ()),
        twin.copy(&file, &p("other")).await.map(|_| ()),
        twin.set_modified(&file, Timestamp::from_millis(0))
            .await
            .map(|_| ()),
        twin.changes(None).await.map(|_| ()),
        twin.usage().await.map(|_| ()),
        twin.probe().await.map(|_| ()),
        twin.read_link(&file).await.map(|_| ()),
        twin.create_link(&p("l"), "t").await,
        twin.config().map(|_| ()),
    ];
    for (i, result) in results.into_iter().enumerate() {
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Locked, "call {i}");
    }
    // What it can do does not depend on being unlocked.
    assert!(twin.abilities().has(Ability::Write));
    assert!(format!("{twin:?}").contains("locked: true"));
}

#[tokio::test]
async fn locking_stops_a_read_and_a_write_that_are_under_way() {
    use futures_util::stream;
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault
            .write_bytes(&p("big"), pattern(400_000))
            .await
            .unwrap();
        sim.set_chunk_size(4096);

        let mut reading = vault.read(&p("big"), None).await.unwrap();
        let first = reading.next().await.unwrap().unwrap();
        assert!(!first.is_empty());
        vault.lock();
        let mut ended = None;
        while let Some(piece) = reading.next().await {
            if let Err(error) = piece {
                ended = Some(error.kind());
                break;
            }
        }
        assert_eq!(
            ended,
            Some(ErrorKind::Locked),
            "{combo:?}: the read ran on after the lock"
        );
        assert!(
            reading.next().await.is_none(),
            "an ended stream stays ended"
        );

        // A write: the vault locks while the body is still arriving.
        vault.unlock_again(PASSWORD).await.unwrap();
        let locker = vault.clone();
        let pieces = (0..20).map(move |i| {
            if i == 3 {
                locker.lock();
            }
            Ok(pattern(30_000))
        });
        let err = vault
            .write(
                &p("never"),
                Body::from_stream(stream::iter(pieces)),
                WriteOptions::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Locked, "{combo:?}");
        vault.unlock_again(PASSWORD).await.unwrap();
        assert!(
            vault.try_stat(&p("never")).await.unwrap().is_none(),
            "no half-written file"
        );
        assert_eq!(vault.read_all(&p("big")).await.unwrap(), pattern(400_000));
    }
}

#[tokio::test]
async fn a_locked_vault_unlocks_again_for_everyone_holding_it() {
    let (_, vault) = new_vault(CipherCombo::SivCtrMac).await;
    vault.write_bytes(&p("f"), "x".into()).await.unwrap();
    let held_by_a_sync: Arc<dyn Store> = Arc::new(vault.clone());
    vault.lock();
    assert_eq!(
        kind_of(held_by_a_sync.read_all(&p("f")).await).await,
        ErrorKind::Locked
    );
    // The wrong password leaves it locked.
    assert_eq!(
        kind_of(vault.unlock_again("nope").await).await,
        ErrorKind::Auth
    );
    assert!(vault.is_locked());
    vault.unlock_again(PASSWORD).await.unwrap();
    assert_eq!(
        held_by_a_sync.read_all(&p("f")).await.unwrap(),
        "x".as_bytes()
    );
    // Unlocking an unlocked vault is harmless.
    vault.unlock_again(PASSWORD).await.unwrap();
    assert_eq!(
        held_by_a_sync.read_all(&p("f")).await.unwrap(),
        "x".as_bytes()
    );
}

#[tokio::test]
async fn idle_time_counts_from_the_last_use() {
    let (_, vault) = new_vault(CipherCombo::SivGcm).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(vault.idle_for() >= Duration::from_millis(50));
    vault.stat(&RelPath::root()).await.unwrap();
    assert!(vault.idle_for() < Duration::from_millis(50));
    // Asking how idle it is, or whether it is locked, is not a use.
    tokio::time::sleep(Duration::from_millis(60)).await;
    let _ = vault.is_locked();
    assert!(vault.idle_for() >= Duration::from_millis(50));
}

#[tokio::test]
async fn nothing_about_the_keys_or_the_password_is_printed() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    let masterkey = sim.get(&p(MASTERKEY_FILE_NAME)).unwrap();
    let keys = crate::format::unlock_masterkey(&masterkey, PASSWORD, b"").unwrap();
    let raw = keys.to_raw();
    let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let session = vault.session().unwrap();
    for text in [
        format!("{vault:?}"),
        format!("{:?}", session.cryptor),
        format!("{keys:?}"),
    ] {
        assert!(!text.contains(PASSWORD));
        assert!(
            !text.contains(&hex[..16]) && !text.contains(&hex[64..80]),
            "{text}"
        );
        assert!(
            !text.contains(
                &format!("{:?}", &raw[..4])
                    .trim_matches(['[', ']'])
                    .to_owned()
            )
        );
    }
}

// ---- damage ------------------------------------------------------------

/// Reads a whole file, returning what arrived before any error and the
/// error.
async fn read_until_error(vault: &VaultStore, clear: &str) -> (Vec<u8>, Option<Error>) {
    let mut stream = match vault.read(&p(clear), None).await {
        Ok(stream) => stream,
        Err(error) => return (Vec::new(), Some(error)),
    };
    let mut got = Vec::new();
    while let Some(piece) = stream.next().await {
        match piece {
            Ok(bytes) => got.extend_from_slice(&bytes),
            Err(error) => return (got, Some(error)),
        }
    }
    (got, None)
}

#[tokio::test]
async fn a_damaged_file_is_corrupt_and_never_yields_an_unverified_byte() {
    const CHUNK: usize = 32 * 1024;
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let whole = pattern(3 * CHUNK + 500);
        vault.write_bytes(&p("f"), whole.clone()).await.unwrap();
        let inner = content_path(&vault, "f").await;
        let good = sim.get(&inner).unwrap();
        let header = combo.header_len();
        let chunk = combo.ciphertext_chunk_len();

        // (what is done to the encrypted file, how many whole chunks may
        // still be returned before the error)
        type Damage = Box<dyn Fn(&mut Vec<u8>)>;
        let cases: Vec<(&str, Damage, usize)> = vec![
            ("a bit of the header nonce", Box::new(|b| b[0] ^= 1), 0),
            (
                "a bit of the header payload",
                Box::new(move |b| b[header - 20] ^= 0x80),
                0,
            ),
            (
                "the last byte of the header",
                Box::new(move |b| b[header - 1] ^= 1),
                0,
            ),
            (
                "a bit of the first chunk",
                Box::new(move |b| b[header + 100] ^= 1),
                0,
            ),
            (
                "the nonce of the second chunk",
                Box::new(move |b| b[header + chunk] ^= 1),
                1,
            ),
            (
                "the tag of the third chunk",
                Box::new(move |b| b[header + 3 * chunk - 1] ^= 1),
                2,
            ),
            (
                "the last byte of the file",
                Box::new(|b| *b.last_mut().unwrap() ^= 1),
                3,
            ),
            (
                "the first two chunks swapped",
                Box::new(move |b| {
                    let first = b[header..header + chunk].to_vec();
                    let second = b[header + chunk..header + 2 * chunk].to_vec();
                    b[header..header + chunk].copy_from_slice(&second);
                    b[header + chunk..header + 2 * chunk].copy_from_slice(&first);
                }),
                0,
            ),
            (
                "the second chunk repeated over the third",
                Box::new(move |b| {
                    let second = b[header + chunk..header + 2 * chunk].to_vec();
                    b[header + 2 * chunk..header + 3 * chunk].copy_from_slice(&second);
                }),
                2,
            ),
            (
                "a whole chunk removed from the middle",
                Box::new(move |b| {
                    b.drain(header + chunk..header + 2 * chunk);
                }),
                1,
            ),
            (
                "cut in the middle of the last chunk",
                Box::new(|b| b.truncate(b.len() - 100)),
                3,
            ),
            (
                "cut in the middle of a full chunk",
                Box::new(move |b| b.truncate(header + chunk + 10)),
                1,
            ),
            ("one byte added at the end", Box::new(|b| b.push(0)), 3),
            (
                "a second header's worth added at the end",
                Box::new(move |b| b.extend(vec![7; header])),
                3,
            ),
        ];
        for (what, damage, may_return) in cases {
            edit(&sim, &inner, |b| damage(b));
            let (got, error) = read_until_error(&vault, "f").await;
            let error = error.unwrap_or_else(|| panic!("{combo:?}: {what}: read succeeded"));
            assert_eq!(
                error.kind(),
                ErrorKind::Corrupt,
                "{combo:?}: {what}: {error}"
            );
            assert_eq!(
                error.path(),
                Some(&p("f")),
                "{combo:?}: {what}: the cleartext path"
            );
            assert!(
                got.len() <= may_return * CHUNK,
                "{combo:?}: {what}: {} bytes came out",
                got.len()
            );
            assert_eq!(
                got[..],
                whole[..got.len()],
                "{combo:?}: {what}: only true bytes came out"
            );
            // A ranged read of the damaged part fails the same way.
            sim.put(&inner, good.clone()).unwrap();
        }
        assert_eq!(vault.read_all(&p("f")).await.unwrap(), whole);

        // Whole chunks cut off the end are the one thing the format cannot
        // see: each chunk is sealed with its position, not with the file's
        // length. Ferry returns the shorter file; SPEC §10.9 says so.
        edit(&sim, &inner, |b| b.truncate(header + 2 * chunk));
        let (got, error) = read_until_error(&vault, "f").await;
        assert!(error.is_none());
        assert_eq!(got[..], whole[..2 * CHUNK]);
        sim.put(&inner, good.clone()).unwrap();

        // Too short to hold a header: reading says Corrupt; `stat` and
        // the listing show a damaged entry rather than leave the file
        // out or fail (`a_file_too_short_to_be_one_is_listed_as_damaged`).
        edit(&sim, &inner, |b| b.truncate(header - 1));
        assert!(vault.stat(&p("f")).await.unwrap().damaged);
        assert_eq!(
            kind_of(vault.read_all(&p("f")).await).await,
            ErrorKind::Corrupt
        );
        assert_eq!(vault.list_all(&RelPath::root()).await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_damaged_range_fails_and_an_undamaged_range_of_the_same_file_still_reads() {
    const CHUNK: usize = 32 * 1024;
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        let whole = pattern(4 * CHUNK);
        vault.write_bytes(&p("f"), whole.clone()).await.unwrap();
        let inner = content_path(&vault, "f").await;
        let third = combo.header_len() + 2 * combo.ciphertext_chunk_len() + 50;
        edit(&sim, &inner, |b| b[third] ^= 4);
        let ok = vault
            .read_range(&p("f"), ByteRange::new(10, CHUNK as u64))
            .await
            .unwrap();
        assert_eq!(ok[..], whole[10..10 + CHUNK]);
        let bad = vault
            .read_range(&p("f"), ByteRange::new(2 * CHUNK as u64 + 5, 10))
            .await;
        assert_eq!(kind_of(bad).await, ErrorKind::Corrupt);
        let spanning = vault
            .read_range(&p("f"), ByteRange::new(CHUNK as u64, 2 * CHUNK as u64))
            .await;
        assert_eq!(kind_of(spanning).await, ErrorKind::Corrupt);
    }
}

#[tokio::test]
async fn a_chunk_from_another_file_or_another_place_is_refused() {
    const CHUNK: usize = 32 * 1024;
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault
            .write_bytes(&p("a"), pattern(2 * CHUNK))
            .await
            .unwrap();
        vault
            .write_bytes(&p("b"), pattern(2 * CHUNK))
            .await
            .unwrap();
        let (a, b) = (
            content_path(&vault, "a").await,
            content_path(&vault, "b").await,
        );
        let header = combo.header_len();
        let chunk = combo.ciphertext_chunk_len();
        // The same cleartext at the same position, from another file.
        let foreign = sim.get(&b).unwrap()[header..header + chunk].to_vec();
        let saved = sim.get(&a).unwrap();
        edit(&sim, &a, |bytes| {
            bytes[header..header + chunk].copy_from_slice(&foreign)
        });
        assert_eq!(
            kind_of(vault.read_all(&p("a")).await).await,
            ErrorKind::Corrupt
        );
        // Another file's header over this file's chunks.
        sim.put(&a, saved.clone()).unwrap();
        let other_header = sim.get(&b).unwrap()[..header].to_vec();
        edit(&sim, &a, |bytes| {
            bytes[..header].copy_from_slice(&other_header)
        });
        assert_eq!(
            kind_of(vault.read_all(&p("a")).await).await,
            ErrorKind::Corrupt
        );
        sim.put(&a, saved).unwrap();
        assert_eq!(vault.read_all(&p("a")).await.unwrap(), pattern(2 * CHUNK));
    }
}

#[tokio::test]
async fn a_name_that_was_tampered_with_or_moved_fails_the_listing_and_is_never_called_absent() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault
            .write_bytes(&p("one/keep.txt"), "keep".into())
            .await
            .unwrap();
        vault
            .write_bytes(&p("one/victim.txt"), "victim".into())
            .await
            .unwrap();
        vault.create_dir(&p("two")).await.unwrap();
        let victim = content_path(&vault, "one/victim.txt").await;
        let bytes = sim.get(&victim).unwrap();
        let storage_one = storage_path(&vault, "one").await;
        let storage_two = storage_path(&vault, "two").await;
        let strict = || reopen(&sim, VaultOptions::default());
        let lenient = || {
            reopen(
                &sim,
                VaultOptions {
                    undecryptable: Undecryptable::Skip,
                },
            )
        };

        // One character of the encrypted name changed.
        let name = victim.name().to_owned();
        let flipped = format!(
            "{}{}",
            if name.starts_with('A') { "B" } else { "A" },
            &name[1..]
        );
        sim.remove(&victim);
        sim.put(&storage_one.join(&flipped).unwrap(), bytes.clone())
            .unwrap();
        let err = strict().await.list_all(&p("one")).await.unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Corrupt, "{combo:?}");
        assert_eq!(
            err.path(),
            Some(&p("one")),
            "the error names the cleartext folder"
        );
        assert!(
            !err.to_string().contains(&flipped[..20]),
            "no encrypted name in the message"
        );
        let names: Vec<String> = lenient()
            .await
            .list_all(&p("one"))
            .await
            .unwrap()
            .iter()
            .map(|e| e.name().to_owned())
            .collect();
        assert_eq!(names, ["keep.txt"]);
        sim.remove(&storage_one.join(&flipped).unwrap());

        // The file moved, name and all, into another folder: its name is
        // sealed to the folder it was in, so it does not decrypt there.
        sim.put(&storage_two.join(&name).unwrap(), bytes.clone())
            .unwrap();
        assert_eq!(
            kind_of(strict().await.list_all(&p("two")).await).await,
            ErrorKind::Corrupt
        );
        assert!(
            lenient()
                .await
                .list_all(&p("two"))
                .await
                .unwrap()
                .is_empty()
        );
        sim.remove(&storage_two.join(&name).unwrap());

        // Not base64url at all, and too short to be a name.
        for junk in [
            "!!!!.c9r",
            "QUJD.c9r",
            "QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVo= (conflicted copy).c9r",
        ] {
            sim.put(&storage_two.join(junk).unwrap(), "x").unwrap();
            assert_eq!(
                kind_of(strict().await.list_all(&p("two")).await).await,
                ErrorKind::Corrupt,
                "{junk}"
            );
            sim.remove(&storage_two.join(junk).unwrap());
        }

        // Put back, everything reads.
        sim.put(&victim, bytes).unwrap();
        assert_eq!(
            strict().await.read_all(&p("one/victim.txt")).await.unwrap(),
            "victim".as_bytes()
        );
    }
}

#[tokio::test]
async fn a_long_name_whose_name_file_is_wrong_is_corrupt_not_absent() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    let name = long_name("file");
    vault
        .write_bytes(&p(&name), "content".into())
        .await
        .unwrap();
    vault
        .write_bytes(&p(&long_name("other")), "other".into())
        .await
        .unwrap();
    let node = node_path(&vault, &name).await;
    let other = node_path(&vault, &long_name("other")).await;
    let name_file = node.join(NAME_FILE).unwrap();
    let good = sim.get(&name_file).unwrap();
    let strict = || reopen(&sim, VaultOptions::default());
    let lenient = || {
        reopen(
            &sim,
            VaultOptions {
                undecryptable: Undecryptable::Skip,
            },
        )
    };

    let damage: Vec<(&str, Option<Bytes>)> = vec![
        ("missing", None),
        (
            "another entry's name",
            Some(sim.get(&other.join(NAME_FILE).unwrap()).unwrap()),
        ),
        ("not text", Some(Bytes::from_static(&[0xff, 0xfe, 0x00]))),
        ("empty", Some(Bytes::new())),
        ("far too large", Some(Bytes::from(vec![b'A'; 100_000]))),
    ];
    for (what, replacement) in damage {
        match replacement {
            Some(bytes) => {
                sim.put(&name_file, bytes).unwrap();
            }
            None => {
                sim.remove(&name_file);
            }
        }
        assert_eq!(
            kind_of(strict().await.list_all(&RelPath::root()).await).await,
            ErrorKind::Corrupt,
            "{what}"
        );
        assert_eq!(
            lenient()
                .await
                .list_all(&RelPath::root())
                .await
                .unwrap()
                .len(),
            1,
            "{what}"
        );
    }
    sim.put(&name_file, good).unwrap();
    assert_eq!(
        strict()
            .await
            .list_all(&RelPath::root())
            .await
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn a_folder_pointer_that_is_damaged_is_corrupt() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    vault.write_bytes(&p("dir/file"), "x".into()).await.unwrap();
    let pointer = node_path(&vault, "dir").await.join(DIR_FILE).unwrap();
    let strict = || reopen(&sim, VaultOptions::default());
    let lenient = || {
        reopen(
            &sim,
            VaultOptions {
                undecryptable: Undecryptable::Skip,
            },
        )
    };
    // Not an ID at all.
    for bad in [
        vec![b'x'; 37],
        vec![0xff, 0xfe],
        b"with space".to_vec(),
        vec![],
        vec![b'x'; 5000],
    ] {
        sim.put(&pointer, bad.clone()).unwrap();
        let vault = strict().await;
        assert_eq!(
            kind_of(vault.list_all(&RelPath::root()).await).await,
            ErrorKind::Corrupt,
            "{bad:?}"
        );
        assert_eq!(
            kind_of(vault.list_all(&p("dir")).await).await,
            ErrorKind::Corrupt
        );
        assert_eq!(
            kind_of(vault.read_all(&p("dir/file")).await).await,
            ErrorKind::Corrupt
        );
        assert!(
            lenient()
                .await
                .list_all(&RelPath::root())
                .await
                .unwrap()
                .is_empty()
        );
    }
    // A well-formed ID that leads nowhere. The format does not seal a
    // pointer, so this cannot be told from a real folder until it is
    // opened; then it is Corrupt, and never "an empty folder".
    sim.put(&pointer, "11111111-2222-4333-8444-555555555555")
        .unwrap();
    let vault = strict().await;
    assert_eq!(vault.list_all(&RelPath::root()).await.unwrap().len(), 1);
    let err = vault.list_all(&p("dir")).await.unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Corrupt);
    assert_eq!(err.path(), Some(&p("dir")));
    assert_eq!(
        kind_of(vault.walk_all(&RelPath::root()).await).await,
        ErrorKind::Corrupt
    );
}

#[tokio::test]
async fn a_damaged_link_target_is_corrupt() {
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        vault.create_link(&p("link"), "target").await.unwrap();
        let target = node_path(&vault, "link").await.join(SYMLINK_FILE).unwrap();
        edit(&sim, &target, |b| *b.last_mut().unwrap() ^= 1);
        assert_eq!(
            kind_of(vault.read_link(&p("link")).await).await,
            ErrorKind::Corrupt
        );
        // It is still listed: what is damaged is where it points.
        assert_eq!(tree(&vault).await["link"], EntryKind::Link);
    }
}

// ---- what is not the vault's, and what an interruption leaves ----------

#[tokio::test]
async fn files_that_are_not_the_vaults_are_ignored_and_never_touched() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    vault.write_bytes(&p("dir/file"), "x".into()).await.unwrap();
    let storage = storage_path(&vault, "dir").await;
    let strays = [
        ".DS_Store",
        "desktop.ini",
        "Thumbs.db",
        "notes.txt",
        "x.c9r.tmp",
        "dirid.c9r.bak",
    ];
    for stray in strays {
        sim.put(&storage.join(stray).unwrap(), "stray").unwrap();
    }
    sim.put(&p("d/README.txt"), "stray").unwrap();
    sim.put(&p("IMPORTANT.rtf"), "the welcome file Cryptomator leaves")
        .unwrap();
    let vault = reopen(&sim, VaultOptions::default()).await;
    assert_eq!(
        tree(&vault)
            .await
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["dir", "dir/file"]
    );

    // A folder is not empty while someone else's file is in its storage,
    // because deleting that file is not the vault's to do.
    vault.delete(&p("dir/file")).await.unwrap();
    let err = vault.delete(&p("dir")).await.unwrap_err();
    assert_eq!(err.reason(), Some(Reason::FolderNotEmpty));
    for stray in strays {
        assert_eq!(
            sim.get(&storage.join(stray).unwrap()).unwrap(),
            "stray".as_bytes()
        );
    }
}

#[tokio::test]
async fn an_interrupted_folder_create_is_invisible_and_can_be_done_again() {
    use ferry_store::backend::sim::{Fault, Op};
    for combo in COMBOS {
        let (sim, vault) = new_vault(combo).await;
        // Fail each inner call of the create in turn.
        let mut step = 0;
        loop {
            let snapshot = sim.snapshot();
            let calls_before = sim.calls();
            sim.inject(
                Fault::fail(Error::unreachable("dropped"))
                    .on([Op::Write, Op::CreateDir])
                    .skip(step)
                    .once(),
            );
            let result = vault.create_dir(&p("new")).await;
            sim.clear_faults();
            if result.is_ok() {
                assert!(step >= 3, "{combo:?}: the create has at least three steps");
                break;
            }
            assert!(sim.calls() > calls_before);
            // Whatever was left, a fresh look at the vault does not show
            // a folder, and nothing errors.
            let fresh = reopen(&sim, VaultOptions::default()).await;
            assert!(
                tree(&fresh).await.is_empty(),
                "{combo:?}: step {step} left a visible folder"
            );
            // And doing it again works, debris and all.
            fresh.create_dir(&p("new")).await.unwrap();
            fresh.write_bytes(&p("new/file"), "x".into()).await.unwrap();
            assert_eq!(tree(&fresh).await.len(), 2);
            sim.restore(&snapshot);
            vault.forget(&RelPath::root());
            step += 1;
            assert!(step < 20);
        }
    }
}

#[tokio::test]
async fn an_interrupted_change_to_a_long_name_never_hides_or_loses_the_file() {
    use ferry_store::backend::sim::{Fault, Op};
    let all = [Op::Write, Op::CreateDir, Op::Rename, Op::Delete];
    for combo in COMBOS {
        // Rename long -> long, failing each changing call in turn. After
        // any failure the file is readable under exactly one of the two
        // names.
        let (sim, vault) = new_vault(combo).await;
        let (from, to) = (long_name("from"), long_name("to"));
        vault
            .write_bytes(&p(&from), "precious".into())
            .await
            .unwrap();
        let mut step = 0;
        loop {
            let snapshot = sim.snapshot();
            sim.inject(
                Fault::fail(Error::unreachable("dropped"))
                    .on(all)
                    .skip(step)
                    .once(),
            );
            let result = vault.rename(&p(&from), &p(&to)).await;
            sim.clear_faults();
            let fresh = reopen(&sim, VaultOptions::default()).await;
            let found = tree(&fresh).await;
            assert_eq!(found.len(), 1, "{combo:?} step {step}: {found:?}");
            let name = found.keys().next().unwrap().clone();
            assert!(name == from || name == to);
            assert_eq!(
                fresh.read_all(&p(&name)).await.unwrap(),
                "precious".as_bytes()
            );
            if result.is_ok() {
                assert_eq!(name, to);
                break;
            }
            // Finishing the job afterwards works whichever side it is on.
            if name == from {
                fresh.rename(&p(&from), &p(&to)).await.unwrap();
            }
            assert_eq!(
                fresh.read_all(&p(&to)).await.unwrap(),
                "precious".as_bytes()
            );
            assert_eq!(tree(&fresh).await.len(), 1);
            sim.restore(&snapshot);
            step += 1;
            assert!(step < 20);
        }
        assert!(step >= 2, "{combo:?}: a long rename has several steps");

        // Delete, the same way: the file is there whole or gone, and a
        // second delete finishes it.
        let mut step = 0;
        loop {
            let snapshot = sim.snapshot();
            sim.inject(
                Fault::fail(Error::unreachable("dropped"))
                    .on(all)
                    .skip(step)
                    .once(),
            );
            let result = vault.delete(&p(&to)).await;
            sim.clear_faults();
            let fresh = reopen(&sim, VaultOptions::default()).await;
            let found = tree(&fresh).await;
            if let Some(name) = found.keys().next() {
                assert_eq!(
                    fresh.read_all(&p(name)).await.unwrap(),
                    "precious".as_bytes()
                );
                fresh.delete(&p(name)).await.unwrap();
            }
            assert!(tree(&fresh).await.is_empty());
            // A name whose node was left half-removed can be written again.
            fresh.write_bytes(&p(&to), "again".into()).await.unwrap();
            assert_eq!(fresh.read_all(&p(&to)).await.unwrap(), "again".as_bytes());
            if result.is_ok() {
                break;
            }
            sim.restore(&snapshot);
            step += 1;
            assert!(step < 20);
        }
    }
}

#[tokio::test]
async fn an_interrupted_folder_delete_leaves_a_folder_that_can_be_deleted_again() {
    use ferry_store::backend::sim::{Fault, Op};
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    vault.create_dir(&p("going")).await.unwrap();
    let mut step = 0;
    loop {
        let snapshot = sim.snapshot();
        sim.inject(
            Fault::fail(Error::unreachable("dropped"))
                .on(Op::Delete)
                .skip(step)
                .once(),
        );
        let result = vault.delete(&p("going")).await;
        sim.clear_faults();
        let fresh = reopen(&sim, VaultOptions::default()).await;
        let found = fresh.list_all(&RelPath::root()).await.unwrap();
        if result.is_ok() {
            assert!(found.is_empty());
            break;
        }
        if !found.is_empty() {
            // Still there. It is never reported as an empty folder on the
            // strength of a pointer alone, and deleting it again works.
            match fresh.list_all(&p("going")).await {
                Ok(entries) => assert!(entries.is_empty()),
                Err(error) => assert_eq!(error.kind(), ErrorKind::Corrupt, "step {step}"),
            }
            fresh.delete(&p("going")).await.unwrap();
        }
        assert!(tree(&fresh).await.is_empty(), "step {step}");
        sim.restore(&snapshot);
        vault.forget(&RelPath::root());
        step += 1;
        assert!(step < 20);
    }
    assert!(step >= 2);
}

// ---- other devices -----------------------------------------------------

#[tokio::test]
async fn a_folder_replaced_by_another_device_is_never_read_as_empty_from_memory() {
    let (sim, here) = new_vault(CipherCombo::SivGcm).await;
    here.write_bytes(&p("shared/old.txt"), "old".into())
        .await
        .unwrap();
    assert_eq!(here.list_all(&p("shared")).await.unwrap().len(), 1); // remembered now

    // Another device deletes the folder and makes a new one of that name.
    let there = reopen(&sim, VaultOptions::default()).await;
    there.delete(&p("shared/old.txt")).await.unwrap();
    there.delete(&p("shared")).await.unwrap();
    there
        .write_bytes(&p("shared/new-1.txt"), "1".into())
        .await
        .unwrap();
    there
        .write_bytes(&p("shared/new-2.txt"), "2".into())
        .await
        .unwrap();

    // Here, the remembered ID leads to storage that no longer exists.
    let names: Vec<String> = here
        .list_all(&p("shared"))
        .await
        .unwrap()
        .iter()
        .map(|e| e.name().to_owned())
        .collect();
    assert_eq!(
        names.len(),
        2,
        "the listing must be the new folder's, not an empty one"
    );
    assert_eq!(
        here.read_all(&p("shared/new-1.txt")).await.unwrap(),
        "1".as_bytes()
    );

    // And a folder that is simply gone is NotFound, not empty.
    there.delete(&p("shared/new-1.txt")).await.unwrap();
    there.delete(&p("shared/new-2.txt")).await.unwrap();
    there.delete(&p("shared")).await.unwrap();
    assert_eq!(
        kind_of(here.list_all(&p("shared")).await).await,
        ErrorKind::NotFound
    );
    assert_eq!(
        kind_of(here.stat(&p("shared/new-1.txt")).await).await,
        ErrorKind::NotFound
    );
}

#[tokio::test]
async fn two_handles_creating_the_same_folder_end_up_with_one_folder() {
    let (sim, a) = new_vault(CipherCombo::SivGcm).await;
    let b = reopen(&sim, VaultOptions::default()).await;
    let (path_a, path_b) = (p("same/from-a"), p("same/from-b"));
    let (ra, rb) = tokio::join!(
        a.write_bytes(&path_a, "a".into()),
        b.write_bytes(&path_b, "b".into())
    );
    ra.unwrap();
    rb.unwrap();
    let fresh = reopen(&sim, VaultOptions::default()).await;
    let found = tree(&fresh).await;
    assert_eq!(
        found.keys().map(String::as_str).collect::<Vec<_>>(),
        ["same", "same/from-a", "same/from-b"],
        "both files are in the one folder"
    );
}

// ---- abilities and the rest of the interface ---------------------------

/// A handle unlocked to skip what it cannot read says that its listings
/// may leave entries out, which is what stops a sync from running through
/// it (SPEC §10.4). A handle unlocked the ordinary way does not, and the
/// vault is the same vault: unlocked the ordinary way again, it syncs.
#[tokio::test]
async fn a_handle_that_skips_unreadable_entries_says_its_listings_are_partial() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    assert!(!vault.skips_unreadable());
    assert!(!vault.abilities().partial_listings);

    let skipping = reopen(
        &sim,
        VaultOptions {
            undecryptable: Undecryptable::Skip,
        },
    )
    .await;
    assert!(skipping.skips_unreadable());
    assert!(skipping.abilities().partial_listings);
    assert!(skipping.clone().abilities().partial_listings);
    assert_eq!(
        skipping.probe().await.unwrap().abilities,
        skipping.abilities()
    );
    // Nothing else about it differs.
    assert_eq!(
        skipping.abilities().with_partial_listings(false),
        vault.abilities()
    );
    // Locked, it still says so: the answer is about the handle.
    skipping.lock();
    assert!(skipping.abilities().partial_listings);

    let strict = reopen(&sim, VaultOptions::default()).await;
    assert!(!strict.abilities().partial_listings);

    // Passing through another store's abilities keeps the warning.
    let through = Abilities::all().intersect(&skipping.abilities());
    assert!(through.partial_listings);
    assert!(
        !Abilities::all()
            .intersect(&strict.abilities())
            .partial_listings
    );
}

/// A store's own pictures of its files (Drive's) are of encrypted bytes
/// under a vault, and a picture it had of a plain file would be that file
/// outside the vault. A vault never offers them and never asks for one,
/// locked or unlocked (SPEC §9.6).
#[tokio::test]
async fn a_vault_never_offers_the_pictures_of_the_store_under_it() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    vault
        .write_bytes(&p("secret.png"), Bytes::from_static(b"plain"))
        .await
        .unwrap();
    // The store underneath has a picture of everything in it, and of a
    // file under the vault's own path as well.
    let jpeg = Bytes::from_static(&[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]);
    for entry in sim.walk_all(&RelPath::root()).await.unwrap() {
        sim.set_thumbnail(&entry.path, jpeg.clone());
    }
    sim.put(&p("secret.png"), "x").unwrap();
    sim.set_thumbnail(&p("secret.png"), jpeg.clone());
    assert!(sim.abilities().thumbnails);
    assert!(
        sim.thumbnail(&p("secret.png"), 256)
            .await
            .unwrap()
            .is_some()
    );

    assert!(!vault.abilities().thumbnails);
    assert!(!vault.probe().await.unwrap().abilities.thumbnails);
    assert!(!VaultStore::abilities_over(Abilities::all().with_thumbnails(true)).thumbnails);
    assert_eq!(vault.thumbnail(&p("secret.png"), 256).await.unwrap(), None);
    assert_eq!(vault.thumbnail(&p("nothing"), 256).await.unwrap(), None);
    // Passing through a second store never brings them back.
    assert!(
        !Abilities::all()
            .with_thumbnails(true)
            .intersect(&sim.abilities())
            .thumbnails
    );
    vault.lock();
    assert!(!vault.abilities().thumbnails);
    assert_eq!(vault.thumbnail(&p("secret.png"), 256).await.unwrap(), None);
}

#[tokio::test]
async fn abilities_follow_the_store_underneath_except_where_encryption_changes_them() {
    let all = VaultStore::abilities_over(Abilities::all());
    for gone in [
        Ability::ContentHash,
        Ability::Copy,
        Ability::ChangeFeed,
        Ability::NormalizationSensitive,
    ] {
        assert!(!all.has(gone), "{gone:?}");
    }
    for kept in [
        Ability::Write,
        Ability::ModifiedTimes,
        Ability::SetModified,
        Ability::VersionTags,
        Ability::StableIds,
        Ability::Rename,
        Ability::AtomicRename,
        Ability::AtomicWrites,
        Ability::WriteIfAbsent,
        Ability::WriteIfVersion,
        Ability::RangeReads,
        Ability::Usage,
        Ability::EmptyFolders,
        Ability::CaseSensitive,
    ] {
        assert!(all.has(kept), "{kept:?}");
    }
    let none = VaultStore::abilities_over(Abilities::none());
    let on: Vec<Ability> = none.iter().collect();
    assert_eq!(on, [Ability::EmptyFolders, Ability::CaseSensitive]);
    assert!(all.is_coherent() && none.is_coherent());

    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    vault.write_bytes(&p("f"), "x".into()).await.unwrap();
    let err = vault.copy(&p("f"), &p("g")).await.unwrap_err();
    assert_eq!(
        (err.kind(), err.reason()),
        (ErrorKind::Unsupported, Some(Reason::MissingAbility))
    );
    let err = vault.changes(None).await.unwrap_err();
    assert_eq!(err.reason(), Some(Reason::MissingAbility));
    assert!(
        vault.stat(&p("f")).await.unwrap().hash.is_none(),
        "no hash of encrypted bytes"
    );
    assert_eq!(vault.probe().await.unwrap().abilities, vault.abilities());
    vault.usage().await.unwrap();

    // Without rename underneath, the vault has none either, and says so.
    sim.set_ability(Ability::Rename, false);
    sim.set_ability(Ability::AtomicRename, false);
    assert!(!vault.abilities().has(Ability::Rename));
    let err = vault.rename(&p("f"), &p("g")).await.unwrap_err();
    assert_eq!(err.reason(), Some(Reason::MissingAbility));
    assert_eq!(vault.read_all(&p("f")).await.unwrap(), "x".as_bytes());
}

#[tokio::test]
async fn a_vault_over_a_store_with_almost_no_abilities_still_conforms() {
    // No rename, no conditional writes, no empty folders, no range reads,
    // no times: the least a store can be.
    let sim = SimStore::with_abilities(Abilities::none().with(Ability::Write).coherent());
    let vault = new_vault_over(&sim, CipherCombo::SivGcm).await;
    vault
        .write_bytes(&p("a/b/c.txt"), pattern(70_000))
        .await
        .unwrap();
    vault
        .write_bytes(&p(&long_name("x")), "long".into())
        .await
        .unwrap();
    let again = reopen(&sim, VaultOptions::default()).await;
    assert_eq!(
        again.read_all(&p("a/b/c.txt")).await.unwrap(),
        pattern(70_000)
    );
    // A range cannot be had where the store underneath has none, and the
    // vault says so rather than reading the whole file to cut a piece.
    assert!(!again.abilities().has(Ability::RangeReads));
    let err = again
        .read_range(&p("a/b/c.txt"), ByteRange::new(40_000, 5))
        .await
        .unwrap_err();
    assert_eq!(err.reason(), Some(Reason::MissingAbility));
    let report = conformance::run(&again).await;
    report.assert_passed();
}

#[tokio::test]
async fn modified_times_versions_and_preconditions_pass_through() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    let when = Timestamp::from_millis(1_700_000_000_000);
    let written = vault
        .write(
            &p("f"),
            Body::from_bytes("one"),
            WriteOptions::new().modified(when),
        )
        .await
        .unwrap();
    assert_eq!(written.modified, Some(when));
    assert_eq!(vault.stat(&p("f")).await.unwrap().modified, Some(when));
    let later = Timestamp::from_millis(1_800_000_000_000);
    assert_eq!(
        vault.set_modified(&p("f"), later).await.unwrap().modified,
        Some(later)
    );
    assert_eq!(sim.tree()[&content_path(&vault, "f").await].modified, later);

    // Write only if absent.
    let err = vault
        .write(
            &p("f"),
            Body::from_bytes("two"),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.reason(), Some(Reason::AlreadyExists));
    assert_eq!(err.path(), Some(&p("f")));
    // Write only over the version that was read.
    let version = vault.stat(&p("f")).await.unwrap().version.unwrap();
    vault
        .write(
            &p("f"),
            Body::from_bytes("two"),
            WriteOptions::new().if_version(version.clone()),
        )
        .await
        .unwrap();
    let err = vault
        .write(
            &p("f"),
            Body::from_bytes("three"),
            WriteOptions::new().if_version(version),
        )
        .await
        .unwrap_err();
    assert_eq!(err.reason(), Some(Reason::VersionMismatch));
    assert_eq!(vault.read_all(&p("f")).await.unwrap(), "two".as_bytes());
    // The same through a long name.
    let long = long_name("v");
    vault
        .write(
            &p(&long),
            Body::from_bytes("1"),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap();
    let err = vault
        .write(
            &p(&long),
            Body::from_bytes("2"),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.reason(), Some(Reason::AlreadyExists));
}

#[tokio::test]
async fn errors_from_the_store_underneath_come_back_with_the_cleartext_path() {
    use ferry_store::backend::sim::{Fault, Op};
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    vault
        .write_bytes(&p("dir/file.txt"), pattern(50_000))
        .await
        .unwrap();
    let file = p("dir/file.txt");
    for op in [
        Op::Read,
        Op::Stat,
        Op::List,
        Op::Write,
        Op::Delete,
        Op::Rename,
    ] {
        sim.inject(Fault::fail(Error::unreachable("the network went away")).on(op));
        let mut results = vec![
            vault.read_all(&file).await.map(|_| ()),
            vault.stat(&file).await.map(|_| ()),
            vault.list_all(&p("dir")).await.map(|_| ()),
            vault.write_bytes(&file, "new".into()).await.map(|_| ()),
        ];
        if op == Op::Rename {
            results.push(vault.rename(&file, &p("dir/other.txt")).await.map(|_| ()));
            results.push(
                vault
                    .rename(&file, &p(&long_name("other")))
                    .await
                    .map(|_| ()),
            );
            results.push(vault.rename(&p("dir"), &p("dir2")).await.map(|_| ()));
        } else {
            results.push(vault.delete(&file).await);
        }
        sim.clear_faults();
        vault.forget(&RelPath::root());
        let mut failed = 0;
        for result in results {
            if let Err(error) = result {
                failed += 1;
                assert_eq!(error.kind(), ErrorKind::Unreachable, "{op:?}");
                let named = error
                    .path()
                    .map(RelPath::as_str)
                    .unwrap_or_default()
                    .to_owned();
                assert!(
                    named.is_empty() || named.starts_with("dir"),
                    "{op:?}: an encrypted path leaked: {named}"
                );
                assert!(!error.to_string().contains(".c9r"), "{op:?}: {error}");
            }
        }
        assert!(failed > 0, "{op:?} never failed anything");
        // Put back whatever the calls that got through changed.
        vault.write_bytes(&file, pattern(50_000)).await.unwrap();
    }
}

#[tokio::test]
async fn listing_a_large_folder_looks_into_entries_several_at_a_time() {
    let (sim, vault) = new_vault(CipherCombo::SivGcm).await;
    for i in 0..40 {
        vault
            .create_dir(&p(&format!("many/folder-{i:02}")))
            .await
            .unwrap();
        vault
            .write_bytes(&p(&format!("many/file-{i:02}")), "x".into())
            .await
            .unwrap();
    }
    let fresh = reopen(&sim, VaultOptions::default()).await;
    sim.set_latency(Duration::from_millis(2));
    let listed = fresh.list_all(&p("many")).await.unwrap();
    assert_eq!(listed.len(), 80);
    assert!(
        sim.max_in_flight() > 1,
        "folder pointers were read one at a time"
    );
    assert!(sim.max_in_flight() <= LIST_CONCURRENCY + 1);
    // Files cost nothing beyond the listing itself: their size comes from
    // the listed size.
    sim.set_latency(Duration::ZERO);
    for i in 0..40 {
        fresh
            .delete(&p(&format!("many/folder-{i:02}")))
            .await
            .unwrap();
    }
    sim.take_log();
    assert_eq!(fresh.list_all(&p("many")).await.unwrap().len(), 40);
    let calls = sim.take_log().len();
    assert!(calls <= 2, "listing 40 files took {calls} calls");
}

// ---- a vault behaves like a plain store, whatever is done to it --------

mod model {
    use proptest::prelude::*;

    use super::*;

    #[derive(Clone, Debug)]
    enum Step {
        Write(String, usize),
        Mkdir(String),
        Delete(String),
        Rename(String, String),
        Reopen,
    }

    /// Few names, so steps collide: short, long, non-ASCII, and one that
    /// differs from another only in case.
    fn name() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("a".to_owned()),
            Just("A".to_owned()),
            Just("b.txt".to_owned()),
            Just("ü 日本".to_owned()),
            Just(long_name("x")),
            Just(long_name("y")),
        ]
    }

    fn a_path() -> impl Strategy<Value = String> {
        proptest::collection::vec(name(), 1..4).prop_map(|parts| parts.join("/"))
    }

    fn size() -> impl Strategy<Value = usize> {
        prop_oneof![
            Just(0usize),
            1..100usize,
            Just(32 * 1024),
            Just(32 * 1024 + 1),
            0..80_000usize
        ]
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            4 => (a_path(), size()).prop_map(|(p, n)| Step::Write(p, n)),
            2 => a_path().prop_map(Step::Mkdir),
            2 => a_path().prop_map(Step::Delete),
            3 => (a_path(), a_path()).prop_map(|(a, b)| Step::Rename(a, b)),
            1 => Just(Step::Reopen),
        ]
    }

    async fn apply(store: &dyn Store, step: &Step, seed: usize) -> Option<ErrorKind> {
        let result = match step {
            Step::Write(path, len) => {
                let content = Bytes::from(vec![(seed % 251) as u8; *len]);
                store.write_bytes(&p(path), content).await.map(|_| ())
            }
            Step::Mkdir(path) => store.create_dir(&p(path)).await,
            Step::Delete(path) => store.delete(&p(path)).await,
            Step::Rename(from, to) => store.rename(&p(from), &p(to)).await.map(|_| ()),
            Step::Reopen => Ok(()),
        };
        result.err().map(|e| e.kind())
    }

    async fn contents(store: &dyn Store) -> BTreeMap<String, Option<Bytes>> {
        let mut found = BTreeMap::new();
        for entry in store.walk_all(&RelPath::root()).await.unwrap() {
            let content = if entry.is_file() {
                let bytes = store.read_all(&entry.path).await.unwrap();
                assert_eq!(entry.size, Some(bytes.len() as u64), "{}", entry.path);
                Some(bytes)
            } else {
                None
            };
            found.insert(entry.path.as_str().to_owned(), content);
        }
        found
    }

    async fn run(combo: CipherCombo, steps: Vec<Step>) -> std::result::Result<(), TestCaseError> {
        // The plain store the vault is compared with holds names in Form
        // C too, since that is what a vault does to them.
        let plain = SimStore::new();
        let under = SimStore::new();
        let mut vault = new_vault_over(&under, combo).await;
        for (i, step) in steps.iter().enumerate() {
            if matches!(step, Step::Reopen) {
                vault = reopen(&under, VaultOptions::default()).await;
            }
            let expected = apply(&plain, step, i).await;
            let got = apply(&vault, step, i).await;
            prop_assert_eq!(got, expected, "step {}: {:?}", i, step);
        }
        prop_assert_eq!(contents(&vault).await, contents(&plain).await);
        // Nothing depended on what this handle remembered.
        let fresh = reopen(&under, VaultOptions::default()).await;
        prop_assert_eq!(contents(&fresh).await, contents(&plain).await);
        // And every file under the vault is accounted for: no node is
        // left behind by anything that was deleted or renamed away.
        let files = contents(&plain)
            .await
            .values()
            .filter(|c| c.is_some())
            .count();
        let folders = contents(&plain).await.len() - files;
        let stored = under.files();
        let content_files = stored
            .keys()
            .filter(|k| {
                k.ends_with(".c9r") && !k.ends_with("/dir.c9r") && !k.ends_with("/dirid.c9r")
            })
            .count();
        let pointers = stored.keys().filter(|k| k.ends_with("/dir.c9r")).count();
        let backups = stored.keys().filter(|k| k.ends_with("/dirid.c9r")).count();
        prop_assert_eq!(content_files, files, "encrypted files");
        prop_assert_eq!(pointers, folders, "folder pointers");
        prop_assert_eq!(backups, folders + 1, "ID backups, the root's included");
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(96))]

        #[test]
        fn a_vault_and_a_plain_store_agree_after_any_run_of_changes(
            steps in proptest::collection::vec(step(), 1..40),
            gcm in any::<bool>(),
        ) {
            let combo = if gcm { CipherCombo::SivGcm } else { CipherCombo::SivCtrMac };
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(run(combo, steps))?;
        }
    }
}

/// The store under a vault usually limits how many requests are in flight
/// at once, and an open stream is one of them (ARCHITECTURE §6.4). The
/// vault must never hold one open while it asks for another: with every
/// slot held that way, nothing is answered again (SPEC §27, 2026-12-23).
///
/// One slot makes it certain instead of likely: any call here that asks
/// for a second request while holding a first would wait for itself, and
/// the limit would have to let it through.
#[tokio::test]
async fn the_vault_never_holds_one_request_open_while_asking_for_another() {
    use ferry_store::layer::{LayerConfig, STALL, stack};
    use futures_util::future::join_all;

    for combo in COMBOS {
        let sim = SimStore::new();
        let config = LayerConfig::default().with_concurrency(1);
        let inner = stack(Arc::new(sim.clone()), &config);
        let all = async {
            let vault = VaultStore::create(
                Arc::clone(&inner),
                PASSWORD,
                fast(combo),
                VaultOptions::default(),
            )
            .await
            .unwrap();
            let long = long_name("list");
            vault.create_dir(&p("Inbox/deep")).await.unwrap();
            vault
                .write_bytes(&p("Diary.txt"), "d".into())
                .await
                .unwrap();
            vault
                .write_bytes(&p(&format!("Inbox/{long}")), pattern(70_000))
                .await
                .unwrap();
            vault.create_dir(&p(&format!("{long}-dir"))).await.unwrap();
            vault.create_link(&p("link"), "Diary.txt").await.unwrap();

            // Six screens at once, as Browse asks when a vault is unlocked.
            let top = RelPath::root();
            let inbox = p("Inbox");
            let listings = join_all((0..6).map(|i| {
                let vault = vault.clone();
                let dir = if i < 4 { top.clone() } else { inbox.clone() };
                async move { vault.list_all(&dir).await }
            }))
            .await;
            for (index, listed) in listings.into_iter().enumerate() {
                let listed = listed.unwrap();
                assert_eq!(listed.len(), if index < 4 { 4 } else { 2 }, "{listed:?}");
            }

            // Every other kind of call, with a stream of the vault's own
            // open across some of them.
            let mut open = vault.list(&top).await.unwrap();
            let first = open.next().await.unwrap().unwrap();
            vault.stat(&first.path).await.unwrap();
            let rest: Vec<_> = open.collect().await;
            assert_eq!(rest.len(), 3);
            assert_eq!(vault.walk_all(&top).await.unwrap().len(), 6);
            assert_eq!(
                vault.read_all(&p(&format!("Inbox/{long}"))).await.unwrap(),
                pattern(70_000)
            );
            assert_eq!(vault.read_link(&p("link")).await.unwrap(), "Diary.txt");
            vault
                .write(
                    &p("Diary.txt"),
                    Body::from_bytes("again"),
                    WriteOptions::new(),
                )
                .await
                .unwrap();
            vault
                .rename(&p("Diary.txt"), &p(&format!("Inbox/{long}-2")))
                .await
                .unwrap();
            vault.rename(&p("Inbox"), &p("Outbox")).await.unwrap();
            vault.delete(&p("link")).await.unwrap();
            vault.delete(&p(&format!("Outbox/{long}"))).await.unwrap();
            vault.delete(&p("Outbox/deep")).await.unwrap();
            vault.lock();
            vault.unlock_again(PASSWORD).await.unwrap();
            assert_eq!(vault.list_all(&p("Outbox")).await.unwrap().len(), 1);
        };
        tokio::time::timeout(STALL / 2, all)
            .await
            .expect("a call on the vault waited for a request of its own to end");
        assert_eq!(
            config.concurrency.let_through(),
            0,
            "{combo:?}: a call held one request open and asked for another"
        );
        assert_eq!(config.concurrency.available(), 1);
    }
}

// ---- a file is under its name only when it is whole (SPEC §10.4) ---------

use ferry_store::backend::sim::{Fault, Op, When};

/// A store that shows a file before it is whole and keeps what arrived of
/// a write that failed: a device folder, an SMB share.
fn partial_writes() -> SimStore {
    SimStore::with_abilities(Abilities::all().without(Ability::AtomicWrites))
}

/// Every inner name that is neither a vault's nor a root file's: what a
/// write may leave behind.
fn litter(sim: &SimStore) -> Vec<String> {
    sim.tree()
        .into_keys()
        .map(|path| path.as_str().to_owned())
        .filter(|path| path.contains(".ferry-"))
        .collect()
}

async fn names(vault: &VaultStore, dir: &str) -> Vec<String> {
    let mut names: Vec<String> = vault
        .list_all(&p(dir))
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.name().to_owned())
        .collect();
    names.sort();
    names
}

/// The fault the owner's phone met (SPEC §27, 2026-12-23): a write into a
/// vault on a device folder was cut short, the encrypted file was left
/// shorter than a header under its real name, and the folder could not be
/// listed again. Cut at every interesting length, for a new file and for
/// a replacement, under a short name and a long one: the folder lists,
/// the old content is still there, and nothing is left behind.
#[tokio::test]
async fn a_write_cut_short_leaves_the_folder_as_it_was() {
    for combo in COMBOS {
        let header = combo.header_len() as u64;
        for name in ["new.txt".to_owned(), long_name("new")] {
            for cut in [0, 1, header - 1, header, header + 7, 40_000] {
                let what = format!("{combo:?}, {} bytes, cut at {cut}", name.len());
                let sim = partial_writes();
                let vault = new_vault_over(&sim, combo).await;
                vault
                    .write_bytes(&p("dir/kept.txt"), "kept".into())
                    .await
                    .unwrap();
                let target = p(&format!("dir/{name}"));

                // A new file.
                sim.inject(
                    Fault::fail(Error::unreachable("gone"))
                        .on(Op::Write)
                        .when(When::Mid(cut))
                        .once(),
                );
                let failed = vault.write_bytes(&target, pattern(70_000)).await;
                assert_eq!(kind_of(failed).await, ErrorKind::Unreachable, "{what}");
                sim.clear_faults();
                assert_eq!(names(&vault, "dir").await, ["kept.txt"], "{what}");
                assert_eq!(litter(&sim), Vec::<String>::new(), "{what}");

                // A replacement: the old content stays until the new is whole.
                vault.write_bytes(&target, "old".into()).await.unwrap();
                sim.inject(
                    Fault::fail(Error::unreachable("gone"))
                        .on(Op::Write)
                        .when(When::Mid(cut))
                        .once(),
                );
                let failed = vault.write_bytes(&target, pattern(70_000)).await;
                assert_eq!(kind_of(failed).await, ErrorKind::Unreachable, "{what}");
                sim.clear_faults();
                assert_eq!(names(&vault, "dir").await.len(), 2, "{what}");
                assert_eq!(vault.read_all(&target).await.unwrap(), "old", "{what}");
                assert_eq!(litter(&sim), Vec::<String>::new(), "{what}");

                // And a write that is not cut short works as ever.
                let entry = vault.write_bytes(&target, pattern(70_000)).await.unwrap();
                assert_eq!(entry.size, Some(70_000), "{what}");
                assert_eq!(vault.read_all(&target).await.unwrap(), pattern(70_000));
                assert_eq!(litter(&sim), Vec::<String>::new(), "{what}");
            }
        }
    }
}

/// A body that gives one piece and then waits to be told to go on, so a
/// test can look at the store while a write is under way.
fn held_body(first: Bytes, rest: Bytes, go: Arc<AtomicBool>) -> Body {
    let pieces = stream::unfold(0_u8, move |step| {
        let (first, rest, go) = (first.clone(), rest.clone(), Arc::clone(&go));
        async move {
            match step {
                0 => Some((Ok(first), 1)),
                1 => {
                    while !go.load(Ordering::Acquire) {
                        tokio::task::yield_now().await;
                    }
                    Some((Ok(rest), 2))
                }
                _ => None,
            }
        }
    });
    Body::from_stream(pieces)
}

/// "Also seen in passing, for the moment a file is being written: a
/// listing of its folder made in that moment answers `Corrupt`" (SPEC
/// §27, 2026-12-23). A listing made at any moment of a write is whole:
/// without the file before it is finished, with the old one while it is
/// being replaced, and it never fails.
#[tokio::test]
async fn a_listing_made_while_a_file_is_being_written_is_whole() {
    for combo in COMBOS {
        for name in ["w.txt".to_owned(), long_name("w")] {
            let what = format!("{combo:?}, {} bytes", name.len());
            let sim = partial_writes();
            let vault = new_vault_over(&sim, combo).await;
            vault
                .write_bytes(&p("kept.txt"), "kept".into())
                .await
                .unwrap();
            let target = p(&name);
            for round in 0..2 {
                let go = Arc::new(AtomicBool::new(false));
                // One byte and then a pause: the encrypted file is, for
                // now, shorter than a header.
                let body = held_body(Bytes::from_static(b"n"), pattern(50_000), Arc::clone(&go));
                let (writer, path) = (vault.clone(), target.clone());
                let write =
                    tokio::spawn(
                        async move { writer.write(&path, body, WriteOptions::new()).await },
                    );
                // Until the writer is waiting on its body.
                for _ in 0..200 {
                    tokio::task::yield_now().await;
                }
                assert!(!write.is_finished(), "{what}");
                for _ in 0..5 {
                    let listed = vault.list_all(&RelPath::root()).await.unwrap();
                    assert_eq!(listed.len(), 1 + round, "{what}: {listed:?}");
                    assert!(listed.iter().all(|entry| !entry.damaged), "{what}");
                    if round == 1 {
                        assert_eq!(vault.read_all(&target).await.unwrap().len(), 50_001);
                    }
                    tokio::task::yield_now().await;
                }
                go.store(true, Ordering::Release);
                let entry = write.await.unwrap().unwrap();
                assert_eq!(entry.size, Some(50_001), "{what}");
                assert_eq!(names(&vault, "").await.len(), 2, "{what}");
                assert_eq!(litter(&sim), Vec::<String>::new(), "{what}");
            }
        }
    }
}

/// A write is a future, and locking the vault or cancelling a job drops
/// it where it stands. What it had written goes with it.
#[tokio::test]
async fn a_write_that_is_dropped_removes_what_it_had_written() {
    let sim = partial_writes();
    let vault = new_vault_over(&sim, CipherCombo::SivGcm).await;
    vault.write_bytes(&p("f"), "old".into()).await.unwrap();
    for target in ["f", "g"] {
        let go = Arc::new(AtomicBool::new(false));
        let body = held_body(pattern(40_000), pattern(10), Arc::clone(&go));
        let (writer, path) = (vault.clone(), p(target));
        let write =
            tokio::spawn(async move { writer.write(&path, body, WriteOptions::new()).await });
        for _ in 0..200 {
            tokio::task::yield_now().await;
        }
        assert_eq!(litter(&sim).len(), 1, "{target}: the write is under way");
        write.abort();
        assert!(write.await.unwrap_err().is_cancelled());
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
        assert_eq!(litter(&sim), Vec::<String>::new(), "{target}");
        assert_eq!(names(&vault, "").await, ["f"], "{target}");
        assert_eq!(vault.read_all(&p("f")).await.unwrap(), "old");
    }
}

/// Replacing a file is three renames' worth of steps on a store whose
/// rename refuses a taken name. Whichever of them fails, the old file is
/// the file, and nothing is left behind.
#[tokio::test]
async fn a_replacement_that_fails_at_any_rename_keeps_the_old_file() {
    for name in ["f.txt".to_owned(), long_name("f")] {
        for skip in 0..3 {
            for when in [When::Before, When::After] {
                let what = format!("{} bytes, rename {skip}, {when:?}", name.len());
                let sim = partial_writes();
                let vault = new_vault_over(&sim, CipherCombo::SivGcm).await;
                let target = p(&name);
                vault.write_bytes(&target, "old".into()).await.unwrap();
                sim.inject(
                    Fault::fail(Error::unreachable("gone"))
                        .on(Op::Rename)
                        .skip(skip)
                        .when(when)
                        .once(),
                );
                let result = vault.write_bytes(&target, "new".into()).await;
                sim.clear_faults();
                // A listing settles whatever a lost reply left unsure.
                assert_eq!(
                    names(&vault, "").await,
                    std::slice::from_ref(&name),
                    "{what}"
                );
                let now = vault.read_all(&target).await.unwrap();
                match result {
                    Ok(_) => assert_eq!(now, "new", "{what}"),
                    // "It failed" after it took effect: either is true.
                    Err(_) if when == When::After => {
                        assert!(now == "old" || now == "new", "{what}: {now:?}");
                    }
                    Err(_) => assert_eq!(now, "old", "{what}"),
                }
                assert_eq!(litter(&sim), Vec::<String>::new(), "{what}");
            }
        }
    }
}

/// What a process killed in mid-write leaves, and what the next listing
/// makes of it: a replaced file still aside is put back under its name;
/// one whose replacement arrived is removed; a temporary file is removed
/// once it is a day old and not before.
#[tokio::test]
async fn a_listing_settles_what_a_killed_write_left() {
    for name in ["f.txt".to_owned(), long_name("f")] {
        let what = format!("{} bytes", name.len());
        let sim = partial_writes();
        let vault = new_vault_over(&sim, CipherCombo::SivGcm).await;
        let target = p(&name);
        vault.write_bytes(&target, "old".into()).await.unwrap();
        vault
            .write_bytes(&p("other"), "other".into())
            .await
            .unwrap();
        let content = content_path(&vault, &name).await;
        let beside = |suffix: &str| p(&format!("{content}{suffix}"));

        // Killed between the two renames: the old file is aside, and a
        // finished temporary file is beside it.
        let bytes = sim.get(&content).unwrap();
        sim.remove(&content);
        sim.put(&beside(".ferry-old-0a0b0c"), bytes.clone())
            .unwrap();
        let fresh = format!(
            ".ferry-tmp-{:x}-0a0b0c",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        );
        sim.put(&beside(&fresh), "not a whole file").unwrap();
        assert_eq!(
            names(&vault, "").await,
            [name.clone(), "other".to_owned()],
            "{what}"
        );
        assert_eq!(vault.read_all(&target).await.unwrap(), "old", "{what}");
        // The temporary file may be someone's write in progress.
        assert_eq!(litter(&sim), [beside(&fresh).as_str().to_owned()], "{what}");

        // Killed after the second rename: the replacement is in place
        // and the old file was not yet removed.
        sim.put(&beside(".ferry-old-111111"), "the version before")
            .unwrap();
        // And a temporary file from last week.
        sim.put(&beside(".ferry-tmp-5f000000-222222"), "half")
            .unwrap();
        // A name of that shape that this code did not make is not ours.
        sim.put(&beside(".ferry-tmp-notatime"), "someone's")
            .unwrap();
        assert_eq!(names(&vault, "").await.len(), 2, "{what}");
        assert_eq!(vault.read_all(&target).await.unwrap(), "old", "{what}");
        let mut left = litter(&sim);
        left.sort();
        let mut expected = vec![
            beside(&fresh).as_str().to_owned(),
            beside(".ferry-tmp-notatime").as_str().to_owned(),
        ];
        expected.sort();
        assert_eq!(left, expected, "{what}");

        // Deleting the file, or the folder it is in, is not stopped by
        // a temporary file: it is Ferry's, and holds nothing whole.
        vault.delete(&target).await.unwrap();
        vault.delete(&p("other")).await.unwrap();
        assert!(names(&vault, "").await.is_empty(), "{what}");
    }
    let sim = partial_writes();
    let vault = new_vault_over(&sim, CipherCombo::SivGcm).await;
    vault.write_bytes(&p("dir/f"), "f".into()).await.unwrap();
    let content = content_path(&vault, "dir/f").await;
    sim.put(&p(&format!("{content}.ferry-tmp-5f000000-222222")), "half")
        .unwrap();
    vault.delete(&p("dir/f")).await.unwrap();
    vault.delete(&p("dir")).await.unwrap();
    assert!(names(&vault, "").await.is_empty());
    assert_eq!(litter(&sim), Vec::<String>::new());
    // A replaced file still aside is a file, and does stop it.
    vault.create_dir(&p("dir")).await.unwrap();
    let storage = storage_path(&vault, "dir").await;
    sim.put(&storage.join("abc.c9r.ferry-old-333333").unwrap(), "x")
        .unwrap();
    let error = vault.delete(&p("dir")).await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::FolderNotEmpty));
}

/// SPEC §10.4, "A file that is not whole". An encrypted file too short
/// to hold a header, or ending inside a chunk, is not a file of the
/// format: something other than Ferry wrote part of one. Its name
/// decrypts, so it is listed, as a damaged entry that is not content:
/// the folder still lists, in both modes, the entry can be deleted, and
/// reading it is `Corrupt`.
#[tokio::test]
async fn a_file_too_short_to_be_one_is_listed_as_damaged_and_can_be_deleted() {
    for combo in COMBOS {
        let header = combo.header_len();
        for name in ["f.txt".to_owned(), long_name("f")] {
            for keep in [0, 1, header - 1, header + 3] {
                for undecryptable in [Undecryptable::Fail, Undecryptable::Skip] {
                    let what = format!("{combo:?}, {} bytes, {keep} kept", name.len());
                    let sim = SimStore::new();
                    new_vault_over(&sim, combo).await;
                    let vault = reopen(&sim, VaultOptions { undecryptable }).await;
                    let target = p(&format!("dir/{name}"));
                    vault.write_bytes(&target, pattern(5000)).await.unwrap();
                    vault
                        .write_bytes(&p("dir/good"), "good".into())
                        .await
                        .unwrap();
                    let inner = content_path(&vault, target.as_str()).await;
                    edit(&sim, &inner, |b| b.truncate(keep));

                    let listed = vault.list_all(&p("dir")).await.unwrap();
                    assert_eq!(listed.len(), 2, "{what}");
                    let entry = listed.iter().find(|e| e.path == target).expect(&what);
                    assert!(entry.damaged, "{what}");
                    assert_eq!(entry.kind, EntryKind::Other, "{what}");
                    assert_eq!(entry.size, None, "{what}");
                    let good = listed.iter().find(|e| e.name() == "good").unwrap();
                    assert!(!good.damaged && good.is_file(), "{what}");
                    assert_eq!(&vault.stat(&target).await.unwrap(), entry, "{what}");
                    // The whole tree walks, too.
                    assert_eq!(tree(&vault).await.len(), 3, "{what}");

                    let error = vault.read_all(&target).await.unwrap_err();
                    assert_eq!(error.kind(), ErrorKind::Corrupt, "{what}");
                    assert_eq!(error.path(), Some(&target), "{what}");

                    // It can be renamed out of the way, and deleted.
                    let moved = p("dir/moved");
                    assert!(
                        vault.rename(&target, &moved).await.unwrap().damaged,
                        "{what}"
                    );
                    vault.delete(&moved).await.unwrap();
                    assert_eq!(names(&vault, "dir").await, ["good"], "{what}");
                    // And written again.
                    vault.write_bytes(&target, "again".into()).await.unwrap();
                    assert_eq!(vault.read_all(&target).await.unwrap(), "again", "{what}");
                }
            }
        }
    }
}

/// The whole contract of a store, and the times and preconditions a
/// caller passes, hold when every write goes by way of a temporary name.
#[tokio::test]
async fn a_vault_over_a_store_without_whole_writes_conforms() {
    for combo in COMBOS {
        let sim = partial_writes();
        let vault = new_vault_over(&sim, combo).await;
        conformance::run(&vault).await.assert_passed();
        assert_eq!(litter(&sim), Vec::<String>::new(), "{combo:?}");

        let when = Timestamp::from_millis(1_700_000_000_000);
        let written = vault
            .write(
                &p("f"),
                Body::from_bytes("one"),
                WriteOptions::new().modified(when).expect_size(3),
            )
            .await
            .unwrap();
        assert_eq!(written.modified, Some(when));
        assert_eq!(written.size, Some(3));
        assert_eq!(vault.stat(&p("f")).await.unwrap(), written);
        // Only if absent: refused, and the file that is there is kept.
        let refused = vault
            .write(
                &p("f"),
                Body::from_bytes("two"),
                WriteOptions::new().if_absent(),
            )
            .await
            .unwrap_err();
        assert_eq!(refused.reason(), Some(Reason::AlreadyExists));
        assert_eq!(refused.path(), Some(&p("f")));
        assert_eq!(vault.read_all(&p("f")).await.unwrap(), "one");
        // A size that is not the body's: refused, and nothing is left.
        let wrong = vault
            .write(
                &p("g"),
                Body::from_bytes("three"),
                WriteOptions::new().expect_size(4),
            )
            .await
            .unwrap_err();
        assert_eq!(wrong.kind(), ErrorKind::Corrupt);
        assert_eq!(
            names(&vault, "").await.iter().filter(|n| *n == "g").count(),
            0
        );
        // A file cannot be written where a folder is.
        vault.create_dir(&p("dir")).await.unwrap();
        let folder = vault.write_bytes(&p("dir"), "x".into()).await.unwrap_err();
        assert_eq!(folder.reason(), Some(Reason::IsAFolder));
        assert_eq!(litter(&sim), Vec::<String>::new(), "{combo:?}");
    }
}
