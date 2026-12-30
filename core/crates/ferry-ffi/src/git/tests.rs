//! Repositories through the boundary: against git's own server on this
//! device, and a stand-in for GitHub.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use serde_json::json;

use self::server::support_github::{CLIENT, GITHUB_TOKEN, StandIn};
use self::server::{Server, TOKEN, USER, git, read, write};
use super::*;
use crate::accounts::AccountState;
use crate::background::{DueRequest, NoticeKind, WakeKind};
use crate::core::testing::{device_draft, started};
use crate::error::ErrorKind;
use crate::events::Event;
use crate::events::testing::Recorder;

#[path = "clone_tests.rs"]
mod clone_tests;
#[path = "../../../ferry-git/tests/support/mod.rs"]
mod server;

fn run<T>(work: impl Future<Output = Result<T, FerryError>>) -> Result<T, FerryError> {
    runtime::block_on(work)
}

fn code<T: std::fmt::Debug>(result: Result<T, FerryError>) -> String {
    let error = result.unwrap_err();
    assert!(!format!("{error} {error:?}").contains(TOKEN));
    error.detail().code
}

fn with_token() -> RepoSignIn {
    RepoSignIn::Token {
        user_name: USER.to_owned(),
        token: TOKEN.to_owned(),
    }
}

fn request(server: &Server) -> RepoCloneRequest {
    RepoCloneRequest {
        url: server.url(),
        sign_in: with_token(),
        name: None,
        location_id: None,
        parent_path: String::new(),
        branch: None,
        depth: None,
        pinned_certificate: None,
    }
}

fn cloned(core: &Core, server: &Server) -> RepoRecord {
    run(async { core.clone_repo(request(server))?.wait().await }).unwrap()
}

fn named(core: &Core) {
    run(async {
        core.set_setting_text("git.author_name".into(), "Anna".into())
            .await?;
        core.set_setting_text("git.author_email".into(), "anna@example.invalid".into())
            .await?;
        core.set_setting_text("general.device_name".into(), "Anna's Phone".into())
            .await?;
        // The conditions of a test machine are not known to the core.
        core.set_setting_json("sync.conditions".into(), "{\"wifi_only\":false}".into())
            .await
    })
    .unwrap();
}

fn synced(core: &Core, id: i64) -> Result<RepoRunReport, FerryError> {
    run(async { core.repo_sync(id, None)?.wait().await })
}

/// The other device.
fn elsewhere(server: &Server, path: &str, text: &str) {
    let work = tempfile::tempdir().unwrap();
    git(
        work.path(),
        &["clone", "-q", server.bare().to_str().unwrap(), "w"],
    );
    let w = work.path().join("w");
    write(&w, path, text);
    git(&w, &["add", "-A"]);
    git(&w, &["commit", "-qm", "elsewhere"]);
    git(&w, &["push", "-q", "origin", "main"]);
}

fn token_in(folder: &Path, token: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(token_in(&path, token));
        } else if std::fs::read(&path).is_ok_and(|bytes| {
            bytes
                .windows(token.len())
                .any(|part| part == token.as_bytes())
        }) {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_repository_is_cloned_edited_synced_and_removed() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n"), ("sub/b.txt", "b\n")]);
    let (core, dir) = started();
    let events = Arc::new(Recorder::default());
    let _listening = core.subscribe(events.clone());
    named(&core);
    let repo = cloned(&core, &server);
    assert_eq!(
        (repo.name.as_str(), repo.branch.as_str()),
        ("notes", "main")
    );
    assert!(repo.has_token && repo.remote_url.as_deref() == Some(server.url().as_str()));
    let root = PathBuf::from(&repo.path);
    assert!(root.ends_with("Repositories/notes"));
    assert!(
        events
            .events()
            .iter()
            .any(|event| matches!(event, Event::RepoProgress { repo_id: None, .. }))
    );

    // Browse reaches it as a location, and through a folder above it.
    write(&root, "sub/new.txt", "new\n");
    write(&root, "fresh/x", "x\n");
    write(&root, "a.txt", "mine\n");
    let above =
        run(core.add_location(device_draft("Docs", root.parent().unwrap(), false))).unwrap();
    let marks = run(core.repo_marks(above.id, "notes".into()))
        .unwrap()
        .unwrap();
    assert_eq!(
        (marks.repo_id, marks.path.as_str(), marks.branch.as_str()),
        (repo.id, "", "main")
    );
    let marks: Vec<_> = marks
        .marks
        .iter()
        .map(|m| (m.name.as_str(), m.mark))
        .collect();
    assert_eq!(
        marks,
        [
            ("a.txt", RepoMark::Changed),
            ("fresh", RepoMark::New),
            ("sub", RepoMark::Changed)
        ]
    );
    assert_eq!(run(core.repo_marks(above.id, String::new())).unwrap(), None);
    let status = run(core.repo_status(repo.id)).unwrap();
    assert_eq!((status.changed, status.new_files, status.ahead), (3, 2, 0));

    let report = synced(&core, repo.id).unwrap();
    assert_eq!(report.result, RepoRunResult::Done);
    assert_eq!((report.committed_files, report.pushed), (3, 1));
    let log = git(
        &server.bare(),
        &["log", "-1", "--format=%an|%ae|%s", "main"],
    );
    assert_eq!(
        log,
        "Anna|anna@example.invalid|Update from Anna's Phone: 3 files"
    );
    let after = run(core.repo(repo.id)).unwrap();
    assert_eq!(after.last_result.as_deref(), Some("done"));
    assert_eq!(after.attention, None);
    let history = run(core.repo_history(
        repo.id,
        RepoHistoryRequest {
            limit: 1,
            ..Default::default()
        },
    ))
    .unwrap();
    assert!(history.commits[0].pushed && history.next.is_some());

    // The token is in the secret store and in no file of Ferry's.
    assert_eq!(token_in(dir.path(), TOKEN), Vec::<PathBuf>::new());
    let secret = state::repo_secret(repo.id);
    let kept = run(core.shared.services.secrets.get(secret.clone())).unwrap();
    assert_eq!(kept.as_deref(), Some(TOKEN));
    run(core.remove_repo(repo.id)).unwrap();
    assert_eq!(run(core.shared.services.secrets.get(secret)).unwrap(), None);
    assert_eq!(read(&root, "a.txt"), "mine\n", "files stay");
    assert!(run(core.repos()).unwrap().is_empty());
    let left: Vec<_> = run(core.locations())
        .unwrap()
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(left, ["Docs"]);
}

