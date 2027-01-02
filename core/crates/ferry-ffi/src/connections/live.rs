//! Signing in for real, and what a failed sign-in may say.
//!
//! The first half needs the test stores (`make stores-up`, then
//! `eval "$(scripts/stores/env.sh)"`) and skips loudly without them. The
//! second half needs nothing and always runs.
//!
//! Written after the SMB password was once passed in the user name's
//! place: every sign-in with an account failed, and the server's refusal,
//! which names the user, carried the password out in an error message.

// A skipped test says so where the person running it will see.
#![allow(clippy::print_stderr)]

use std::sync::Arc;

use super::*;
use crate::core::testing::started;
use crate::events::testing::Recorder;
use crate::files::ListRequest;
use crate::locations::LocationDraft;

/// The Samba container's settings, or `None` with the reason on standard
/// error.
#[cfg(feature = "smb")]
fn samba(test: &str) -> Option<(SmbSettings, String)> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let found = (|| {
        Some((
            SmbSettings {
                host: var("FERRY_TEST_SMB_HOST")?,
                away_host: None,
                port: var("FERRY_TEST_SMB_PORT")?.parse().ok()?,
                share: var("FERRY_TEST_SMB_SHARE")?,
                user: Some(var("FERRY_TEST_SMB_USER")?),
                domain: None,
                sign_in: SmbSignIn::Account,
            },
            var("FERRY_TEST_SMB_PASSWORD")?,
        ))
    })();
    if found.is_none() {
        eprintln!(
            "SKIPPED {test}: the Samba test store is not set up. Run `make stores-up` and \
             `eval \"$(scripts/stores/env.sh)\"` (FERRY_TEST_SMB_HOST, _PORT, _SHARE, _USER, \
             _PASSWORD)."
        );
    }
    found
}

fn draft(settings: ConnectionSettings, secret: &str) -> ConnectionDraft {
    ConnectionDraft {
        name: "Server".into(),
        settings,
        secret: Some(secret.to_owned()),
        account_id: None,
    }
}

fn location(connection_id: i64) -> LocationDraft {
    LocationDraft {
        name: format!("Top of {connection_id}"),
        connection_id: Some(connection_id),
        path: String::new(),
        bookmark: None,
        create_folder: false,
        probe: false,
    }
}

/// Everything a report can show or a log can print, as one text.
fn everything(report: &ConnectionReport) -> String {
    let mut text = format!("{report:?}\n{}", report.summary);
    for line in &report.lines {
        text.push_str(&format!("\n{} {}", line.label, line.value));
    }
    if let Some(failure) = &report.failure {
        text.push_str(&said(failure));
    }
    text
}

/// Every form of an error a screen or a log could show.
fn said(error: &FerryError) -> String {
    let detail = error.detail();
    format!(
        "\n{error}\n{error:?}\n{detail:?}\n{}\n{:?}\n{:?}",
        detail.code, detail.message, detail.path
    )
}

/// Samba lists its shares through a helper that can fail on its own (SPEC
/// §27). A share that is named is judged by itself, and only by itself.
#[cfg(feature = "smb")]
#[test]
fn a_share_that_opens_is_taken_though_the_list_of_shares_fails() {
    const NAME: &str = "a_share_that_opens_is_taken_though_the_list_of_shares_fails";
    let Some((mut settings, password)) = samba(NAME) else {
        return;
    };
    let Some(port) = std::env::var("FERRY_TEST_SMB_NOLIST_PORT")
        .ok()
        .and_then(|port| port.parse().ok())
    else {
        eprintln!("SKIPPED {NAME}: FERRY_TEST_SMB_NOLIST_PORT is not set (scripts/stores/env.sh).");
        return;
    };
    settings.port = port;
    let (core, _dir) = started();
    let test = |share: &str, password: &str| {
        let mut smb = settings.clone();
        share.clone_into(&mut smb.share);
        let run = core
            .test_connection_draft(draft(ConnectionSettings::Smb { smb }, password))
            .unwrap();
        runtime::block_on(run.wait()).unwrap()
    };
    let named = test(&settings.share, &password);
    assert!(named.ok, "{named:?}");
    assert!(
        named
            .lines
            .iter()
            .any(|line| line.value == "the server could not list them"),
        "the server listed its shares, so this shows nothing: {named:?}"
    );
    // The share's own failures, and the sign-in's, are said as before.
    let absent = test("no-such-share", &password);
    assert!(!absent.ok, "{absent:?}");
    assert_ne!(absent.state, ConnectionState::NeedsSignIn, "{absent:?}");
    let refused = test(&settings.share, "wrong-Synthetic-pw-7732");
    assert_eq!(refused.state, ConnectionState::NeedsSignIn, "{refused:?}");
    // With no share named there is only the list.
    let all = test("", &password);
    assert!(!all.ok, "{all:?}");
}

