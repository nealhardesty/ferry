//! Google's answers in the shapes its documentation shows, replayed by a
//! scripted server, and the requests the client sends, checked field by
//! field. Where `fake.rs` is a model that behaves, this is a script that
//! does not think: a mistake shared by the client and the fake shows here.
//!
//! The bodies follow the documentation as read on 2026-12-22. They were not
//! captured from Google; `make test-drive` is what meets the real thing.

use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::drive::oauth::{
    Authorizer, DRIVE_SCOPE, Endpoints, MemoryTokenStore, OAuthClient, OAuthConfig, Redirect,
    Secret, reversed_client_id,
};
use ferry_store::backend::drive::{DriveConfig, DriveConnection, DriveStore};
use ferry_store::{EntryKind, ErrorKind, Store, StoreExt};
use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::{CLIENT_ID, p};

fn oauth(server: &MockServer) -> OAuthClient {
    OAuthClient::new(
        OAuthConfig::new(CLIENT_ID).with_endpoints(Endpoints::under(&server.uri())),
        reqwest::Client::new(),
    )
}

fn form(request: &Request) -> Vec<(String, String)> {
    reqwest::Url::parse(&format!(
        "http://x/?{}",
        String::from_utf8_lossy(&request.body)
    ))
    .unwrap()
    .query_pairs()
    .map(|(k, v)| (k.into_owned(), v.into_owned()))
    .collect()
}

fn field<'a>(form: &'a [(String, String)], name: &str) -> Option<&'a str> {
    form.iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn query_of(url: &str) -> Vec<(String, String)> {
    reqwest::Url::parse(url)
        .unwrap()
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

async fn drive_at(server: &MockServer) -> DriveStore {
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "ya29.a0-wire",
            "expires_in": 3599,
            "scope": DRIVE_SCOPE,
            "token_type": "Bearer"
        })))
        .mount(server)
        .await;
    let connection = DriveConnection::builder(
        OAuthConfig::new(CLIENT_ID).with_endpoints(Endpoints::under(&server.uri())),
        Arc::new(MemoryTokenStore::with_token("1//wire-refresh")),
    )
    .base_urls(
        format!("{}/drive/v3", server.uri()),
        format!("{}/upload/drive/v3", server.uri()),
    )
    .build()
    .unwrap();
    DriveStore::new(connection, DriveConfig::default().at_folder("0AWireRootId"))
}

// ----- Sign-in -----

#[tokio::test]
async fn the_sign_in_address_is_what_google_documents_for_an_installed_app() {
    let server = crate::own_server().await;
    let client = oauth(&server);
    let request = client
        .begin(&Redirect::ReversedClientId, Some("someone@example.com"))
        .unwrap();
    let query = query_of(&request.url);
    assert!(
        request
            .url
            .starts_with(&format!("{}/o/oauth2/v2/auth?", server.uri()))
    );
    assert_eq!(field(&query, "client_id"), Some(CLIENT_ID));
    assert_eq!(field(&query, "response_type"), Some("code"));
    assert_eq!(
        field(&query, "scope"),
        Some("https://www.googleapis.com/auth/drive")
    );
    assert_eq!(field(&query, "code_challenge_method"), Some("S256"));
    assert_eq!(field(&query, "login_hint"), Some("someone@example.com"));
    assert_eq!(field(&query, "state"), Some(request.state.as_str()));
    // The reversed client ID, one slash (SPEC §8.5).
    assert_eq!(
        field(&query, "redirect_uri"),
        Some("com.googleusercontent.apps.000000000000-not-a-real-client:/oauth2redirect")
    );
    assert_eq!(
        reversed_client_id(CLIENT_ID).unwrap(),
        "com.googleusercontent.apps.000000000000-not-a-real-client"
    );
    // The challenge is the SHA-256 of the verifier, and the verifier is
    // nowhere in the address.
    let challenge = field(&query, "code_challenge").unwrap();
    assert_eq!(challenge.len(), 43);
    let verifier = request.code_verifier.expose();
    assert!((43..=128).contains(&verifier.len()));
    assert!(!request.url.contains(verifier));
    assert!(!query.iter().any(|(k, _)| k == "client_secret"));
    // Each sign-in is its own.
    let again = client.begin(&Redirect::ReversedClientId, None).unwrap();
    assert_ne!(again.state, request.state);
    assert_ne!(again.code_verifier.expose(), verifier);
    assert!(!query_of(&again.url).iter().any(|(k, _)| k == "login_hint"));

    // The loopback form, for a Desktop-type client.
    let loopback = client
        .begin(&Redirect::Loopback { port: 49_152 }, None)
        .unwrap();
    assert_eq!(loopback.redirect_uri, "http://127.0.0.1:49152");
}