#[test]
fn a_clone_that_fails_leaves_no_trace() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, dir) = started();
    let mut wrong = request(&server);
    wrong.sign_in = RepoSignIn::None;
    assert_eq!(
        code(run(async { core.clone_repo(wrong)?.wait().await })),
        "git.auth"
    );
    assert!(run(core.repos()).unwrap().is_empty() && run(core.locations()).unwrap().is_empty());
    // An address with the token in it signs in, and is kept without it.
    let mut hidden = request(&server);
    hidden.sign_in = RepoSignIn::None;
    hidden.url = server
        .url()
        .replacen("127", &format!("{USER}:{TOKEN}@127"), 1);
    let repo = run(async { core.clone_repo(hidden)?.wait().await }).unwrap();
    assert!(repo.has_token);
    assert!(!format!("{repo:?}").contains(TOKEN));
    assert_eq!(token_in(dir.path(), TOKEN), Vec::<PathBuf>::new());
    assert_eq!(
        code(run(async {
            core.clone_repo(request(&server))?.wait().await
        })),
        "git.clone.exists"
    );
    let mut name = request(&server);
    name.name = Some("../up".into());
    assert_eq!(
        code(run(async { core.clone_repo(name)?.wait().await })),
        "git.clone.name"
    );
    // GitHub's token is for GitHub.
    let mut other = request(&server);
    other.name = Some("other".into());
    other.sign_in = RepoSignIn::Account { account_id: 1 };
    assert_eq!(
        code(run(async { core.clone_repo(other)?.wait().await })),
        "github.not-github"
    );
}

/// The app ended before the person read it, so it is still there.
#[test]
fn a_file_that_was_given_back_is_said_until_it_was_read() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, _dir) = started();
    named(&core);
    let repo = cloned(&core, &server);
    let root = core
        .shared
        .repo_root(&core.shared.repo_row(repo.id).unwrap())
        .unwrap();
    write(&root, ".git/ferry/moved-out/a.txt", "another app's\n");
    write(&root, "a.txt", "newer\n");
    synced(&core, repo.id).unwrap();
    for _ in 0..2 {
        let status = run(core.repo_status(repo.id)).unwrap();
        assert_eq!(status.given_back.len(), 1);
        assert_eq!(status.given_back[0].path, "a.txt");
        assert_eq!(status.given_back[0].now_at, "a (kept by Ferry).txt");
    }
    assert_eq!(read(&root, "a (kept by Ferry).txt"), "another app's\n");
    assert_eq!(read(&root, "a.txt"), "newer\n");
    let shown = run(core.repo_status(repo.id)).unwrap().given_back;
    run(core.repo_given_back_seen(repo.id, shown)).unwrap();
    let told = || run(core.repo_status(repo.id)).unwrap().given_back;
    assert!(told().is_empty());
    // Also when nothing can finish a move that was cut off.
    write(&root, ".git/ferry/moved-out/a.txt", "a third\n");
    write(&root, ".git/ferry/move.json", "");
    assert_eq!(code(synced(&core, repo.id)), "git.corrupt");
    assert_eq!(told().len(), 1);
    run(core.repo_given_back_seen(repo.id, told())).unwrap();
    assert!(told().is_empty());
}

