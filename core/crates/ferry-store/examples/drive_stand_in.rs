//! A stand-in for Google Drive on this computer, for trying the Android app
//! whole: `make android-drive-walk`. It never talks to Google.
//!
//! It is the fake the backend's own tests run against
//! (`tests/drive/fake.rs`), with the one page the tests have no use for:
//! the sign-in page, with a button for each way it can end. A debug build
//! is pointed at it by a file in its own folder; a release build cannot be.
//!
//!     drive_stand_in [PORT]        (default 18765)
//!
//! What a script may ask of it, beside what Drive answers:
//! `/stand-in/files` lists what is there and what is in its trash,
//! `/stand-in/revoke` ends every sign-in as Google does when access is
//! taken away, `/stand-in/api-off` makes the next listing say the Drive API
//! is not switched on.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    missing_docs,
    unreachable_pub,
    dead_code
)]

use std::collections::HashMap;
use std::net::TcpListener;
use std::sync::OnceLock;

use wiremock::matchers::{body_string_contains, method, path, path_regex};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

#[path = "../tests/drive/fake.rs"]
mod fake;

use fake::{DOCUMENT, FakeDrive, Fault, ROOT_ID};

static PORT: OnceLock<u16> = OnceLock::new();

/// Where the fake listens: only on this computer.
pub async fn own_server() -> MockServer {
    let port = PORT.get().copied().unwrap_or(18765);
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("the port is free");
    MockServer::builder().listener(listener).start().await
}

/// Google's sign-in page, as far as Ferry can tell the difference.
fn sign_in_page(request: &Request) -> ResponseTemplate {
    let asked: HashMap<String, String> = request
        .url
        .query_pairs()
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    let of = |name: &str| asked.get(name).cloned().unwrap_or_default();
    let back = |answer: &str| {
        format!("{}?{answer}&amp;state={}", of("redirect_uri"), of("state"))
            .replace('"', "")
            .replace('<', "")
    };
    let html = format!(
        "<!doctype html><meta name=viewport content='width=device-width'>\
         <title>Not Google</title><body style='font:20px sans-serif;padding:24px'>\
         <h2>Stand-in for Google</h2><p>Nothing here is Google's.</p>\
         <p><a href=\"{}\">Allow</a></p><p><a href=\"{}\">Refuse</a></p>\
         <p><a href=\"{}\">Policy</a></p>\
         <p><a href=\"{}\">Allow without Drive</a></p>",
        back("code=4/fake-authorization-code"),
        back("error=access_denied"),
        back("error=admin_policy_enforced"),
        back("code=unticked"),
    );
    ResponseTemplate::new(200).set_body_raw(html, "text/html")
}

fn fill(drive: &FakeDrive) {
    let photos = drive.add_folder(ROOT_ID, "Photos");
    drive.add(&photos, "one.txt", "text/plain", b"from-drive\n");
    drive.add(&photos, "two.txt", "text/plain", b"also-from-drive\n");
    drive.add(ROOT_ID, "Read me.txt", "text/plain", b"A file in Drive.\n");
    drive.add(ROOT_ID, "Trip plan", DOCUMENT, b"");
}

#[tokio::main]
async fn main() {
    if let Some(port) = std::env::args().nth(1).and_then(|port| port.parse().ok()) {
        let _ = PORT.set(port);
    }
    let (drive, server) = FakeDrive::start().await;
    fill(&drive);
    Mock::given(method("GET"))
        .and(path("/o/oauth2/v2/auth"))
        .respond_with(sign_in_page)
        .with_priority(1)
        .mount(&server)
        .await;
    // Drive's box was left unticked: a sign-in, without the permission.
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(body_string_contains("code=unticked"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"access_token":"none","expires_in":3599,"refresh_token":"none","scope":"openid","token_type":"Bearer"}"#,
            "application/json",
        ))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex("^/stand-in/"))
        .respond_with(move |request: &Request| match request.url.path() {
            "/stand-in/files" => {
                let state = drive.lock();
                let mut lines = vec![format!("deleted-for-good {}", state.permanent_deletes)];
                for file in state.files.values() {
                    let folder = file
                        .parent
                        .as_ref()
                        .and_then(|parent| state.files.get(parent))
                        .map_or("", |parent| parent.name.as_str());
                    let place = if file.trashed { "trash" } else { "there" };
                    let content = String::from_utf8_lossy(&file.content);
                    lines.push(format!("{place} {folder}/{} {}", file.name, content.trim()));
                }
                ResponseTemplate::new(200).set_body_string(lines.join("\n"))
            }
            "/stand-in/revoke" => {
                drive.revoke_grant();
                ResponseTemplate::new(200)
            }
            "/stand-in/api-off" => {
                drive.inject(Fault::Status {
                    method: "GET",
                    path: "/drive/v3/files",
                    status: 403,
                    reason: "accessNotConfigured",
                    retry_after: None,
                });
                ResponseTemplate::new(200)
            }
            _ => ResponseTemplate::new(404),
        })
        .with_priority(1)
        .mount(&server)
        .await;
    println!("A stand-in for Google Drive: {}", server.uri());
    std::future::pending::<()>().await;
}