#[tokio::test]
async fn the_code_is_exchanged_with_the_verifier_and_no_secret() {
    let server = crate::own_server().await;
    // The answer Google documents for an installed app's exchange.
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string_contains("grant_type=authorization_code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "ya29.a0AfH6SMBx-example",
            "expires_in": 3920,
            "token_type": "Bearer",
            "scope": "https://www.googleapis.com/auth/drive",
            "refresh_token": "1//0gexample-refresh",
            "refresh_token_expires_in": 604_799
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = oauth(&server);
    let request = client.begin(&Redirect::ReversedClientId, None).unwrap();
    let redirect = format!(
        "{}?state={}&code=4%2F0Aexample-code&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive",
        request.redirect_uri, request.state
    );
    let code = request.code_from_redirect(&redirect).unwrap();
    assert_eq!(code.expose(), "4/0Aexample-code");
    let tokens = client.exchange(&request, &code).await.unwrap();
    assert_eq!(tokens.access_token.expose(), "ya29.a0AfH6SMBx-example");
    assert_eq!(
        tokens.refresh_token.as_ref().unwrap().expose(),
        "1//0gexample-refresh"
    );
    assert_eq!(tokens.expires_in, Duration::from_secs(3920));
    assert!(tokens.grants_drive());
    assert!(
        !format!("{tokens:?}").contains("ya29"),
        "tokens are not printed"
    );

    let all = server.received_requests().await.unwrap();
    assert_eq!(all.len(), 1);
    let sent = form(&all[0]);
    assert_eq!(field(&sent, "client_id"), Some(CLIENT_ID));
    assert_eq!(field(&sent, "code"), Some("4/0Aexample-code"));
    assert_eq!(
        field(&sent, "code_verifier"),
        Some(request.code_verifier.expose())
    );
    assert_eq!(
        field(&sent, "redirect_uri"),
        Some(request.redirect_uri.as_str())
    );
    assert_eq!(
        field(&sent, "client_secret"),
        None,
        "an installed app has no secret"
    );
}

#[tokio::test]
async fn a_desktop_clients_secret_is_sent_when_there_is_one() {
    let server = crate::own_server().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "ya29.x", "expires_in": 3599, "token_type": "Bearer",
            "scope": DRIVE_SCOPE, "refresh_token": "1//r"
        })))
        .mount(&server)
        .await;
    let config = OAuthConfig::new(CLIENT_ID)
        .with_client_secret("GOCSPX-not-really-secret")
        .with_endpoints(Endpoints::under(&server.uri()));
    assert!(!format!("{config:?}").contains("GOCSPX"));
    let client = OAuthClient::new(config, reqwest::Client::new());
    let request = client
        .begin(&Redirect::Loopback { port: 5000 }, None)
        .unwrap();
    assert!(
        !request.url.contains("GOCSPX"),
        "never in the browser's address"
    );
    client
        .exchange(&request, &Secret::new("code"))
        .await
        .unwrap();
    client.refresh(&Secret::new("1//r")).await.unwrap();
    for request in server.received_requests().await.unwrap() {
        assert_eq!(
            field(&form(&request), "client_secret"),
            Some("GOCSPX-not-really-secret")
        );
    }
}

#[tokio::test]
async fn a_redirect_that_is_not_this_sign_ins_is_refused() {
    let server = crate::own_server().await;
    let request = oauth(&server)
        .begin(&Redirect::ReversedClientId, None)
        .unwrap();
    let state = &request.state;
    let wrong = request.code_from_redirect("x:/oauth2redirect?state=someone-elses&code=4/abc");
    assert_eq!(wrong.unwrap_err().kind(), ErrorKind::Auth);
    let none = request.code_from_redirect("x:/oauth2redirect?code=4/abc");
    assert_eq!(none.unwrap_err().kind(), ErrorKind::Auth);
    // "Cancel" on the consent page is the user's choice, not a failure.
    let declined = request.code_from_redirect(&format!("?error=access_denied&state={state}"));
    assert_eq!(declined.unwrap_err().kind(), ErrorKind::Cancelled);
    let other = request.code_from_redirect(&format!("?error=server_error&state={state}"));
    assert_eq!(other.unwrap_err().kind(), ErrorKind::Auth);
    let empty = request.code_from_redirect(&format!("?state={state}"));
    assert_eq!(empty.unwrap_err().kind(), ErrorKind::Auth);
    // Only the query string is fine too, as a loopback listener has it.
    assert_eq!(
        request
            .code_from_redirect(&format!("state={state}&code=abc"))
            .unwrap()
            .expose(),
        "abc"
    );
}