#[cfg(feature = "smb")]
#[test]
fn samba_takes_the_account_and_a_wrong_password_is_refused_without_being_repeated() {
    const WRONG: &str = "wrong-Synthetic-pw-7731";
    let Some((settings, password)) =
        samba("samba_takes_the_account_and_a_wrong_password_is_refused_without_being_repeated")
    else {
        return;
    };
    let smb = |settings: &SmbSettings| ConnectionSettings::Smb {
        smb: settings.clone(),
    };
    let (core, _dir) = started();
    let recorder = Arc::new(Recorder::default());
    runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        // The account signs in: tested as a draft, saved, and used.
        let tried = core
            .test_connection_draft(draft(smb(&settings), &password))?
            .wait()
            .await?;
        assert!(tried.ok, "{tried:?}");
        assert_eq!(tried.state, ConnectionState::Ok);
        let saved = core
            .add_connection(draft(smb(&settings), &password))
            .await?;
        let report = core.test_connection(saved.id).await?.wait().await?;
        assert!(report.ok, "{report:?}");
        assert!(!everything(&report).contains(&password));
        let place = core.add_location(location(saved.id)).await?;
        let name = format!("ffi-sign-in-{}.txt", std::process::id());
        core.write_small(place.id, name.clone(), b"signed in".to_vec(), true)
            .await?;
        let listed = core
            .list(place.id, String::new(), ListRequest::default())
            .await?;
        assert!(listed.entries.iter().any(|entry| entry.name == name));
        assert_eq!(
            core.read_range(place.id, name.clone(), 0, 20).await?,
            b"signed in"
        );
        core.delete(place.id, name, false)?.wait().await?;

        // A wrong password: refused as a sign-in, and said nowhere.
        let refused = core
            .test_connection_draft(draft(smb(&settings), WRONG))?
            .wait()
            .await?;
        assert!(!refused.ok);
        assert_eq!(refused.state, ConnectionState::NeedsSignIn, "{refused:?}");
        assert_eq!(refused.failure.as_ref().unwrap().kind(), ErrorKind::Auth);
        let text = everything(&refused);
        assert!(!text.contains(WRONG), "the password is in: {text}");
        assert!(!text.contains(&password));
        // And through a saved connection and a location, as an error.
        let bad = core.add_connection(draft(smb(&settings), WRONG)).await?;
        let place = core.add_location(location(bad.id)).await?;
        let error = core
            .list(place.id, String::new(), ListRequest::default())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Auth);
        assert!(!said(&error).contains(WRONG), "{}", said(&error));
        Ok::<_, FerryError>(())
    })
    .unwrap();
    let events = format!("{:?}", recorder.events());
    assert!(!events.contains(&password) && !events.contains(WRONG));
}

