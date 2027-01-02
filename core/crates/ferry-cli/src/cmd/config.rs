//! `ferry config`: everything that was set up, written to one file and
//! brought back from one (SPEC §13, SPEC §24.6).
//!
//! **A passphrase is never an argument.** It comes from the terminal with
//! the echo off, from `FERRY_BACKUP_PASSPHRASE`, or from standard input
//! with `--password-stdin`.

use std::sync::Arc;

use ferry_ffi::{
    BackupAsked, BackupAskedKind, BackupContents, BackupItem, BackupItemKind, BackupOptions,
    BackupPassphrase, BackupRestored, BackupStanding, BackupWritten,
};

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::prompt::{self, Secret, Source};
use crate::{Command, action, out};

const EXPORT: &[Flag] = &[
    Flag::switch(
        "with-secrets",
        "passwords, sign-ins, SSH keys and kept vault passwords too",
    ),
    Flag::switch(
        "no-passphrase",
        "do not encrypt the file: anyone who can open it can read it",
    ),
];
const IMPORT: &[Flag] = &[
    Flag::switch("yes", "add everything that is new"),
    Flag::value(
        "only",
        "KEYS",
        "add these items, by the keys the list shows, comma-separated, and what they need",
    ),
];

pub(crate) const COMMAND: Command = Command {
    name: "config",
    summary: "write everything you set up to one file, and bring it back",
    about: "The file has your connections, locations, vaults, syncs, favorites, web shares,\n\
            repositories and settings. It has no files of yours and no history.\n\n\
            ferry config export setup.age --with-secrets asks for a passphrase and encrypts the\n\
            file, in the form the 'age' tool opens too. Without --with-secrets the file names\n\
            each password and key that will be asked for instead.\n\n\
            ferry config import setup.age shows what a file has and changes nothing. With --yes\n\
            or --only it adds items. What you have already stays as it is. Syncs come in\n\
            switched off, and their first run deletes nothing. A folder of another device has to\n\
            be picked here: 'ferry location pick'.",
    actions: &[
        action!("export", "<file>", "write the file", EXPORT, export),
        action!(
            "import",
            "<file>",
            "show what a file has, or add it with --yes or --only",
            IMPORT,
            import
        ),
    ],
};

const ENV: &str = "FERRY_BACKUP_PASSPHRASE";

fn passphrase(app: &App, new: bool) -> Result<Secret, Failure> {
    prompt::secret(Source {
        stdin: app.password_stdin,
        env: ENV,
        question: if new {
            "A passphrase for the file"
        } else {
            "The passphrase of the file"
        },
        confirm: new,
    })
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

/// The full path of a file named on the command line.
fn absolute(file: &str) -> Result<String, Failure> {
    let path = std::path::absolute(file)
        .map_err(|error| Failure::io("cli.config.file", std::path::Path::new(file), &error))?;
    Ok(path.to_string_lossy().into_owned())
}

async fn export(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let file = absolute(&args.next("<file>")?)?;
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
    let core = app.core().await?;
    let written = core.write_backup(file, options).await?;
    if !written.encrypted {
        app.out.note(if include_secrets {
            "The file is not encrypted. Anyone who can open it can use the passwords in it."
        } else {
            "The file is not encrypted. Anyone who can open it can read your setup."
        });
    }
    app.out.result(&written, |written: &BackupWritten| {
        format!(
            "{} items written to {}\n{}",
            written.items,
            written.path,
            asked_lines("not in the file, and asked for later:", &written.asked_for)
        )
    });
    Ok(())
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

fn remark(item: &BackupItem) -> String {
    let mut parts = vec![match &item.standing {
        BackupStanding::New => "new".to_owned(),
        BackupStanding::Here => "here already".to_owned(),
        BackupStanding::Different => "has another value here".to_owned(),
        BackupStanding::Unusable { code } => format!("cannot be used: {code}"),
    }];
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

fn describe(contents: &BackupContents) -> String {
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
    let rows: Vec<Vec<String>> = contents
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
    text.push_str(&out::table(&["KEY", "KIND", "NAME", "WHAT", "HERE"], &rows));
    text
}

fn restored(done: &BackupRestored) -> String {
    let mut text = format!("{} items added\n", done.added.len());
    text.push_str(&asked_lines("will be asked for:", &done.asked_for));
    if !done.to_pick.is_empty() {
        text.push_str("folders to pick, with 'ferry location pick <location> <folder>':\n");
        for location in &done.to_pick {
            let was = location.was.as_deref().unwrap_or_default();
            text.push_str(&format!(
                "  {} (it was {})\n",
                plain(&location.name),
                plain(was)
            ));
        }
    }
    if !done.sync_ids.is_empty() {
        text.push_str("syncs come in switched off: 'ferry sync set <sync> --enable'\n");
    }
    text
}

async fn import(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let file = absolute(&args.next("<file>")?)?;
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
    let contents = Arc::clone(&opened).contents().await?;
    let keys: Vec<String> = if let Some(only) = args.value("only") {
        only.split(',')
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty())
            .collect()
    } else if args.has("yes") {
        contents
            .items
            .iter()
            .filter(|item| item.suggested)
            .map(|item| item.key.clone())
            .collect()
    } else {
        app.out.result(&contents, describe);
        app.out.note(
            "Nothing was changed. --yes adds everything that is new, --only KEYS some of it.",
        );
        return Ok(());
    };
    let done = opened.restore(keys).await?;
    app.out.result(&done, restored);
    Ok(())
}
