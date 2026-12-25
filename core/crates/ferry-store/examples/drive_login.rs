//! `make drive-login`: signs a test Google account in for `make test-drive`.
//!
//! The loopback flow for a **Desktop-type** client (Google refuses the
//! loopback address for iOS-type clients): open the system browser, listen
//! on 127.0.0.1 for the redirect, exchange the code, and keep the refresh
//! token in a file only its owner can read, **outside the repository**
//! (SPEC §25). Nothing secret is printed.
//!
//! Reads from the environment:
//!
//! * `FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID` (required)
//! * `FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET` (optional; see the guide)
//! * `FERRY_TEST_GOOGLE_TOKEN_FILE` (optional; default
//!   `~/.config/ferry/test-drive.token`)

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::drive::DriveConnection;
use ferry_store::backend::drive::oauth::{
    MemoryTokenStore, OAuthClient, OAuthConfig, Redirect, Secret,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const WAIT: Duration = Duration::from_secs(300);

fn token_file() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("FERRY_TEST_GOOGLE_TOKEN_FILE") {
        return Some(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".config/ferry/test-drive.token"))
}

fn open_browser(url: &str) -> bool {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(url)
        .status()
        .is_ok_and(|status| status.success())
}

/// Waits for the browser to arrive at the loopback address and returns the
/// query string it came with.
async fn receive_redirect(listener: &TcpListener) -> std::io::Result<String> {
    loop {
        let (mut socket, _) = listener.accept().await?;
        let mut request = Vec::new();
        let mut buffer = [0_u8; 2048];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 16 * 1024 {
            let read = socket.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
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
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        socket.write_all(answer.as_bytes()).await?;
        socket.shutdown().await.ok();
        if let Some(query) = query {
            return Ok(query);
        }
    }
}

fn keep(path: &PathBuf, token: &Secret) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(token.expose().as_bytes())?;
    file.write_all(b"\n")
}

async fn run() -> Result<(), String> {
    let client_id = std::env::var("FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID")
        .ok()
        .filter(|id| !id.trim().is_empty())
        .ok_or(
            "FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID is not set. Create a Desktop-type OAuth \
             client (docs/guides/google-client-id.md, \"For the command-line tool\") and put \
             its ID in ~/.config/ferry/dev.env",
        )?;
    let secret = std::env::var("FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET").unwrap_or_default();
    let path = token_file().ok_or("HOME is not set, so there is nowhere to keep the token")?;

    let config = OAuthConfig::new(client_id).with_client_secret(secret);
    let http = ferry_store::backend::drive::default_client().map_err(|e| e.to_string())?;
    let oauth = OAuthClient::new(config.clone(), http);

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| format!("could not listen on the loopback address: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let request = oauth
        .begin(&Redirect::Loopback { port }, None)
        .map_err(|e| e.to_string())?;

    println!("Opening the browser to sign in to Google.");
    println!("Use the TEST account. If Google warns that the app is unverified,");
    println!("choose Advanced and continue: the app is your own client.");
    if !open_browser(&request.url) {
        println!("The browser did not open. Open this address yourself:\n");
        println!("{}\n", request.url);
    }
    println!("Waiting for the sign-in to finish (up to five minutes)...");

    let query = tokio::time::timeout(WAIT, receive_redirect(&listener))
        .await
        .map_err(|_| "no sign-in arrived in five minutes")?
        .map_err(|e| format!("the redirect could not be read: {e}"))?;
    let code = request
        .code_from_redirect(&query)
        .map_err(|e| format!("the sign-in did not complete: {e}"))?;
    let tokens = oauth
        .exchange(&request, &code)
        .await
        .map_err(|e| format!("the code could not be exchanged: {e}"))?;
    let refresh = tokens
        .refresh_token
        .ok_or("Google returned no refresh token")?;
    keep(&path, &refresh).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    println!("Signed in. The refresh token is in {}", path.display());
    println!("(readable only by you; it is not in the repository).");

    // Prove it works, and say which account it is.
    let store = Arc::new(MemoryTokenStore::with_token(refresh.expose()));
    let connection = DriveConnection::builder(config, store)
        .build()
        .map_err(|e| e.to_string())?;
    match connection.account().await {
        Ok(account) => println!(
            "Drive answers for {}.",
            account
                .email
                .as_deref()
                .unwrap_or("an account with no email")
        ),
        Err(error) => return Err(format!("signed in, but Drive refused a request: {error}")),
    }
    println!("Now run: make test-drive");
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("drive-login: {message}");
            ExitCode::FAILURE
        }
    }
}
