//! `ferry config export` and `import`: everything that was set up, written
//! to one file and brought back from one (SPEC §13, SPEC §24.6).
//!
//! **A passphrase is never an argument.** It comes from the terminal with
//! the echo off, from `FERRY_BACKUP_PASSPHRASE`, or from standard input
//! with `--password-stdin`.

use std::sync::Arc;

use ferry_config::{Carried, Held, Kind, Names, Place, Setup};
use ferry_ffi::{
    BackupAsked, BackupAskedKind, BackupContents, BackupFile, BackupItem, BackupItemKind,
    BackupOptions, BackupPassphrase, BackupRestored, BackupStanding, BackupWritten, ErrorKind,
    RestoredRepository,
};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::out;
use crate::prompt::{self, Secret, Source};

pub(super) const EXPORT: &[Flag] = &[
    Flag::switch(
        "with-secrets",
        "passwords, sign-ins, SSH keys and kept vault passwords too",
    ),
    Flag::switch(
        "no-passphrase",
        "do not encrypt the file: anyone who can open it can read it",
    ),
];
pub(super) const IMPORT: &[Flag] = &[
    Flag::switch("yes", "add everything that is new"),
    Flag::value(
        "only",
        "KEYS",
        "add these items, by the keys the list shows, comma-separated, and what they need",
    ),
];

/// The full path of a file named on the command line.
fn file(app: &App, given: &str) -> Result<String, Failure> {
    Ok(app.at(given)?.to_string_lossy().into_owned())
}

const ENV: &str = "FERRY_BACKUP_PASSPHRASE";

fn passphrase(app: &App, new: bool) -> Result<Secret, Failure> {
    prompt::secret(
        app,
        Source {
            env: ENV,
            question: if new {
                "A passphrase for the file"
            } else {
                "The passphrase of the file"
            },
            confirm: new,
        },
    )
}

const fn asked_word(kind: BackupAskedKind) -> &'static str {
    match kind {
        BackupAskedKind::Password => "password",
        BackupAskedKind::SshKey => "SSH key",
        BackupAskedKind::SignIn => "sign-in",
        BackupAskedKind::VaultPassword => "vault password",
        BackupAskedKind::SharePassword => "web share password or link",
        BackupAskedKind::Token => "repository token",
    }
}

fn asked_lines(head: &str, asked: &[BackupAsked]) -> String {
    if asked.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = asked
        .iter()
        .map(|asked| format!("  {}: {}\n", asked_word(asked.kind), asked.name))
        .collect();
    format!("{head}\n{}", lines.concat())
}

pub(super) async fn export(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let file = file(&app, &args.next("<file>")?)?;
    args.done()?;
    let include_secrets = args.has("with-secrets");
    let protection = if args.has("no-passphrase") {
        BackupPassphrase::None
    } else {
        BackupPassphrase::Given {
            passphrase: passphrase(&app, true)?.to_string(),
        }
    };
    let options = BackupOptions {
        include_secrets,
        passphrase: protection,
    };
    // What the person wrote into the setup file is in it too. With a mistake
    // in the file, the last good one.
    let core = app.core().await?;
    if let Err(error) = app.setup.follow(&core, false).await {
        app.out.note(&Failure::from(error).plainly());
    }
    let setup_file = app.setup.to_carry()?.unwrap_or_default();
    let written = core
        .write_backup_of_computer(file, options, setup_file)
        .await?;
    if !written.encrypted {
        app.out.note(if include_secrets {
            "The file is not encrypted. Anyone who can open it can use the passwords in it."
        } else {
            "The file is not encrypted. Anyone who can open it can read your setup."
        });
    }
    app.out.result(&written, |written: &BackupWritten| {
        format!(
            "{} written to {}\n{}",
            items(written.items as usize),
            written.path,
            asked_lines("not in the file, and asked for later:", &written.asked_for)
        )
    });
    Ok(())
}

fn items(count: usize) -> String {
    if count == 1 {
        "1 item".to_owned()
    } else {
        format!("{count} items")
    }
}

