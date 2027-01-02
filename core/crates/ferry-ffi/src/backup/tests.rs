//! Writing a configuration out and bringing it back, between whole cores
//! in temporary folders.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use ferry_backup::{DeviceKind, MadeBy, Secret};
use ferry_db::{LocationId, RepoSpec, ShareAccess, ShareSpec, SyncId, keys};
use serde_json::{Value, json};

use super::*;
use crate::accounts::{AccountDraft, AccountKind};
use crate::connections::{
    ConnectionDraft, ConnectionSettings, DriveSettings, S3Settings, SmbSettings, SmbSignIn,
};
use crate::core::testing::{config, device_draft, started};
use crate::core::{CoreConfig, Tuning};
use crate::locations::LocationDraft;
use crate::services::{SecretStore, Services};
use crate::ssh::{SshSettings, SshSignIn, SshTerminal};
use crate::sync_runs::{RunResult, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};
use crate::vaults::{VaultCipher, VaultCreateRequest};

const PASSPHRASE: &str = "a passphrase for the tests";
/// Every secret of [`filled`] begins with this.
const MARK: &str = "hidden-value-";

fn run<T: Send + 'static>(
    work: impl Future<Output = Result<T, FerryError>>,
) -> Result<T, FerryError> {
    runtime::block_on(work)
}

fn code<T: std::fmt::Debug>(result: Result<T, FerryError>) -> String {
    let error = result.unwrap_err();
    assert!(!format!("{error} {error:?}").contains(MARK));
    error.detail().code
}

/// A secret store that can refuse, or do something, at the nth secret.
type Hook = Box<dyn Fn(&str) -> Result<(), FerryError> + Send + Sync>;

#[derive(Default)]
struct Store {
    all: Mutex<BTreeMap<String, String>>,
    sets: AtomicUsize,
    on_set: Mutex<Option<(usize, Hook)>>,
    unreadable: Mutex<Option<String>>,
}

impl Store {
    fn all(&self) -> BTreeMap<String, String> {
        self.all.lock().unwrap().clone()
    }
    /// From now on, `hook` is asked at the nth secret that is stored.
    fn at(&self, nth: usize, hook: Hook) {
        self.sets.store(0, Ordering::SeqCst);
        *self.on_set.lock().unwrap() = Some((nth, hook));
    }
}

#[async_trait::async_trait]
impl SecretStore for Store {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        if self.unreadable.lock().unwrap().as_deref() == Some(name.as_str()) {
            return Err(FerryError::new(ErrorKind::Locked, "app.keychain.locked"));
        }
        Ok(self.all.lock().unwrap().get(&name).cloned())
    }
    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        let nth = self.sets.fetch_add(1, Ordering::SeqCst);
        if let Some((at, hook)) = &*self.on_set.lock().unwrap()
            && *at == nth
        {
            hook(&name)?;
        }
        self.all.lock().unwrap().insert(name, value);
        Ok(())
    }
    async fn delete(&self, name: String) -> Result<(), FerryError> {
        self.all.lock().unwrap().remove(&name);
        Ok(())
    }
}

/// One device with Ferry on it.
struct Device {
    core: Arc<Core>,
    secrets: Arc<Store>,
    config: CoreConfig,
    dir: tempfile::TempDir,
}

fn start(config: &CoreConfig, secrets: &Arc<Store>) -> Arc<Core> {
    let services = Services {
        secrets: Arc::clone(secrets) as Arc<dyn SecretStore>,
        platform_stores: Vec::new(),
    };
    run(Core::start_with(
        config.clone(),
        services,
        Tuning::default(),
    ))
    .unwrap()
}

impl Device {
    fn new() -> Self {
        let (config, dir) = config();
        let secrets = Arc::new(Store::default());
        Self {
            core: start(&config, &secrets),
            secrets,
            config,
            dir,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// How many rows of each kind there are, and the settings.
    fn holds(&self) -> Value {
        let db = self.core.database();
        json!({
            "accounts": db.accounts().unwrap(),
            "connections": db.connections().unwrap(),
            "locations": db.locations().unwrap(),
            "vaults": db.vaults().unwrap(),
            "syncs": db.syncs().unwrap(),
            "favorites": db.favourites().unwrap(),
            "shares": db.shares().unwrap(),
            "repositories": db.meta("backup.repositories").unwrap(),
            "settings": db.changed_settings().unwrap(),
        })
    }

    /// Written with a low cost, so that the tests are quick.
    fn write(
        &self,
        name: &str,
        secrets: bool,
        passphrase: Option<&str>,
    ) -> (String, BackupWritten) {
        let path = self.path(name).to_string_lossy().into_owned();
        let options = BackupOptions {
            include_secrets: secrets,
            passphrase: passphrase.map_or(BackupPassphrase::None, |text| BackupPassphrase::Given {
                passphrase: text.to_owned(),
            }),
        };
        let shared = Arc::clone(&self.core.shared);
        let to = path.clone();
        let written = run(async move {
            shared
                .write_backup(to, options, None, Cost::for_tests())
                .await
        })
        .unwrap();
        (path, written)
    }

    fn open(&self, path: &str, passphrase: Option<&str>) -> Result<Arc<BackupFile>, FerryError> {
        run(self
            .core
            .open_backup(path.to_owned(), passphrase.map(str::to_owned)))
    }

    /// Opens a file that says this.
    fn open_text(&self, name: &str, text: &str) -> Result<Arc<BackupFile>, FerryError> {
        let path = self.path(name);
        std::fs::write(&path, text).unwrap();
        self.open(&path.to_string_lossy(), None)
    }
}

fn contents(file: &Arc<BackupFile>) -> BackupContents {
    run(Arc::clone(file).contents()).unwrap()
}

fn item_named<'a>(
    contents: &'a BackupContents,
    kind: BackupItemKind,
    name: &str,
) -> &'a BackupItem {
    contents
        .items
        .iter()
        .find(|item| item.kind == kind && item.name == name)
        .unwrap_or_else(|| panic!("no {kind:?} {name}"))
}

fn restore(file: &Arc<BackupFile>, keys: Vec<String>) -> Result<BackupRestored, FerryError> {
    run(Arc::clone(file).restore(keys))
}

/// What the app has chosen to begin with.
fn suggested(file: &Arc<BackupFile>) -> Vec<String> {
    contents(file)
        .items
        .into_iter()
        .filter(|item| item.suggested)
        .map(|item| item.key)
        .collect()
}

fn smb(host: &str) -> ConnectionSettings {
    ConnectionSettings::Smb {
        smb: SmbSettings {
            host: host.into(),
            away_host: None,
            port: 445,
            share: "media".into(),
            user: Some("me".into()),
            domain: None,
            sign_in: SmbSignIn::Account,
        },
    }
}

fn ssh(sign_in: SshSignIn) -> ConnectionSettings {
    ConnectionSettings::Ssh {
        ssh: SshSettings {
            host: "box.example".into(),
            away_host: None,
            port: 22,
            user: "me".into(),
            sign_in,
            public_key: None,
            host_key: None,
            folder: None,
            terminal: SshTerminal::Automatic,
            files: None,
        },
    }
}

