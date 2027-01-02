//! `ferry vault`: create, add, unlock, lock and inspect Cryptomator
//! vaults (SPEC §10).
//!
//! A vault is a folder in some location, holding files in Cryptomator's
//! vault format 8. Once created or added it is a location like any other:
//! `ferry ls Papers:`, `ferry put`, `ferry cp`, and a sync's hub or target.
//!
//! **A password is never an argument.** It comes from the terminal with
//! the echo off, from `FERRY_VAULT_PASSWORD`, or from standard input with
//! `--password-stdin`.

use std::sync::Arc;

use ferry_config::{Kind, Place};
use ferry_ffi::{
    ErrorKind, FerryError, LocationDraft, LocationKind, LocationRecord, NoticeLevel, VaultCipher,
    VaultCreateRequest, VaultDetection, VaultNotice, VaultSettings, VaultStatus, vault_notices,
};
use serde::Serialize;

use crate::app::{App, Target, join};
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

const IN: Flag = Flag::value(
    "in",
    "FOLDER",
    "the folder that holds, or will hold, the encrypted files, as ~/folder, \
     CONNECTION:folder or LOCATION[:folder]",
);
const KEEP: Flag = Flag::switch(
    "keep",
    "keep the password in the secret store: no command asks for it, and syncs open the vault \
     by themselves",
);
const UNATTENDED: Flag = Flag::switch(
    "unattended",
    "goes with --keep, which means the same without it",
);
const LOCK_AFTER: Flag = Flag::value(
    "lock-after",
    "SECONDS",
    "lock after this long idle; 0 never locks for idleness",
);

const CREATE: &[Flag] = &[
    IN,
    Flag::value(
        "cipher",
        "CIPHER",
        "gcm (the default: AES-GCM) or ctr-hmac (AES-CTR with HMAC, for old readers)",
    ),
    KEEP,
    UNATTENDED,
    LOCK_AFTER,
];
const ADD: &[Flag] = &[IN];
const UNLOCK: &[Flag] = &[KEEP, UNATTENDED];
const LOCK: &[Flag] = &[Flag::switch("all", "every vault")];
const SET: &[Flag] = &[
    Flag::value("name", "NAME", "a new name"),
    LOCK_AFTER,
    Flag::switch("forget", "stop keeping the password"),
    KEEP,
    UNATTENDED,
];

pub(crate) const COMMAND: Command = Command {
    name: "vault",
    summary: "create, unlock, lock and inspect Cryptomator vaults",
    about: "A vault keeps a folder encrypted wherever it is stored: names, sizes (nearly) and\n\
            content. Ferry reads and writes Cryptomator's vault format 8, so the vault opens\n\
            in Cryptomator's own apps, and theirs open here.\n\n\
            Once created or added, the vault is a location under its own name:\n  \
            ferry vault create Papers --in NAS:vaults/papers\n  \
            ferry put tax-return.pdf Papers:2026/\n  \
            ferry ls -l Papers:2026\n\n\
            A command that looks inside a vault unlocks it: with the password ferry was\n\
            asked to keep ('vault unlock NAME --keep'), or by asking, and it locks when the\n\
            command ends. With the daemon running, 'vault unlock NAME' opens it until\n\
            'vault lock NAME' or the end of the daemon, and its syncs run meanwhile.\n\n\
            CAUTION: Ferry's vault code is written from Cryptomator's published format and\n\
            has not been audited. Keep a second copy of anything you cannot lose. 'ferry\n\
            vault notices' has this and what the format does and does not hide.",
    actions: &[
        action!(
            "create",
            "<name> --in <location>[:<path>]",
            "create a new, empty vault in a folder, and unlock it",
            CREATE,
            create
        ),
        action!(
            "add",
            "<name> --in <location>[:<path>]",
            "add a vault that already exists, made here or by Cryptomator",
            ADD,
            add
        ),
        action!(
            "detect",
            "<location>[:<path>]",
            "say whether a folder is a vault's encrypted files, without a password",
            &[],
            detect
        ),
        action!("list", "", "list the vaults", &[], list),
        action!("info", "<vault>", "show one vault", &[], info),
        action!(
            "unlock",
            "<vault>",
            "open a vault until it is locked or the daemon stops; with --keep, from now on",
            UNLOCK,
            unlock
        ),
        action!(
            "lock",
            "<vault> | --all",
            "lock a vault and stop keeping its password, so the next command asks again",
            LOCK,
            lock
        ),
        action!(
            "set",
            "<vault>",
            "rename a vault, or change when it locks and what is kept",
            SET,
            set
        ),
        action!(
            "remove",
            "<vault>",
            "remove a vault from ferry; no file is touched",
            &[],
            remove
        ),
        action!(
            "notices",
            "",
            "what to know before trusting a vault with something",
            &[],
            notices
        ),
    ],
};