/// A repository in the state a switch from `main` to `other` leaves when
/// Ferry is ended after the first of its two files.
fn half_switched(core: &Core, server: &Server) -> (i64, PathBuf) {
    server.seed(&[("a.txt", "one\n"), ("b.txt", "one\n")]);
    named(core);
    let id = cloned(core, server).id;
    let root = core
        .shared
        .repo_root(&core.shared.repo_row(id).unwrap())
        .unwrap();
    let from = run(core.repo_status(id)).unwrap();
    run(core.repo_create_branch(id, "other".into(), None, true)).unwrap();
    write(&root, "a.txt", "two\n");
    write(&root, "b.txt", "two\n");
    git(&root, &["add", "."]);
    let (name, mail) = ("user.name=A", "user.email=a@example.com");
    git(&root, &["-c", name, "-c", mail, "commit", "-qm", "two"]);
    let to = run(core.repo_status(id)).unwrap().head.unwrap();
    run(core.repo_switch_branch(id, from.branch.unwrap())).unwrap();
    let note = serde_json::json!({
        "from": from.head.unwrap(), "to": to, "branch": "refs/heads/other", "at": to,
        "on": "main",
    });
    write(&root, ".git/ferry/move.json", &note.to_string());
    write(&root, "a.txt", "two\n");
    (id, root)
}

/// Its screen shows the branch as it was meant to be, not a folder that is
/// half of each.
#[test]
fn looking_at_a_repository_finishes_a_switch_that_was_cut_off() {
    let server = Server::start(true);
    let (core, _dir) = started();
    let (id, root) = half_switched(&core, &server);
    let look = || run(core.repo_status(id)).unwrap();

    // Another part of Ferry has it: only read, and nobody waits.
    let turn = core.shared.git.turn(id);
    let held = run(async { Ok(turn.lock().await) }).unwrap();
    assert_eq!(look().branch.as_deref(), Some("main"));
    drop(held);
    // The same for a Sync, which finishes it itself.
    super::state::locked(&core.shared.git.running).insert(id, 1);
    assert_eq!(look().branch.as_deref(), Some("main"));
    super::state::locked(&core.shared.git.running).remove(&id);
    // And for another process.
    let other = ferry_git::Repo::hold(&root).unwrap();
    assert_eq!(look().branch.as_deref(), Some("main"));
    drop(other);
    assert_eq!(read(&root, "b.txt"), "one\n");

    let status = look();
    assert_eq!(status.branch.as_deref(), Some("other"));
    assert_eq!(status.changed, 0);
    assert_eq!(read(&root, "b.txt"), "two\n");
    assert_eq!(run(core.repo(id)).unwrap().branch, "other");

    // A damaged note: nothing can finish that, and it is still looked at.
    write(&root, ".git/ferry/move.json", "");
    for _ in 0..2 {
        assert_eq!(look().changed, 0);
    }
    assert_eq!(read(&root, ".git/ferry/move.json"), "");
}

/// After a sync wrote every file again, one look reads them, and the index
/// then knows them: the looks after it read none.
#[test]
fn a_slow_look_is_slow_once() {
    let server = Server::start(true);
    let names: Vec<String> = (0..150).map(|n| format!("f{n}.txt")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&name[..], "one\n")).collect();
    server.seed(&files);
    let (core, _dir) = started();
    named(&core);
    let id = cloned(&core, &server).id;
    let root = core
        .shared
        .repo_root(&core.shared.repo_row(id).unwrap())
        .unwrap();
    let index = || std::fs::read(root.join(".git/index")).unwrap();
    git(&root, &["read-tree", "--empty"]);
    git(&root, &["read-tree", "HEAD"]);
    let before = index();
    // A quick look writes nothing.
    let changed = || run(core.repo_status(id)).unwrap().changed;
    core.shared.git.looks_are_slow.store(false, Relaxed);
    assert!(
        run(core.repo_changes(id, 0, 10))
            .unwrap()
            .changes
            .is_empty()
    );
    assert!(index() == before);
    core.shared.git.looks_are_slow.store(true, Relaxed);
    // While a change has its turn, the last step is left out.
    let turn = core.shared.git.turn(id);
    let held = run(async { Ok(turn.lock().await) }).unwrap();
    assert_eq!(changed(), 0);
    run(async {
        core.shared.files_are_remembered(id).await;
        Ok(())
    })
    .unwrap();
    assert!(index() == before);
    drop(held);
    assert_eq!(changed(), 0);
    // Waits for it.
    assert!(
        run(core.repo_changes(id, 0, 10))
            .unwrap()
            .changes
            .is_empty()
    );
    let after = index();
    assert!(after != before);
    assert_eq!(changed(), 0);
    assert_eq!(changed(), 0);
    assert!(index() == after);
}