const fn kind_word(kind: BackupItemKind) -> &'static str {
    match kind {
        BackupItemKind::GoogleClientId => "Google client ID",
        BackupItemKind::Account => "account",
        BackupItemKind::Connection => "connection",
        BackupItemKind::Location => "location",
        BackupItemKind::Vault => "vault",
        BackupItemKind::Sync => "sync",
        BackupItemKind::Favorite => "favorite",
        BackupItemKind::Share => "web share",
        BackupItemKind::Repository => "repository",
        BackupItemKind::Setting => "setting",
    }
}

fn standing_word(standing: &BackupStanding) -> String {
    match standing {
        BackupStanding::New => "new".to_owned(),
        BackupStanding::Here => "here already".to_owned(),
        BackupStanding::Different => "has another value here".to_owned(),
        BackupStanding::Unusable { code } => format!("cannot be used: {code}"),
    }
}

fn remark(item: &BackupItem) -> String {
    let mut parts = vec![standing_word(&item.standing)];
    if let Some(name) = &item.new_name {
        parts.push(format!("will be called \"{name}\""));
    }
    if let Some(asks) = item.asks {
        parts.push(format!("will ask for its {}", asked_word(asks)));
    }
    if item.must_be_picked {
        parts.push("its folder must be picked".to_owned());
    }
    parts.join(", ")
}

/// What a file says is a stranger's text: nothing in it may move the
/// cursor, color the terminal or turn the line around.
fn plain(text: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars().map(|c| if odd(c) { ' ' } else { c }).collect()
}

fn describe(shown: &Shown) -> String {
    let contents = &shown.contents;
    let mut text = format!(
        "made      {} UTC, by ferry {}{}\nsecrets   {}\n\n",
        out::time(contents.made_ms),
        plain(&contents.made_with),
        contents
            .made_on
            .as_deref()
            .map(|name| format!(" on {}", plain(name)))
            .unwrap_or_default(),
        if contents.with_secrets { "yes" } else { "no" },
    );
    let mut rows: Vec<Vec<String>> = contents
        .items
        .iter()
        .map(|item| {
            vec![
                plain(&item.key),
                kind_word(item.kind).to_owned(),
                plain(&item.name),
                plain(item.detail.as_deref().unwrap_or_default()),
                plain(&remark(item)),
            ]
        })
        .collect();
    rows.extend(shown.setup_file.iter().map(|extra| {
        vec![
            extra.key.clone(),
            extra.kind.word().to_owned(),
            plain(&extra.name),
            "in its setup file".to_owned(),
            standing_word(&extra.standing),
        ]
    }));
    text.push_str(&out::table(&["KEY", "KIND", "NAME", "WHAT", "HERE"], &rows));
    text
}

/// An entry of the setup file that came along, and that the backup's own
/// items do not have.
#[derive(Debug, Clone, Serialize)]
struct Extra {
    key: String,
    kind: Kind,
    name: String,
    standing: BackupStanding,
    suggested: bool,
}

/// What `import` prints when it only looks.
#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    contents: BackupContents,
    /// More from the setup file of the computer that made it.
    setup_file: Vec<Extra>,
}

/// A device folder that is here too, and was picked without a question.
#[derive(Serialize)]
struct Picked {
    name: String,
    folder: String,
}

/// An entry of the carried setup file that was left out.
#[derive(Serialize)]
struct Left {
    kind: Kind,
    name: String,
    why: String,
}

/// What `import` prints when it has added something.
#[derive(Serialize)]
struct Brought {
    #[serde(flatten)]
    restored: BackupRestored,
    /// Folders that are here under the same path.
    picked: Vec<Picked>,
    /// What came into the setup file besides.
    setup_file: Vec<(Kind, String)>,
    left: Vec<Left>,
    /// What of the setup file waits for something.
    waits: Vec<Held>,
    /// Repositories that were not cloned here yet.
    repositories: Vec<RestoredRepository>,
}

