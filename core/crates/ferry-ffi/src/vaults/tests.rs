//! Vaults through the boundary: create, add, unlock, lock, use as a
//! location, and every typed failure (SPEC §10).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::sim::SimStore;

use super::*;
use crate::core::testing::{config, device_draft};
use crate::core::{CoreConfig, Tuning};
use crate::events::testing::Recorder;
use crate::files::{EntryKind, ListRequest};
use crate::locations::LocationKind;
use crate::services::Services;

const PASSWORD: &str = "correct horse battery staple";
/// The lowest cost scrypt takes: these tests are about the boundary, and
/// the vault crate's own tests pay the real cost (ARCHITECTURE §13.3).
const QUICK: u32 = 16;

/// A core over a temporary directory, with one device location to put a
/// vault in.
struct Fixture {
    core: Arc<Core>,
    config: CoreConfig,
    services: Services,
    folder: PathBuf,
    storage: i64,
    _dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let (config, dir) = config();
        let services = Services::in_memory();
        let core = start(&config, &services);
        let folder = dir.path().join("encrypted");
        let storage =
            runtime::block_on(core.add_location(device_draft("Encrypted", &folder, true)))
                .unwrap()
                .id;
        Self {
            core,
            config,
            services,
            folder,
            storage,
            _dir: dir,
        }
    }

    fn request(&self, name: &str) -> VaultCreateRequest {
        VaultCreateRequest {
            location_id: self.storage,
            name: name.to_owned(),
            password: PASSWORD.to_owned(),
            cipher: VaultCipher::AesGcm,
            keep_password: false,
            unattended: false,
            lock_after_secs: None,
        }
    }

    fn create(&self, request: VaultCreateRequest) -> VaultStatus {
        runtime::block_on(self.core.create_vault_with_cost(request, QUICK)).unwrap()
    }

    /// Stops the core and starts another on the same folders and the same
    /// secret store: a new process, as far as the core can tell.
    fn restart(&mut self) {
        runtime::block_on(async {
            self.core.stop().await;
            Ok(())
        })
        .unwrap();
        self.core = start(&self.config, &self.services);
    }
}

fn start(config: &CoreConfig, services: &Services) -> Arc<Core> {
    let tuning = Tuning {
        vault_idle_check: Duration::from_millis(50),
        ..Tuning::default()
    };
    runtime::block_on(Core::start_with(config.clone(), services.clone(), tuning)).unwrap()
}

/// Every file under `root`, by its path relative to it.
fn files_under(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                found.push((relative, std::fs::read(&path).unwrap()));
            }
        }
    }
    found.sort();
    found
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn a_vault_is_created_unlocked_and_becomes_a_location() {
    let fixture = Fixture::new();
    let recorder = Arc::new(Recorder::default());
    let _subscription = fixture.core.subscribe(recorder.clone()).unwrap();
    let status = fixture.create(fixture.request("Papers"));

    assert!(status.unlocked);
    assert!(status.unaudited, "creation carries the notice (SPEC §10.6)");
    assert_eq!(status.cipher, Some(VaultCipher::AesGcm));
    assert!(status.vault_uuid.is_some());
    assert_eq!(status.lock_after_secs, 600, "SPEC §18: ten minutes");
    assert_eq!(status.vault.storage_location_id, fixture.storage);
    let abilities = status.abilities.clone().unwrap();
    assert!(abilities.is_writable());
    assert!(abilities.has(crate::StoreAbility::EmptyFolders));
    assert!(abilities.has(crate::StoreAbility::CaseSensitive));
    assert!(!abilities.has(crate::StoreAbility::Copy));
    assert_eq!(abilities.names.max_name_bytes, 255);

    // The two root files of format 8, and the folder tree (SPEC §10.1).
    assert!(fixture.folder.join("vault.cryptomator").is_file());
    assert!(fixture.folder.join("masterkey.cryptomator").is_file());
    assert!(fixture.folder.join("d").is_dir());

    let (inside, detection, listed) = runtime::block_on(async {
        let inside = fixture
            .core
            .location(status.vault.location_id.unwrap())
            .await?;
        let detection = fixture.core.detect_vault(fixture.storage).await?;
        Ok((inside, detection, fixture.core.vaults().await?))
    })
    .unwrap();
    assert_eq!(inside.kind, LocationKind::Vault);
    assert_eq!(inside.name, "Papers");
    assert_eq!(inside.vault_id, Some(status.vault.id));
    assert_eq!(detection, VaultDetection::Cryptomator);
    assert_eq!(listed, vec![status.clone()]);

    runtime::block_on(async {
        fixture.core.stop().await;
        Ok(())
    })
    .unwrap();
    let events = recorder.events();
    assert!(events.contains(&Event::VaultUnlocked {
        vault_id: status.vault.id
    }));
    assert!(events.contains(&Event::DefinitionsChanged {
        what: Definition::Vaults
    }));
    assert!(events.contains(&Event::VaultLocked {
        vault_id: status.vault.id,
        reason: LockReason::Stopped
    }));
}