/// What the vault commands print with `--json`.
#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    status: VaultStatus,
    /// The location that holds the encrypted files.
    storage: Option<LocationRecord>,
    /// What to tell the user. Present when something was created.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notices: Vec<VaultNotice>,
}

const fn cipher_name(cipher: VaultCipher) -> &'static str {
    match cipher {
        VaultCipher::AesGcm => "AES-GCM (gcm)",
        VaultCipher::AesCtrHmac => "AES-CTR with HMAC (ctr-hmac)",
    }
}

fn lock_after(seconds: u32) -> String {
    if seconds == 0 {
        "never for idleness".to_owned()
    } else {
        format!("after {seconds} s idle")
    }
}

fn describe(shown: &Shown) -> String {
    let status = &shown.status;
    let vault = &status.vault;
    let mut text = format!("vault     {} (#{})\n", vault.name, vault.id);
    text.push_str(&format!(
        "state     {}\n",
        if status.skipping_unreadable {
            "unlocked, skipping damaged files: no sync runs through it"
        } else if status.unlocked {
            "unlocked"
        } else {
            "locked"
        }
    ));
    if let Some(storage) = &shown.storage {
        text.push_str(&format!("stored in {} (#{})\n", storage.name, storage.id));
    }
    if vault.location_id.is_some() {
        text.push_str(&format!("use as    {}:\n", vault.name));
    }
    if let Some(cipher) = status.cipher {
        text.push_str(&format!("cipher    {}\n", cipher_name(cipher)));
    }
    if let Some(uuid) = &status.vault_uuid {
        text.push_str(&format!("vault id  {uuid}\n"));
    }
    text.push_str(&format!(
        "locks     {}\n",
        lock_after(status.lock_after_secs)
    ));
    text.push_str(&format!(
        "password  {}\n",
        if vault.keep_password {
            "kept; syncs open it by themselves"
        } else if status.unlocked {
            "not kept: open until it is locked or the daemon stops"
        } else {
            "not kept: asked for each time"
        }
    ));
    for notice in &shown.notices {
        text.push_str(&format!("\n{}: {}\n", notice.title, notice.text));
    }
    text
}

async fn shown(
    app: &App,
    status: VaultStatus,
    notices: Vec<VaultNotice>,
) -> Result<Shown, Failure> {
    let core = app.core().await?;
    let storage = core.location(status.vault.storage_location_id).await.ok();
    Ok(Shown {
        status,
        storage,
        notices,
    })
}

fn caution() -> Vec<VaultNotice> {
    vault_notices()
        .into_iter()
        .filter(|notice| notice.level == NoticeLevel::Caution)
        .collect()
}

fn lock_after_flag(args: &Args) -> Result<Option<u32>, Failure> {
    args.number::<u32>("lock-after")
}

fn keeps(args: &Args) -> Result<bool, Failure> {
    let keep = args.has("keep");
    if args.has("unattended") && !keep {
        return Err(Failure::usage(
            "--unattended needs --keep: a vault cannot unlock itself without its password",
        ));
    }
    Ok(keep)
}

