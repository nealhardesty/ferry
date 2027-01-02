//! Signing in against a stand-in for Google on the loopback address.
//!
//! The stand-in answers the four requests a sign-in makes (the token
//! exchange, the revocation, `about` and a listing) and records what it
//! was sent. Nothing here has met Google: that is `make test-drive`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use crate::accounts::AccountState;
use crate::connections::{ConnectionDraft, ConnectionSettings, DriveSettings};
use crate::core::testing::started;
use crate::core::{Core, CoreConfig};
use crate::drive::{DriveRedirect, DriveSignInDraft, client_secret_name};
use crate::error::ErrorKind;
use crate::locations::LocationDraft;
use crate::registry::account_secret;
use crate::services::{SecretStore, Services};

const CLIENT: &str = "123456-synthetic.apps.googleusercontent.com";
const REFRESH: &str = "1//synthetic-refresh-token";

/// A stand-in for Google: its address, and every request it was sent.
struct Fake {
    base: String,
    seen: Arc<Mutex<Vec<String>>>,
    /// Who signs in.
    who: Arc<Mutex<String>>,
}

impl Fake {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let who = Arc::new(Mutex::new("someone@example.com".to_owned()));
        let signs_in = Arc::clone(&who);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = Vec::new();
                let mut buffer = [0_u8; 4096];
                let (head, length) = loop {
                    let Ok(read) = stream.read(&mut buffer) else {
                        break (String::new(), 0);
                    };
                    request.extend_from_slice(&buffer[..read]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&request[..end]).into_owned();
                        let length = head
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        break (head, end + 4 + length);
                    }
                    if read == 0 {
                        break (String::new(), 0);
                    }
                };
                while request.len() < length {
                    let Ok(read) = stream.read(&mut buffer) else {
                        break;
                    };
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                }
                let line = head.lines().next().unwrap_or("").to_owned();
                let body = String::from_utf8_lossy(&request[head.len().min(request.len())..])
                    .trim()
                    .to_owned();
                let target = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                let answer = if target.starts_with("/token") {
                    format!(
                        r#"{{"access_token":"synthetic-access","expires_in":3600,"refresh_token":"{REFRESH}","scope":"https://www.googleapis.com/auth/drive","token_type":"Bearer"}}"#
                    )
                } else if target.starts_with("/drive/v3/about") {
                    format!(
                        r#"{{"user":{{"emailAddress":"{}","displayName":"Some One"}},"storageQuota":{{"limit":"1000","usage":"10"}}}}"#,
                        signs_in.lock().unwrap()
                    )
                } else if target.starts_with("/drive/v3/files/root") {
                    r#"{"id":"root-id"}"#.to_owned()
                } else if target.starts_with("/drive/v3/files") {
                    r#"{"files":[]}"#.to_owned()
                } else {
                    "{}".to_owned()
                };
                log.lock().unwrap().push(format!("{line}\n{body}"));
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{answer}",
                    answer.len()
                );
            }
        });
        Self { base, seen, who }
    }

    fn saw(&self, start: &str) -> bool {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .any(|request| request.starts_with(start))
    }
}

fn draft(account_id: Option<i64>, client_id: &str) -> DriveSignInDraft {
    DriveSignInDraft {
        client_id: client_id.to_owned(),
        client_secret: None,
        redirect: DriveRedirect::ReversedClientId,
        account_id,
        login_hint: None,
        keep: false,
    }
}

/// What the Android app asks for: its own package name as the scheme, and
/// a sign-in that outlives the process.
fn kept_draft() -> DriveSignInDraft {
    DriveSignInDraft {
        redirect: DriveRedirect::Custom {
            uri: "com.example.app:/oauth2redirect".into(),
        },
        keep: true,
        ..draft(None, CLIENT)
    }
}

fn answer(begun: &super::DriveSignIn) -> String {
    format!(
        "{}?state={}&code=synthetic-code&scope=x",
        begun.redirect_uri,
        state_of(&begun.url)
    )
}

fn state_of(url: &str) -> String {
    url.split(['?', '&'])
        .find_map(|part| part.strip_prefix("state="))
        .expect("the address carries a state")
        .to_owned()
}