#[test]
fn both_ciphers_can_be_chosen() {
    for cipher in [VaultCipher::AesGcm, VaultCipher::AesCtrHmac] {
        let fixture = Fixture::new();
        let mut request = fixture.request("Vault");
        request.cipher = cipher;
        let status = fixture.create(request);
        assert_eq!(status.cipher, Some(cipher));
        let inside = status.vault.location_id.unwrap();
        let read = runtime::block_on(async {
            fixture
                .core
                .write_small(inside, "a.txt".into(), b"hello".to_vec(), false)
                .await?;
            fixture
                .core
                .read_range(inside, "a.txt".into(), 0, 100)
                .await
        })
        .unwrap();
        assert_eq!(read, b"hello");
    }
}

#[test]
fn files_are_written_read_renamed_and_deleted_through_the_vault() {
    let fixture = Fixture::new();
    let status = fixture.create(fixture.request("Papers"));
    let inside = status.vault.location_id.unwrap();
    let core = &fixture.core;
    let secret_text = b"the quick brown fox jumps over the lazy dog".to_vec();

    runtime::block_on(async {
        core.create_folder(inside, "taxes/2026".into()).await?;
        let written = core
            .write_small(
                inside,
                "taxes/2026/return.txt".into(),
                secret_text.clone(),
                false,
            )
            .await?;
        assert_eq!(written.size, Some(secret_text.len() as u64));
        assert_eq!(written.name, "return.txt");

        let top = core
            .list(inside, String::new(), ListRequest::default())
            .await?;
        assert_eq!(top.total, 1);
        assert_eq!(top.entries[0].name, "taxes");
        assert_eq!(top.entries[0].kind, EntryKind::Folder);

        // A ranged read decrypts only what covers it (SPEC §10.4).
        let part = core
            .read_range(inside, "taxes/2026/return.txt".into(), 4, 5)
            .await?;
        assert_eq!(part, b"quick");

        let moved = core
            .rename(
                inside,
                "taxes/2026/return.txt".into(),
                "filed/return-2026.txt".into(),
            )
            .await?;
        assert_eq!(moved.path, "filed/return-2026.txt");
        let gone = core.stat(inside, "taxes/2026/return.txt".into()).await;
        assert_eq!(gone.unwrap_err().kind(), ErrorKind::NotFound);

        // Nothing is overwritten by accident.
        let clash = core
            .write_small(inside, "filed/return-2026.txt".into(), b"x".to_vec(), false)
            .await
            .unwrap_err();
        assert_eq!(clash.detail().code, "files.exists");

        let report = core.delete(inside, "taxes".into(), true)?.wait().await?;
        assert_eq!(report.folders, 2);
        let after = core
            .list(inside, String::new(), ListRequest::default())
            .await?;
        assert_eq!(
            after
                .entries
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            ["filed"]
        );
        Ok(())
    })
    .unwrap();

    // Neither a name nor a byte of content is on disk in the clear.
    for (path, bytes) in files_under(&fixture.folder) {
        assert!(!path.contains("return"), "{path}");
        assert!(!path.contains("filed"), "{path}");
        assert!(!contains(&bytes, b"quick brown"), "{path} holds cleartext");
    }
}