#[tokio::test]
async fn consent_without_drive_is_not_a_sign_in() {
    // The consent page lets the user untick a scope. Google then answers
    // 200 with tokens that cannot touch Drive.
    let server = crate::own_server().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "ya29.useless", "expires_in": 3599, "token_type": "Bearer",
            "scope": "openid", "refresh_token": "1//useless"
        })))
        .mount(&server)
        .await;
    let client = oauth(&server);
    let tokens = Arc::new(MemoryTokenStore::new());
    let authorizer = Authorizer::new(client.clone(), tokens.clone());
    let request = client.begin(&Redirect::ReversedClientId, None).unwrap();
    let refused = authorizer
        .complete_sign_in(&request, &Secret::new("code"))
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Auth);
    // Both apps know this fault by these words (`DriveSignInFault`,
    // `DriveFault`): change them in all three places or in none.
    assert!(
        refused
            .to_string()
            .to_lowercase()
            .contains("access to google drive was not granted"),
        "{refused}"
    );
    assert!(
        tokens.peek().is_none(),
        "nothing is kept from a sign-in without Drive"
    );
}

#[tokio::test]
async fn refresh_answers_are_told_apart() {
    let server = crate::own_server().await;
    let client = oauth(&server);
    // Revoked, expired (7 days in Testing), or unused for six months.
    let gone = Mock::given(method("POST"))
        .and(path("/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_grant",
            "error_description": "Token has been expired or revoked."
        })))
        .mount_as_scoped(&server)
        .await;
    let refused = client.refresh(&Secret::new("1//old")).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Auth);
    assert!(!refused.is_retryable());
    assert!(!refused.to_string().contains("1//old"));
    let sent = form(&server.received_requests().await.unwrap()[0]);
    assert_eq!(field(&sent, "refresh_token"), Some("1//old"));
    assert_eq!(field(&sent, "client_id"), Some(CLIENT_ID));
    assert_eq!(field(&sent, "client_secret"), None);
    drop(gone);

    // Google itself failing is not "sign in again".
    let down = Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(503).set_body_string("Service Unavailable"))
        .mount_as_scoped(&server)
        .await;
    let waiting = client.refresh(&Secret::new("1//old")).await.unwrap_err();
    assert_eq!(waiting.kind(), ErrorKind::Unreachable);
    assert!(waiting.is_retryable());
    drop(down);

    // The wrong client ID is a build fault, and says so.
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": "invalid_client",
            "error_description": "The OAuth client was not found."
        })))
        .mount(&server)
        .await;
    let wrong = client.refresh(&Secret::new("1//old")).await.unwrap_err();
    assert_eq!(wrong.kind(), ErrorKind::Auth);
    assert!(wrong.to_string().contains("invalid_client"), "{wrong}");
}

#[tokio::test]
async fn revoking_posts_the_token_and_reads_the_answer() {
    let server = crate::own_server().await;
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .and(body_string_contains("token=1%2F%2Fgood"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .and(body_string_contains("token=1%2F%2Fgone"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_token", "error_description": "Token expired or revoked"
        })))
        .mount(&server)
        .await;
    let client = oauth(&server);
    client.revoke(&Secret::new("1//good")).await.unwrap();
    // Already revoked is what signing out wanted.
    client.revoke(&Secret::new("1//gone")).await.unwrap();

    // Signing out forgets the token even when Google cannot be told.
    let dead = crate::own_server().await;
    let dead_client = oauth(&dead);
    drop(dead);
    let tokens = Arc::new(MemoryTokenStore::with_token("1//kept"));
    let authorizer = Authorizer::new(dead_client, tokens.clone());
    let _ = authorizer.sign_out().await;
    assert!(tokens.peek().is_none());
}

// ----- Drive -----