/// Of a lock nobody can tell the owner of, the log says what is known, and no
/// name.
#[test]
fn a_lock_without_a_mark_goes_to_the_log() {
    let server = Server::start(true);
    let (core, _dir) = started();
    let (id, root) = half_switched(&core, &server);
    write(&root, ".git/ferry/running", "");
    write(&root, ".git/index.lock", "");
    let error = run(core.repo_stage(id, vec!["a.txt".into()])).unwrap_err();
    assert_eq!(error.detail().code, "git.busy");
    let log = PathBuf::from(core.log_info().folder).join("ferry.log");
    let log = std::fs::read_to_string(log).unwrap();
    let line = log
        .lines()
        .find(|line| line.contains(ferry_git::UNMARKED))
        .unwrap();
    assert!(line.contains(&format!("repository {id}: ")), "{line}");
    assert!(!line.contains("a.txt") && !line.contains(root.to_str().unwrap()));
}

/// A person, or a sync of the folder, wrote a file after the cut: it stays,
/// and the switch is undone around it, as the next change would do.
#[test]
fn looking_keeps_what_was_written_after_the_cut() {
    for (file, other) in [("a.txt", "b.txt"), ("b.txt", "a.txt")] {
        let server = Server::start(true);
        let (core, _dir) = started();
        let (id, root) = half_switched(&core, &server);
        write(&root, file, "mine\n");
        write(&root, "new.txt", "mine too\n");
        for _ in 0..2 {
            let status = run(core.repo_status(id)).unwrap();
            assert_eq!(status.branch.as_deref(), Some("main"), "{file}");
            assert_eq!((status.changed, status.new_files), (2, 1), "{file}");
        }
        assert_eq!(read(&root, file), "mine\n");
        assert_eq!(read(&root, "new.txt"), "mine too\n");
        assert_eq!(read(&root, other), "one\n");
        assert!(!root.join(".git/ferry/move.json").exists());
    }
}

/// A deletion after the cut is somebody's change, as an edit is: it stays,
/// and a sync of the folder has nothing to bring back everywhere.
#[test]
fn a_file_deleted_after_the_cut_stays_deleted() {
    let server = Server::start(true);
    let (core, _dir) = started();
    let (id, root) = half_switched(&core, &server);
    std::fs::remove_file(root.join("b.txt")).unwrap();
    for _ in 0..2 {
        let status = run(core.repo_status(id)).unwrap();
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.changed, 1);
    }
    assert!(!root.join("b.txt").exists());
    assert_eq!(read(&root, "a.txt"), "one\n");
}

/// Another git has its lock, or has begun something: the repository is
/// shown, nothing is touched, and nobody waits for the next look.
#[test]
fn a_look_leaves_what_another_git_is_doing() {
    let server = Server::start(true);
    let (core, _dir) = started();
    let (id, root) = half_switched(&core, &server);
    let lock = root.join(".git/index.lock");
    std::fs::write(&lock, "its").unwrap();
    write(&root, ".git/ferry/running", "");
    let look = || run(core.repo_status(id)).unwrap();
    assert_eq!(look().branch.as_deref(), Some("main"));
    assert_eq!(read(&root, ".git/index.lock"), "its");
    std::fs::remove_file(&lock).unwrap();
    git(&root, &["switch", "-qc", "mine"]);
    assert_eq!(look().branch.as_deref(), Some("mine"));
    assert_eq!(read(&root, "b.txt"), "one\n");
    git(&root, &["switch", "-q", "main"]);
    assert_eq!(look().branch.as_deref(), Some("other"));
    assert_eq!(look().changed, 0);
}

/// Two panes, or a pane and a background sync, look at the same moment.
#[test]
fn several_who_look_at_once_finish_it_once() {
    let server = Server::start(true);
    let (core, _dir) = started();
    let (id, root) = half_switched(&core, &server);
    let looks = run(async {
        Ok(tokio::join!(
            core.repo_status(id),
            core.repo_status(id),
            core.repo_status(id),
            core.repo_status(id),
        ))
    })
    .unwrap();
    for look in [looks.0, looks.1, looks.2, looks.3] {
        look.unwrap();
    }
    let status = run(core.repo_status(id)).unwrap();
    assert_eq!(status.branch.as_deref(), Some("other"));
    assert_eq!(status.changed, 0);
    assert_eq!(read(&root, "a.txt"), "two\n");
    assert_eq!(read(&root, "b.txt"), "two\n");
}

