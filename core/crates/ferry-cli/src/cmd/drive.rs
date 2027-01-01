//! `ferry drive`: sign in to Google Drive from a terminal (SPEC §8.5,
//! SPEC §24.6).
//!
//! Ferry ships no Google client: you bring your own (decision D-10). For a
//! terminal that is a **Desktop-type** client, because Google hands a
//! Desktop client's sign-in back to a loopback address and refuses that for
//! the iOS-type client the app uses. Its ID comes from the environment the
//! first time and is kept in the secret store with the account, never in
//! the database, a log or an argument.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use ferry_ffi::{
    AccountKind, AccountRecord, AccountState, Core, DriveRedirect, DriveSignInDraft, ErrorKind,
};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::Failure;
use crate::{Command, action, out};

/// The Desktop-type client's ID.
pub(crate) const ENV_CLIENT_ID: &str = "FERRY_GOOGLE_CLIENT_ID";
/// The Desktop-type client's secret, which Google issues with it.
pub(crate) const ENV_CLIENT_SECRET: &str = "FERRY_GOOGLE_CLIENT_SECRET";

const WAIT: Duration = Duration::from_secs(300);

const LOGIN: &[Flag] = &[
    Flag::value(
        "account",
        "ACCOUNT",
        "sign this account in again, with the client it already has",
    ),
    Flag::value("hint", "ADDRESS", "the address to fill in on Google's page"),
    Flag::switch("no-browser", "print the address to open and do not open it"),
];

pub(crate) const COMMAND: Command = Command {
    name: "drive",
    summary: "sign in to and out of Google Drive",
    about: "Ferry uses your own Google client; none is built in. Create a Desktop-type OAuth\n\
            client (docs/guides/google-client-id.md, \"A client for the command line\") and\n\
            give its ID once:\n  \
            FERRY_GOOGLE_CLIENT_ID=….apps.googleusercontent.com \\\n  \
            FERRY_GOOGLE_CLIENT_SECRET=… ferry drive login\n\n\
            The browser opens; ferry listens on 127.0.0.1 for Google's answer. The client\n\
            and the sign-in are kept in the secret store with the account. Then:\n  \
            ferry connection add Drive --kind drive --account <account>\n  \
            ferry location add \"My Drive\" --connection Drive\n\n\
            This has been tested against a stand-in for Google, and not yet against Google.",
    actions: &[
        action!(
            "login",
            "[--account <account>]",
            "sign in, in the browser",
            LOGIN,
            login
        ),
        action!(
            "logout",
            "<account>",
            "revoke the sign-in at Google and remove it here",
            &[],
            logout
        ),
        action!(
            "status",
            "[<account>]",
            "ask Google whether each account is still signed in",
            &[],
            status
        ),
    ],
};

async fn account(app: &App, text: &str) -> Result<AccountRecord, Failure> {
    let accounts = app.core().await?.accounts().await?;
    let number = text.strip_prefix('#').unwrap_or(text).parse::<i64>().ok();
    accounts
        .iter()
        .find(|account| account.display_name == text)
        .or_else(|| accounts.iter().find(|account| Some(account.id) == number))
        .cloned()
        .ok_or_else(|| {
            Failure::new(
                ErrorKind::NotFound,
                "cli.account.not-found",
                format!("no account is called \"{text}\""),
            )
        })
}