/// The location a vault's files are in: the one named, or a new location
/// for a folder inside it.
async fn storage(app: &App, text: &str, create: bool) -> Result<LocationRecord, Failure> {
    if let Some(location) = super::sync::folder_side(app, text, create).await? {
        return Ok(location);
    }
    let target: Target = app.target(text).await?;
    if target.location.kind == LocationKind::Vault {
        return Err(Failure::new(
            ErrorKind::Unsupported,
            "cli.vault.in-vault",
            "a vault inside a vault is not supported",
        ));
    }
    if target.path.is_empty() {
        return Ok(target.location);
    }
    let core = app.core().await?;
    if create {
        core.create_folder(target.location.id, target.path.clone())
            .await?;
    } else {
        core.stat(target.location.id, target.path.clone()).await?;
    }
    // A location for that folder, so the vault has one to live in. One
    // that is already there for the same folder is used again.
    let path = match target.location.kind {
        LocationKind::Remote => join(target.location.path.trim_matches('/'), &target.path),
        _ => format!(
            "{}/{}",
            target.location.path.trim_end_matches('/'),
            target.path
        ),
    };
    let existing = core.locations().await?.into_iter().find(|location| {
        location.connection_id == target.location.connection_id
            && location.kind == target.location.kind
            && location.path.trim_matches('/') == path.trim_matches('/')
    });
    if let Some(location) = existing {
        return Ok(location);
    }
    let name = match target.location.connection_id {
        Some(id) => {
            let connections = core.connections().await?;
            let connection = connections.iter().find(|connection| connection.id == id);
            let connection = connection.map_or("", |connection| connection.name.as_str());
            format!("{connection}:{path}")
        }
        None => Place::here(&path).write(&app.setup.place().home),
    };
    let draft = LocationDraft {
        name,
        connection_id: target.location.connection_id,
        path,
        bookmark: None,
        create_folder: false,
        probe: true,
    };
    Ok(core.add_location(draft).await?)
}

async fn create(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<name>")?;
    args.done()?;
    let place = args.required("in")?.to_owned();
    let cipher = match args.value("cipher") {
        None | Some("gcm") => VaultCipher::AesGcm,
        Some("ctr-hmac") => VaultCipher::AesCtrHmac,
        Some(other) => {
            return Err(Failure::usage(format!("--cipher {other}: gcm or ctr-hmac")));
        }
    };
    let keep_password = keeps(&args)?;
    let lock_after_secs = lock_after_flag(&args)?;
    let core = app.core().await?;
    app.is_free(Kind::Vault, &name).await?;
    let storage = storage(&app, &place, true).await?;
    // Look before asking for a password that could not be used.
    match core.detect_vault(storage.id).await? {
        VaultDetection::NotAVault => {}
        _ => {
            return Err(FerryError::new(ErrorKind::Conflict, "vault.exists")
                .with_message(format!(
                    "{place} is already a vault: add it with 'ferry vault add'"
                ))
                .into());
        }
    }
    let password = app.vault_password(&name, true)?;
    if password.is_empty() {
        return Err(Failure::usage("a vault needs a password"));
    }
    let request = VaultCreateRequest {
        location_id: storage.id,
        name,
        password: password.as_str().to_owned(),
        cipher,
        keep_password,
        unattended: keep_password,
        lock_after_secs,
    };
    let change = app.changes_setup().await?;
    let status = core.create_vault(request).await?;
    app.record(change).await?;
    app.uses_vault(status.vault.id).await;
    let result = shown(&app, status, caution()).await?;
    app.out.result(&result, |result| {
        format!("created and unlocked\n{}", describe(result))
    });
    Ok(())
}

async fn add(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<name>")?;
    args.done()?;
    let place = args.required("in")?.to_owned();
    let core = app.core().await?;
    app.is_free(Kind::Vault, &name).await?;
    let storage = storage(&app, &place, false).await?;
    let change = app.changes_setup().await?;
    let status = core.add_vault(storage.id, name).await?;
    app.record(change).await?;
    let result = shown(&app, status, Vec::new()).await?;
    app.out
        .result(&result, |result| format!("added\n{}", describe(result)));
    Ok(())
}

/// What `ferry vault detect --json` prints.
#[derive(Serialize)]
struct Detected {
    location_id: i64,
    path: String,
    holds: VaultDetection,
    /// Whether ferry can open what is there.
    supported: bool,
}