fn holds(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn the_callback_scheme_is_the_client_id_reversed() {
    assert_eq!(
        super::drive_callback_scheme(CLIENT.to_owned()).unwrap(),
        "com.googleusercontent.apps.123456-synthetic"
    );
    let wrong = super::drive_callback_scheme("not a client".to_owned()).unwrap_err();
    assert_eq!(wrong.kind(), ErrorKind::Auth);
}

#[test]
fn a_sign_in_keeps_its_token_and_client_in_the_secret_store_and_nowhere_else() {
    let fake = Fake::start();
    let (core, dir) = started();
    core.shared.drive.point_at(&fake.base);
    let secrets = Arc::clone(&core.shared.services.secrets);
    crate::runtime::block_on(async {
        // Nothing is recorded by beginning.
        let begun = core.begin_drive_sign_in(draft(None, CLIENT)).await?;
        assert!(
            begun
                .url
                .starts_with(&format!("{}/o/oauth2/v2/auth?", fake.base))
        );
        assert!(begun.url.contains("code_challenge=") && !begun.url.contains("secret"));
        assert_eq!(
            begun.callback_scheme.as_deref(),
            Some("com.googleusercontent.apps.123456-synthetic")
        );
        assert!(
            begun
                .redirect_uri
                .starts_with("com.googleusercontent.apps.123456-synthetic:")
        );
        assert!(!format!("{begun:?}").contains("synthetic"));
        assert!(core.accounts().await?.is_empty());

        // A redirect that answers some other request is refused, and the
        // sign-in still waits for its own.
        let forged = core
            .complete_drive_sign_in(begun.id, "?state=someone-elses&code=x".into())
            .await
            .unwrap_err();
        assert_eq!(forged.kind(), ErrorKind::Auth);
        assert!(core.accounts().await?.is_empty());
        assert!(!fake.saw("POST /token"));

        let redirect = format!(
            "{}?state={}&code=synthetic-code",
            begun.redirect_uri,
            state_of(&begun.url)
        );
        let account = core
            .complete_drive_sign_in(begun.id, redirect.clone())
            .await?;
        assert_eq!(account.display_name, "someone@example.com");
        assert_eq!(account.login.as_deref(), Some("someone@example.com"));
        assert_eq!(account.state, AccountState::Ok);
        assert!(account.has_token);
        assert!(fake.saw("POST /token"));
        // Once: the same redirect a second time is not a sign-in.
        let again = core
            .complete_drive_sign_in(begun.id, redirect)
            .await
            .unwrap_err();
        assert_eq!(again.detail().code, "drive.sign-in.unknown");

        // The token and the client are in the secret store...
        assert_eq!(
            secrets.get(account_secret(account.id)).await?.as_deref(),
            Some(REFRESH)
        );
        let client = secrets.get(client_secret_name(account.id)).await?.unwrap();
        assert!(client.contains(CLIENT));
        // ...and in no file the core wrote.
        let mut stack = vec![dir.path().to_path_buf()];
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    for secret in [REFRESH, "123456-synthetic", "synthetic-access"] {
                        assert!(!holds(&bytes, secret), "{secret} is in {}", path.display());
                    }
                }
            }
        }

        // The sign-in works, and a connection through it opens.
        let who = core.drive_account_info(account.id).await?;
        assert_eq!(who.email.as_deref(), Some("someone@example.com"));
        assert_eq!((who.used, who.total), (Some(10), Some(1000)));
        assert!(!core.drive_needs_sign_in(account.id).await?);
        assert!(
            core.backends()
                .iter()
                .any(|b| b.kind == crate::connections::ConnectionKind::GoogleDrive && b.built)
        );
        let connection = core
            .add_connection(ConnectionDraft {
                name: "Drive".into(),
                settings: ConnectionSettings::GoogleDrive {
                    drive: DriveSettings::default(),
                },
                secret: None,
                account_id: Some(account.id),
            })
            .await?;
        let location = core
            .add_location(LocationDraft {
                name: "My Drive".into(),
                connection_id: Some(connection.id),
                path: String::new(),
                bookmark: None,
                create_folder: false,
                probe: false,
            })
            .await?;
        let listed = core
            .list(
                location.id,
                String::new(),
                crate::files::ListRequest::default(),
            )
            .await?;
        assert!(listed.entries.is_empty());
        assert!(fake.saw("GET /drive/v3/files"));

        // Signing in again uses the client the account already has.
        let second = core
            .begin_drive_sign_in(draft(Some(account.id), ""))
            .await?;
        assert!(second.url.contains("123456-synthetic"));
        core.cancel_drive_sign_in(second.id);

        // Signed out: revoked at Google, the token gone, the account and
        // its client kept for signing in again.
        let out = core.drive_sign_out(account.id).await?;
        assert_eq!(out.state, AccountState::NeedsSignIn);
        assert!(fake.saw("POST /revoke"));
        assert!(secrets.get(account_secret(account.id)).await?.is_none());
        assert!(secrets.get(client_secret_name(account.id)).await?.is_some());
        assert!(core.drive_needs_sign_in(account.id).await?);

        // Removed, the client goes too (its connection first).
        core.remove_location(location.id).await?;
        core.remove_connection(connection.id).await?;
        core.remove_account(account.id).await?;
        assert!(secrets.get(client_secret_name(account.id)).await?.is_none());
        Ok::<_, crate::error::FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_sign_in_the_user_declines_records_nothing() {
    let fake = Fake::start();
    let (core, _dir) = started();
    core.shared.drive.point_at(&fake.base);
    crate::runtime::block_on(async {
        let none = core.begin_drive_sign_in(draft(None, "")).await.unwrap_err();
        assert_eq!(none.detail().code, "drive.client.missing");
        let begun = core.begin_drive_sign_in(draft(None, CLIENT)).await?;
        let declined = core
            .complete_drive_sign_in(
                begun.id,
                format!("?error=access_denied&state={}", state_of(&begun.url)),
            )
            .await
            .unwrap_err();
        assert_eq!(declined.kind(), ErrorKind::Cancelled);
        assert!(core.accounts().await?.is_empty());
        assert!(!fake.saw("POST /token"));
        // A Drive connection with no account says to sign in.
        let connection = core
            .add_connection(ConnectionDraft {
                name: "Drive".into(),
                settings: ConnectionSettings::GoogleDrive {
                    drive: DriveSettings::default(),
                },
                secret: None,
                account_id: None,
            })
            .await?;
        let location = core
            .add_location(LocationDraft {
                name: "My Drive".into(),
                connection_id: Some(connection.id),
                path: String::new(),
                bookmark: None,
                create_folder: false,
                probe: false,
            })
            .await?;
        let refused = core
            .list(
                location.id,
                String::new(),
                crate::files::ListRequest::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "connection.drive.account.missing");
        Ok::<_, crate::error::FerryError>(())
    })
    .unwrap();
}

const KEPT: &str = "drive.sign-in";

/// A core over folders and secrets that outlive it, pointed at the fake:
/// starting a second one is the app being ended and opened again.
async fn core_over(config: &CoreConfig, secrets: &Arc<dyn SecretStore>, fake: &Fake) -> Arc<Core> {
    let services = Services {
        secrets: Arc::clone(secrets),
        platform_stores: Vec::new(),
    };
    let core = Core::start(config.clone(), services).await.unwrap();
    core.shared.drive.point_at(&fake.base);
    core
}

#[test]
fn a_kept_sign_in_is_finished_by_the_next_process_and_then_gone() {
    let fake = Fake::start();
    let (config, _dir) = crate::core::testing::config();
    let secrets = Services::in_memory().secrets;
    crate::runtime::block_on(async {
        let first = core_over(&config, &secrets, &fake).await;
        assert!(first.resume_drive_sign_in().await?.is_none());
        let begun = first.begin_drive_sign_in(kept_draft()).await?;
        assert_eq!(begun.redirect_uri, "com.example.app:/oauth2redirect");
        assert_eq!(begun.callback_scheme, None);
        assert!(begun.url.contains("com.example.app"));
        // Asked again in the same process, it is the same one.
        let same = first.resume_drive_sign_in().await?.unwrap();
        assert!(same == begun);
        first.stop().await;
        drop(first);

        let next = core_over(&config, &secrets, &fake).await;
        let resumed = next.resume_drive_sign_in().await?.unwrap();
        assert!(resumed.url == begun.url && resumed.redirect_uri == begun.redirect_uri);
        // Bound to its own state, in this process too.
        let forged = next
            .complete_drive_sign_in(resumed.id, "x:/y?state=someone-elses&code=x".into())
            .await
            .unwrap_err();
        assert_eq!(forged.kind(), ErrorKind::Auth);
        assert!(!fake.saw("POST /token"));
        assert!(secrets.get(KEPT.into()).await?.is_some());
        let account = next
            .complete_drive_sign_in(resumed.id, answer(&begun))
            .await?;
        assert_eq!(account.login.as_deref(), Some("someone@example.com"));
        assert!(secrets.get(KEPT.into()).await?.is_none());
        assert!(next.resume_drive_sign_in().await?.is_none());
        Ok::<_, crate::error::FerryError>(())
    })
    .unwrap();
}

#[test]
fn only_the_last_kept_sign_in_counts_and_every_end_removes_it() {
    let fake = Fake::start();
    let (core, _dir) = started();
    core.shared.drive.point_at(&fake.base);
    let secrets = Arc::clone(&core.shared.services.secrets);
    crate::runtime::block_on(async {
        // Beginning another forgets the one before.
        let old = core.begin_drive_sign_in(kept_draft()).await?;
        let new = core.begin_drive_sign_in(kept_draft()).await?;
        let late = core
            .complete_drive_sign_in(old.id, answer(&old))
            .await
            .unwrap_err();
        assert_eq!(late.detail().code, "drive.sign-in.unknown");
        assert!(core.resume_drive_sign_in().await?.unwrap() == new);

        // Google refused: over, and not to be answered again.
        let refused = format!("?error=admin_policy_enforced&state={}", state_of(&new.url));
        let error = core
            .complete_drive_sign_in(new.id, refused.clone())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Auth);
        assert!(secrets.get(KEPT.into()).await?.is_none());
        let again = core
            .complete_drive_sign_in(new.id, refused)
            .await
            .unwrap_err();
        assert_eq!(again.detail().code, "drive.sign-in.unknown");

        // Cancelled.
        let begun = core.begin_drive_sign_in(kept_draft()).await?;
        core.cancel_drive_sign_in(begun.id);
        for _ in 0..200 {
            if secrets.get(KEPT.into()).await?.is_none() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(secrets.get(KEPT.into()).await?.is_none());

        // Out of time, for whoever asks and for whoever answers.
        let begun = core.begin_drive_sign_in(kept_draft()).await?;
        let text = secrets.get(KEPT.into()).await?.unwrap();
        let mut kept: serde_json::Value = serde_json::from_str(&text).unwrap();
        kept["until_ms"] = 1.into();
        secrets.set(KEPT.into(), kept.to_string()).await?;
        assert!(core.resume_drive_sign_in().await?.is_none());
        assert!(secrets.get(KEPT.into()).await?.is_none());
        let late = core
            .complete_drive_sign_in(begun.id, answer(&begun))
            .await
            .unwrap_err();
        assert_eq!(late.detail().code, "drive.sign-in.unknown");
        assert!(core.accounts().await?.is_empty());
        assert!(!fake.saw("POST /token"));
        Ok::<_, crate::error::FerryError>(())
    })
    .unwrap();
}

/// Any app on a phone can call the address the browser comes back to.
#[test]
fn an_answer_with_a_wrong_or_missing_state_changes_nothing() {
    let fake = Fake::start();
    let (core, _dir) = started();
    core.shared.drive.point_at(&fake.base);
    let secrets = Arc::clone(&core.shared.services.secrets);
    crate::runtime::block_on(async {
        for keep in [false, true] {
            let begun = core
                .begin_drive_sign_in(DriveSignInDraft {
                    keep,
                    ..kept_draft()
                })
                .await?;
            let kept = secrets.get(KEPT.into()).await?;
            assert_eq!(kept.is_some(), keep);
            let right = state_of(&begun.url);
            for forged in [
                String::new(),
                "com.example.app:/oauth2redirect".to_owned(),
                "?code=4/x".to_owned(),
                "?code=4/x&state=".to_owned(),
                "?code=4/x&state=wrong".to_owned(),
                format!("?code=4/x&state={right}x"),
                format!("?code=4/x&other={right}"),
                // Refusals too: nobody else may end it either.
                "?error=access_denied".to_owned(),
                "?error=access_denied&state=wrong".to_owned(),
                "?error=admin_policy_enforced&state=wrong".to_owned(),
            ] {
                let error = core
                    .complete_drive_sign_in(begun.id, forged.clone())
                    .await
                    .unwrap_err();
                assert_eq!(error.kind(), ErrorKind::Auth, "{forged}");
            }
            assert!(!fake.saw("POST /token"));
            assert!(core.accounts().await?.is_empty());
            assert!(secrets.get(KEPT.into()).await? == kept);
        }
        // The one under way is as good as before.
        let begun = core.resume_drive_sign_in().await?.unwrap();
        core.complete_drive_sign_in(begun.id, answer(&begun))
            .await?;
        assert_eq!(core.accounts().await?.len(), 1);
        Ok::<_, crate::error::FerryError>(())
    })
    .unwrap();
}

/// How `make android-drive-walk` points a debug build at a stand-in. Only this
/// device's own address is taken, so that the file can never send a
/// sign-in anywhere else.
#[cfg(debug_assertions)]
#[test]
fn a_debug_build_takes_a_stand_in_on_this_device_only() {
    let (core, _dir) = started();
    let file = std::path::Path::new(&core.shared.config.support_dir).join("drive-stand-in");
    let begin = || {
        crate::runtime::block_on(core.begin_drive_sign_in(draft(None, CLIENT)))
            .unwrap()
            .url
    };
    assert!(begin().starts_with("https://accounts.google.com/"));
    std::fs::write(&file, "http://127.0.0.1:4321\n").unwrap();
    assert!(begin().starts_with("http://127.0.0.1:4321/o/oauth2/v2/auth?"));
    for elsewhere in ["https://example.com", "http://127.0.0.1:80@example.com", ""] {
        std::fs::write(&file, elsewhere).unwrap();
        assert!(begin().starts_with("https://accounts.google.com/"));
    }
}

/// SPEC §7, P1. The same account signed in to as another person reaches
/// another Drive: what its syncs remember is not true of that one.
#[test]
fn nothing_is_lost_when_another_person_signs_in_to_an_account() {
    let fake = Fake::start();
    let (core, dir) = started();
    core.shared.drive.point_at(&fake.base);
    crate::runtime::block_on(async {
        let begun = core.begin_drive_sign_in(draft(None, CLIENT)).await?;
        let account = core
            .complete_drive_sign_in(begun.id, answer(&begun))
            .await?;
        let connection = core
            .add_connection(ConnectionDraft {
                name: "Drive".into(),
                settings: ConnectionSettings::GoogleDrive {
                    drive: DriveSettings::default(),
                },
                secret: None,
                account_id: Some(account.id),
            })
            .await?;
        let drive = core
            .add_location(LocationDraft {
                name: "My Drive".into(),
                connection_id: Some(connection.id),
                path: String::new(),
                bookmark: None,
                create_folder: false,
                probe: false,
            })
            .await?;
        let here = core
            .add_location(crate::core::testing::device_draft(
                "Here",
                &dir.path().join("here"),
                true,
            ))
            .await?;
        let sync = core
            .add_sync(crate::syncs::new_sync_draft(
                "Notes".into(),
                here.id,
                vec![drive.id],
                crate::syncs::SyncMode::TwoWay,
            ))
            .await?
            .sync
            .sync
            .id;
        let db = &core.shared.db;
        let id = ferry_db::SyncId(sync);
        let pair = db.pairs(id)?.remove(0).id;
        db.establish_snapshot(pair, None, None, 1)?;

        // The same person again: nothing is another.
        let begun = core
            .begin_drive_sign_in(draft(Some(account.id), ""))
            .await?;
        core.complete_drive_sign_in(begun.id, answer(&begun))
            .await?;
        assert!(db.pair(pair)?.snapshot_since.is_some());
        assert!(!db.sync(id)?.needs_preview);

        // A deletion that could be resumed, for the person before.
        let spec = ferry_db::NewTransfer::new(
            ferry_db::TransferKind::Delete,
            ferry_db::LocationId(drive.id),
            vec!["a".into()],
        );
        let job = db.enqueue_transfer(&spec, 1)?.id;
        db.fail_transfer(job, "unreachable", None, 2)?;

        *fake.who.lock().unwrap() = "another@example.com".into();
        let begun = core
            .begin_drive_sign_in(draft(Some(account.id), ""))
            .await?;
        let now = core
            .complete_drive_sign_in(begun.id, answer(&begun))
            .await?;
        assert_eq!(now.login.as_deref(), Some("another@example.com"));
        assert!(db.pair(pair)?.snapshot_since.is_none());
        assert!(db.sync(id)?.needs_preview);
        core.resume_transfer(job.0).unwrap_err();

        // The app ends after Google answered and before it was written down
        // who that is: taken for another person's at the next start.
        let job = db.enqueue_transfer(&spec, 3)?.id;
        db.establish_snapshot(pair, None, None, 4)?;
        super::settle_cut_short(db)?;
        assert!(db.pair(pair)?.snapshot_since.is_some(), "not cut short");
        db.set_meta(&format!("drive.signing-in.{}", account.id), "1")?;
        super::settle_cut_short(db)?;
        assert!(db.pair(pair)?.snapshot_since.is_none());
        assert_eq!(db.transfer(job)?.state, ferry_db::TransferState::Failed);
        assert_eq!(db.account(ferry_db::AccountId(account.id))?.login, None);
        Ok::<_, crate::error::FerryError>(())
    })
    .unwrap();
}