fn env(app: &App, name: &str) -> Option<String> {
    app.caller
        .variable(name)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Answers browsers on the loopback listener until one arrives with a
/// query, which is Google's redirect, and returns that query.
async fn receive_redirect(listener: &TcpListener) -> std::io::Result<String> {
    loop {
        let (mut socket, _) = match listener.accept() {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
            accepted => accepted?,
        };
        socket.set_nonblocking(false)?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut request = Vec::new();
        let mut buffer = [0_u8; 2048];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 16 * 1024 {
            match socket.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
        }
        let text = String::from_utf8_lossy(&request);
        let target = text.split_whitespace().nth(1).unwrap_or("");
        let query = target.split_once('?').map(|(_, query)| query.to_owned());
        let (status, message) = match &query {
            Some(_) => ("200 OK", "Ferry has what it needs. You can close this tab."),
            // A browser asking for the favicon, or anything else.
            None => ("404 Not Found", "Nothing here."),
        };
        let page =
            format!("<!doctype html><meta charset=utf-8><title>Ferry</title><p>{message}</p>");
        let _ = write!(
            socket,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        if let Some(query) = query {
            return Ok(query);
        }
    }
}

/// Gives up a sign-in that did not come to its end.
struct Stops {
    core: Arc<Core>,
    sign_in: Option<u64>,
}

impl Drop for Stops {
    fn drop(&mut self) {
        if let Some(id) = self.sign_in {
            self.core.cancel_drive_sign_in(id);
        }
    }
}

async fn login(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let again = match args.value("account") {
        Some(text) => Some(account(&app, text).await?),
        None => None,
    };
    let client_id = env(&app, ENV_CLIENT_ID);
    if client_id.is_none() && again.is_none() {
        // Said loudly, and before anything is listened on or opened.
        return Err(Failure::new(
            ErrorKind::Auth,
            "cli.drive.client-id.missing",
            format!(
                "{ENV_CLIENT_ID} is not set. Ferry has no Google client of its own: create a \
                 Desktop-type OAuth client (docs/guides/google-client-id.md) and set \
                 {ENV_CLIENT_ID} and {ENV_CLIENT_SECRET} for this one command. Nothing was done"
            ),
        ));
    }
    let core = app.core().await?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|error| {
        Failure::new(
            ErrorKind::Internal,
            "cli.drive.listen",
            format!("could not listen on the loopback address: {error}"),
        )
    })?;
    // Waited for in turns, so that the command can be stopped meanwhile.
    listener
        .set_nonblocking(true)
        .map_err(|error| Failure::new(ErrorKind::Internal, "cli.drive.listen", error))?;
    let port = listener
        .local_addr()
        .map_err(|error| Failure::new(ErrorKind::Internal, "cli.drive.listen", error))?
        .port();
    let begun = core
        .begin_drive_sign_in(DriveSignInDraft {
            client_secret: client_id
                .as_ref()
                .and_then(|_| env(&app, ENV_CLIENT_SECRET)),
            client_id: client_id.unwrap_or_default(),
            redirect: DriveRedirect::Loopback { port },
            account_id: again.as_ref().map(|account| account.id),
            login_hint: args.value("hint").map(str::to_owned),
            keep: false,
        })
        .await?;
    if args.has("no-browser") || !app.caller.open(&begun.url) {
        app.out
            .note(&format!("Open this address to sign in:\n\n{}\n", begun.url));
    } else {
        app.out.note(
            "The browser is open at Google's sign-in. If Google warns that the app is \
             unverified, choose Advanced and continue: the client is your own.",
        );
    }
    app.out
        .note("Waiting for the sign-in to finish (up to five minutes)...");
    let mut stops = Stops {
        core: Arc::clone(&core),
        sign_in: Some(begun.id),
    };
    let query = match tokio::time::timeout(WAIT, receive_redirect(&listener)).await {
        Ok(Ok(query)) => query,
        Ok(Err(error)) => {
            return Err(Failure::new(
                ErrorKind::Internal,
                "cli.drive.redirect",
                format!("the redirect could not be read: {error}"),
            ));
        }
        Err(_) => {
            return Err(Failure::new(
                ErrorKind::Cancelled,
                "cli.drive.timed-out",
                "no sign-in arrived in five minutes. Nothing was recorded",
            ));
        }
    };
    stops.sign_in = None;
    let signed_in = core.complete_drive_sign_in(begun.id, query).await?;
    app.out.result(&signed_in, |account| {
        format!(
            "Signed in as {} (#{}).\nNext: ferry connection add Drive --kind drive --account {}",
            account.display_name, account.id, account.id
        )
    });
    Ok(())
}

async fn logout(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let found = account(&app, &args.next("<account>")?).await?;
    args.done()?;
    let core = app.core().await?;
    let after = core.drive_sign_out(found.id).await?;
    app.out.result(&after, |account| {
        format!(
            "Signed out \"{}\": revoked at Google and forgotten here. 'ferry drive login \
             --account {}' signs it in again.",
            account.display_name, account.id
        )
    });
    Ok(())
}

#[derive(Serialize)]
struct Status {
    #[serde(flatten)]
    account: AccountRecord,
    needs_sign_in: Option<bool>,
    /// Why Google could not be asked, when it could not.
    unknown_because: Option<String>,
}

async fn status(app: Arc<App>, mut args: Args) -> Result<(), Failure> {
    let only = args.maybe();
    args.done()?;
    let core = app.core().await?;
    let accounts = match only {
        Some(text) => vec![account(&app, &text).await?],
        None => core
            .accounts()
            .await?
            .into_iter()
            .filter(|account| account.kind == AccountKind::Google)
            .collect(),
    };
    let mut all = Vec::new();
    for found in accounts {
        let (needs_sign_in, unknown_because) = match core.drive_needs_sign_in(found.id).await {
            Ok(needs) => (Some(needs), None),
            Err(error) => (None, Some(Failure::from(error).text())),
        };
        // The check records what it found; show the account as it is now.
        let account = core
            .accounts()
            .await?
            .into_iter()
            .find(|account| account.id == found.id)
            .unwrap_or(found);
        all.push(Status {
            account,
            needs_sign_in,
            unknown_because,
        });
    }
    let signed_out = all.iter().any(|status| status.needs_sign_in == Some(true));
    app.out.result(&all, |all| {
        if all.is_empty() {
            return "No Google accounts. 'ferry drive login' signs one in.".to_owned();
        }
        let rows: Vec<Vec<String>> = all
            .iter()
            .map(|status| {
                vec![
                    format!("#{}", status.account.id),
                    status.account.display_name.clone(),
                    match (status.needs_sign_in, status.account.state) {
                        (Some(false), _) => "signed in".to_owned(),
                        (Some(true), _) | (None, AccountState::NeedsSignIn) => {
                            "needs sign-in".to_owned()
                        }
                        (None, AccountState::Ok) => "unknown".to_owned(),
                    },
                    status.unknown_because.clone().unwrap_or_default(),
                ]
            })
            .collect();
        out::table(&["", "ACCOUNT", "STATE", ""], &rows)
    });
    if signed_out {
        return Err(Failure::Quiet(crate::fail::exit_for(ErrorKind::Auth)));
    }
    Ok(())
}