/// The folder, or Ferry's own in it, cannot be written now: the repository
/// is shown as it is, nothing is lost, and a later look finishes it.
#[cfg(unix)]
#[test]
#[allow(clippy::print_stderr)]
fn a_folder_that_cannot_be_written_is_shown_and_finished_later() {
    use std::os::unix::fs::PermissionsExt;
    for shut in ["", ".git/ferry"] {
        let server = Server::start(true);
        let (core, _dir) = started();
        let (id, root) = half_switched(&core, &server);
        let folder = root.join(shut);
        let mode = |mode| {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o555);
        if std::fs::write(folder.join("probe"), "").is_ok() {
            eprintln!("SKIPPED: this user may write everywhere, so nothing can be shut");
            mode(0o755);
            return;
        }
        for _ in 0..2 {
            let status = run(core.repo_status(id));
            let files = (read(&root, "a.txt"), read(&root, "b.txt"));
            assert_eq!(files, ("two\n".into(), "one\n".into()), "{shut:?}");
            assert_eq!(status.unwrap().branch.as_deref(), Some("main"), "{shut:?}");
        }
        mode(0o755);
        // Not at once: a look that failed waits a while.
        assert_eq!(run(core.repo_status(id)).unwrap().changed, 1);
        super::state::locked(&core.shared.git.unfinished).clear();
        let status = run(core.repo_status(id)).unwrap();
        assert_eq!(status.branch.as_deref(), Some("other"), "{shut:?}");
        assert_eq!(status.changed, 0, "{shut:?}");
        assert_eq!(read(&root, "b.txt"), "two\n");
    }
}

#[test]
fn a_repository_inside_a_location_is_found_added_and_kept() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, _dir) = started();
    named(&core);
    let home = tempfile::tempdir().unwrap();
    let place = run(core.add_location(device_draft("Home", home.path(), false))).unwrap();
    std::fs::create_dir_all(home.path().join("work/deep")).unwrap();
    git(
        &home.path().join("work"),
        &["clone", "-q", server.bare().to_str().unwrap(), "notes"],
    );
    let root = home.path().join("work/notes");
    let hidden = server
        .url()
        .replacen("127", &format!("{USER}:{TOKEN}@127"), 1);
    git(&root, &["remote", "set-url", "origin", &hidden]);
    let found = run(core.find_repos(place.id, "work".into())).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].path.as_str(), found[0].repo_id),
        ("work/notes", None)
    );
    assert_eq!(found[0].remote_url.as_deref(), Some(server.url().as_str()));
    // The token cannot be taken out of .git/config: nothing is half added,
    // and trying again works.
    write(&root, ".git/config.lock", "");
    run(core.add_repo(place.id, "work/notes".into(), RepoSignIn::None)).unwrap_err();
    assert!(run(core.repos()).unwrap().is_empty());
    std::fs::remove_file(root.join(".git/config.lock")).unwrap();
    let repo = run(core.add_repo(place.id, "work/notes".into(), RepoSignIn::None)).unwrap();
    assert!(
        repo.has_token,
        "the token moved from .git/config to the secret store"
    );
    assert_eq!(token_in(&root, TOKEN), Vec::<PathBuf>::new());
    assert_eq!(
        code(run(core.add_repo(
            place.id,
            "work/notes".into(),
            RepoSignIn::None
        ))),
        "git.repo.exists"
    );
    let known = run(core.find_repos(place.id, String::new())).unwrap();
    assert_eq!(known[0].repo_id, Some(repo.id));
    // Its hidden location is in use, however unused it is by syncs.
    core.shared.sweep_sync_folders(true);
    assert_eq!(run(core.repos()).unwrap().len(), 1);
    write(&root, "a.txt", "two\n");
    synced(&core, repo.id).unwrap();
    assert_eq!(server.show("main:a.txt").as_deref(), Some("two\n"));
    // Removing the location takes the repository and its token along.
    run(core.remove_location(place.id)).unwrap();
    assert!(run(core.repos()).unwrap().is_empty());
    let kept = run(core
        .shared
        .services
        .secrets
        .get(state::repo_secret(repo.id)))
    .unwrap();
    assert_eq!(kept, None);
    assert_eq!(read(&root, "a.txt"), "two\n");
}