#[tokio::test]
async fn a_listing_in_googles_own_words() {
    let server = crate::own_server().await;
    let drive = drive_at(&server).await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/files"))
        .and(query_param("q", "'0AWireRootId' in parents and trashed = false"))
        .and(header("authorization", "Bearer ya29.a0-wire"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "kind": "drive#fileList",
            "incompleteSearch": false,
            "files": [
                {
                    "kind": "drive#file",
                    "id": "1aBcD_efGhIjKlMnOpQrStUvWxYz012345",
                    "name": "holiday.jpg",
                    "mimeType": "image/jpeg",
                    "parents": ["0AWireRootId"],
                    "size": "2048576",
                    "md5Checksum": "9e107d9d372bb6826bd81d3542a419d6",
                    "modifiedTime": "2026-11-30T18:22:05.123Z",
                    "createdTime": "2026-11-30T18:22:01.000Z",
                    "version": "7",
                    "headRevisionId": "0B7xExampleRevisionIdZz09",
                    "trashed": false,
                    "ownedByMe": true,
                    "capabilities": {"canTrash": true, "canEdit": true, "canDownload": true}
                },
                {
                    "id": "1FolderIdFolderIdFolderIdFolderId",
                    "name": "Projects",
                    "mimeType": "application/vnd.google-apps.folder",
                    "parents": ["0AWireRootId"],
                    "modifiedTime": "2025-01-02T03:04:05Z",
                    "createdTime": "2024-06-07T08:09:10.5Z",
                    "version": "112"
                },
                {
                    "id": "1DocIdDocIdDocIdDocIdDocIdDocIdDocId",
                    "name": "Budget",
                    "mimeType": "application/vnd.google-apps.spreadsheet",
                    "modifiedTime": "2026-12-01T00:00:00.000Z",
                    "version": "3051",
                    "webViewLink": "https://docs.google.com/spreadsheets/d/1DocId/edit?usp=drivesdk",
                    "size": "1024"
                },
                {
                    "id": "1ShortcutIdShortcutIdShortcutIdSh",
                    "name": "To Projects",
                    "mimeType": "application/vnd.google-apps.shortcut",
                    "modifiedTime": "2026-12-02T00:00:00.000Z",
                    "shortcutDetails": {
                        "targetId": "1FolderIdFolderIdFolderIdFolderId",
                        "targetMimeType": "application/vnd.google-apps.folder"
                    }
                },
                {"id": "1Bare", "name": "bare-minimum.bin", "mimeType": "application/octet-stream"},
                {"id": "1Future", "name": "future.bin", "mimeType": "application/x-new",
                 "size": "5", "aFieldGoogleAddsLater": {"nested": [1, 2, 3]}}
            ]
        })))
        .mount(&server)
        .await;
    let listed = drive.list_all(&p("")).await.unwrap();
    assert_eq!(listed.len(), 6);
    let by = |name: &str| listed.iter().find(|e| e.name() == name).unwrap();

    let photo = by("holiday.jpg");
    assert_eq!(photo.kind, EntryKind::File);
    assert_eq!(photo.size, Some(2_048_576), "sizes arrive as strings");
    assert_eq!(photo.modified.unwrap().as_millis(), 1_796_062_925_123);
    assert_eq!(
        photo.hash.as_ref().unwrap().to_hex(),
        "9e107d9d372bb6826bd81d3542a419d6"
    );
    assert_eq!(
        photo.version.as_ref().unwrap().as_str(),
        "0B7xExampleRevisionIdZz09"
    );
    assert_eq!(
        photo.store_id.as_ref().unwrap().as_str(),
        "1aBcD_efGhIjKlMnOpQrStUvWxYz012345"
    );

    let folder = by("Projects");
    assert_eq!((folder.kind, folder.size), (EntryKind::Folder, None));
    assert!(folder.hash.is_none());

    // A Google document reports a "size" these days; it still has no bytes
    // to sync.
    let sheet = by("Budget");
    assert_eq!((sheet.kind, sheet.size), (EntryKind::Other, None));
    assert_eq!(by("To Projects").kind, EntryKind::Link);
    // A record with nothing optional in it is still a file.
    let bare = by("bare-minimum.bin");
    assert_eq!(
        (bare.kind, bare.size, bare.modified),
        (EntryKind::File, None, None)
    );
    assert!(bare.version.is_none());
    assert_eq!(by("future.bin").size, Some(5), "unknown fields are ignored");
}