async fn detect(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let text = args.next("<location>[:<path>]")?;
    args.done()?;
    let target = app.target(&text).await?;
    let core = app.core().await?;
    // The check is of a location's root, so a folder inside one is looked
    // at directly: the two files that mark a vault (SPEC §10.1).
    let holds = if target.path.is_empty() {
        core.detect_vault(target.location.id).await?
    } else {
        let there = |name: &'static str| {
            let core = Arc::clone(&core);
            let path = target.child(name);
            let location = target.location.id;
            async move {
                match core.stat(location, path).await {
                    Ok(_) => Ok(true),
                    Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
                    Err(error) => Err(error),
                }
            }
        };
        if there("vault.cryptomator").await? {
            VaultDetection::Cryptomator
        } else if there("vault.uvf").await? {
            VaultDetection::Uvf
        } else if there("masterkey.cryptomator").await? {
            VaultDetection::Legacy
        } else {
            VaultDetection::NotAVault
        }
    };
    let detected = Detected {
        location_id: target.location.id,
        path: target.path.clone(),
        holds,
        supported: holds == VaultDetection::Cryptomator,
    };
    app.out.result(&detected, |detected| {
        match detected.holds {
            VaultDetection::Cryptomator => {
                "a Cryptomator vault (format 8): add it with 'ferry vault add'"
            }
            VaultDetection::Legacy => {
                "a Cryptomator vault in an older format, which ferry does not read: \
                 migrate it with Cryptomator first"
            }
            VaultDetection::Uvf => {
                "a vault in the Unified Vault Format, which ferry does not read yet"
            }
            VaultDetection::NotAVault => "not a vault",
        }
        .to_owned()
    });
    Ok(())
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let vaults = core.vaults().await?;
    let locations = core.locations().await?;
    app.out.result(&vaults, |vaults| {
        if vaults.is_empty() {
            return "no vaults yet: 'ferry vault create NAME --in LOCATION'".to_owned();
        }
        let rows: Vec<Vec<String>> = vaults
            .iter()
            .map(|status| {
                let stored = locations
                    .iter()
                    .find(|location| location.id == status.vault.storage_location_id)
                    .map(|location| location.name.clone())
                    .unwrap_or_default();
                vec![
                    status.vault.id.to_string(),
                    status.vault.name.clone(),
                    stored,
                    if status.vault.keep_password {
                        "kept"
                    } else if status.unlocked {
                        "asked for, open now"
                    } else {
                        "asked for"
                    }
                    .to_owned(),
                    lock_after(status.lock_after_secs),
                ]
            })
            .collect();
        out::table(&["ID>", "NAME", "STORED IN", "PASSWORD", "LOCKS"], &rows)
    });
    Ok(())
}

async fn info(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let status = app.vault(&args.next("<vault>")?).await?;
    args.done()?;
    let result = shown(&app, status, Vec::new()).await?;
    app.out.result(&result, describe);
    Ok(())
}

async fn unlock(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let found = app.vault(&args.next("<vault>")?).await?;
    args.done()?;
    let keep = keeps(&args)?;
    let core = app.core().await?;
    let id = found.vault.id;
    let mut stays = false;
    // With a kept password and nothing to change, this is only a check
    // that it still opens the vault.
    let mut status = if found.vault.keep_password && !keep {
        app.unlock(id).await?
    } else {
        let password = app.vault_password(&found.vault.name, false)?;
        app.uses_vault(id).await;
        let status = core
            .unlock_vault(id, Some(password.as_str().to_owned()), false)
            .await?;
        if keep {
            let settings = VaultSettings {
                name: status.vault.name.clone(),
                lock_after_secs: status.vault.lock_after_secs,
                keep_password: true,
                unattended: true,
            };
            let change = app.changes_setup().await?;
            let status = core
                .update_vault(id, settings, Some(password.as_str().to_owned()))
                .await?;
            app.record(change).await?;
            status
        } else {
            stays = app.holds_vault(id, password.as_str());
            status
        }
    };
    if !status.unlocked {
        status = core.vault(id).await?;
    }
    // What waited in the setup file for the vault to be open can go on.
    let name = &status.vault.name;
    let held = app.setup.held();
    if held.iter().any(|held| held.vault.as_ref() == Some(name)) {
        app.setup.follow(&core, true).await?;
    }
    let kept = status.vault.keep_password;
    let result = shown(&app, status, Vec::new()).await?;
    app.out.result(&result, |result| {
        let mut text = format!("the password opens \"{}\"\n", result.status.vault.name);
        text.push_str(if kept {
            "it is kept in the secret store: no command asks for it, and syncs open the vault\n"
        } else if stays {
            "the vault stays open until 'ferry vault lock' or until the daemon stops\n"
        } else {
            "it is not kept: each command that looks inside will ask (--keep changes that)\n"
        });
        text
    });
    Ok(())
}

