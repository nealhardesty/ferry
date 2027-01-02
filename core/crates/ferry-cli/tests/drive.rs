//! Signing in to Google Drive with the browser on another computer (SPEC
//! §28.5), against a stand-in for Google.

// What a test skips it says on standard error.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::time::Duration;

use common::Bench;

const ASKS: &str = "has what it needs: ";

/// Answers like Google where a debug build asks it, and returns its address.
fn stand_in() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if first.is_empty() {
                    first = line;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body).into_owned();
            let answer = if first.contains("/token") && body.contains("code=right-code") {
                r#"{"access_token":"a","expires_in":3600,"refresh_token":"r",
                    "scope":"https://www.googleapis.com/auth/drive","token_type":"Bearer"}"#
            } else if first.contains("/about") {
                r#"{"user":{"emailAddress":"sam@example.com","displayName":"Sam"}}"#
            } else {
                "{}"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    base
}

/// The command at a terminal of its own, which the system's `script` gives.
fn login(bench: &Bench, answers: &[&dyn Fn(&str) -> String]) -> Option<(String, i32)> {
    let ferry = env!("CARGO_BIN_EXE_ferry");
    let mut script = Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null", ferry, "drive", "login"]);
    } else {
        let line = format!("'{ferry}' drive login");
        script.args(["-qec", &line, "/dev/null"]);
    }
    let started = script
        .env("FERRY_DATA_DIR", bench.path("data"))
        .env("FERRY_SECRETS", "file")
        .env("FERRY_TEST_TOOLS", bench.path("tools"))
        .env(
            "FERRY_GOOGLE_CLIENT_ID",
            "made-up.apps.googleusercontent.com",
        )
        .env("HOME", bench.path("home"))
        // Nobody's browser opens in a test.
        .env("SSH_CONNECTION", "192.0.2.1 50000 192.0.2.2 22")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut script) = started else {
        eprintln!("\n*** SKIPPED the sign-in at a terminal: there is no 'script' here ***\n");
        return None;
    };
    let mut out = script.stdout.take().unwrap();
    let mut keys = script.stdin.take().unwrap();
    let mut shown = Vec::new();
    let mut piece = [0; 1024];
    for (at, answer) in answers.iter().enumerate() {
        while String::from_utf8_lossy(&shown).matches(ASKS).count() <= at {
            let read = out.read(&mut piece).unwrap();
            assert!(read > 0, "never asked: {}", String::from_utf8_lossy(&shown));
            shown.extend_from_slice(&piece[..read]);
        }
        // Echo is off a moment after the question is written.
        std::thread::sleep(Duration::from_millis(300));
        let answer = answer(&String::from_utf8_lossy(&shown));
        keys.write_all(format!("{answer}\n").as_bytes()).unwrap();
        keys.flush().unwrap();
    }
    out.read_to_end(&mut shown).unwrap();
    drop(keys);
    let status = script.wait().unwrap().code().unwrap();
    Some((String::from_utf8_lossy(&shown).into_owned(), status))
}

/// What stands after `name=` in what was shown.
fn after<'a>(shown: &'a str, name: &str) -> &'a str {
    let rest = &shown[shown.find(name).unwrap() + name.len()..];
    rest.split(|letter: char| letter == '&' || letter.is_whitespace())
        .next()
        .unwrap()
}

#[test]
fn the_address_where_a_browser_elsewhere_ends_is_pasted_back() {
    if !cfg!(debug_assertions) {
        eprintln!("\n*** SKIPPED the sign-in: a release build asks only Google itself ***\n");
        return;
    }
    for daemon in [false, true] {
        let mut bench = Bench::new();
        bench.run(&["location", "list"]).ok();
        bench.write("data/drive-stand-in", stand_in().as_bytes());
        if daemon {
            bench.start_daemon();
        }
        // Over SSH nothing is opened, and wrong answers use nothing up.
        let answers: [&dyn Fn(&str) -> String; 4] = [
            &|_| String::new(),
            &|_| "https://accounts.google.com/signin?state=other".to_owned(),
            &|_| "http://127.0.0.1:1/?code=secret-code&state=other".to_owned(),
            &|shown| {
                let state = after(shown, "state=");
                format!("http://127.0.0.1:1/?state={state}&code=right-code")
            },
        ];
        let Some((shown, status)) = login(&bench, &answers) else {
            return;
        };
        assert!(shown.contains("No browser has come here yet"), "{shown}");
        assert!(shown.contains("Finish the sign-in"), "{shown}");
        assert!(shown.contains("another sign-in"), "{shown}");
        assert!(!shown.contains("secret-code"), "{shown}");
        assert!(!shown.contains("right-code"), "{shown}");
        assert_eq!(status, 0, "{shown}");
        assert!(shown.contains("Signed in as sam@example.com"), "{shown}");
    }
}