const fn kind_in_file(kind: BackupItemKind) -> Option<Kind> {
    match kind {
        BackupItemKind::Connection => Some(Kind::Connection),
        BackupItemKind::Location => Some(Kind::Location),
        BackupItemKind::Vault => Some(Kind::Vault),
        BackupItemKind::Sync => Some(Kind::Sync),
        _ => None,
    }
}

/// The repository of a setup file that an item of a backup is: the item has
/// the name of its folder.
fn repository_of<'a>(setup: &'a Setup, folder: &str) -> Option<&'a String> {
    setup
        .repositories
        .iter()
        .find(|(_, repository)| {
            matches!(&repository.folder, Place::Here(path)
                if std::path::Path::new(path).file_name().is_some_and(|name| name == folder))
        })
        .map(|(name, _)| name)
}

/// What of the carried file the items do not have.
fn extras(app: &App, carried: &Carried, items: &[BackupItem]) -> Vec<Extra> {
    let home = &app.setup.place().home;
    let used = app.setup.used().unwrap_or_default();
    let setup = carried.setup();
    let mut extras = Vec::new();
    for kind in Kind::ALL {
        for name in setup.names(kind) {
            let is_item = items.iter().any(|item| match item.kind {
                BackupItemKind::Repository => {
                    kind == Kind::Repository && repository_of(setup, &item.name) == Some(name)
                }
                of => kind_in_file(of) == Some(kind) && item.name == *name,
            });
            if is_item {
                continue;
            }
            let here = carried.is_in(&used, kind, name, home);
            extras.push(Extra {
                key: format!("file:{}", extras.len() + 1),
                kind,
                name: name.clone(),
                standing: if here {
                    BackupStanding::Here
                } else {
                    BackupStanding::New
                },
                suggested: !here,
            });
        }
    }
    extras
}

fn brought(done: &Brought) -> String {
    let restored = &done.restored;
    let count = restored.added.len() + done.setup_file.len();
    let mut text = format!("{} added\n", items(count));
    for (kind, name) in &done.setup_file {
        text.push_str(&format!(
            "  {} \"{}\", from its setup file\n",
            kind.word(),
            plain(name)
        ));
    }
    for left in &done.left {
        text.push_str(&format!(
            "not added: {} \"{}\": {}\n",
            left.kind.word(),
            plain(&left.name),
            plain(&left.why)
        ));
    }
    if !restored.asked_for.is_empty() {
        text.push_str("to be given once:\n");
        for asked in &restored.asked_for {
            let name = plain(&asked.name);
            let how = match asked.kind {
                BackupAskedKind::Password | BackupAskedKind::SshKey => {
                    format!(": 'ferry secrets ask \"{name}\"'")
                }
                BackupAskedKind::VaultPassword => format!(": 'ferry vault unlock \"{name}\"'"),
                BackupAskedKind::SignIn
                | BackupAskedKind::SharePassword
                | BackupAskedKind::Token => String::new(),
            };
            text.push_str(&format!("  {} of {name}{how}\n", asked_word(asked.kind)));
        }
    }
    if !done.picked.is_empty() {
        text.push_str("folders that are on this computer too:\n");
        for picked in &done.picked {
            text.push_str(&format!("  {}\n", plain(&picked.folder)));
        }
    }
    if !restored.to_pick.is_empty() {
        text.push_str("folders to pick, each once:\n");
        for location in &restored.to_pick {
            let was = location.was.as_deref().unwrap_or("not known");
            text.push_str(&format!(
                "  ferry location pick \"{}\" FOLDER   (it was {})\n",
                plain(&location.name),
                plain(was)
            ));
        }
    }
    if !done.repositories.is_empty() {
        text.push_str("repositories to clone:\n");
        for repository in &done.repositories {
            text.push_str(&format!(
                "  ferry repo clone --restored \"{}\"\n",
                plain(&repository.name)
            ));
        }
    }
    for held in &done.waits {
        text.push_str(&format!("{}\n", plain(&held.to_string())));
    }
    let syncs = !restored.sync_ids.is_empty()
        || done.setup_file.iter().any(|(kind, _)| *kind == Kind::Sync);
    if syncs {
        text.push_str(
            "syncs come in switched off: 'ferry sync set <sync> --enable'. The first run deletes \
             nothing\n",
        );
    }
    text
}

