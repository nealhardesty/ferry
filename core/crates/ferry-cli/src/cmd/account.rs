//! `ferry account`: the sign-ins connections and repositories share.

use std::sync::Arc;

use ferry_ffi::{AccountDraft, AccountKind, AccountState};

use crate::app::{App, ENV_ACCOUNT_TOKEN};
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::prompt;
use crate::{Command, action, out};

const ADD: &[Flag] = &[
    Flag::value("kind", "KIND", "google or github"),
    Flag::value("login", "LOGIN", "the address or user name signed in as"),
    Flag::value(
        "scope",
        "SCOPE,…",
        "what the token was granted, separated by commas",
    ),
];

pub(crate) const COMMAND: Command = Command {
    name: "account",
    summary: "list, add and remove signed-in accounts",
    about: "An account is one sign-in (Google, GitHub) that several connections or\n\
            repositories can share. 'ferry drive login' signs in to Google in a browser.\n\
            Here an account is added with a token you already have: read from\n\
            FERRY_ACCOUNT_TOKEN, or from standard input with --password-stdin, and kept in\n\
            the secret store. Without either, the account is added signed out.",
    actions: &[
        action!("list", "", "list the accounts", &[], list),
        action!("add", "<name> --kind <kind>", "add an account", ADD, add),
        action!(
            "remove",
            "<account>",
            "remove an account and its stored token",
            &[],
            remove
        ),
    ],
};

const fn kind_name(kind: AccountKind) -> &'static str {
    match kind {
        AccountKind::Google => "google",
        AccountKind::GitHub => "github",
    }
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    let accounts = core.accounts().await?;
    app.out.result(&accounts, |accounts| {
        if accounts.is_empty() {
            return "no accounts".to_owned();
        }
        let rows: Vec<Vec<String>> = accounts
            .iter()
            .map(|account| {
                vec![
                    account.id.to_string(),
                    account.display_name.clone(),
                    kind_name(account.kind).to_owned(),
                    account.login.clone().unwrap_or_default(),
                    match account.state {
                        AccountState::Ok => "signed in",
                        AccountState::NeedsSignIn => "needs sign-in",
                    }
                    .to_owned(),
                ]
            })
            .collect();
        out::table(&["ID>", "NAME", "KIND", "LOGIN", "STATE"], &rows)
    });
    Ok(())
}

async fn add(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let display_name = args.next("<name>")?;
    args.done()?;
    let kind = match args.required("kind")? {
        "google" => AccountKind::Google,
        "github" => AccountKind::GitHub,
        other => return Err(Failure::usage(format!("--kind {other}: google or github"))),
    };
    let token = if app.password_stdin {
        Some(prompt::from_stdin(&app)?.as_str().to_owned())
    } else {
        app.caller.variable(ENV_ACCOUNT_TOKEN)
    };
    let draft = AccountDraft {
        kind,
        display_name,
        login: args.value("login").map(str::to_owned),
        scopes: args
            .value("scope")
            .map(|scopes| {
                scopes
                    .split(',')
                    .map(str::trim)
                    .filter(|scope| !scope.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        token: token.filter(|token| !token.is_empty()),
    };
    let core = app.core().await?;
    let added = core.add_account(draft).await?;
    app.out.result(&added, |added| {
        format!("added \"{}\" (#{})", added.display_name, added.id)
    });
    Ok(())
}

async fn remove(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let text = args.next("<account>")?;
    args.done()?;
    let core = app.core().await?;
    let accounts = core.accounts().await?;
    let number = text.strip_prefix('#').unwrap_or(&text).parse::<i64>().ok();
    let found = accounts
        .iter()
        .find(|account| account.display_name == text)
        .or_else(|| accounts.iter().find(|account| Some(account.id) == number))
        .ok_or_else(|| {
            Failure::new(
                ferry_ffi::ErrorKind::NotFound,
                "cli.account.not-found",
                format!("no account is called \"{text}\""),
            )
        })?;
    core.remove_account(found.id).await?;
    app.out.result(found, |found| {
        format!("removed \"{}\" and its stored token", found.display_name)
    });
    Ok(())
}