#[tokio::test]
async fn googles_error_bodies_become_ferrys_kinds() {
    // (status, reason, Retry-After, kind, retryable)
    let cases: &[(u16, &str, Option<&str>, ErrorKind, bool)] = &[
        (403, "userRateLimitExceeded", None, ErrorKind::Quota, true),
        (403, "rateLimitExceeded", None, ErrorKind::Quota, true),
        (
            403,
            "sharingRateLimitExceeded",
            None,
            ErrorKind::Quota,
            true,
        ),
        (429, "rateLimitExceeded", Some("7"), ErrorKind::Quota, true),
        (403, "dailyLimitExceeded", None, ErrorKind::Quota, false),
        (403, "storageQuotaExceeded", None, ErrorKind::Quota, false),
        (
            403,
            "teamDriveFileLimitExceeded",
            None,
            ErrorKind::Quota,
            false,
        ),
        (
            403,
            "insufficientFilePermissions",
            None,
            ErrorKind::Permission,
            false,
        ),
        (
            403,
            "appNotAuthorizedToFile",
            None,
            ErrorKind::Permission,
            false,
        ),
        (403, "domainPolicy", None, ErrorKind::Permission, false),
        (403, "insufficientPermissions", None, ErrorKind::Auth, false),
        (404, "notFound", None, ErrorKind::NotFound, false),
        (400, "badRequest", None, ErrorKind::Internal, false),
        (500, "backendError", None, ErrorKind::Unreachable, true),
        (502, "badGateway", None, ErrorKind::Unreachable, true),
        (503, "backendError", Some("2"), ErrorKind::Unreachable, true),
        (504, "gatewayTimeout", None, ErrorKind::Unreachable, true),
    ];
    for (status, reason, retry_after, kind, retryable) in cases {
        let server = crate::own_server().await;
        let drive = drive_at(&server).await;
        let mut answer = ResponseTemplate::new(*status).set_body_json(json!({
            "error": {
                "errors": [{
                    "domain": "usageLimits",
                    "reason": reason,
                    "message": "The message Google sends.",
                    "locationType": "header",
                    "location": "Authorization"
                }],
                "code": status,
                "message": "The message Google sends."
            }
        }));
        if let Some(seconds) = retry_after {
            answer = answer.insert_header("Retry-After", *seconds);
        }
        Mock::given(method("GET"))
            .and(path("/drive/v3/files"))
            .respond_with(answer)
            .mount(&server)
            .await;
        let failed = drive.stat(&p("some/file.txt")).await.unwrap_err();
        assert_eq!(failed.kind(), *kind, "{status} {reason}");
        assert_eq!(failed.is_retryable(), *retryable, "{status} {reason}");
        assert_eq!(
            failed.path(),
            Some(&p("some/file.txt")),
            "{status} {reason}"
        );
        assert_eq!(
            failed.retry_after(),
            retry_after.map(|s| Duration::from_secs(s.parse().unwrap())),
            "{status} {reason}"
        );
        assert!(!failed.to_string().contains("ya29"), "{failed}");
    }
}

#[tokio::test]
async fn an_answer_that_is_not_googles_json_is_still_an_error_of_the_right_kind() {
    // A captive portal, a proxy, a load balancer's page.
    for (status, body, kind) in [
        (
            503,
            "<html><body><h1>503 Service Unavailable</h1></body></html>",
            ErrorKind::Unreachable,
        ),
        (
            403,
            "<html>Blocked by the network administrator</html>",
            ErrorKind::Permission,
        ),
        (429, "", ErrorKind::Quota),
        (404, "Not Found", ErrorKind::NotFound),
    ] {
        let server = crate::own_server().await;
        let drive = drive_at(&server).await;
        Mock::given(method("GET"))
            .and(path("/drive/v3/files"))
            .respond_with(ResponseTemplate::new(status).set_body_string(body))
            .mount(&server)
            .await;
        let failed = drive.stat(&p("a")).await.unwrap_err();
        assert_eq!(failed.kind(), kind, "{status}");
        assert!(!failed.to_string().contains("<html>"), "{failed}");
    }
    // A 200 that is not JSON cannot be Google (TLS would have refused a
    // portal): it is reported as a fault, once, and not retried.
    let server = crate::own_server().await;
    let drive = drive_at(&server).await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/files"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>Sign in to Wi-Fi</html>"))
        .mount(&server)
        .await;
    let failed = drive.stat(&p("a")).await.unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Internal);
    assert!(!failed.is_retryable());
    assert!(!failed.to_string().contains("Wi-Fi"), "{failed}");
}