#[test]
fn a_conflict_needs_a_person_and_the_exit_clears_it() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, _dir) = started();
    named(&core);
    let repo = cloned(&core, &server);
    let root = PathBuf::from(&repo.path);
    elsewhere(&server, "a.txt", "theirs\n");
    write(&root, "a.txt", "mine\n");
    let report = synced(&core, repo.id).unwrap();
    assert_eq!(report.result, RepoRunResult::Conflict);
    assert_eq!(report.conflict_reason.as_deref(), Some("git.conflict"));
    assert_eq!(report.conflict_files, ["a.txt"]);
    assert!(!report.can_open_pull_request, "not on GitHub");
    assert_eq!(
        run(core.repo(repo.id)).unwrap().attention.as_deref(),
        Some("git.conflict")
    );
    // Somebody was looking: no notice.
    assert_eq!(core.notices_waiting(), 0);
    let away = run(async { core.repo_push_to_new_branch(repo.id, None)?.wait().await }).unwrap();
    assert!(
        away.branch.starts_with("ferry/annas-phone-20"),
        "{}",
        away.branch
    );
    assert_eq!(
        server.show(&format!("{}:a.txt", away.branch)).as_deref(),
        Some("mine\n")
    );
    let after = run(core.repo(repo.id)).unwrap();
    assert_eq!((after.attention, after.branch), (None, away.branch));
    run(core.repo_switch_branch(repo.id, "main".into())).unwrap();
    assert_eq!(read(&root, "a.txt"), "theirs\n");
    assert_eq!(run(core.repo(repo.id)).unwrap().branch, "main");
}

#[test]
fn auto_sync_carries_a_change_and_tells_of_a_conflict() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n"), ("b.txt", "one\n")]);
    let (core, _dir) = started();
    named(&core);
    let repo = cloned(&core, &server);
    let root = PathBuf::from(&repo.path);
    let settings = |auto_sync| RepoSettings {
        name: "My Notes".into(),
        auto_sync,
        author_name: None,
        author_email: None,
        commit_message: Some("{branch}: {count}".into()),
    };
    for bad in [
        RepoAutoSync::OnChange { delay_secs: 1 },
        RepoAutoSync::Every { minutes: 5 },
        RepoAutoSync::Daily {
            hour: 24,
            minute: 0,
        },
    ] {
        assert_eq!(
            code(run(core.update_repo(repo.id, settings(bad)))),
            "git.auto-sync.invalid"
        );
    }
    let due = || DueRequest {
        wake: WakeKind::Timer,
        deadline_ms: None,
        sync_id: None,
        in_background: true,
    };
    let wake = || run(async { core.run_due_until(due())?.wait().await }).unwrap();
    // Off: a change stays where it is.
    write(&root, "a.txt", "two\n");
    wake();
    assert_eq!(server.show("main:a.txt").as_deref(), Some("one\n"));

    // On change: what was not carried before is, at the next wake.
    let on_change = RepoAutoSync::OnChange { delay_secs: 5 };
    let record = run(core.update_repo(repo.id, settings(on_change.clone()))).unwrap();
    assert_eq!(
        (record.name.as_str(), &record.auto_sync),
        ("My Notes", &on_change)
    );
    wake();
    assert_eq!(server.show("main:a.txt").as_deref(), Some("two\n"));
    assert_eq!(
        git(&server.bare(), &["log", "-1", "--format=%s", "main"]),
        "main: 1"
    );

    // And one that Ferry is told of, once it has been quiet.
    let events = Arc::new(Recorder::default());
    let _listening = core.subscribe(events.clone());
    write(&root, "a.txt", "three\n");
    core.note_changed(repo.location_id);
    run(async {
        tokio::time::timeout(
            Duration::from_secs(60),
            events.wait_for(|event| matches!(event, Event::RepoChanged { .. })),
        )
        .await
        .map_err(|error| FerryError::internal("test", error))
    })
    .unwrap();
    until(|| server.show("main:a.txt").as_deref() == Some("three\n"));

    // A schedule. Its first time comes round with the clock, which the
    // test sets by writing the last sync into the past.
    let hourly = RepoAutoSync::Every { minutes: 60 };
    run(core.update_repo(repo.id, settings(hourly))).unwrap();
    until(|| !run(core.repo_status(repo.id)).unwrap().running);
    elsewhere(&server, "b.txt", "theirs\n");
    write(&root, "b.txt", "mine\n");
    let report = wake();
    assert!(report.next_wake_ms.is_some_and(|at| at > now_ms()));
    assert_eq!(core.notices_waiting(), 0);
    let row = core.shared.repo_row(repo.id).unwrap();
    core.shared
        .db
        .record_repo_sync(row.id, ferry_db::RepoState::Ok, Some("done"), 1)
        .unwrap();
    rewind(&core, repo.id);
    let before = git(&server.bare(), &["rev-parse", "main"]);
    wake();
    assert_eq!(
        git(&server.bare(), &["rev-parse", "main"]),
        before,
        "nothing was pushed"
    );
    assert_eq!(read(&root, "b.txt"), "mine\n");
    let notices = run(core.take_notices(10)).unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, NoticeKind::RepoAttention);
    assert_eq!(notices[0].repo_id, Some(repo.id));
    assert_eq!(notices[0].repo_name.as_deref(), Some("My Notes"));
    assert_eq!(notices[0].detail.as_deref(), Some("git.conflict"));
}