#[test]
fn a_locked_vault_answers_locked_and_carries_on_when_unlocked() {
    let fixture = Fixture::new();
    let status = fixture.create(fixture.request("Papers"));
    let (vault, inside) = (status.vault.id, status.vault.location_id.unwrap());
    let core = &fixture.core;
    let recorder = Arc::new(Recorder::default());
    let _subscription = core.subscribe(recorder.clone()).unwrap();

    runtime::block_on(async {
        core.write_small(inside, "a.txt".into(), b"one".to_vec(), false)
            .await?;
        assert!(core.lock_vault(vault)?);
        assert!(!core.lock_vault(vault)?, "already locked");
        assert!(!core.vault(vault).await?.unlocked);

        for refused in [
            core.list(inside, String::new(), ListRequest::default())
                .await
                .err(),
            core.stat(inside, "a.txt".into()).await.err(),
            core.read_range(inside, "a.txt".into(), 0, 3).await.err(),
            core.write_small(inside, "b.txt".into(), vec![1], false)
                .await
                .err(),
            core.delete(inside, "a.txt".into(), false)?
                .wait()
                .await
                .err(),
        ] {
            let refused = refused.expect("a locked vault refuses");
            assert_eq!(refused.kind(), ErrorKind::Locked);
            assert_eq!(refused.detail().code, "vault.locked");
            assert!(
                refused.is_waiting(),
                "locked is waiting, not failed (SPEC §16.3)"
            );
        }

        let wrong = core
            .unlock_vault(vault, Some("not it".into()), false)
            .await
            .unwrap_err();
        assert_eq!(wrong.kind(), ErrorKind::Auth);
        assert_eq!(wrong.detail().code, "vault.password.wrong");
        let none = core.unlock_vault(vault, None, false).await.unwrap_err();
        assert_eq!(none.detail().code, "vault.password.needed");
        assert!(!core.vault(vault).await?.unlocked);

        let unlocked = core
            .unlock_vault(vault, Some(PASSWORD.into()), false)
            .await?;
        assert!(unlocked.unlocked);
        assert_eq!(core.read_range(inside, "a.txt".into(), 0, 3).await?, b"one");
        // Events come by a task of their own, so they are waited for.
        let (locked, opened) = (
            Event::VaultLocked {
                vault_id: vault,
                reason: LockReason::User,
            },
            Event::VaultUnlocked { vault_id: vault },
        );
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            recorder.wait_for(|event| *event == locked).await;
            recorder.wait_for(|event| *event == opened).await;
        })
        .await
        .expect("both events arrive");
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_new_process_finds_the_vault_locked_and_unlocks_it_again() {
    let mut fixture = Fixture::new();
    let status = fixture.create(fixture.request("Papers"));
    let (vault, inside) = (status.vault.id, status.vault.location_id.unwrap());
    runtime::block_on(fixture.core.write_small(
        inside,
        "note.txt".into(),
        b"still here".to_vec(),
        false,
    ))
    .unwrap();

    fixture.restart();
    let core = &fixture.core;
    runtime::block_on(async {
        let found = core.vault(vault).await?;
        assert!(
            !found.unlocked,
            "keys never outlive the process (SPEC §10.5)"
        );
        assert_eq!(
            found.cipher, None,
            "nothing is known of a locked vault's settings"
        );
        assert_eq!(found.vault.location_id, Some(inside));
        let locked = core.stat(inside, "note.txt".into()).await.unwrap_err();
        assert_eq!(locked.detail().code, "vault.locked");

        core.unlock_vault(vault, Some(PASSWORD.into()), false)
            .await?;
        let read = core.read_range(inside, "note.txt".into(), 0, 64).await?;
        assert_eq!(read, b"still here");
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_password_is_kept_only_when_asked_and_never_in_the_database() {
    let fixture = Fixture::new();
    let plain = fixture.create(fixture.request("Plain"));
    let name = vault_secret(plain.vault.id);
    let kept = runtime::block_on(fixture.services.secrets.get(name)).unwrap();
    assert_eq!(kept, None, "off by default (SPEC §10.5)");
    assert!(!plain.vault.keep_password);

    let database = Path::new(&fixture.config.support_dir).join(crate::core::DATABASE_FILE);
    fixture.core.database().checkpoint().unwrap();
    for file in files_under(Path::new(&fixture.config.support_dir)) {
        assert!(
            !contains(&file.1, PASSWORD.as_bytes()),
            "{} holds the password",
            file.0
        );
    }
    assert!(database.is_file());
    assert!(!format!("{:?}", fixture.request("x")).contains(PASSWORD));
    assert!(!format!("{plain:?}").contains(PASSWORD));
}

#[test]
fn a_kept_password_unlocks_without_asking_and_unattended_unlocks_itself() {
    let fixture = Fixture::new();
    let mut request = fixture.request("Backups");
    request.keep_password = true;
    let status = fixture.create(request);
    let (vault, inside) = (status.vault.id, status.vault.location_id.unwrap());
    let core = &fixture.core;
    assert!(status.vault.keep_password);
    assert!(!status.vault.unattended);

    runtime::block_on(async {
        let kept = fixture.services.secrets.get(vault_secret(vault)).await?;
        assert_eq!(kept.as_deref(), Some(PASSWORD));
        core.write_small(inside, "a.txt".into(), b"a".to_vec(), false)
            .await?;

        // Kept, not unattended: locked stays locked until the app asks,
        // which it does after biometrics (SPEC §10.5).
        core.lock_vault(vault)?;
        let waiting = core.stat(inside, "a.txt".into()).await.unwrap_err();
        assert_eq!(waiting.detail().code, "vault.locked");
        assert!(core.unlock_vault(vault, None, false).await?.unlocked);

        // Unattended: a locked vault unlocks itself when it is needed.
        let settings = VaultSettings {
            name: "Backups".into(),
            lock_after_secs: None,
            keep_password: true,
            unattended: true,
        };
        assert!(
            core.update_vault(vault, settings, None)
                .await?
                .vault
                .unattended
        );
        core.lock_vault(vault)?;
        assert_eq!(core.stat(inside, "a.txt".into()).await?.size, Some(1));
        assert!(core.vault(vault).await?.unlocked);

        // Turning keeping off deletes the kept password.
        let off = VaultSettings {
            name: "Backups".into(),
            lock_after_secs: None,
            keep_password: false,
            unattended: false,
        };
        let after = core.update_vault(vault, off, None).await?;
        assert!(!after.vault.keep_password);
        assert_eq!(
            fixture.services.secrets.get(vault_secret(vault)).await?,
            None
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn keeping_a_password_checks_it_first() {
    let fixture = Fixture::new();
    let status = fixture.create(fixture.request("Papers"));
    let vault = status.vault.id;
    let core = &fixture.core;
    let keep = |unattended| VaultSettings {
        name: "Renamed".into(),
        lock_after_secs: Some(30),
        keep_password: true,
        unattended,
    };
    runtime::block_on(async {
        let wrong = core
            .update_vault(vault, keep(false), Some("nope".into()))
            .await;
        assert_eq!(wrong.unwrap_err().detail().code, "vault.password.wrong");
        let none = core.update_vault(vault, keep(false), None).await;
        assert_eq!(none.unwrap_err().detail().code, "vault.password.needed");
        assert_eq!(
            fixture.services.secrets.get(vault_secret(vault)).await?,
            None
        );

        let mut contradictory = keep(true);
        contradictory.keep_password = false;
        let refused = core
            .update_vault(vault, contradictory, None)
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "vault.unattended.needs-password");

        let kept = core
            .update_vault(vault, keep(true), Some(PASSWORD.into()))
            .await?;
        assert_eq!(kept.vault.name, "Renamed");
        assert_eq!(kept.lock_after_secs, 30);
        assert!(kept.vault.unattended);
        // The inside location is renamed with its vault.
        let inside = core.location(kept.vault.location_id.unwrap()).await?;
        assert_eq!(inside.name, "Renamed");
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_idle_vault_locks_itself() {
    let fixture = Fixture::new();
    let recorder = Arc::new(Recorder::default());
    let _subscription = fixture.core.subscribe(recorder.clone()).unwrap();
    let mut request = fixture.request("Papers");
    request.lock_after_secs = Some(1);
    let status = fixture.create(request);
    let vault = status.vault.id;
    assert_eq!(status.lock_after_secs, 1);

    let locked = runtime::block_on(async {
        let wait = recorder.wait_for(|event| matches!(event, Event::VaultLocked { .. }));
        match tokio::time::timeout(Duration::from_secs(10), wait).await {
            Ok(event) => Ok(event),
            Err(_) => Err(FerryError::internal("test", "the vault did not lock")),
        }
    })
    .unwrap();
    assert_eq!(
        locked,
        Event::VaultLocked {
            vault_id: vault,
            reason: LockReason::Idle
        }
    );
    assert!(
        !runtime::block_on(fixture.core.vault(vault))
            .unwrap()
            .unlocked
    );
}

/// A viewer asks for the details of the file it shows, now and then, while
/// its reader is at work in it (SPEC §10.5): each time is a use, answered by
/// the vault and not from something kept. Left alone, the vault locks.
#[test]
fn asking_for_a_files_details_keeps_a_vault_open() {
    let fixture = Fixture::new();
    let mut request = fixture.request("Papers");
    request.lock_after_secs = Some(2);
    let status = fixture.create(request);
    let vault = status.vault.id;
    let inside = status.vault.location_id.unwrap();
    let core = &fixture.core;
    let handle = core.shared.registry.vault(vault).unwrap();
    runtime::block_on(async {
        core.create_folder(inside, "Letters".into()).await?;
        // Twice as long as it stays open unused, with a question now and then.
        for _ in 0..8 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let before = handle.idle_for();
            core.stat(inside, "Letters".into()).await?;
            assert!(before >= Duration::from_millis(400), "{before:?}");
            assert!(handle.idle_for() < Duration::from_millis(400));
            assert!(core.vault(vault).await?.unlocked);
        }
        // Asking how the vault is does not count.
        for _ in 0..12 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if !core.vault(vault).await?.unlocked {
                return Ok(());
            }
        }
        Err(FerryError::internal("test", "the vault did not lock"))
    })
    .unwrap();
}

#[test]
fn a_vault_that_never_locks_for_idleness_stays_unlocked() {
    let fixture = Fixture::new();
    let mut request = fixture.request("Papers");
    request.lock_after_secs = Some(0);
    let status = fixture.create(request);
    std::thread::sleep(Duration::from_millis(300));
    assert!(fixture.core.shared.lock_idle_vaults().is_empty());
    assert!(
        runtime::block_on(fixture.core.vault(status.vault.id))
            .unwrap()
            .unlocked
    );
}

#[test]
fn locking_the_app_locks_every_vault() {
    let fixture = Fixture::new();
    let status = fixture.create(fixture.request("Papers"));
    let recorder = Arc::new(Recorder::default());
    let _subscription = fixture.core.subscribe(recorder.clone()).unwrap();
    fixture.core.report_app_lock(true);
    assert!(
        !runtime::block_on(fixture.core.vault(status.vault.id))
            .unwrap()
            .unlocked
    );
    runtime::block_on(async {
        fixture.core.stop().await;
        Ok(())
    })
    .unwrap();
    assert!(recorder.events().contains(&Event::VaultLocked {
        vault_id: status.vault.id,
        reason: LockReason::AppLock
    }));
}

#[test]
fn lock_all_counts_what_it_locked() {
    let fixture = Fixture::new();
    fixture.create(fixture.request("One"));
    assert_eq!(fixture.core.lock_all_vaults(), 1);
    assert_eq!(fixture.core.lock_all_vaults(), 0);
}

#[test]
fn what_a_location_holds_is_told_apart_without_a_password() {
    let fixture = Fixture::new();
    let core = &fixture.core;
    let root = fixture._dir.path();
    let add = |name: &str, file: Option<&str>| {
        let folder = root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        if let Some(file) = file {
            std::fs::write(folder.join(file), b"{}").unwrap();
        }
        runtime::block_on(core.add_location(device_draft(name, &folder, false)))
            .unwrap()
            .id
    };
    let plain = add("plain", None);
    let legacy = add("legacy", Some("masterkey.cryptomator"));
    let uvf = add("uvf", Some("vault.uvf"));

    runtime::block_on(async {
        assert_eq!(core.detect_vault(plain).await?, VaultDetection::NotAVault);
        assert_eq!(core.detect_vault(legacy).await?, VaultDetection::Legacy);
        assert_eq!(core.detect_vault(uvf).await?, VaultDetection::Uvf);

        let not_one = core.add_vault(plain, "Plain".into()).await.unwrap_err();
        assert_eq!(not_one.kind(), ErrorKind::NotFound);
        assert_eq!(not_one.detail().code, "vault.not-a-vault");
        for old in [legacy, uvf] {
            let refused = core.add_vault(old, "Old".into()).await.unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::Unsupported);
            assert_eq!(refused.detail().code, "vault.unsupported");
        }
        assert!(core.vaults().await?.is_empty(), "nothing was added");
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_vault_is_not_created_over_another() {
    let fixture = Fixture::new();
    fixture.create(fixture.request("First"));
    let again = runtime::block_on(
        fixture
            .core
            .create_vault_with_cost(fixture.request("Second"), QUICK),
    )
    .unwrap_err();
    assert_eq!(again.kind(), ErrorKind::Conflict);
    assert_eq!(again.detail().code, "vault.exists");
    assert_eq!(runtime::block_on(fixture.core.vaults()).unwrap().len(), 1);
}

#[test]
fn a_request_that_is_missing_something_is_refused_before_anything_is_written() {
    let fixture = Fixture::new();
    let core = &fixture.core;
    let mut nameless = fixture.request(" ");
    nameless.name = " ".into();
    let mut no_password = fixture.request("Papers");
    no_password.password.clear();
    let mut unattended = fixture.request("Papers");
    unattended.unattended = true;
    let mut nowhere = fixture.request("Papers");
    nowhere.location_id = 999;
    let codes: Vec<String> = [nameless, no_password, unattended, nowhere]
        .into_iter()
        .map(|request| {
            runtime::block_on(core.create_vault_with_cost(request, QUICK))
                .unwrap_err()
                .detail()
                .code
        })
        .collect();
    assert_eq!(
        codes,
        [
            "vault.name.empty",
            "vault.password.empty",
            "vault.unattended.needs-password",
            "db.not-found"
        ]
    );
    assert!(
        files_under(&fixture.folder).is_empty(),
        "nothing was written"
    );
}

#[test]
fn removing_a_vault_touches_no_file_and_it_can_be_added_again() {
    let fixture = Fixture::new();
    let mut request = fixture.request("Papers");
    request.keep_password = true;
    let status = fixture.create(request);
    let (vault, inside) = (status.vault.id, status.vault.location_id.unwrap());
    let core = &fixture.core;

    runtime::block_on(async {
        core.write_small(inside, "kept.txt".into(), b"kept".to_vec(), false)
            .await?;
        let before = files_under(&fixture.folder);

        // The two locations cannot be pulled from under the vault.
        let inside_refused = core.remove_location(inside).await.unwrap_err();
        assert_eq!(inside_refused.detail().code, "location.is-vault");
        let storage_refused = core.remove_location(fixture.storage).await.unwrap_err();
        assert_eq!(storage_refused.detail().code, "location.in-use");

        core.remove_vault(vault).await?;
        assert_eq!(files_under(&fixture.folder), before, "no file was touched");
        assert!(core.vaults().await?.is_empty());
        assert_eq!(
            core.location(inside).await.unwrap_err().kind(),
            ErrorKind::NotFound
        );
        assert_eq!(
            fixture.services.secrets.get(vault_secret(vault)).await?,
            None
        );

        let added = core
            .add_vault(fixture.storage, "Papers again".into())
            .await?;
        assert!(!added.unlocked);
        let twice = core
            .add_vault(fixture.storage, "Twice".into())
            .await
            .unwrap_err();
        assert_eq!(twice.detail().code, "vault.already-added");
        core.unlock_vault(added.vault.id, Some(PASSWORD.into()), false)
            .await?;
        let read = core
            .read_range(added.vault.location_id.unwrap(), "kept.txt".into(), 0, 16)
            .await?;
        assert_eq!(read, b"kept");
        Ok(())
    })
    .unwrap();
}

#[test]
fn damage_to_the_root_files_is_corrupt_not_a_wrong_password() {
    let mut fixture = Fixture::new();
    let status = fixture.create(fixture.request("Papers"));
    let vault = status.vault.id;

    // Settings changed after signing (SPEC §10.3).
    let config = fixture.folder.join("vault.cryptomator");
    let original = std::fs::read_to_string(&config).unwrap();
    let mut parts: Vec<String> = original.split('.').map(str::to_owned).collect();
    let flipped = if parts[2].starts_with('A') { "B" } else { "A" };
    parts[2].replace_range(0..1, flipped);
    std::fs::write(&config, parts.join(".")).unwrap();
    fixture.restart();
    let resigned = runtime::block_on(fixture.core.unlock_vault(
        vault,
        Some(PASSWORD.into()),
        false,
    ))
    .unwrap_err();
    assert_eq!(resigned.kind(), ErrorKind::Corrupt);
    assert_eq!(resigned.detail().code, "vault.corrupt");

    // The master key file gone.
    std::fs::write(&config, &original).unwrap();
    std::fs::remove_file(fixture.folder.join("masterkey.cryptomator")).unwrap();
    let no_key = runtime::block_on(
        fixture
            .core
            .unlock_vault(vault, Some(PASSWORD.into()), false),
    )
    .unwrap_err();
    assert_eq!(no_key.kind(), ErrorKind::Corrupt);

    // The whole vault gone from under its location.
    std::fs::remove_file(&config).unwrap();
    let gone = runtime::block_on(
        fixture
            .core
            .unlock_vault(vault, Some(PASSWORD.into()), false),
    )
    .unwrap_err();
    assert_eq!(gone.kind(), ErrorKind::NotFound);
    assert_eq!(gone.detail().code, "vault.not-a-vault");
}

#[test]
fn an_entry_that_cannot_be_read_fails_the_listing_unless_browsing_asks_to_skip() {
    let fixture = Fixture::new();
    let status = fixture.create(fixture.request("Papers"));
    let (vault, inside) = (status.vault.id, status.vault.location_id.unwrap());
    let core = &fixture.core;
    runtime::block_on(core.write_small(inside, "real.txt".into(), b"real".to_vec(), false))
        .unwrap();

    // What a sync service's conflict copy looks like: a name in the
    // vault's root folder that does not decrypt (SPEC §10.4).
    let real = files_under(&fixture.folder)
        .into_iter()
        .map(|(path, _)| path)
        .find(|path| {
            path.starts_with("d/") && path.ends_with(".c9r") && !path.ends_with("dirid.c9r")
        })
        .expect("the encrypted file");
    let junk = fixture
        .folder
        .join(Path::new(&real).parent().unwrap())
        .join("bm90IGEgcmVhbCBuYW1l.c9r");
    std::fs::write(junk, b"not a vault file").unwrap();

    runtime::block_on(async {
        // The folder was listed a moment ago; a fresh listing reads it
        // again.
        let failed = core
            .list(inside, String::new(), ListRequest::default())
            .await
            .unwrap_err();
        assert_eq!(
            failed.kind(),
            ErrorKind::Corrupt,
            "never left out (SPEC §10.4)"
        );

        core.unlock_vault(vault, Some(PASSWORD.into()), true)
            .await?;
        let browsed = core
            .list(inside, String::new(), ListRequest::default())
            .await?;
        assert_eq!(
            browsed
                .entries
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>(),
            ["real.txt"]
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_vault_works_over_any_store_and_files_copy_in_and_out_of_it() {
    // The storage is the simulated store; the plain side is a device
    // folder: an encrypted backup and its restore (SPEC §10).
    let fixture = Fixture::new();
    let core = &fixture.core;
    let dir = fixture._dir.path();
    let sim = Arc::new(SimStore::new());

    runtime::block_on(async {
        let mut draft = device_draft("Bucket", &dir.join("unused"), true);
        draft.probe = false;
        let bucket = core.add_location(draft).await?.id;
        core.shared.registry.attach(bucket, sim.clone());

        let source = dir.join("plain");
        std::fs::create_dir_all(source.join("photos/2026")).unwrap();
        std::fs::write(source.join("photos/2026/a.jpg"), vec![7_u8; 100_000]).unwrap();
        std::fs::write(source.join("photos/note.txt"), b"hello").unwrap();
        std::fs::write(source.join("empty.bin"), b"").unwrap();
        let plain = core
            .add_location(device_draft("Plain", &source, false))
            .await?
            .id;

        let mut request = fixture.request("Backup");
        request.location_id = bucket;
        let status = core.create_vault_with_cost(request, QUICK).await?;
        let inside = status.vault.location_id.unwrap();

        // In: device folder into the vault.
        let sent = core
            .copy(plain, String::new(), inside, "from-phone".into(), false)?
            .wait()
            .await?;
        assert_eq!((sent.files, sent.bytes), (3, 100_005));
        assert!(sent.skipped.is_empty());

        // What landed in the bucket is ciphertext under encrypted names.
        for (path, bytes) in sim.files() {
            assert!(!path.contains("photos") && !path.contains("note"), "{path}");
            assert!(!contains(&bytes, b"hello"), "{path} holds cleartext");
        }

        // Again without overwrite: every file is left and reported.
        let again = core
            .copy(plain, String::new(), inside, "from-phone".into(), false)?
            .wait()
            .await?;
        assert_eq!(again.files, 0);
        assert_eq!(again.skipped.len(), 3);
        assert!(
            again
                .skipped
                .iter()
                .all(|skipped| skipped.reason == "exists")
        );

        // Out: the vault back to a device folder, byte for byte.
        let restored = dir.join("restored");
        let back = core
            .add_location(device_draft("Restored", &restored, true))
            .await?
            .id;
        let fetched = core
            .copy(inside, "from-phone".into(), back, String::new(), false)?
            .wait()
            .await?;
        assert_eq!((fetched.files, fetched.bytes), (3, 100_005));
        assert_eq!(files_under(&restored), files_under(&source));
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_unaudited_notice_comes_first_and_every_code_is_its_own() {
    let notices = vault_notices();
    assert_eq!(notices[0].code, NOTICE_UNAUDITED);
    assert_eq!(notices[0].level, NoticeLevel::Caution);
    assert!(notices[0].text.contains("second copy"));
    let codes: std::collections::BTreeSet<_> = notices.iter().map(|n| n.code.clone()).collect();
    assert_eq!(codes.len(), notices.len());
    // SPEC §10.9 has four properties of the format.
    let information = notices
        .iter()
        .filter(|notice| notice.level == NoticeLevel::Information)
        .count();
    assert_eq!(information, 4);
}