/// What `ferry vault lock --json` prints.
#[derive(Serialize)]
struct Locked {
    /// The vaults whose kept password was forgotten.
    forgotten: Vec<String>,
}

async fn lock(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let core = app.core().await?;
    let which = if args.has("all") {
        args.done()?;
        core.vaults().await?
    } else {
        let one = app.vault(&args.next("<vault> or --all")?).await?;
        args.done()?;
        vec![one]
    };
    let mut forgotten = Vec::new();
    for status in which {
        if status.vault.keep_password {
            let settings = VaultSettings {
                name: status.vault.name.clone(),
                lock_after_secs: status.vault.lock_after_secs,
                keep_password: false,
                unattended: false,
            };
            let change = app.changes_setup().await?;
            core.update_vault(status.vault.id, settings, None).await?;
            app.record(change).await?;
            forgotten.push(status.vault.name.clone());
        }
        core.lock_vault(status.vault.id)?;
    }
    app.out.result(&Locked { forgotten }, |locked| {
        if locked.forgotten.is_empty() {
            "locked; no password was being kept".to_owned()
        } else {
            format!(
                "locked; the password is no longer kept for: {}",
                locked.forgotten.join(", ")
            )
        }
    });
    Ok(())
}

async fn set(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let found = app.vault(&args.next("<vault>")?).await?;
    args.done()?;
    let keep = keeps(&args)?;
    if keep && args.has("forget") {
        return Err(Failure::usage("--keep and --forget cannot both be given"));
    }
    let core = app.core().await?;
    let vault = &found.vault;
    let mut settings = VaultSettings {
        name: args.value("name").unwrap_or(&vault.name).to_owned(),
        lock_after_secs: lock_after_flag(&args)?.or(vault.lock_after_secs),
        keep_password: vault.keep_password,
        unattended: vault.unattended,
    };
    let mut password = None;
    if args.has("forget") {
        settings.keep_password = false;
        settings.unattended = false;
    } else if keep {
        settings.keep_password = true;
        settings.unattended = true;
        if !vault.keep_password {
            password = Some(app.vault_password(&vault.name, false)?);
        }
    }
    if settings.name != vault.name {
        app.is_free(Kind::Vault, &settings.name).await?;
    }
    app.uses_vault(vault.id).await;
    let change = app.changes_setup().await?;
    let status = core
        .update_vault(
            vault.id,
            settings,
            password.map(|password| password.as_str().to_owned()),
        )
        .await?;
    app.record(change).await?;
    let result = shown(&app, status, Vec::new()).await?;
    app.out.result(&result, describe);
    Ok(())
}

async fn remove(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.next("<vault>")?;
    args.done()?;
    if app.removes_waiting(Kind::Vault, &name).await? {
        return Ok(());
    }
    let found = app.vault(&name).await?;
    let core = app.core().await?;
    let change = app.changes_setup().await?;
    change.may_remove(Kind::Vault, &found.vault.name)?;
    core.remove_vault(found.vault.id).await?;
    app.record(change).await?;
    app.out.result(&found.vault, |vault| {
        format!(
            "removed \"{}\" from ferry; its files were not touched",
            vault.name
        )
    });
    Ok(())
}

async fn notices(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    app.out.result(&vault_notices(), |notices| {
        notices
            .iter()
            .map(|notice| {
                let mark = match notice.level {
                    NoticeLevel::Caution => "CAUTION",
                    NoticeLevel::Information => "note",
                };
                format!("{mark}: {}\n  {}\n\n", notice.title, notice.text)
            })
            .collect::<String>()
            .trim_end()
            .to_owned()
    });
    Ok(())
}