async fn connect(
    core: &Core,
    name: &str,
    settings: ConnectionSettings,
    account: Option<i64>,
) -> i64 {
    core.add_connection(ConnectionDraft {
        name: name.into(),
        settings,
        secret: account.is_none().then(|| format!("{MARK}{name}")),
        account_id: account,
    })
    .await
    .unwrap()
    .id
}

async fn on(core: &Core, name: &str, connection: i64, path: &str) -> i64 {
    core.add_location(LocationDraft {
        name: name.into(),
        connection_id: Some(connection),
        path: path.into(),
        bookmark: None,
        create_folder: false,
        probe: false,
    })
    .await
    .unwrap()
    .id
}

/// A device with one of everything.
fn filled() -> Device {
    let device = Device::new();
    let (core, dir) = (Arc::clone(&device.core), device.dir.path().to_owned());
    run(async move {
        let token = |name: &str| Some(format!("{{\"refresh_token\":\"{MARK}{name}\"}}"));
        let google = core
            .add_account(AccountDraft {
                kind: AccountKind::Google,
                display_name: "Anna Drive".into(),
                login: Some("anna@example.invalid".into()),
                scopes: vec!["drive".into()],
                token: token("google"),
            })
            .await?
            .id;
        core.shared
            .services
            .secrets
            .set(
                crate::drive::client_secret_name(google),
                format!("{{\"client_id\":\"1-test\",\"client_secret\":\"{MARK}client\"}}"),
            )
            .await?;
        let github = core
            .add_account(AccountDraft {
                kind: AccountKind::GitHub,
                display_name: "anna-example".into(),
                login: Some("anna-example".into()),
                scopes: Vec::new(),
                token: token("github"),
            })
            .await?
            .id;
        let nas = connect(&core, "NAS", smb("nas.example"), None).await;
        let bucket = ConnectionSettings::S3 {
            s3: S3Settings {
                endpoint: Some("https://s3.example".into()),
                region: None,
                bucket: "files".into(),
                prefix: None,
                access_key_id: "KEY".into(),
                virtual_host_style: false,
            },
        };
        connect(&core, "Bucket", bucket, None).await;
        connect(&core, "Box", ssh(SshSignIn::Key), None).await;
        let drive = ConnectionSettings::GoogleDrive {
            drive: DriveSettings::default(),
        };
        let drive = connect(&core, "Drive", drive, Some(google)).await;
        on(&core, "My Drive", drive, "").await;
        let media = on(&core, "Media", nas, "media").await;

        let phone = dir.join("phone");
        std::fs::create_dir_all(phone.join("pictures/raw")).unwrap();
        let phone = core
            .add_location(device_draft("Phone", &phone, true))
            .await?
            .id;
        let pictures = core
            .add_sync_folder(phone, "pictures".into(), false)
            .await?
            .id;
        let safe = core
            .add_location(device_draft("Safe", &dir.join("safe"), true))
            .await?
            .id;
        let vault = core
            .create_vault_with_cost(
                VaultCreateRequest {
                    location_id: safe,
                    name: "Papers".into(),
                    password: format!("{MARK}vault"),
                    cipher: VaultCipher::default(),
                    keep_password: true,
                    unattended: true,
                    lock_after_secs: Some(90),
                },
                2,
            )
            .await?;

        let inside = core
            .locations()
            .await?
            .iter()
            .find(|location| location.vault_id == Some(vault.vault.id))
            .unwrap()
            .id;

        let mut draft = new_sync_draft("Pictures".into(), pictures, vec![media], SyncMode::TwoWay);
        draft.filter_text = "*.tmp".into();
        draft.trash_days = 7;
        let sync = core.add_sync(draft).await?.sync.sync.id;
        core.exclude(sync, None, "raw".into(), true, false).await?;
        core.add_sync(new_sync_draft(
            "To the vault".into(),
            phone,
            vec![inside],
            SyncMode::Mirror,
        ))
        .await?;
        core.add_favourite(phone, "pictures".into()).await?;

        let db = core.database();
        let mut share = ShareSpec::new(LocationId(media), "public", "public");
        share.access = ShareAccess::Password;
        share.secret_ref = Some("share.1.secret".into());
        share.enabled = true;
        db.create_share(&share, 1)?;
        let secrets = &core.shared.services.secrets;
        secrets
            .set("share.1.secret".into(), format!("{MARK}share"))
            .await?;
        for (name, account, secret) in [
            ("notes", Some(github), None),
            ("tools", None, Some("repo.2.token")),
        ] {
            let folder = dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            let at = core
                .add_location(device_draft(name, &folder, false))
                .await?
                .id;
            let mut spec = RepoSpec::new(
                LocationId(at),
                format!("https://git.example/a/{name}.git"),
                "main",
            );
            spec.account_id = account.map(ferry_db::AccountId);
            spec.secret_ref = secret.map(str::to_owned);
            spec.user_name = secret.map(|_| "anna".to_owned());
            db.create_repo(&spec, 1)?;
        }
        secrets
            .set("repo.2.token".into(), format!("{MARK}repo"))
            .await?;
        for (key, value) in [
            ("general.device_name", json!("Anna's Phone")),
            ("accounts.google_client_id", json!("1-this-kind")),
            ("sync.trash_days", json!(12)),
            ("security.app_lock", json!(true)),
            ("app.slideshow.seconds", json!(4)),
            ("recents.excluded_locations", json!([phone, 999])),
        ] {
            core.set_setting_json(key.into(), value.to_string()).await?;
        }
        db.set_meta(super::look::CLIENT_IDS, "{\"android\":\"2-other-kind\"}")?;
        Ok(())
    })
    .unwrap();
    device
}

/// Each item as a person sees it, without numbers.
fn seen(contents: &BackupContents) -> Vec<(BackupItemKind, String, Option<String>)> {
    let mut all: Vec<_> = contents
        .items
        .iter()
        .map(|item| (item.kind, item.name.clone(), item.detail.clone()))
        .collect();
    all.sort();
    all
}