/// One answer that a repository is not there is no reason to alarm a
/// person; a second one is.
#[test]
fn an_unattended_run_looks_twice_before_it_says_a_repository_is_gone() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, _dir) = started();
    named(&core);
    let repo = cloned(&core, &server);
    let root = PathBuf::from(&repo.path);
    let (there, away) = (root.join(".git"), root.join("away"));
    let unattended = || {
        core.shared
            .start_repo_run(repo.id, super::run::Work::Sync { message: None }, true)
            .unwrap()
    };
    let looks = || {
        let log = PathBuf::from(core.log_info().folder).join("ferry.log");
        let log = std::fs::read_to_string(log).unwrap_or_default();
        log.matches("(.git/: No such file or directory").count()
    };
    let pause = |ms| {
        core.shared.git.second_look_ms.store(ms, Relaxed);
    };

    // Not there once. It comes back while Ferry waits.
    pause(20_000);
    std::fs::rename(&there, &away).unwrap();
    let going = unattended();
    until(|| looks() == 1);
    std::fs::rename(&away, &there).unwrap();
    run(going.wait()).unwrap();
    assert_eq!(core.notices_waiting(), 0);
    let record = run(core.repo(repo.id)).unwrap();
    assert_eq!(record.attention, None);
    assert!(record.last_sync_ms.is_some());

    // Gone.
    pause(1);
    std::fs::rename(&there, &away).unwrap();
    assert_eq!(code(run(unattended().wait())), "git.open.not-a-repository");
    assert_eq!(looks(), 2);
    let notices = run(core.take_notices(10)).unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, NoticeKind::RepoAttention);

    // A person who asks is answered at once.
    assert_eq!(
        code(run(core.repo_sync(repo.id, None).unwrap().wait())),
        "git.open.not-a-repository"
    );
    assert_eq!(looks(), 2);
}

/// A repository added long ago.
fn rewind(core: &Core, id: i64) {
    core.shared
        .db
        .set_repo_created(ferry_db::RepoId(id), 1)
        .unwrap();
}

fn until(done: impl Fn() -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(std::time::Instant::now() < end, "it did not come to that");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn discarding_says_what_goes_and_brings_it_back() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, _dir) = started();
    let repo = cloned(&core, &server);
    let root = PathBuf::from(&repo.path);
    write(&root, "a.txt", "mine\n");
    write(&root, "new.txt", "new\n");
    let paths = vec!["a.txt".to_owned(), "new.txt".to_owned()];
    let preview = run(core.repo_discard_preview(repo.id, paths.clone())).unwrap();
    assert_eq!(
        (preview.changed, preview.new_files),
        (vec!["a.txt".into()], vec!["new.txt".into()])
    );
    assert_eq!(preview.kept_days, 30);
    let kept = run(core.repo_discard(repo.id, paths)).unwrap().unwrap();
    assert_eq!(read(&root, "a.txt"), "one\n");
    assert!(!root.join("new.txt").exists());
    run(core.repo_restore_discarded(repo.id, kept.id)).unwrap();
    assert_eq!(read(&root, "a.txt"), "mine\n");
    assert_eq!(read(&root, "new.txt"), "new\n");
    // Nobody to commit as.
    assert_eq!(
        run(core.repo_identity(repo.id)).unwrap().name_from,
        RepoIdentitySource::Missing
    );
    assert_eq!(code(synced(&core, repo.id)), "git.identity.missing");
}

#[test]
fn another_server_does_not_get_the_token() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, _dir) = started();
    let repo = cloned(&core, &server);
    let other = Server::start(false);
    let changed = run(core.set_repo_remote(repo.id, other.url())).unwrap();
    assert!(!changed.has_token);
    let _ = run(async { core.repo_fetch(repo.id)?.wait().await });
    assert!(other.requests() > 0);
    assert!(other.authorizations().iter().all(Option::is_none));
}

async fn at_stand_in(core: &Core) -> StandIn {
    let stand_in = StandIn::start().await;
    core.shared.git.set_endpoints(stand_in.endpoints());
    stand_in
}

