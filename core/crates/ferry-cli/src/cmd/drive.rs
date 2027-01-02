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
    Flag::switch(
        "no-browser",
        "print the address, to open on any computer, and ask for the one it ends at",
    ),
];

pub(crate) const COMMAND: Command = Command {
    name: "drive",
    summary: "sign in to and out of Google Drive",
    about: "Ferry uses your own Google client; none is built in. Create a Desktop-type OAuth\n\
            client, as this page says under \"A client for the command line\":\n  \
            https://github.com/nealhardesty/ferry/blob/master/docs/guides/google-client-id.md\n\
            and give its ID once:\n  \
            FERRY_GOOGLE_CLIENT_ID=….apps.googleusercontent.com \\\n  \
            FERRY_GOOGLE_CLIENT_SECRET=… ferry drive login\n\n\
            The browser opens; ferry listens on 127.0.0.1 for Google's answer. On a computer\n\
            without a browser, and over SSH, it prints the address to open anywhere else; the\n\
            page where that ends does not load, and its address is pasted back. The client\n\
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

/// Waits for the browser of this computer.
async fn arrives(listener: &TcpListener) -> Result<String, Failure> {
    match tokio::time::timeout(WAIT, receive_redirect(listener)).await {
        Ok(Ok(query)) => Ok(query),
        Ok(Err(error)) => Err(Failure::new(
            ErrorKind::Internal,
            "cli.drive.redirect",
            format!("the redirect could not be read: {error}"),
        )),
        Err(_) => Err(Failure::new(
            ErrorKind::Cancelled,
            "cli.drive.timed-out",
            "no sign-in arrived in five minutes. Nothing was recorded",
        )),
    }
}

/// The answer to the sign-in at `address`: pasted by the person, or brought
/// by a browser that is on this computer after all.
async fn pasted_or_arrived(
    app: &Arc<App>,
    listener: TcpListener,
    address: &str,
) -> Result<String, Failure> {
    let mut arriving = tokio::spawn(async move { arrives(&listener).await });
    loop {
        let asking = Arc::clone(app);
        let typed = tokio::task::spawn_blocking(move || {
            asking.caller.ask(
                "The address (it is not shown), or only Enter if the page says that Ferry has \
                 what it needs: ",
            )
        })
        .await
        .map_err(|error| Failure::new(ErrorKind::Internal, "cli.drive.ask", error))?;
        let typed = match typed {
            Ok(typed) => typed,
            // Nobody can paste: a browser may still come.
            Err(Failure::Core(error)) if error.detail().code == "cli.password.no-terminal" => {
                app.out
                    .note("Waiting for the sign-in to finish (up to five minutes)...");
                return (&mut arriving)
                    .await
                    .map_err(|error| Failure::new(ErrorKind::Internal, "cli.drive.ask", error))?;
            }
            Err(failure) => {
                arriving.abort();
                return Err(failure);
            }
        };
        if typed.trim().is_empty() {
            if arriving.is_finished() {
                return (&mut arriving)
                    .await
                    .map_err(|error| Failure::new(ErrorKind::Internal, "cli.drive.ask", error))?;
            }
            app.out
                .note("No browser has come here yet. Paste the address where yours ended.");
            continue;
        }
        match answer_in(&typed, address) {
            Ok(query) => {
                arriving.abort();
                return Ok(query);
            }
            Err(why) => app.out.note(why),
        }
    }
}

/// One parameter of an address, as it is written there.
fn parameter<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let query = text.split_once('?').map_or(text, |(_, query)| query);
    let query = query.split('#').next().unwrap_or(query);
    query.split('&').find_map(|part| {
        part.split_once('=')
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| value)
    })
}