#[test]
fn everything_comes_back_on_a_new_device_and_only_once() {
    let old = filled();
    let (path, written) = old.write("backup.json", true, None);
    assert!(!written.encrypted && written.with_secrets);
    assert_eq!(written.asked_for, []);

    let new = Device::new();
    let file = new.open(&path, None).unwrap();
    let all = contents(&file);
    assert_eq!(all.made_on.as_deref(), Some("Anna's Phone"));
    assert_eq!(all.items.len() as u32, written.items);
    for item in &all.items {
        assert_eq!(item.standing, BackupStanding::New, "{item:?}");
        assert_eq!(
            (item.suggested, &item.new_name, item.asks),
            (true, &None, None)
        );
        assert_eq!(
            item.must_be_picked,
            item.kind == BackupItemKind::Location && ["Phone", "Safe"].contains(&&*item.name),
            "{item:?}"
        );
    }
    // Nothing of this device, and no working copy as a folder.
    assert!(!all.items.iter().any(|item| {
        item.name.starts_with("security.")
            || item.name == "general.device_name"
            || (item.kind == BackupItemKind::Location && item.name == "notes")
    }));

    let done = restore(&file, suggested(&file)).unwrap();
    assert_eq!(done.added.len(), all.items.len());
    assert_eq!(done.asked_for, []);
    assert_eq!(done.sync_ids.len(), 2);
    let mut waiting: Vec<_> = done.to_pick.iter().map(|at| at.name.clone()).collect();
    waiting.sort();
    assert_eq!(waiting, ["Phone", "Safe"]);
    assert!(
        done.to_pick
            .iter()
            .all(|at| at.waits_to_be_picked && at.path.is_empty())
    );

    // The same secrets, each once, and nothing else.
    let values = |device: &Device| {
        let mut all: Vec<_> = device.secrets.all().into_values().collect();
        all.sort();
        all
    };
    assert_eq!(values(&new), values(&old));
    assert_eq!(values(&new).len(), 9);
    let db = new.core.database();
    assert!(db.integrity_check().unwrap().is_ok());
    for sync in db.syncs().unwrap() {
        assert!(!sync.enabled, "{}", sync.name);
        for pair in db.pairs(sync.id).unwrap() {
            assert!(pair.is_first_run());
        }
    }
    assert!(!db.shares().unwrap()[0].enabled);
    let pictures = &db.syncs().unwrap()[0];
    assert_eq!((pictures.trash_days, &*pictures.filter_text), (7, "*.tmp"));
    assert_eq!(db.exclusions(pictures.id).unwrap()[0].path, "raw");
    let vault = &db.vaults().unwrap()[0];
    assert!(vault.keep_password && vault.unattended);
    assert_eq!(vault.lock_after_secs, Some(90));
    let phone = done
        .to_pick
        .iter()
        .find(|at| at.name == "Phone")
        .unwrap()
        .id;
    assert_eq!(
        db.setting(&keys::RECENTS_EXCLUDED_LOCATIONS).unwrap(),
        [LocationId(phone)]
    );
    assert_eq!(
        db.setting(&keys::GOOGLE_CLIENT_ID).unwrap().as_deref(),
        Some("1-this-kind")
    );

    // What the new device writes says the same, the client ID of the other
    // kind of device and the repositories that were not cloned included.
    let (again, _) = new.write("again.json", true, None);
    let other = Device::new();
    assert_eq!(
        seen(&contents(&other.open(&again, None).unwrap())),
        seen(&all)
    );

    // And once more changes nothing, on either.
    for device in [&new, &old] {
        for path in [&path, &again] {
            let before = device.holds();
            let file = device.open(path, None).unwrap();
            let all = contents(&file);
            assert!(
                all.items
                    .iter()
                    .all(|item| item.standing == BackupStanding::Here),
                "{all:#?}"
            );
            let keys = all.items.into_iter().map(|item| item.key).collect();
            assert_eq!(restore(&file, keys).unwrap().added, Vec::<String>::new());
            assert_eq!(device.holds(), before);
        }
    }
}

/// How a computer's files and its terminals are reached comes back as it was,
/// also from a Ferry that is older or newer than this one.
#[test]
fn the_ways_to_a_computer_come_back() {
    use crate::ssh::SshFiles;
    // What was saved, and how it is read after the restore.
    let cases = [
        (
            json!({"files": "commands", "terminal": "plain"}),
            (Some(SshFiles::Commands), SshTerminal::Plain),
        ),
        (
            json!({"files": "sftp-program", "terminal": "mosh"}),
            (Some(SshFiles::SftpProgram), SshTerminal::Mosh),
        ),
        // By 0.13.0.
        (json!({"mosh": true}), (None, SshTerminal::Mosh)),
        (json!({"mosh": false}), (None, SshTerminal::Automatic)),
        // By a later one.
        (
            json!({"files": "by-post", "terminal": "pigeon"}),
            (Some(SshFiles::Unknown), SshTerminal::Automatic),
        ),
    ];
    for (saved, read) in cases {
        let old = Device::new();
        let core = Arc::clone(&old.core);
        let id = run(async move { Ok(connect(&core, "Box", ssh(SshSignIn::Key), None).await) });
        let id = ferry_db::ConnectionId(id.unwrap());
        let set = |connection: &ferry_db::Connection| {
            let mut spec = connection.spec.clone();
            let settings = spec.settings.as_object_mut().unwrap();
            settings.remove("files");
            settings.remove("terminal");
            settings.extend(saved.as_object().unwrap().clone());
            Some(spec)
        };
        old.core.database().change_connection(id, 1, set).unwrap();
        let (path, _) = old.write("backup.json", true, None);

        let new = Device::new();
        let file = new.open(&path, None).unwrap();
        let done = restore(&file, suggested(&file)).unwrap();
        assert_eq!(done.added.len(), 1);
        let core = Arc::clone(&new.core);
        let now = run(async move { core.connections().await }).unwrap();
        let ConnectionSettings::Ssh { ssh } = &now[0].settings else {
            panic!("{now:?}");
        };
        assert_eq!((ssh.files, ssh.terminal), read, "{saved}");
        assert_eq!((&*ssh.host, &*ssh.user), ("box.example", "me"));
    }
}

#[test]
fn without_secrets_it_names_each_one_and_holds_none() {
    let old = filled();
    let (path, written) = old.write("backup.json", false, None);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains(MARK));
    let asked = |kind, name: &str| BackupAsked {
        kind,
        name: name.to_owned(),
    };
    let mut expected = vec![
        asked(BackupAskedKind::SignIn, "Anna Drive"),
        asked(BackupAskedKind::SignIn, "anna-example"),
        asked(BackupAskedKind::Password, "NAS"),
        asked(BackupAskedKind::Password, "Bucket"),
        asked(BackupAskedKind::SshKey, "Box"),
        asked(BackupAskedKind::VaultPassword, "Papers"),
        asked(BackupAskedKind::SharePassword, "public"),
        asked(BackupAskedKind::Token, "tools"),
    ];
    let sorted = |mut list: Vec<BackupAsked>| {
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    };
    expected = sorted(expected);
    assert_eq!(sorted(written.asked_for), expected);

    let new = Device::new();
    let file = new.open(&path, None).unwrap();
    let done = restore(&file, suggested(&file)).unwrap();
    assert_eq!(sorted(done.asked_for), expected);
    assert!(new.secrets.all().is_empty());
    let db = new.core.database();
    // None of it pretends to have what it has not.
    assert!(
        db.connections()
            .unwrap()
            .iter()
            .all(|row| row.secret_ref.is_none())
    );
    let accounts = db.accounts().unwrap();
    assert!(accounts.iter().all(|row| {
        row.secret_ref.is_none() && row.state == ferry_db::AccountState::NeedsSignIn
    }));
    let vault = &db.vaults().unwrap()[0];
    assert!(!vault.keep_password && !vault.unattended && vault.secret_ref.is_none());
}