/// What was chosen: keys of the backup's items, and entries of the carried
/// file.
type Chosen = (Vec<String>, Vec<Extra>);

fn chosen(
    args: &Args,
    contents: &BackupContents,
    carried: &Carried,
    extras: &[Extra],
) -> Result<Option<Chosen>, Failure> {
    if args.has("yes") {
        let items = contents.items.iter().filter(|item| item.suggested);
        let extras = extras.iter().filter(|extra| extra.suggested);
        return Ok(Some((
            items.map(|item| item.key.clone()).collect(),
            extras.cloned().collect(),
        )));
    }
    let Some(only) = args.value("only") else {
        return Ok(None);
    };
    let (mut keys, mut files) = (Vec::new(), Vec::new());
    for key in only.split(',').map(str::trim).filter(|key| !key.is_empty()) {
        if !key.starts_with("file:") {
            keys.push(key.to_owned());
            continue;
        }
        let extra = extras
            .iter()
            .find(|extra| extra.key == key)
            .ok_or_else(|| {
                Failure::new(
                    ErrorKind::NotFound,
                    "backup.item.unknown",
                    format!("the file has no item {key}"),
                )
            })?;
        files.push(extra.clone());
    }
    // With what each is built on.
    let mut at = 0;
    while let Some(extra) = files.get(at) {
        for (kind, name) in carried.needs(extra.kind, &extra.name) {
            let item = contents
                .items
                .iter()
                .find(|item| kind_in_file(item.kind) == Some(kind) && item.name == name);
            if let Some(item) = item {
                if item.standing == BackupStanding::New && !keys.contains(&item.key) {
                    keys.push(item.key.clone());
                }
            } else if let Some(more) = extras
                .iter()
                .find(|extra| extra.kind == kind && extra.name == name)
                && !files.iter().any(|extra| extra.key == more.key)
            {
                files.push(more.clone());
            }
        }
        at += 1;
    }
    Ok(Some((keys, files)))
}

/// What the connections, locations and vaults of the backup, and the syncs
/// it has just brought, are called here.
async fn names_here(
    app: &App,
    opened: &Arc<BackupFile>,
    contents: &BackupContents,
    keys: &[String],
) -> Result<Names, Failure> {
    let core = app.core().await?;
    let mut names = Names::new();
    let (connections, locations) = (core.connections().await?, core.locations().await?);
    let vaults = core.vaults().await?;
    for (kind, old, id) in Arc::clone(opened).places_here().await? {
        let name = match kind {
            BackupItemKind::Connection => connections
                .iter()
                .find(|record| record.id == id)
                .map(|record| record.name.clone()),
            BackupItemKind::Location => locations
                .iter()
                .find(|record| record.id == id)
                .map(|record| record.name.clone()),
            BackupItemKind::Vault => vaults
                .iter()
                .find(|status| status.vault.id == id)
                .map(|status| status.vault.name.clone()),
            _ => None,
        };
        if let (Some(kind), Some(name)) = (kind_in_file(kind), name) {
            names.insert((kind, old), name);
        }
    }
    for item in &contents.items {
        if item.kind == BackupItemKind::Sync && keys.contains(&item.key) {
            let name = item.new_name.as_ref().unwrap_or(&item.name);
            names.insert((Kind::Sync, item.name.clone()), name.clone());
        }
    }
    Ok(names)
}