#[tokio::test]
async fn about_in_googles_own_words() {
    let server = crate::own_server().await;
    let drive = drive_at(&server).await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/about"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user": {
                "kind": "drive#user",
                "displayName": "Test Person",
                "emailAddress": "test.person@example.com",
                "permissionId": "01234567890123456789",
                "me": true
            },
            "storageQuota": {
                "limit": "16106127360",
                "usage": "5368709120",
                "usageInDrive": "1073741824",
                "usageInDriveTrash": "1024"
            }
        })))
        .mount(&server)
        .await;
    let usage = drive.usage().await.unwrap();
    assert_eq!(usage.total, Some(16_106_127_360));
    // Mail and Photos count against the same limit: `usage`, not
    // `usageInDrive`, is what decides whether an upload fits.
    assert_eq!(usage.used, Some(5_368_709_120));
    assert_eq!(usage.available, Some(10_737_418_240));
    let account = drive.account().await.unwrap();
    assert_eq!(account.email.as_deref(), Some("test.person@example.com"));
    assert_eq!(account.display_name.as_deref(), Some("Test Person"));
}

#[tokio::test]
async fn a_resumable_upload_follows_googles_documented_exchange() {
    let server = crate::own_server().await;
    let drive = drive_at(&server).await;
    let data = crate::pattern(6_000_000);
    let session = format!(
        "{}/upload/drive/v3/files?uploadType=resumable&upload_id=xa298sd_sdlkj2",
        server.uri()
    );
    // Nothing called big.bin yet.
    Mock::given(method("GET"))
        .and(path("/drive/v3/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": []})))
        .mount(&server)
        .await;
    // 1. The session: metadata in, an address out in `Location`.
    Mock::given(method("POST"))
        .and(path("/upload/drive/v3/files"))
        .and(query_param("uploadType", "resumable"))
        .and(header("X-Upload-Content-Type", "application/octet-stream"))
        .and(header("X-Upload-Content-Length", "6000000"))
        .and(header("content-type", "application/json; charset=UTF-8"))
        .respond_with(ResponseTemplate::new(200).insert_header("Location", session.as_str()))
        .expect(1)
        .mount(&server)
        .await;
    // 2. The bytes, in one piece since they fit the default 8 MiB.
    Mock::given(method("PUT"))
        .and(path("/upload/drive/v3/files"))
        .and(query_param("upload_id", "xa298sd_sdlkj2"))
        .and(header("Content-Range", "bytes 0-5999999/6000000"))
        .and(header("Content-Length", "6000000"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "1NewFileId", "name": "big.bin", "mimeType": "application/octet-stream",
            "parents": ["0AWireRootId"], "size": "6000000",
            "md5Checksum": md5_hex(&data),
            "modifiedTime": "2026-12-22T10:00:00.000Z", "headRevisionId": "0BRev1", "version": "1"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let entry = drive.write_bytes(&p("big.bin"), data.into()).await.unwrap();
    assert_eq!(entry.size, Some(6_000_000));
    assert_eq!(entry.version.unwrap().as_str(), "0BRev1");
    let requests = server.received_requests().await.unwrap();
    let open = requests
        .iter()
        .find(|r| r.method.as_str() == "POST" && r.url.path().starts_with("/upload"))
        .unwrap();
    let metadata: serde_json::Value = serde_json::from_slice(&open.body).unwrap();
    assert_eq!(metadata["name"], "big.bin");
    assert_eq!(metadata["parents"], json!(["0AWireRootId"]));
}

#[tokio::test]
async fn an_upload_whose_md5_comes_back_wrong_is_reported_corrupt() {
    let server = crate::own_server().await;
    let drive = drive_at(&server).await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": []})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/upload/drive/v3/files"))
        .and(query_param("uploadType", "multipart"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "1Damaged", "name": "a.txt", "mimeType": "text/plain", "size": "5",
            "md5Checksum": "00000000000000000000000000000000",
            "modifiedTime": "2026-12-22T10:00:00.000Z"
        })))
        .mount(&server)
        .await;
    let failed = drive
        .write_bytes(&p("a.txt"), "hello".into())
        .await
        .unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Corrupt);
}

fn md5_hex(data: &[u8]) -> String {
    use md5::{Digest, Md5};
    Md5::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