/// No server at all: every kind of connection fails, and none of the
/// failures repeats its secret, in any form a screen or a log could show.
#[test]
fn a_failed_sign_in_never_says_its_secret() {
    const SECRET: &str = "Synthetic-Secret-48151623";
    let smb = ConnectionSettings::Smb {
        smb: SmbSettings {
            host: "127.0.0.1".into(),
            away_host: None,
            port: 1,
            share: "media".into(),
            user: Some("someone".into()),
            domain: Some("WORKGROUP".into()),
            sign_in: SmbSignIn::Account,
        },
    };
    let s3 = ConnectionSettings::S3 {
        s3: S3Settings {
            endpoint: Some("http://127.0.0.1:1".into()),
            region: None,
            bucket: "ferry".into(),
            prefix: None,
            access_key_id: "AKIDEXAMPLE".into(),
            virtual_host_style: false,
        },
    };
    let ssh = ConnectionSettings::Ssh {
        ssh: crate::ssh::SshSettings {
            host: "127.0.0.1".into(),
            away_host: None,
            port: 1,
            user: "someone".into(),
            sign_in: crate::ssh::SshSignIn::Password,
            public_key: None,
            host_key: Some(
                crate::ssh::ssh_make_key(String::new()).map_or(String::new(), |k| k.public_key),
            ),
            folder: None,
            terminal: crate::ssh::SshTerminal::Automatic,
            files: None,
        },
    };
    let dav = |user: Option<&str>| ConnectionSettings::WebDav {
        webdav: WebDavSettings {
            url: "http://127.0.0.1:1/dav".into(),
            user: user.map(str::to_owned),
            pinned_certificate: None,
        },
    };
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        for settings in [smb, s3, dav(Some("someone")), dav(None), ssh] {
            let draft = draft(settings, SECRET);
            assert!(!format!("{draft:?}").contains(SECRET));
            let tried = core.test_connection_draft(draft.clone())?.wait().await?;
            assert!(!tried.ok);
            assert!(
                !everything(&tried).contains(SECRET),
                "{}",
                everything(&tried)
            );
            let saved = core.add_connection(draft).await?;
            assert!(!format!("{saved:?}").contains(SECRET));
            let report = core.test_connection(saved.id).await?.wait().await?;
            assert!(
                !everything(&report).contains(SECRET),
                "{}",
                everything(&report)
            );
            // Used through a location, the failure is an error, not a report.
            let place = core.add_location(location(saved.id)).await?;
            let error = core
                .list(place.id, String::new(), ListRequest::default())
                .await
                .unwrap_err();
            assert!(!said(&error).contains(SECRET), "{}", said(&error));
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
    assert!(!format!("{:?}", recorder.events()).contains(SECRET));
    // And it is in no file the core wrote. (The secret store of these
    // tests is in memory, which is the one place it belongs.)
    let mut stack = vec![dir.path().to_path_buf()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                assert!(
                    !bytes.windows(SECRET.len()).any(|w| w == SECRET.as_bytes()),
                    "the secret is in {}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn an_edit_is_tested_with_the_stored_secret_and_a_certificate_is_only_fetched_over_tls() {
    let (core, _dir) = started();
    runtime::block_on(async {
        let settings = ConnectionSettings::S3 {
            s3: S3Settings {
                endpoint: Some("http://127.0.0.1:1".into()),
                region: None,
                bucket: "ferry".into(),
                prefix: None,
                access_key_id: "AKIDEXAMPLE".into(),
                virtual_host_style: false,
            },
        };
        let saved = core
            .add_connection(draft(settings.clone(), "Stored-Synthetic-Key"))
            .await?;
        // The edit gives no secret: the stored one is used, so the test
        // gets as far as the server (which is not there) instead of
        // stopping at "the secret is missing".
        let mut edit = draft(settings, "");
        edit.secret = None;
        let report = core
            .test_connection_edit(saved.id, edit)
            .await?
            .wait()
            .await?;
        assert!(!report.ok);
        if cfg!(feature = "s3") {
            assert_eq!(report.state, ConnectionState::Unreachable, "{report:?}");
        }
        assert_ne!(
            report.failure.as_ref().map(|f| f.detail().code),
            Some("connection.secret.missing".to_owned())
        );
        assert!(!everything(&report).contains("Stored-Synthetic-Key"));
        // Nothing was recorded on the connection.
        assert_eq!(
            core.connection(saved.id).await?.state,
            ConnectionState::Unknown
        );
        let none = core
            .test_connection_edit(saved.id + 100, draft(dead_dav(), "x"))
            .await;
        assert_eq!(none.err().map(|e| e.kind()), Some(ErrorKind::NotFound));

        let plain = core
            .fetch_certificate("http://127.0.0.1:1".into())
            .await
            .unwrap_err();
        assert_eq!(plain.kind(), ErrorKind::Unsupported);
        if cfg!(feature = "webdav") {
            let dead = core
                .fetch_certificate("https://127.0.0.1:1".into())
                .await
                .unwrap_err();
            assert_eq!(dead.kind(), ErrorKind::Unreachable);
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

fn dead_dav() -> ConnectionSettings {
    ConnectionSettings::WebDav {
        webdav: WebDavSettings {
            url: "http://127.0.0.1:1/dav".into(),
            user: None,
            pinned_certificate: None,
        },
    }
}