#[test]
fn github_signs_in_with_a_code() {
    let (core, dir) = started();
    run(async {
        let stand_in = at_stand_in(&core).await;
        assert_eq!(
            core.shared
                .begin_github("")
                .await
                .unwrap_err()
                .detail()
                .code,
            "github.client.missing"
        );
        stand_in.set(|script| {
            script.polls = [
                json!({ "error": "authorization_pending" }),
                json!({ "access_token": GITHUB_TOKEN }),
            ]
            .into();
        });
        let sign_in = core.shared.begin_github(CLIENT).await?;
        assert_eq!(sign_in.user_code(), "WDJB-MJHT");
        assert!(sign_in.expires_ms() > now_ms());
        assert!(!format!("{sign_in:?}").contains("device-code"));
        let account = Arc::clone(&sign_in).wait().await?;
        assert_eq!(account.login.as_deref(), Some("Ada"));
        assert_eq!(account.scopes, ["repo"]);
        assert_eq!(
            account.commit_email.as_deref(),
            Some("583231+Ada@users.noreply.github.com")
        );
        assert!(stand_in.script.lock().unwrap().bodies[0].contains("scope=repo"));
        // The same person again: the same account.
        let again = core.github_sign_in_with_token(GITHUB_TOKEN.into()).await?;
        assert_eq!(again.id, account.id);
        assert_eq!(core.accounts().await?.len(), 1);
        assert_eq!(
            core.github_sign_in_with_token("wrong".into())
                .await
                .unwrap_err()
                .detail()
                .code,
            "github.token.refused"
        );
        // Given up.
        let second = core.shared.begin_github(CLIENT).await?;
        second.cancel();
        assert_eq!(
            second.wait().await.unwrap_err().kind(),
            ErrorKind::Cancelled
        );
        let page = core.github_repositories(account.id, None, 1).await?;
        assert_eq!((page.repositories.len(), page.next_page), (50, Some(2)));
        // Taken back at GitHub: the account says so.
        stand_in.set(|script| script.revoked = true);
        assert_eq!(
            core.github_repositories(account.id, None, 1)
                .await
                .unwrap_err()
                .kind(),
            ErrorKind::Auth
        );
        assert_eq!(core.accounts().await?[0].state, AccountState::NeedsSignIn);
        Ok(())
    })
    .unwrap();
    assert_eq!(token_in(dir.path(), GITHUB_TOKEN), Vec::<PathBuf>::new());
}

#[test]
fn pull_requests_are_read_and_opened_for_the_branch() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let (core, _dir) = started();
    let repo = cloned(&core, &server);
    run(async {
        let stand_in = at_stand_in(&core).await;
        assert_eq!(
            core.repo_pull_requests(repo.id, PullRequestFilter::Open, 1)
                .await
                .unwrap_err()
                .detail()
                .code,
            "github.not-github"
        );
        let account = core.github_sign_in_with_token(GITHUB_TOKEN.into()).await?;
        core.set_repo_remote(repo.id, "https://github.com/ada/notes.git".into())
            .await?;
        let sign_in = RepoSignIn::Account {
            account_id: account.id,
        };
        let record = core.set_repo_sign_in(repo.id, sign_in).await?;
        assert_eq!(record.github_name.as_deref(), Some("ada/notes"));
        // No name is set anywhere: it is the account's.
        let who = core.repo_identity(repo.id).await?;
        assert_eq!(who.name.as_deref(), Some("Ada L."));
        assert_eq!(who.email_from, RepoIdentitySource::GitHub);
        let open = core
            .repo_pull_requests(repo.id, PullRequestFilter::Open, 1)
            .await?;
        assert_eq!(open.pull_requests.len(), 1);
        let detail = core.repo_pull_request(repo.id, 7).await?;
        assert_eq!(detail.checks.len(), 4);
        assert_eq!(
            core.repo_pull_request_comments(repo.id, 7)
                .await?
                .comments
                .len(),
            3
        );
        assert!(core.repo_pull_request_files(repo.id, 7, 1).await?.files[1].without_text);
        let nothing = core.repo_pull_request_draft(repo.id).await.unwrap_err();
        assert_eq!(nothing.detail().code, "github.pull-request.nothing");
        core.repo_create_branch(repo.id, "idea".into(), None, true)
            .await?;
        write(Path::new(&repo.path), "idea.txt", "idea\n");
        core.repo_stage(repo.id, vec![]).await?;
        let commit = core
            .repo_commit(repo.id, "An idea\n\nWith reasons.".into())
            .await?;
        assert_eq!(
            (commit.author_name.as_str(), commit.pushed),
            ("Ada L.", false)
        );
        let draft = core.repo_pull_request_draft(repo.id).await?;
        assert_eq!(
            (draft.title.as_str(), draft.body.as_str()),
            ("An idea", "With reasons.")
        );
        assert_eq!((draft.head.as_str(), draft.base.as_str()), ("idea", "main"));
        let opened = core.repo_open_pull_request(repo.id, draft).await?;
        assert_eq!(opened.number, 100);
        let again = core.repo_pull_request_draft(repo.id).await.unwrap_err();
        assert_eq!(again.detail().code, "github.pull-request.exists");
        drop(stand_in);
        Ok(())
    })
    .unwrap();
}