/// Google's answer in what a person has pasted, or what is wrong with it in
/// words that say what to paste. A wrong paste must not use the sign-in up.
fn answer_in(pasted: &str, address: &str) -> Result<String, &'static str> {
    // A terminal or a message may have broken the long line.
    let pasted: String = pasted
        .chars()
        .filter(|letter| !letter.is_whitespace())
        .collect();
    let pasted = pasted.trim_matches(['"', '\'', '<', '>']);
    let answers = parameter(pasted, "code").is_some() || parameter(pasted, "error").is_some();
    if !answers {
        return Err(if pasted.contains("accounts.google.com") {
            "That is the address to open, or a page on the way. Finish the sign-in, and then copy \
             the address where the browser ends: it begins with http://127.0.0.1."
        } else {
            "There is no answer from Google in that. Copy the whole address from the address bar \
             of the page that did not load: it begins with http://127.0.0.1."
        });
    }
    if parameter(pasted, "state") != parameter(address, "state") {
        return Err(
            "That is the answer to another sign-in, or a part of it is missing. Open the address \
             above, and paste the one where the browser ends now.",
        );
    }
    let query = pasted.split_once('?').map_or(pasted, |(_, query)| query);
    Ok(query.split('#').next().unwrap_or(query).to_owned())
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
                 Desktop-type OAuth client ('ferry help drive' names the page that says how) and set \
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
    let mut stops = Stops {
        core: Arc::clone(&core),
        sign_in: Some(begun.id),
    };
    // Over SSH a browser would open in front of somebody else, or nobody.
    let elsewhere = args.has("no-browser")
        || env(&app, "SSH_CONNECTION").is_some()
        || !app.caller.open(&begun.url);
    let query = if elsewhere {
        app.out.note(&format!(
            "Open this address in a browser, on any computer, and sign in:\n\n{}\n\nAt the end \
             Google sends the browser to an address that begins with http://127.0.0.1:{port}. On \
             another computer that page does not load, and that is right: what Ferry needs is in \
             its address. Copy the whole address from the address bar and paste it here.\n",
            begun.url
        ));
        pasted_or_arrived(&app, listener, &begun.url).await?
    } else {
        app.out.note(
            "The browser is open at Google's sign-in. If Google warns that the app is \
             unverified, choose Advanced and continue: the client is your own.\n\
             No browser here? Ctrl-C, and then 'ferry drive login --no-browser'.",
        );
        app.out
            .note("Waiting for the sign-in to finish (up to five minutes)...");
        arrives(&listener).await?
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

#[cfg(test)]
mod tests {
    use super::*;

    const ASKED: &str =
        "https://accounts.google.com/o/oauth2/v2/auth?client_id=x&state=s-1_Z&scope=y";

    #[test]
    fn the_answer_is_found_in_what_is_pasted() {
        let right = "state=s-1_Z&code=4/0Ab_c&scope=email";
        for pasted in [
            format!("http://127.0.0.1:5123/?{right}"),
            format!("  http://127.0.0.1:5123/?{right}#\n"),
            format!("\"http://127.0.0.1:5123/?{right}\""),
            "http://127.0.0.1:5123/?state=s-1_Z&code=4/0\n Ab_c&scope=email".to_owned(),
            right.to_owned(),
        ] {
            assert_eq!(answer_in(&pasted, ASKED).as_deref(), Ok(right), "{pasted}");
        }
        let declined = "http://127.0.0.1:5123/?error=access_denied&state=s-1_Z";
        assert!(answer_in(declined, ASKED).is_ok());
    }

    #[test]
    fn a_wrong_paste_says_what_to_paste() {
        assert!(answer_in(ASKED, ASKED).unwrap_err().contains("to open"));
        for (pasted, says) in [
            ("4/0Ab_c", "whole address"),
            ("http://127.0.0.1:5123/", "whole address"),
            ("http://127.0.0.1:5123/?code=4/0&state=other", "another"),
            ("http://127.0.0.1:5123/?code=4/0", "another"),
        ] {
            let why = answer_in(pasted, ASKED).unwrap_err();
            assert!(why.contains(says), "{pasted}: {why}");
        }
    }
}
