//! The GitHub client against a stand-in for GitHub.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/github.rs"]
mod support;

use ferry_git::ChangeKind;
use ferry_git::github::{CheckState, Draft, Filter, GitHub, Poll, State};
use serde_json::json;
use support::{CLIENT, GITHUB_TOKEN, StandIn};

async fn signed_in() -> (StandIn, GitHub) {
    let stand_in = StandIn::start().await;
    let github = GitHub::new(stand_in.endpoints(), Some(GITHUB_TOKEN.to_owned())).unwrap();
    (stand_in, github)
}

#[tokio::test]
async fn the_device_flow_waits_slows_down_and_is_granted() {
    let stand_in = StandIn::start().await;
    let github = GitHub::new(stand_in.endpoints(), None).unwrap();
    let error = github
        .begin_device_flow("unknown", "repo")
        .await
        .unwrap_err();
    assert_eq!(error.code(), Some("github.sign-in.unavailable"));
    let code = github.begin_device_flow(CLIENT, "repo").await.unwrap();
    assert_eq!(code.user_code, "WDJB-MJHT");
    assert_eq!(code.interval.as_secs(), 1);
    assert!(!format!("{code:?}").contains("WDJB"));
    stand_in.set(|script| {
        script.polls = [
            json!({ "error": "authorization_pending" }),
            json!({ "error": "slow_down", "interval": 10 }),
            json!({ "error": "slow_down" }),
            json!({ "access_token": GITHUB_TOKEN, "token_type": "bearer", "scope": "repo" }),
            json!({ "error": "access_denied" }),
            json!({ "error": "expired_token" }),
        ]
        .into();
    });
    let mut waits = Vec::new();
    let token = loop {
        match github.poll_device_flow(CLIENT, &code).await.unwrap() {
            Poll::Waiting(next) => waits.push(next.as_secs()),
            Poll::Granted(token) => break token,
        }
    };
    assert_eq!(waits, [1, 10, 6]);
    assert_eq!(token.as_str(), GITHUB_TOKEN);
    for wanted in ["github.sign-in.denied", "github.sign-in.expired"] {
        let error = github.poll_device_flow(CLIENT, &code).await.unwrap_err();
        assert_eq!(error.code(), Some(wanted));
    }
    // No client secret is ever sent: there is none.
    let script = stand_in.script.lock().unwrap();
    assert!(script.bodies.iter().all(|body| !body.contains("secret")));
}

#[tokio::test]
async fn repositories_are_paged_and_searched() {
    let (_stand_in, github) = signed_in().await;
    let first = github.repositories(None, 1).await.unwrap();
    assert_eq!((first.items.len(), first.next), (50, Some(2)));
    let last = github.repositories(None, 3).await.unwrap();
    assert_eq!((last.items.len(), last.next), (20, None));
    let found = github.repositories(Some("REPO-11"), 1).await.unwrap();
    let names: Vec<_> = found.items.iter().map(|r| r.full_name.as_str()).collect();
    assert_eq!(names.len(), 11, "11 and 110 to 119");
    assert!(names.contains(&"ada/repo-119") && found.items[0].can_push);
}

#[tokio::test]
async fn a_pull_request_is_read_whole() {
    let (stand_in, github) = signed_in().await;
    let open = github
        .pull_requests("ada/notes", Filter::Open, 1)
        .await
        .unwrap();
    assert_eq!(open.items.len(), 1);
    let closed = github
        .pull_requests("ada/notes", Filter::Closed, 2)
        .await
        .unwrap();
    assert_eq!((closed.items.len(), closed.next), (10, None));
    assert_eq!(closed.items[0].state, State::Closed);
    let detail = github.pull_request("ada/notes", 7).await.unwrap();
    assert_eq!((detail.body.as_str(), detail.commits), ("Words", 2));
    let checks: Vec<_> = detail
        .checks
        .unwrap()
        .into_iter()
        .map(|check| (check.name, check.state))
        .collect();
    assert_eq!(
        checks,
        [
            ("build".to_owned(), CheckState::Passed),
            ("test".to_owned(), CheckState::Running),
            ("lint".to_owned(), CheckState::Failed),
            ("legacy".to_owned(), CheckState::Passed),
        ]
    );
    let (comments, more) = github.comments("ada/notes", 7).await.unwrap();
    let ids: Vec<_> = comments.iter().map(|comment| comment.id).collect();
    assert_eq!(
        (ids, more),
        (vec![2, 1, 4], false),
        "by time, and no empty approval"
    );
    assert_eq!(comments[0].author, "ghost");
    assert_eq!(comments[0].line, Some(1));
    let files = github.files("ada/notes", 7, 1).await.unwrap().items;
    assert_eq!(files[0].hunks.as_ref().unwrap()[0].lines.len(), 2);
    assert!(files[1].hunks.is_none() && files[1].kind == ChangeKind::Added);
    assert_eq!(files[2].old_path.as_deref(), Some("c.txt"));
    // A token without the permission for checks still reads the rest.
    stand_in.set(|script| script.no_checks = true);
    assert!(
        github
            .pull_request("ada/notes", 7)
            .await
            .unwrap()
            .checks
            .is_none()
    );
}

#[tokio::test]
async fn a_pull_request_is_opened_or_says_why_not() {
    let (_stand_in, github) = signed_in().await;
    let draft = |head: &str| Draft {
        title: "T".into(),
        body: "B".into(),
        head: head.into(),
        base: "main".into(),
        draft: true,
    };
    let opened = github
        .open_pull_request("ada/notes", &draft("new"))
        .await
        .unwrap();
    assert_eq!((opened.number, opened.state), (100, State::Draft));
    let found = github
        .open_pull_request_of("ada/notes", "new")
        .await
        .unwrap();
    assert_eq!(found.unwrap().number, 100);
    assert!(
        github
            .open_pull_request_of("ada/notes", "none")
            .await
            .unwrap()
            .is_none()
    );
    for (head, code) in [
        ("side", "github.pull-request.exists"),
        ("main", "github.pull-request.nothing"),
    ] {
        let error = github
            .open_pull_request("ada/notes", &draft(head))
            .await
            .unwrap_err();
        assert_eq!(error.code(), Some(code));
    }
}

#[tokio::test]
async fn refusals_have_codes_and_never_hold_the_token() {
    let (stand_in, github) = signed_in().await;
    let code = |error: ferry_git::Error| {
        assert!(!format!("{error} {error:?}").contains(GITHUB_TOKEN));
        error.code()
    };
    let missing = github.pull_request("ada/nowhere", 1).await.unwrap_err();
    assert_eq!(code(missing), Some("github.not-found"));
    let bad = github.with_token("gho_wrong").user().await.unwrap_err();
    assert_eq!(code(bad), Some("github.token.refused"));
    stand_in.set(|script| script.limited = true);
    let limited = github.user().await.unwrap_err();
    assert_eq!(code(limited), Some("github.rate-limited"));
    stand_in.set(|script| {
        script.limited = false;
        script.broken = true;
    });
    let down = github.user().await.unwrap_err();
    assert!(matches!(down, ferry_git::Error::Net(_)), "{down}");
}