/// Picks the folders that are on this computer under the same path, `~`
/// being whoever's home it is. Only for a backup that a computer made: a
/// phone's paths mean nothing here.
async fn pick_what_is_here(
    app: &App,
    opened: &Arc<BackupFile>,
    carried: &Carried,
    restored: &mut BackupRestored,
) -> Result<Vec<Picked>, Failure> {
    let core = app.core().await?;
    let places = Arc::clone(opened).places_here().await?;
    let mut picked = Vec::new();
    let mut to_pick = Vec::new();
    for location in std::mem::take(&mut restored.to_pick) {
        let folder = places
            .iter()
            .find(|(kind, _, id)| *kind == BackupItemKind::Location && *id == location.id)
            .and_then(|(_, old, _)| carried.folder_of(old, &app.setup.place().home))
            .filter(|folder| std::path::Path::new(folder).is_dir());
        let Some(folder) = folder else {
            to_pick.push(location);
            continue;
        };
        let pick = core.pick_location_folder(location.id, folder.clone(), None, false);
        match pick.await {
            Ok(_) => picked.push(Picked {
                name: location.name,
                folder,
            }),
            Err(error) => {
                app.out
                    .note(&format!("{folder}: {}", Failure::from(error).plainly()));
                to_pick.push(location);
            }
        }
    }
    restored.to_pick = to_pick;
    Ok(picked)
}

pub(super) async fn import(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let file = file(&app, &args.next("<file>")?)?;
    args.done()?;
    if args.has("yes") && args.has("only") {
        return Err(Failure::usage("give --yes or --only, not both"));
    }
    let core = app.core().await?;
    let opened = match core.open_backup(file.clone(), None).await {
        Err(error) if error.detail().code == "backup.passphrase.needed" => {
            let given = passphrase(&app, false)?.to_string();
            core.open_backup(file, Some(given)).await?
        }
        opened => opened?,
    };
    let home = app.setup.place().home.clone();
    let carried = match opened.setup_file() {
        None => Carried::default(),
        Some(text) => Carried::read(text, &home).unwrap_or_else(|why| {
            app.out.note(&format!(
                "the setup file in it cannot be read, so only the backup's own items are used: {}",
                plain(&why)
            ));
            Carried::default()
        }),
    };
    let mut contents = Arc::clone(&opened).contents().await?;
    // A device folder is known again only on the device it is from. One that
    // the setup files of both call the same is no news either.
    let used = app.setup.used().unwrap_or_default();
    for item in &mut contents.items {
        if matches!(item.kind, BackupItemKind::Sync | BackupItemKind::Location)
            && item.standing == BackupStanding::New
            && let Some(kind) = kind_in_file(item.kind)
            && carried.is_in(&used, kind, &item.name, &home)
        {
            item.standing = BackupStanding::Here;
            item.suggested = false;
            item.new_name = None;
            item.must_be_picked = false;
        }
    }
    let extras = extras(&app, &carried, &contents.items);
    let Some((keys, files)) = chosen(&args, &contents, &carried, &extras)? else {
        let shown = Shown {
            contents,
            setup_file: extras,
        };
        app.out.result(&shown, describe);
        app.out.note(
            "Nothing was changed. --yes adds everything that is new, --only KEYS some of it.",
        );
        return Ok(());
    };

    let mut change = app.changes_setup().await?;
    let mut restored = Arc::clone(&opened).restore(keys.clone()).await?;
    let picked = pick_what_is_here(&app, &opened, &carried, &mut restored).await?;
    change.name_what_came(&core).await?;
    // They may have another name since.
    let locations = core.locations().await?;
    for location in &mut restored.to_pick {
        if let Some(now) = locations.iter().find(|now| now.id == location.id) {
            location.clone_from(now);
        }
    }
    let names = names_here(&app, &opened, &contents, &restored.added).await?;
    app.record(change).await?;

    let mut wanted: Vec<(Kind, String)> = files
        .into_iter()
        .map(|extra| (extra.kind, extra.name))
        .collect();
    for item in &contents.items {
        if item.kind == BackupItemKind::Repository
            && restored.added.contains(&item.key)
            && let Some(name) = repository_of(carried.setup(), &item.name)
        {
            wanted.push((Kind::Repository, name.clone()));
        }
    }
    let added = app.setup.bring(&core, &carried, &wanted, &names).await?;
    let done = Brought {
        restored,
        picked,
        setup_file: added.added,
        left: added
            .left
            .into_iter()
            .map(|(kind, name, why)| Left { kind, name, why })
            .collect(),
        waits: added.report.held,
        repositories: core.restored_repositories().await?,
    };
    app.out.result(&done, brought);
    Ok(())
}