#[test]
fn a_password_the_store_keeps_to_itself_is_named_and_another_failure_ends_it() {
    let old = filled();
    let refuse = |name: &str| *old.secrets.unreadable.lock().unwrap() = Some(name.to_owned());
    refuse("vault.1.password");
    let (_, written) = old.write("backup.json", true, None);
    assert_eq!(
        written.asked_for,
        [BackupAsked {
            kind: BackupAskedKind::VaultPassword,
            name: "Papers".into()
        }]
    );
    refuse("connection.1.secret");
    let path = old.path("other.json");
    let failed = run(old.core.write_backup(
        path.to_string_lossy().into_owned(),
        BackupOptions {
            include_secrets: true,
            passphrase: BackupPassphrase::None,
        },
    ));
    assert_eq!(code(failed), "app.keychain.locked");
    assert!(!path.exists());
}

#[test]
fn what_is_here_is_neither_overwritten_nor_renamed_nor_doubled() {
    let old = filled();
    let (path, _) = old.write("backup.json", true, None);
    let new = Device::new();
    let core = Arc::clone(&new.core);
    let mine = new.path("mine");
    run(async move {
        // The same server under another name, and another one under the
        // same name.
        connect(&core, "Home", smb("NAS.example."), None).await;
        connect(&core, "Box", ssh(SshSignIn::Password), None).await;
        let other = connect(&core, "NAS", smb("other.example"), None).await;
        on(&core, "Media", other, "media").await;
        core.add_location(device_draft("Phone", &mine, true))
            .await?;
        core.set_setting_json("sync.trash_days".into(), "99".into())
            .await?;
        core.set_setting_json("accounts.google_client_id".into(), "\"mine\"".into())
            .await?;
        Ok(())
    })
    .unwrap();
    let before = new.holds();
    let secrets = new.secrets.all();

    let file = new.open(&path, None).unwrap();
    let all = contents(&file);
    let found = |kind, name| item_named(&all, kind, name);
    let nas = found(BackupItemKind::Connection, "NAS");
    assert_eq!(nas.standing, BackupStanding::Here);
    let media = found(BackupItemKind::Location, "Media");
    assert_eq!(media.standing, BackupStanding::New);
    assert_eq!(media.new_name.as_deref(), Some("Media (2)"));
    let phone = found(BackupItemKind::Location, "Phone");
    assert_eq!(phone.new_name.as_deref(), Some("Phone (2)"));
    let days = found(BackupItemKind::Setting, "sync.trash_days");
    assert_eq!(days.standing, BackupStanding::Different);
    assert!(!days.suggested);
    let this = DeviceKind::this().as_str();
    let client = found(BackupItemKind::GoogleClientId, this);
    assert_eq!(client.standing, BackupStanding::Different);

    restore(&file, suggested(&file)).unwrap();
    let after = new.holds();
    for kind in [
        "accounts",
        "connections",
        "locations",
        "vaults",
        "syncs",
        "shares",
    ] {
        let (before, after) = (before[kind].as_array(), after[kind].as_array());
        for row in before.unwrap() {
            assert!(after.unwrap().contains(row), "{kind}: {row}");
        }
    }
    assert_eq!(after["settings"]["sync.trash_days"], 99);
    assert_eq!(after["settings"]["accounts.google_client_id"], "mine");
    let now = new.secrets.all();
    assert!(
        secrets
            .iter()
            .all(|(name, value)| now.get(name) == Some(value))
    );
    let hosts: Vec<String> = new
        .core
        .database()
        .connections()
        .unwrap()
        .iter()
        .filter(|row| row.kind == ferry_db::ConnectionKind::Smb)
        .map(|row| row.settings["host"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(hosts, ["NAS.example.", "other.example"]);

    // A value that differs is replaced when the person says so.
    restore(&file, vec!["setting:sync.trash_days".into()]).unwrap();
    assert_eq!(new.holds()["settings"]["sync.trash_days"], 12);
}

#[test]
fn an_item_brings_what_it_needs_and_nothing_else() {
    let old = filled();
    let (path, _) = old.write("backup.json", true, None);
    let new = Device::new();
    let file = new.open(&path, None).unwrap();
    let all = contents(&file);
    let key = item_named(&all, BackupItemKind::Sync, "To the vault")
        .key
        .clone();
    let done = restore(&file, vec![key]).unwrap();
    assert_eq!(done.added.len(), 4, "{done:?}");
    let db = new.core.database();
    assert!(db.connections().unwrap().is_empty() && db.accounts().unwrap().is_empty());
    // Phone, Safe and the inside of the vault.
    assert_eq!(db.locations().unwrap().len(), 3);
    assert_eq!(new.secrets.all().len(), 1);
    assert_eq!(
        code(restore(&file, vec!["sync:77".into()])),
        "backup.item.unknown"
    );
    assert_eq!(
        code(restore(&file, vec!["nonsense".into()])),
        "backup.item.unknown"
    );
}

#[test]
fn a_secret_that_cannot_be_kept_leaves_nothing_behind() {
    let old = filled();
    let (path, _) = old.write("backup.json", true, None);
    for nth in [0, 4, 8] {
        let new = Device::new();
        let file = new.open(&path, None).unwrap();
        let before = new.holds();
        new.secrets.at(
            nth,
            Box::new(|_| Err(FerryError::new(ErrorKind::Locked, "app.keychain.locked"))),
        );
        assert_eq!(
            code(restore(&file, suggested(&file))),
            "app.keychain.locked"
        );
        assert_eq!(new.holds(), before, "at {nth}");
        assert!(new.secrets.all().is_empty(), "at {nth}");
        // And it works when the store does.
        *new.secrets.on_set.lock().unwrap() = None;
        restore(&file, suggested(&file)).unwrap();
        assert_eq!(new.secrets.all().len(), 9);
    }
}

#[test]
fn a_database_that_refuses_leaves_no_secret_behind() {
    let old = filled();
    let (path, _) = old.write("backup.json", true, None);
    let new = Device::new();
    let file = new.open(&path, None).unwrap();
    // While the secrets are being stored, somebody takes the name of the
    // web share: the last thing the transaction gets to.
    let core = Arc::clone(&new.core);
    let mine = core
        .database()
        .create_location(&ferry_db::LocationSpec::device("Mine", "/mine"), 1)
        .unwrap();
    new.secrets.at(
        5,
        Box::new(move |_| {
            let share = ShareSpec::new(mine.id, "", "PUBLIC");
            core.database().create_share(&share, 1)?;
            Ok(())
        }),
    );
    assert!(restore(&file, suggested(&file)).is_err());
    let db = new.core.database();
    assert!(new.secrets.all().is_empty());
    assert_eq!(db.locations().unwrap().len(), 1);
    assert!(db.accounts().unwrap().is_empty() && db.connections().unwrap().is_empty());
    assert!(db.changed_settings().unwrap().is_empty());
}

#[test]
fn what_a_restore_that_was_cut_off_stored_goes_at_the_next_start() {
    let device = Device::new();
    let noted = |at_ms: i64, name: &str| json!([{"at_ms": at_ms, "names": [name]}]).to_string();
    let store = |name: &str| {
        let mut all = device.secrets.all.lock().unwrap();
        all.insert(name.to_owned(), "x".into());
    };
    store("connection.5.secret");
    store("connection.6.secret");
    let db = device.core.database();
    db.set_meta("backup.secrets", &noted(1, "connection.5.secret"))
        .unwrap();
    runtime::block_on(async {
        device.core.stop().await;
        Ok(())
    })
    .unwrap();
    let core = start(&device.config, &device.secrets);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while device.secrets.all().len() > 1 {
        assert!(std::time::Instant::now() < until, "still there");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // One that another process is storing right now stays.
    let now = crate::convert::now_ms();
    core.database()
        .set_meta("backup.secrets", &noted(now, "connection.6.secret"))
        .unwrap();
    runtime::block_on(async {
        core.shared.finish_restores().await;
        Ok(())
    })
    .unwrap();
    assert_eq!(device.secrets.all().len(), 1);
}

/// Every file below a folder, by its path, trash and all.
fn files(root: &Path) -> BTreeMap<String, String> {
    fn walk(at: &Path, root: &Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, out);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                out.insert(name.into_owned(), text);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// SPEC §7, and above everything else here: a sync that had run for long on
/// its old device, and had seen its folders equal, is pointed at two that
/// differ. Nothing in either is deleted, whichever way it syncs.
#[test]
fn an_imported_sync_deletes_nothing_in_folders_that_differ() {
    for mode in [SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly] {
        let old = Device::new();
        let (a, b) = (old.path("a"), old.path("b"));
        std::fs::create_dir_all(&a).unwrap();
        for n in 0..20 {
            std::fs::write(a.join(format!("file-{n:02}.txt")), format!("number {n}")).unwrap();
        }
        let core = Arc::clone(&old.core);
        let (from, to) = (a.clone(), b.clone());
        run(async move {
            core.set_setting_json("sync.conditions".into(), "{\"wifi_only\":false}".into())
                .await?;
            let hub = core.add_location(device_draft("A", &from, true)).await?.id;
            let target = core.add_location(device_draft("B", &to, true)).await?.id;
            let draft = new_sync_draft("S".into(), hub, vec![target], mode);
            let sync = core.add_sync(draft).await?.sync.sync.id;
            core.start_sync_approved(sync, RunTrigger::Manual)?
                .wait()
                .await?;
            Ok(())
        })
        .unwrap();
        assert!(b.join("file-07.txt").exists());
        let (path, _) = old.write("backup.json", false, None);

        let new = Device::new();
        let file = new.open(&path, None).unwrap();
        let done = restore(&file, suggested(&file)).unwrap();
        let sync = done.sync_ids[0];
        let core = Arc::clone(&new.core);
        let go = |core: &Arc<Core>| {
            let core = Arc::clone(core);
            run(async move {
                core.start_sync_approved(sync, RunTrigger::Manual)?
                    .wait()
                    .await
            })
        };

        // Nobody picked its folders: switched on or not, it waits.
        let db = new.core.database();
        assert!(!db.sync(SyncId(sync)).unwrap().enabled);
        run(core.set_sync_enabled(sync, true)).unwrap();
        let waited = go(&core).unwrap();
        assert_eq!(waited.run.result, Some(RunResult::Waiting), "{waited:?}");
        assert!(!Path::new("/dev/null/not-picked").exists());

        // An older and a newer copy, each with something of its own.
        let (c, d) = (new.path("c"), new.path("d"));
        for (folder, range) in [(&c, 0..15), (&d, 5..20)] {
            std::fs::create_dir_all(folder).unwrap();
            for n in range {
                std::fs::write(
                    folder.join(format!("file-{n:02}.txt")),
                    format!("number {n}"),
                )
                .unwrap();
            }
        }
        std::fs::write(c.join("both.txt"), "as it is in c").unwrap();
        std::fs::write(d.join("both.txt"), "as it is in d").unwrap();
        std::fs::write(d.join("only-d.txt"), "only in d").unwrap();
        let before = [files(&c), files(&d)];
        for at in &done.to_pick {
            let folder = if at.name == "A" { &c } else { &d };
            assert_eq!(
                at.was.as_deref(),
                Some(&*old.path(&at.name.to_lowercase()).to_string_lossy())
            );
            let picked = run(core.pick_location_folder(
                at.id,
                folder.to_string_lossy().into_owned(),
                None,
                false,
            ))
            .unwrap();
            assert!(!picked.waits_to_be_picked && picked.was.is_none());
        }
        for _ in 0..2 {
            let ran = go(&core).unwrap();
            assert!(
                matches!(
                    ran.run.result,
                    Some(RunResult::Done | RunResult::DoneWithIssues)
                ),
                "{mode:?}: {ran:?}"
            );
        }
        let after = [files(&c), files(&d)];
        for (before, after) in before.iter().zip(&after) {
            for (name, text) in before {
                assert!(after.contains_key(name), "{mode:?}: {name} is gone");
                assert!(
                    after.values().any(|other| other == text),
                    "{mode:?}: what was in {name} is gone"
                );
            }
        }
        assert!(after[1].contains_key("file-00.txt"), "{mode:?}: it did run");
    }
}

#[test]
fn picking_a_folder_takes_its_sync_folders_along_and_is_done_once() {
    let old = filled();
    let (path, _) = old.write("backup.json", true, None);
    let new = Device::new();
    let file = new.open(&path, None).unwrap();
    let done = restore(&file, suggested(&file)).unwrap();
    let id = |name: &str| done.to_pick.iter().find(|at| at.name == name).unwrap().id;
    let pick = |id: i64, at: &Path, create: bool| {
        run(new
            .core
            .pick_location_folder(id, at.to_string_lossy().into_owned(), None, create))
    };
    let phone = id("Phone");
    // Nothing opens it, and nobody is told that it is the top of the disk.
    let listed = run(new
        .core
        .list(phone, String::new(), crate::files::ListRequest::default()));
    assert_eq!(code(listed), crate::codes::FOLDER_NOT_PICKED);
    assert_eq!(
        code(pick(phone, Path::new("relative"), false)),
        "location.path.relative"
    );
    assert_eq!(
        code(pick(phone, &new.path("nowhere"), false)),
        "location.folder.missing"
    );
    let root = new.path("phone");
    pick(phone, &root, true).unwrap();
    assert!(root.join("pictures").is_dir());
    let folders = run(new.core.sync_folders(phone)).unwrap();
    assert_eq!(folders[0].path, root.join("pictures").to_string_lossy());
    assert!(!folders[0].waits_to_be_picked);
    assert_eq!(code(pick(phone, &root, true)), "location.folder.picked");
    assert_eq!(
        code(pick(9999, &root, true)),
        code(run(new.core.location(9999)))
    );

    // Two sides of one sync cannot be one inside the other.
    let pair = Device::new();
    let core = Arc::clone(&pair.core);
    let (a, b) = (pair.path("a"), pair.path("b"));
    run(async move {
        let a = core.add_location(device_draft("A", &a, true)).await?.id;
        let b = core.add_location(device_draft("B", &b, true)).await?.id;
        core.add_sync(new_sync_draft("S".into(), a, vec![b], SyncMode::TwoWay))
            .await
    })
    .unwrap();
    let (path, _) = pair.write("pair.json", false, None);
    let other = Device::new();
    let file = other.open(&path, None).unwrap();
    let done = restore(&file, suggested(&file)).unwrap();
    let pick = |id: i64, at: &str| {
        run(other.core.pick_location_folder(
            id,
            other.path(at).to_string_lossy().into_owned(),
            None,
            true,
        ))
    };
    pick(done.to_pick[0].id, "x").unwrap();
    for nested in ["x", "x/inside", ""] {
        assert_eq!(code(pick(done.to_pick[1].id, nested)), "sync.overlap");
    }
    assert!(!other.path("x/inside").exists());
    pick(done.to_pick[1].id, "xy").unwrap();
}

/// An app starts with Ferry's own folder as a location, and may name it
/// with a `/` at its end.
fn with_own_folder(name: &str) -> (Device, i64) {
    let (mut config, dir) = config();
    let documents = PathBuf::from(&config.documents_dir);
    config.documents_dir.push('/');
    let secrets = Arc::new(Store::default());
    let core = start(&config, &secrets);
    let device = Device {
        core,
        secrets,
        config,
        dir,
    };
    let own = run(device
        .core
        .add_location(device_draft(name, &documents, true)))
    .unwrap()
    .id;
    (device, own)
}

#[test]
fn ferrys_own_folder_is_the_one_that_is_here() {
    let (old, own) = with_own_folder("Ferry on the old one");
    let core = Arc::clone(&old.core);
    let away = old.path("away");
    run(async move {
        let photos = core.add_sync_folder(own, "a/photos".into(), true).await?.id;
        let away = core.add_location(device_draft("Away", &away, true)).await?;
        core.add_sync(new_sync_draft(
            "Photos".into(),
            photos,
            vec![away.id],
            SyncMode::TwoWay,
        ))
        .await
    })
    .unwrap();
    let (path, _) = old.write("backup.json", false, None);

    let (new, here) = with_own_folder("Ferry on the new one");
    let file = new.open(&path, None).unwrap();
    let all = contents(&file);
    let item = item_named(&all, BackupItemKind::Location, "Ferry on the old one");
    assert_eq!(item.standing, BackupStanding::Here);
    assert_eq!(item.detail.as_deref(), Some("Ferry"));
    assert!(!item.must_be_picked && !item.suggested);
    let done = restore(&file, suggested(&file)).unwrap();
    let waiting: Vec<_> = done.to_pick.iter().map(|at| at.name.as_str()).collect();
    assert_eq!(waiting, ["Away"]);
    // One location for it, with its own name, and the sync's folder in it.
    let folders = run(new.core.sync_folders(here)).unwrap();
    assert_eq!(folders[0].parent_path.as_deref(), Some("a/photos"));
    assert!(!folders[0].waits_to_be_picked);
    let documents = Path::new(&new.config.documents_dir);
    assert_eq!(Path::new(&folders[0].path), documents.join("a/photos"));
    assert!(documents.join("a/photos").is_dir());
    assert!(!new.core.database().syncs().unwrap()[0].enabled);

    // Where it is no location, it waits like any other folder.
    let without = Device::new();
    let all = contents(&without.open(&path, None).unwrap());
    let item = item_named(&all, BackupItemKind::Location, "Ferry on the old one");
    assert!(item.must_be_picked && item.suggested);
}

#[test]
fn a_passphrase_is_asked_for_checked_and_kept() {
    let old = filled();
    let (path, written) = old.write("backup.json.age", true, Some(PASSPHRASE));
    assert!(written.encrypted);
    let bytes = std::fs::read(&path).unwrap();
    assert!(ferry_backup::is_encrypted(&bytes));
    let new = Device::new();
    assert_eq!(code(new.open(&path, None)), "backup.passphrase.needed");
    assert_eq!(
        code(new.open(&path, Some("other"))),
        "backup.passphrase.wrong"
    );
    assert!(contents(&new.open(&path, Some(PASSPHRASE)).unwrap()).encrypted);

    // One that is kept opens it, and writes the next.
    assert!(!run(new.core.has_backup_passphrase()).unwrap());
    let keep = |text: &str| run(new.core.keep_backup_passphrase(Some(text.to_owned())));
    assert_eq!(code(keep("")), "backup.passphrase.empty");
    keep("another one").unwrap();
    assert_eq!(code(new.open(&path, None)), "backup.passphrase.needed");
    keep(PASSPHRASE).unwrap();
    assert!(run(new.core.has_backup_passphrase()).unwrap());
    new.open(&path, None).unwrap();
    // It is not part of what is backed up.
    let (plain, _) = new.write("plain.json", true, None);
    assert!(!std::fs::read_to_string(plain).unwrap().contains(PASSPHRASE));
    run(new.core.keep_backup_passphrase(None)).unwrap();
    let options = BackupOptions {
        include_secrets: false,
        passphrase: BackupPassphrase::Kept,
    };
    let to = new.path("kept.age").to_string_lossy().into_owned();
    assert_eq!(
        code(run(new.core.write_backup(to, options))),
        "backup.passphrase.none-kept"
    );
}

#[test]
fn a_file_is_there_whole_and_for_its_owner_only() {
    let device = Device::new();
    let folder = device.path("copies");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("b.json"), "what was there").unwrap();
    device.write("copies/b.json", true, None);
    let names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["b.json"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(folder.join("b.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let write = |to: &str| {
        let options = BackupOptions {
            include_secrets: false,
            passphrase: BackupPassphrase::None,
        };
        run(device.core.write_backup(to.to_owned(), options))
    };
    assert_eq!(code(write("relative.json")), "backup.path");
    let nowhere = folder.join("none/b.json");
    assert_eq!(code(write(&nowhere.to_string_lossy())), "backup.write");
}

/// A small backup, for the tests that change it.
fn small() -> Setup {
    let made_by = MadeBy {
        version: "1".into(),
        device_name: None,
        device_kind: DeviceKind::Computer,
    };
    Setup::new(1, made_by, true)
}

#[test]
fn a_file_that_is_not_a_backup_or_a_newer_one_says_so() {
    let device = Device::new();
    let open = |text: &str| code(device.open_text("f", text));
    assert_eq!(open(""), "backup.not-a-backup");
    assert_eq!(open("{\"hello\":1}"), "backup.not-a-backup");
    let mut newer = serde_json::to_value(small()).unwrap();
    newer["format"] = json!(2);
    assert_eq!(open(&newer.to_string()), "backup.too-new");
    newer["format"] = json!(1);
    newer["locations"] = json!([{"id": 1, "kind": "device", "name": "x", "path": "../up"}]);
    assert_eq!(open(&newer.to_string()), "backup.damaged");
    let folder = device.dir.path().to_string_lossy().into_owned();
    assert_eq!(code(device.open(&folder, None)), "backup.not-a-backup");
    assert_eq!(
        code(device.open(&device.path("none").to_string_lossy(), None)),
        "backup.read"
    );
    let large = std::fs::File::create(device.path("large")).unwrap();
    large.set_len(ferry_backup::MAX_BYTES as u64 + 1).unwrap();
    assert_eq!(
        code(device.open(&device.path("large").to_string_lossy(), None)),
        "backup.too-large"
    );
}

/// One item that makes no sense does not take the others with it, and
/// cannot be chosen.
#[test]
fn an_item_that_makes_no_sense_is_marked_and_the_rest_comes_back() {
    let old = filled();
    let (path, _) = old.write("backup.json", false, None);
    let good: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut bad = good.clone();
    for connection in bad["connections"].as_array_mut().unwrap() {
        if connection["name"] == "NAS" {
            connection["settings"]["host"] = json!("  ");
        } else if connection["name"] == "Bucket" {
            connection["kind"] = json!("gopher");
        }
    }
    bad["syncs"][1]["triggers"] = json!([{"scheduled": {"every": {"minutes": 1}}}]);
    bad["repositories"][0]["address"] = json!("ssh://git.example/x");
    bad["repositories"][1]["name"] = json!("../../up");
    bad["shares"][0]["name"] = json!("s");
    bad["settings"]["sync.trash_days"] = json!("many");
    bad["settings"]["no.such.setting"] = json!(1);
    bad["settings"]["security.app_lock"] = json!(true);
    bad["favorites"][0]["kind"] = json!("star");
    let new = Device::new();
    let file = new.open_text("bad.json", &bad.to_string()).unwrap();
    let all = contents(&file);
    let why = |kind, name: &str| match &item_named(&all, kind, name).standing {
        BackupStanding::Unusable { code } => code.clone(),
        other => format!("{other:?}"),
    };
    use BackupItemKind as Kind;
    for (kind, name, code) in [
        (Kind::Connection, "NAS", "connection.smb.host.empty"),
        (Kind::Connection, "Bucket", "backup.item.unknown-kind"),
        (Kind::Location, "Media", "backup.item.needs-unusable"),
        (Kind::Sync, "Pictures", "backup.item.needs-unusable"),
        (Kind::Sync, "To the vault", "sync.schedule.too-often"),
        (Kind::Repository, "notes", "git.remote.ssh"),
        (Kind::Repository, "../../up", "git.clone.name"),
        (Kind::Share, "s", "share.name.invalid"),
        (Kind::Setting, "sync.trash_days", "settings.value.type"),
        (Kind::Setting, "no.such.setting", "backup.item.unknown-kind"),
        (
            Kind::Setting,
            "security.app_lock",
            "backup.item.unknown-kind",
        ),
        (Kind::Favorite, "pictures", "backup.item.unknown-kind"),
    ] {
        assert_eq!(why(kind, name), code, "{kind:?} {name}");
    }
    let key = item_named(&all, Kind::Location, "Media").key.clone();
    assert_eq!(code(restore(&file, vec![key])), "backup.item.unusable");
    let chosen = suggested(&file);
    assert!(!chosen.is_empty());
    assert_eq!(
        restore(&file, chosen.clone()).unwrap().added.len(),
        chosen.len()
    );
}

/// Every place of a real backup, one after the other, gets a value that
/// does not belong there. Whatever it is, the file is refused, or what can
/// be used of it comes back whole.
#[test]
fn no_value_anywhere_makes_it_panic_or_come_in_by_half() {
    fn places(value: &Value, at: &str, out: &mut Vec<String>) {
        out.push(at.to_owned());
        match value {
            Value::Array(list) => list
                .iter()
                .enumerate()
                .for_each(|(n, value)| places(value, &format!("{at}/{n}"), out)),
            Value::Object(map) => map.iter().for_each(|(key, value)| {
                places(
                    value,
                    &format!("{at}/{}", key.replace('~', "~0").replace('/', "~1")),
                    out,
                );
            }),
            _ => {}
        }
    }
    let old = filled();
    let (path, _) = old.write("backup.json", true, None);
    let good: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut all = Vec::new();
    places(&good, "", &mut all);
    let (mut refused, mut taken) = (0, 0);
    let device = Device::new();
    for place in all.iter().skip(1) {
        for odd in [
            json!(null),
            json!(4_294_967_295_u32),
            json!(-1),
            json!(""),
            json!("a/b"),
            json!("é\u{202e}\u{7f}"),
            json!([]),
            json!({}),
            json!(1),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(place).unwrap() = odd.clone();
            let what = format!("{place} = {odd}");
            let file = match device.open_text("bad.json", &bad.to_string()) {
                Ok(file) => file,
                Err(error) => {
                    refused += 1;
                    let code = error.detail().code;
                    assert!(
                        ["backup.damaged", "backup.not-a-backup", "backup.too-new"]
                            .contains(&&*code),
                        "{what}: {code}"
                    );
                    continue;
                }
            };
            let keys = suggested(&file);
            let setup = &file.setup;
            // All of it must be something the database takes: tried on one
            // that is thrown away.
            taken += 1;
            let look = device.core.shared.look_at(setup).unwrap();
            assert_eq!(look.items.len() as u32, count(setup), "{what}");
            if taken % 3 == 0 {
                let empty = Device::new();
                let path = device.path("bad.json").to_string_lossy().into_owned();
                let file = empty.open(&path, None).unwrap();
                let added = restore(&file, keys.clone())
                    .unwrap_or_else(|error| panic!("{what}: {error:?}"))
                    .added;
                assert_eq!(added.len(), keys.len(), "{what}");
                assert!(empty.core.database().integrity_check().unwrap().is_ok());
            }
        }
    }
    assert!(
        refused > 300 && taken > 300,
        "{refused} refused, {taken} taken"
    );
}

/// A chain of vaults in vaults, as deep as a file may have it.
#[test]
fn vaults_in_vaults_without_end_are_no_way_out_of_the_stack() {
    let mut setup = small();
    let location = |id, vault| ferry_backup::Location {
        id,
        kind: if vault == 0 { "device" } else { "vault" }.into(),
        name: format!("L{id}"),
        connection: None,
        vault: (vault != 0).then_some(vault),
        path: None,
        was: None,
        origin: None,
        parent: None,
        parent_path: None,
    };
    let deep = 9_000;
    setup.locations = (1..=deep).rev().map(|n| location(n, n - 1)).collect();
    setup.vaults = (1..deep)
        .map(|n| ferry_backup::Vault {
            id: n,
            name: format!("V{n}"),
            location: n,
            lock_after_secs: None,
            keep_password: true,
            unattended: true,
            password: Some(Secret::new(format!("{MARK}{n}"))),
        })
        .collect();
    let device = Device::new();
    let text = serde_json::to_string(&setup).unwrap();
    let file = device.open_text("deep.json", &text).unwrap();
    let all = contents(&file);
    assert_eq!(all.items.len(), deep as usize);
    assert!(
        all.items
            .iter()
            .all(|item| item.standing == BackupStanding::New)
    );
}

#[test]
fn a_copy_is_due_when_something_changed_and_at_most_once_a_day() {
    let device = filled();
    let core = &device.core;
    let status = || run(core.backup_status()).unwrap();
    let first = status();
    assert!(first.changed && first.due && first.last_ms.is_none());
    assert_eq!(status().fingerprint, first.fingerprint);

    let (_, written) = device.write("backup.json", false, None);
    assert_eq!(written.fingerprint, first.fingerprint);
    run(core.note_backup_failed("backup.write".into())).unwrap();
    let failed = status();
    assert_eq!(failed.failed_code.as_deref(), Some("backup.write"));
    assert!(failed.due);
    run(core.note_backup_made(written.fingerprint)).unwrap();
    let made = status();
    assert!(!made.changed && !made.due && made.failed_ms.is_none());

    // A change counts, a password that was replaced too. It is not due
    // before the day is over.
    let connection = core.database().connections().unwrap().remove(0);
    std::thread::sleep(std::time::Duration::from_millis(5));
    run(core.update_connection(
        connection.id.0,
        ConnectionDraft {
            name: connection.name.clone(),
            settings: crate::backends::settings_of(&connection).unwrap(),
            secret: Some(format!("{MARK}new")),
            account_id: None,
        },
    ))
    .unwrap();
    let changed = status();
    assert!(changed.changed && !changed.due);
    let day = 24 * 60 * 60 * 1000;
    for off in [-day, day] {
        let last = json!({"fingerprint": "x", "made_ms": crate::convert::now_ms() + off});
        core.database()
            .set_meta("backup.last", &last.to_string())
            .unwrap();
        assert!(status().due, "{off}");
    }

    // Recents and runs are no part of it.
    let before = status().fingerprint;
    core.database().set_meta("something", "else").unwrap();
    assert_eq!(status().fingerprint, before);
}

#[test]
fn a_copy_has_a_name_of_its_own_and_only_the_old_ones_of_this_device_go() {
    let device = filled();
    let name = run(device.core.backup_file_name(true)).unwrap();
    assert!(name.starts_with("ferry-backup-anna"), "{name}");
    assert!(name.ends_with(".json.age"));
    let plain = run(device.core.backup_file_name(false)).unwrap();
    assert!(plain.ends_with(".json"));
    let other = Device::new();
    let theirs = run(other.core.backup_file_name(true)).unwrap();
    let names = vec![name.clone(), theirs, "holiday.jpg".to_owned()];
    assert!(
        run(device.core.old_backups(names.clone(), 1))
            .unwrap()
            .is_empty()
    );
    // The installation's own ID is in neither the name nor the file.
    let (path, _) = device.write("backup.json", false, None);
    let id = device.core.database().device_id().unwrap().to_string();
    assert!(!name.contains(&id));
    assert!(!std::fs::read_to_string(path).unwrap().contains(&id));
}

#[test]
fn a_secret_of_a_backup_is_in_no_log_and_no_debug_output() {
    let old = filled();
    let (path, written) = old.write("backup.json", true, None);
    let new = Device::new();
    let file = new.open(&path, None).unwrap();
    let all = contents(&file);
    let done = restore(&file, suggested(&file)).unwrap();
    let options = BackupOptions {
        include_secrets: true,
        passphrase: BackupPassphrase::Given {
            passphrase: format!("{MARK}passphrase"),
        },
    };
    let shown = format!("{file:?} {all:?} {done:?} {written:?} {options:?}");
    assert!(!shown.contains(MARK));
    crate::log::warn(&new.core.shared, "test", &format!("{MARK}NAS"));
    for device in [&old, &new] {
        for (name, text) in files(Path::new(&device.config.support_dir)) {
            assert!(!text.contains(MARK), "{name}");
        }
    }
}

/// A phone takes a computer's backup as it takes another phone's. The setup
/// file in it says nothing to a phone, and the value that keeps a computer
/// from locking vaults is not in it.
#[test]
fn a_backup_of_a_computer_is_one_like_any_other() {
    let old = filled();
    let core = Arc::clone(&old.core);
    let path = old.path("computer.json").to_string_lossy().into_owned();
    let to = path.clone();
    run(async move {
        let lock = "security.vault_lock_after_secs".to_owned();
        core.set_setting_int(lock, 0).await?;
        let options = BackupOptions {
            include_secrets: false,
            passphrase: BackupPassphrase::None,
        };
        let file = "version = 1\n[sync.More]\n".to_owned();
        core.write_backup_of_computer(to, options, file).await
    })
    .unwrap();
    let (plain, _) = old.write("plain.json", false, None);

    let new = Device::new();
    let file = new.open(&path, None).unwrap();
    assert_eq!(file.setup_file(), Some("version = 1\n[sync.More]\n"));
    let other = new.open(&plain, None).unwrap();
    assert_eq!(other.setup_file(), None);
    let lock = |contents: &BackupContents| {
        contents
            .items
            .iter()
            .any(|item| item.name == "security.vault_lock_after_secs")
    };
    let (of_computer, of_phone) = (contents(&file), contents(&other));
    assert!(lock(&of_phone) && !lock(&of_computer));
    assert_eq!(of_computer.items.len() + 1, of_phone.items.len());

    let done = restore(&file, suggested(&file)).unwrap();
    assert!(!done.sync_ids.is_empty() && !done.to_pick.is_empty());
    for sync in new.core.database().syncs().unwrap() {
        assert!(!sync.enabled, "{}", sync.name);
    }
    // What is here now is known by the name it has in the file.
    let here = run(Arc::clone(&file).places_here()).unwrap();
    for (kind, name) in [
        (BackupItemKind::Connection, "NAS"),
        (BackupItemKind::Location, "Phone"),
    ] {
        assert!(
            here.iter()
                .any(|(k, n, _)| (*k, n.as_str()) == (kind, name))
        );
    }
}

#[test]
fn the_plain_started_core_has_nothing_to_back_up_but_says_so_well() {
    let (core, dir) = started();
    let path = dir.path().join("b.json").to_string_lossy().into_owned();
    let options = BackupOptions {
        include_secrets: true,
        passphrase: BackupPassphrase::None,
    };
    let written = run(core.write_backup(path.clone(), options)).unwrap();
    assert_eq!((written.items, written.asked_for.len()), (0, 0));
    let file = run(core.open_backup(path, None)).unwrap();
    assert!(contents(&file).items.is_empty());
    assert!(restore(&file, Vec::new()).unwrap().added.is_empty());
}
