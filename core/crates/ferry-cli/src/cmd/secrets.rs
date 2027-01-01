//! `ferry secrets`: where passwords and keys are, which are missing, and
//! giving them (SPEC §28.5, §28.11). They are never in the setup file.

use std::sync::Arc;

use ferry_config::needs_secret;
use ferry_ffi::{
    ConnectionDraft, ConnectionRecord, ConnectionSettings, SshSignIn, VaultSettings, VaultStatus,
};
use serde::Serialize;

use crate::app::{App, ENV_CONNECTION_SECRET};
use crate::args::{Args, Flag};
use crate::cmd::config::{told, use_now};
use crate::fail::Failure;
use crate::prompt::{self, Source};
use crate::secrets::Choice;
use crate::{Command, action, out};

const ASK: &[Flag] = &[Flag::value(
    "identity",
    "FILE",
    "for a computer over SSH: the private key to sign in with",
)];

pub(crate) const COMMAND: Command = Command {
    name: "secrets",
    summary: "passwords and keys: where they are stored, and which are missing",
    about: "The setup file never holds a password or a key. They are stored apart from it, in the\n\
            place that --secrets or FERRY_SECRETS names. After copying a setup file to another\n\
            computer, 'ferry secrets ask' goes through what that computer does not have yet.",
    actions: &[
        action!(
            "list",
            "",
            "where they are stored, and what is there; never a secret itself",
            &[],
            list
        ),
        action!(
            "ask",
            "[<connection or vault>]",
            "ask for what is missing, or for this one again, and store it",
            ASK,
            ask
        ),
    ],
};

#[derive(Serialize)]
struct Listed {
    /// `keychain`, `file`, `memory` or `none`.
    stored_in: &'static str,
    secrets: Vec<Secret>,
}

#[derive(Serialize)]
struct Secret {
    kind: &'static str,
    name: String,
    stored: bool,
}

const fn place(choice: Choice) -> &'static str {
    match choice {
        Choice::Keychain => "in the login keychain",
        Choice::File => "in a file in the data folder that only you can read. It is not encrypted",
        Choice::Memory => "nowhere: they are forgotten when ferry ends",
        Choice::Unchosen => "nowhere yet: choose with --secrets file",
    }
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let connections = core.connections().await?;
    let mut secrets: Vec<Secret> = connections
        .into_iter()
        .filter(|connection| connection.has_secret || needs_secret(&connection.settings))
        .map(|connection| Secret {
            kind: "connection",
            name: connection.name,
            stored: connection.has_secret,
        })
        .collect();
    secrets.extend(core.vaults().await?.into_iter().map(|status| Secret {
        kind: "vault",
        name: status.vault.name,
        stored: status.vault.keep_password,
    }));
    let listed = Listed {
        stored_in: app.secrets.name(),
        secrets,
    };
    app.out.result(&listed, |listed| {
        let rows: Vec<Vec<String>> = listed
            .secrets
            .iter()
            .map(|secret| {
                let state = match (secret.stored, secret.kind) {
                    (true, _) => "stored",
                    (false, "vault") => "asked for each time",
                    (false, _) => "missing: 'ferry secrets ask'",
                };
                vec![
                    secret.kind.to_owned(),
                    secret.name.clone(),
                    state.to_owned(),
                ]
            })
            .collect();
        format!(
            "Stored {}.\n{}",
            place(app.secrets),
            out::table(&["KIND", "NAME", "PASSWORD OR KEY"], &rows)
        )
    });
    Ok(())
}

async fn ask(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let name = args.maybe();
    args.done()?;
    let core = app.core().await?;
    let connections = core.connections().await?;
    let vaults = core.vaults().await?;
    let (connections, vaults): (Vec<ConnectionRecord>, Vec<VaultStatus>) = match &name {
        None if args.has("identity") => {
            return Err(Failure::usage("--identity goes with one connection"));
        }
        None => {
            let wanted = app.setup.used().unwrap_or_default();
            (
                connections
                    .into_iter()
                    .filter(|has| !has.has_secret && needs_secret(&has.settings))
                    .collect(),
                vaults
                    .into_iter()
                    .filter(|has| {
                        let sync = wanted.vaults.get(&has.vault.name);
                        !has.vault.keep_password && sync.is_some_and(|vault| vault.stored)
                    })
                    .collect(),
            )
        }
        Some(name) => match vaults.into_iter().find(|has| has.vault.name == *name) {
            Some(vault) => (Vec::new(), vec![vault]),
            None => (vec![app.connection(name).await?], Vec::new()),
        },
    };
    let mut stored = Vec::new();
    for connection in &connections {
        ask_connection(&app, connection, args.value("identity")).await?;
        stored.push(connection.name.clone());
    }
    for status in &vaults {
        ask_vault(&app, status).await?;
        stored.push(status.vault.name.clone());
    }
    // What waited for it in the setup file can go on.
    let report = if stored.is_empty() || app.setup.held().is_empty() {
        None
    } else {
        Some(use_now(&app, &[]).await?)
    };
    app.out.result(&stored, |stored| {
        if stored.is_empty() {
            return "Nothing is missing.".to_owned();
        }
        let mut text = format!("stored: {}\n", stored.join(", "));
        if let Some(report) = &report {
            text.push_str(&told(report));
        }
        text
    });
    Ok(())
}

async fn ask_connection(
    app: &App,
    connection: &ConnectionRecord,
    identity: Option<&str>,
) -> Result<(), Failure> {
    let name = &connection.name;
    let mut settings = connection.settings.clone();
    let secret = match (&mut settings, identity) {
        (ConnectionSettings::Ssh { ssh }, Some(file)) => {
            let key = crate::cmd::connection::read_identity(app, file)?;
            ssh.sign_in = SshSignIn::Key;
            ssh.public_key = Some(key.public_key);
            key.private_key
        }
        (ConnectionSettings::Ssh { ssh }, None) if ssh.sign_in == SshSignIn::Key => {
            return Err(Failure::usage(format!(
                "\"{name}\" signs in with a key: 'ferry secrets ask \"{name}\" --identity FILE'"
            )));
        }
        (_, Some(_)) => {
            return Err(Failure::usage(format!(
                "--identity is for a computer over SSH, and \"{name}\" is not one"
            )));
        }
        _ => prompt::secret(
            app,
            Source {
                env: ENV_CONNECTION_SECRET,
                question: &format!("Password or secret key for \"{name}\""),
                confirm: false,
            },
        )?
        .as_str()
        .to_owned(),
    };
    if secret.is_empty() {
        return Err(Failure::usage("nothing was typed; nothing was stored"));
    }
    let change = app.changes_setup().await?;
    let draft = ConnectionDraft {
        name: name.clone(),
        settings,
        secret: Some(secret),
        account_id: connection.account_id,
    };
    let core = app.core().await?;
    core.update_connection(connection.id, draft).await?;
    app.record(change).await
}

async fn ask_vault(app: &App, status: &VaultStatus) -> Result<(), Failure> {
    let vault = &status.vault;
    let password = app.vault_password(&vault.name, false)?;
    let core = app.core().await?;
    app.uses_vault(vault.id).await;
    let change = app.changes_setup().await?;
    let settings = VaultSettings {
        name: vault.name.clone(),
        lock_after_secs: vault.lock_after_secs,
        keep_password: true,
        unattended: vault.unattended,
    };
    core.update_vault(vault.id, settings, Some(password.as_str().to_owned()))
        .await?;
    app.record(change).await
}
