//! Clone, fetch, pull, push and the Sync button against git's own server,
//! with the real `git` as the other device and as the judge.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use ferry_git::{
    Address, CloneOptions, Credentials, Error, Net, Outcome, Phase, PullMode, Repo, Situation,
    clone, find, inspect,
};
use support::{
    Mode, Server, TOKEN, USER, anna, assert_sound, change, git, read, request, run, write,
};
use tokio_util::sync::CancellationToken;

fn code(result: Result<impl std::fmt::Debug, Error>) -> &'static str {
    let error = result.unwrap_err();
    assert!(!format!("{error} {error:?}").contains(TOKEN));
    error.code().unwrap_or("network")
}

/// The other device: a clone by git itself, pushed straight to the folder.
fn elsewhere(server: &Server, path: &str, text: &str) {
    elsewhere_on(server, "main", path, text);
}

fn elsewhere_on(server: &Server, branch: &str, path: &str, text: &str) {
    let work = tempfile::tempdir().unwrap();
    let bare = server.bare();
    git(
        work.path(),
        &["clone", "-q", "-b", branch, bare.to_str().unwrap(), "w"],
    );
    let w = work.path().join("w");
    write(&w, path, text);
    git(&w, &["add", "-A"]);
    git(&w, &["commit", "-qm", &format!("elsewhere: {path}")]);
    git(&w, &["push", "-q", "origin", branch]);
}

#[test]
fn a_clone_is_what_git_would_make_and_holds_no_token() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n"), ("deep/er/b.txt", "two\n")]);
    let repo = server.cloned("mine");
    assert_eq!(read(repo.root(), "deep/er/b.txt"), "two\n");
    assert_sound(repo.root());
    let status = repo.status().unwrap();
    assert_eq!(status.situation, Situation::Normal);
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert_eq!(status.upstream.as_deref(), Some("origin/main"));
    assert_eq!((status.ahead, status.behind, status.blocked), (0, 0, None));
    assert_eq!(repo.default_branch().as_deref(), Some("main"));
    assert_eq!(
        git(repo.root(), &["remote", "get-url", "origin"]),
        server.url()
    );
    // Nothing but the clone is left beside it.
    let beside: Vec<_> = fs::read_dir(server.dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert!(beside.is_empty(), "{beside:?}");

    write(repo.root(), "a.txt", "one\nmore\n");
    change(&repo).sync(&server.net(), &request()).unwrap();
    no_token_below(repo.root());
}

fn no_token_below(folder: &Path) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            no_token_below(&path);
        } else if let Ok(bytes) = fs::read(&path) {
            let found = bytes
                .windows(TOKEN.len())
                .any(|part| part == TOKEN.as_bytes());
            assert!(!found, "the token is in {}", path.display());
        }
    }
}

#[test]
fn an_empty_repository_is_cloned_and_gets_its_first_push() {
    let server = Server::start(false);
    let repo = server.cloned("mine");
    assert_eq!(repo.status().unwrap().situation, Situation::NoCommits);
    let changing = change(&repo);
    assert_eq!(
        changing.sync(&server.net(), &request()).unwrap().outcome(),
        Outcome::UpToDate
    );
    write(repo.root(), "a.txt", "first\n");
    let report = changing.sync(&server.net(), &request()).unwrap();
    assert_eq!((report.committed_files, report.pushed), (1, 1));
    assert_eq!(server.show("main:a.txt").as_deref(), Some("first\n"));
    assert_eq!(
        git(repo.root(), &["rev-parse", "--abbrev-ref", "@{u}"]),
        "origin/main"
    );
}

#[test]
fn a_wrong_token_and_other_refusals_have_codes_and_leave_nothing() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let into = server.dir.path().join("mine");
    let quiet: ferry_git::Watcher = Arc::new(|_| {});
    let net =
        |credentials| server.net_as(credentials, CancellationToken::new(), Arc::clone(&quiet));
    let options = CloneOptions::default();
    let wrong = Some(Credentials::new(USER, "wrong"));
    assert_eq!(code(clone(&net(wrong), &into, &options)), "git.auth");
    assert_eq!(code(clone(&net(None), &into, &options)), "git.auth");
    server.behave(Mode::Page);
    assert_eq!(
        code(clone(&server.net(), &into, &options)),
        "git.remote.odd-answer"
    );
    server.behave(Mode::Status(404));
    assert_eq!(
        code(clone(&server.net(), &into, &options)),
        "git.remote.not-found"
    );
    server.behave(Mode::Status(403));
    assert_eq!(
        code(clone(&server.net(), &into, &options)),
        "git.remote.refused"
    );
    server.behave(Mode::Status(503));
    assert_eq!(code(clone(&server.net(), &into, &options)), "network");
    server.behave(Mode::Normal);
    let missing = CloneOptions {
        branch: Some("nowhere".to_owned()),
        depth: None,
        mark: None,
    };
    assert_eq!(
        code(clone(&server.net(), &into, &missing)),
        "git.branch.missing"
    );
    assert!(!into.exists());
    fs::create_dir(&into).unwrap();
    write(&into, "mine.txt", "mine");
    assert_eq!(
        code(clone(&server.net(), &into, &options)),
        "git.clone.exists"
    );
    assert_eq!(read(&into, "mine.txt"), "mine");
}

#[test]
fn a_token_never_follows_a_redirect_to_another_server() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let other = Server::start(false);
    server.behave(Mode::Redirect(other.url()));
    let into = server.dir.path().join("mine");
    assert_eq!(
        code(clone(&server.net(), &into, &CloneOptions::default())),
        "git.redirect"
    );
    assert_eq!(other.requests(), 0);
}

#[test]
fn a_rewritten_address_in_the_repository_does_not_get_the_token() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let repo = server.cloned("mine");
    let other = Server::start(false);
    let key = format!("url.http://127.0.0.1:{}/.insteadOf", other.port());
    git(
        repo.root(),
        &[
            "config",
            &key,
            &format!("http://127.0.0.1:{}/", server.port()),
        ],
    );
    let _ = change(&repo).fetch(&server.net());
    assert!(
        other.authorizations().iter().all(Option::is_none),
        "a token went elsewhere"
    );
    assert_eq!(other.requests(), 0);
}

#[test]
fn a_clone_can_be_canceled_and_leaves_nothing() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    server.behave(Mode::Silent);
    let cancel = CancellationToken::new();
    let net = server.net_as(None, cancel.clone(), Arc::new(|_| {}));
    let stop = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.cancel();
    });
    let began = Instant::now();
    let into = server.dir.path().join("mine");
    let error = clone(&net, &into, &CloneOptions::default()).unwrap_err();
    assert!(error.is_cancelled(), "{error}");
    assert!(began.elapsed() < Duration::from_secs(20));
    assert!(!into.exists());
}

#[test]
fn a_shallow_clone_syncs_and_can_be_deepened() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "0\n")]);
    for n in 1..8 {
        elsewhere(&server, "a.txt", &format!("{n}\n"));
    }
    let into = server.dir.path().join("mine");
    let options = CloneOptions {
        branch: None,
        depth: Some(2),
        mark: None,
    };
    let repo = clone(&server.net(), &into, &options).unwrap();
    assert!(repo.status().unwrap().shallow);
    let page = repo.history(None, None, None, 50).unwrap();
    assert_eq!((page.commits.len(), page.cut_off), (2, true));
    // Work on both sides, on top of a history that is not all here.
    elsewhere(&server, "b.txt", "theirs\n");
    write(&into, "c.txt", "mine\n");
    let report = change(&repo).sync(&server.net(), &request()).unwrap();
    assert!(report.rebased && report.conflict.is_none(), "{report:?}");
    assert_eq!(server.show("main:c.txt").as_deref(), Some("mine\n"));

    let had = repo.history(None, None, None, 50).unwrap().commits.len();
    change(&repo).deepen(&server.net(), Some(3)).unwrap();
    let repo = Repo::open(&into).unwrap();
    let has = repo.history(None, None, None, 50).unwrap().commits.len();
    assert_eq!(has, had + 3);
    change(&repo).deepen(&server.net(), None).unwrap();
    let repo = Repo::open(&into).unwrap();
    assert!(!repo.status().unwrap().shallow);
    assert_eq!(
        repo.history(None, None, None, 50).unwrap().commits.len(),
        git(&server.bare(), &["rev-list", "main"]).lines().count()
    );
    assert_sound(&into);
}

#[test]
fn sync_fast_forwards_commits_rebases_and_pushes() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n"), ("b.txt", "one\n")]);
    let repo = server.cloned("mine");
    let changing = change(&repo);
    assert_eq!(
        changing.sync(&server.net(), &request()).unwrap().outcome(),
        Outcome::UpToDate
    );

    elsewhere(&server, "a.txt", "two\n");
    let report = changing.sync(&server.net(), &request()).unwrap();
    assert_eq!(
        (report.pulled, report.pushed, report.rebased),
        (1, 0, false)
    );
    assert_eq!(read(repo.root(), "a.txt"), "two\n");

    elsewhere(&server, "a.txt", "three\n");
    write(repo.root(), "b.txt", "mine\n");
    write(repo.root(), "new/c.txt", "new\n");
    fs::write(repo.root().join(".gitignore"), "secret\n").unwrap();
    write(repo.root(), "secret", "not for git\n");
    let report = changing.sync(&server.net(), &request()).unwrap();
    assert_eq!(report.committed_files, 3);
    assert!(report.rebased);
    assert_eq!((report.pulled, report.pushed), (1, 1));
    assert_eq!(read(repo.root(), "a.txt"), "three\n");
    assert_eq!(server.show("main:b.txt").as_deref(), Some("mine\n"));
    assert_eq!(server.show("main:secret"), None);
    let log = git(
        &server.bare(),
        &["log", "-1", "--format=%an|%ae|%s", "main"],
    );
    assert_eq!(log, "Anna|anna@example.invalid|Update from test: 3 files");
    // One line of history, and the merges nobody asked for are not there.
    assert_eq!(git(&server.bare(), &["rev-list", "--merges", "main"]), "");
    drop(changing);
    assert_sound(repo.root());
}

#[test]
fn a_conflict_touches_nothing_and_the_exit_keeps_both_sides() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n"), ("b.txt", "one\n")]);
    let repo = server.cloned("mine");
    elsewhere(&server, "a.txt", "theirs\n");
    write(repo.root(), "a.txt", "mine\n");
    write(repo.root(), "b.txt", "mine too\n");
    let before = git(&server.bare(), &["rev-parse", "main"]);
    let changing = change(&repo);
    let report = changing.sync(&server.net(), &request()).unwrap();
    let conflict = report.conflict.clone().unwrap();
    assert_eq!(report.outcome(), Outcome::Conflict);
    assert_eq!(
        (conflict.reason, conflict.files),
        ("git.conflict", vec!["a.txt".to_owned()])
    );
    assert_eq!(git(&server.bare(), &["rev-parse", "main"]), before);
    assert_eq!(read(repo.root(), "a.txt"), "mine\n");
    assert_eq!(repo.situation(), Situation::Normal);
    // Again: the same answer, and no second commit.
    let again = changing.sync(&server.net(), &request()).unwrap();
    assert!(again.conflict.is_some() && again.committed.is_none());

    let report = changing
        .push_to_new_branch(&server.net(), "ferry/phone", &request())
        .unwrap();
    assert_eq!((report.branch.as_str(), report.pushed), ("ferry/phone", 1));
    assert_eq!(server.show("ferry/phone:a.txt").as_deref(), Some("mine\n"));
    assert_eq!(server.show("main:a.txt").as_deref(), Some("theirs\n"));
    assert_eq!(repo.branch_name().as_deref(), Some("ferry/phone"));
    assert_eq!(read(repo.root(), "b.txt"), "mine too\n");
    changing.switch("main", &|_, _| {}).unwrap();
    assert_eq!(read(repo.root(), "a.txt"), "theirs\n");
    assert_eq!(
        changing.sync(&server.net(), &request()).unwrap().outcome(),
        Outcome::UpToDate
    );
    drop(changing);
    assert_sound(repo.root());
}

#[test]
fn an_exit_that_cannot_be_pushed_is_undone() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    let repo = server.cloned("mine");
    write(repo.root(), "a.txt", "mine\n");
    server.behave(Mode::Refuse("/git-receive-pack", 403));
    let changing = change(&repo);
    assert_eq!(
        code(changing.push_to_new_branch(&server.net(), "away", &request())),
        "git.remote.refused"
    );
    assert_eq!(repo.branch_name().as_deref(), Some("main"));
    assert_eq!(read(repo.root(), "a.txt"), "mine\n");
    assert_eq!(repo.branches(0, 10).unwrap().1, 1);
}

#[test]
fn somebody_who_pushes_first_is_not_overwritten() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    let repo = server.cloned("mine");
    write(repo.root(), "mine.txt", "mine\n");
    let bare = server.bare();
    server.before_push(move || {
        let work = tempfile::tempdir().unwrap();
        git(work.path(), &["clone", "-q", bare.to_str().unwrap(), "w"]);
        let w = work.path().join("w");
        write(&w, "theirs.txt", "theirs\n");
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-qm", "quicker"]);
        git(&w, &["push", "-q", "origin", "main"]);
    });
    let report = change(&repo).sync(&server.net(), &request()).unwrap();
    assert!(report.rebased, "{report:?}");
    assert_eq!(report.pushed, 1);
    assert_eq!(server.show("main:theirs.txt").as_deref(), Some("theirs\n"));
    assert_eq!(server.show("main:mine.txt").as_deref(), Some("mine\n"));
    assert_sound(repo.root());
}

#[test]
fn history_replaced_on_the_server_is_noticed() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    elsewhere(&server, "a.txt", "two\n");
    let repo = server.cloned("mine");
    // Somebody takes the last commit back, by force.
    git(&server.bare(), &["update-ref", "refs/heads/main", "main~1"]);
    let report = change(&repo).sync(&server.net(), &request()).unwrap();
    assert_eq!(report.conflict.unwrap().reason, "git.remote.rewritten");
    assert_eq!(read(repo.root(), "a.txt"), "two\n");
    assert_eq!(server.show("main:a.txt").as_deref(), Some("one\n"));
}

#[test]
fn a_branch_deleted_on_the_server_is_not_brought_back() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    let repo = server.cloned("mine");
    let changing = change(&repo);
    changing
        .create_branch("side", None, true, &|_, _| {})
        .unwrap();
    write(repo.root(), "side.txt", "side\n");
    let report = changing.sync(&server.net(), &request()).unwrap();
    assert_eq!(report.pushed, 1);
    git(&server.bare(), &["branch", "-D", "side"]);
    write(repo.root(), "side.txt", "more\n");
    assert_eq!(
        code(changing.sync(&server.net(), &request())),
        "git.upstream.gone"
    );
    assert_eq!(
        run(&server.bare(), &["rev-parse", "side"]).status.code(),
        Some(128)
    );
    assert_eq!(read(repo.root(), "side.txt"), "more\n");
    // Pushing is asked for by name, and does.
    changing.push(&server.net()).unwrap();
    assert_eq!(server.show("side:side.txt").as_deref(), Some("side\n"));
}

#[test]
fn pull_respects_changes_and_the_chosen_mode() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n"), ("b.txt", "one\n")]);
    let repo = server.cloned("mine");
    let changing = change(&repo);
    elsewhere(&server, "a.txt", "two\n");
    write(repo.root(), "a.txt", "edited\n");
    let blocked = changing
        .pull(&server.net(), PullMode::FastForward, None)
        .unwrap_err();
    assert_eq!(blocked.code(), Some("git.pull.changes"));
    assert_eq!(read(repo.root(), "a.txt"), "edited\n");
    // A change that is not in the way stays.
    write(repo.root(), "a.txt", "one\n");
    write(repo.root(), "b.txt", "edited\n");
    let report = changing
        .pull(&server.net(), PullMode::FastForward, None)
        .unwrap();
    assert_eq!(report.pulled, 1);
    assert_eq!(read(repo.root(), "a.txt"), "two\n");
    assert_eq!(read(repo.root(), "b.txt"), "edited\n");
    // Both sides have commits.
    changing.stage(&[]).unwrap();
    changing.commit("mine", Some(&anna())).unwrap();
    elsewhere(&server, "a.txt", "three\n");
    assert_eq!(
        code(changing.pull(&server.net(), PullMode::FastForward, None)),
        "git.pull.diverged"
    );
    let report = changing
        .pull(&server.net(), PullMode::Rebase, Some(&anna()))
        .unwrap();
    assert!(report.rebased);
    assert_eq!(repo.status().unwrap().ahead, 1);
}

#[test]
fn a_large_push_is_streamed_and_reports_progress() {
    let server = Server::start(true);
    let repo = server.cloned("mine");
    // Bytes that do not compress, well over what is sent whole.
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let big: Vec<u8> = (0..6_000_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect();
    fs::write(repo.root().join("big.bin"), &big).unwrap();
    let sent = Arc::new(AtomicU32::new(0));
    let count = Arc::clone(&sent);
    let net = server.net_as(
        server.credentials(),
        CancellationToken::new(),
        Arc::new(move |progress| {
            if progress.phase == ferry_git::Phase::Sending {
                count.fetch_add(1, Ordering::Relaxed);
            }
        }),
    );
    change(&repo).sync(&net, &request()).unwrap();
    assert!(sent.load(Ordering::Relaxed) > 0);
    let other = server.cloned("other");
    assert_eq!(fs::read(other.root().join("big.bin")).unwrap(), big);
}

#[test]
fn a_repository_made_by_git_is_found_and_synced() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let home = server.dir.path().join("home/projects");
    fs::create_dir_all(&home).unwrap();
    git(
        &home,
        &["clone", "-q", server.bare().to_str().unwrap(), "notes"],
    );
    let root = home.join("notes");
    // An address with a token in it, as people have them.
    let hidden = server
        .url()
        .replacen("127", &format!("{USER}:{TOKEN}@127"), 1);
    git(&root, &["remote", "set-url", "origin", &hidden]);
    let found = find(server.dir.path().join("home").as_path(), 4);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].branch.as_deref(), Some("main"));
    assert_eq!(found[0].remote.as_ref().unwrap().as_str(), server.url());
    assert!(!format!("{found:?}").contains(TOKEN));
    let repo = Repo::open(&root).unwrap();
    let remote = repo.remote_address().unwrap().unwrap();
    assert_eq!(remote.secret, Some((USER.to_owned(), TOKEN.to_owned())));
    repo.set_remote(&remote.address).unwrap();
    no_token_below(&root);
    write(&root, "a.txt", "two\n");
    change(&repo).sync(&server.net(), &request()).unwrap();
    assert_eq!(server.show("main:a.txt").as_deref(), Some("two\n"));
    git(
        &root,
        &["remote", "set-url", "origin", "git@example.invalid:a/b.git"],
    );
    assert_eq!(inspect(&root).unwrap().blocked, Some("git.remote.ssh"));
}

#[test]
fn a_state_another_tool_left_is_refused() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    let repo = server.cloned("mine");
    git(repo.root(), &["switch", "-qc", "side"]);
    write(repo.root(), "a.txt", "side\n");
    git(repo.root(), &["commit", "-qam", "side"]);
    git(repo.root(), &["switch", "-q", "main"]);
    write(repo.root(), "a.txt", "main\n");
    git(repo.root(), &["commit", "-qam", "main"]);
    assert!(!run(repo.root(), &["merge", "side"]).status.success());
    let half = read(repo.root(), "a.txt");
    assert_eq!(repo.status().unwrap().blocked, Some("git.state.merge"));
    let changing = change(&repo);
    assert_eq!(
        code(changing.sync(&server.net(), &request())),
        "git.state.merge"
    );
    assert_eq!(read(repo.root(), "a.txt"), half);
    git(repo.root(), &["merge", "--abort"]);
    assert!(!run(repo.root(), &["rebase", "side"]).status.success());
    assert_eq!(
        code(changing.sync(&server.net(), &request())),
        "git.state.rebase"
    );
    git(repo.root(), &["rebase", "--abort"]);
    git(repo.root(), &["checkout", "-q", "--detach"]);
    assert_eq!(
        code(changing.sync(&server.net(), &request())),
        "git.state.detached"
    );
}

#[test]
fn a_rebase_keeps_author_words_and_time() {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    let repo = server.cloned("mine");
    write(repo.root(), "mine.txt", "mine\n");
    git(repo.root(), &["add", "-A"]);
    git(
        repo.root(),
        &[
            "commit",
            "-qm",
            "Grüße\n\nZwei Zeilen,\n  eingerückt",
            "--author=Zoë Ünal <zoe@example.invalid>",
            "--date=2001-02-03T04:05:06+0530",
        ],
    );
    let format = "--format=%an|%ae|%aI|%B";
    let before = git(repo.root(), &["log", "-1", format]);
    elsewhere(&server, "a.txt", "two\n");
    change(&repo).sync(&server.net(), &request()).unwrap();
    assert_eq!(git(&server.bare(), &["log", "-1", format, "main"]), before);
}

/// A server with one commit, and a clone of it.
fn seeded() -> (Server, Repo) {
    let server = Server::start(false);
    server.seed(&[("a.txt", "one\n")]);
    let repo = server.cloned("mine");
    (server, repo)
}

/// `git checkout -b feature origin/main` writes down that `feature` follows
/// `main`. What is made on it is not to land there.
#[test]
fn a_branch_is_only_ever_pushed_to_its_own_name() {
    let (server, repo) = seeded();
    git(
        repo.root(),
        &["checkout", "-q", "-b", "feature", "origin/main"],
    );
    write(repo.root(), "wip.txt", "half done\n");
    let report = change(&repo).sync(&server.net(), &request()).unwrap();
    assert_eq!(report.pushed, 1);
    let log = |branch| git(&server.bare(), &["log", "--format=%s", branch]);
    assert_eq!(log("main").lines().count(), 1);
    assert_eq!(log("feature").lines().count(), 2);
    let merge = git(repo.root(), &["config", "branch.feature.merge"]);
    assert_eq!(merge, "refs/heads/feature");
}

#[test]
fn a_branch_of_another_remote_is_not_sent_to_this_one() {
    let (server, repo) = seeded();
    let fork = server.create("fork.git");
    let url = server.url().replace("notes.git", "fork.git");
    let root = repo.root();
    git(root, &["remote", "add", "fork", &url]);
    git(root, &["checkout", "-q", "-b", "work"]);
    git(root, &["config", "branch.work.remote", "fork"]);
    git(root, &["config", "branch.work.merge", "refs/heads/work"]);
    write(root, "private.txt", "for my fork\n");
    let changing = change(&repo);
    let head = git(root, &["rev-parse", "HEAD"]);
    let net = server.net();
    assert_eq!(code(changing.sync(&net, &request())), "git.remote.other");
    assert_eq!(code(changing.push(&net)), "git.remote.other");
    assert_eq!(code(changing.fetch(&net)), "git.remote.other");
    let away = changing.push_to_new_branch(&net, "away", &request());
    assert_eq!(code(away), "git.remote.other");
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head, "nothing committed");
    assert_eq!(git(&server.bare(), &["branch"]), "* main");
    assert_eq!(git(&fork, &["branch"]), "");
    // A branch made here is for the same remote.
    changing
        .create_branch("more", None, true, &|_, _| {})
        .unwrap();
    assert_eq!(git(root, &["config", "branch.more.remote"]), "fork");
    changing.switch("main", &|_, _| {}).unwrap();
    changing.sync(&net, &request()).unwrap();
}

#[test]
fn the_exit_does_not_move_a_branch_that_is_there() {
    let (server, repo) = seeded();
    // Made after the last fetch, so nothing here knows of it.
    git(&server.bare(), &["branch", "release", "main"]);
    write(repo.root(), "a.txt", "mine\n");
    let changing = change(&repo);
    let away = changing.push_to_new_branch(&server.net(), "release", &request());
    assert_eq!(code(away), "git.branch.exists");
    let log = git(&server.bare(), &["log", "--format=%s", "release"]);
    assert_eq!(log.lines().count(), 1);
    assert_eq!(repo.branch_name().as_deref(), Some("main"));
    assert_eq!(read(repo.root(), "a.txt"), "mine\n");
}

/// A pull that was cut off, then an edit of a file it was to change: both
/// changes are in what is pushed.
#[test]
fn an_edit_after_a_cut_off_pull_does_not_undo_a_colleagues_change() {
    let server = Server::start(false);
    server.seed(&[("n", "1\n2\n3\n4\n5\n6\n7\n")]);
    let repo = server.cloned("mine");
    elsewhere(&server, "n", "1 THEIRS\n2\n3\n4\n5\n6\n7\n");
    change(&repo).fetch(&server.net()).unwrap();
    let root = repo.root();
    let id = |name: &str| git(root, &["rev-parse", name]);
    let (from, to) = (id("HEAD"), id("origin/main"));
    // As the move writes it down before the first file.
    let note =
        format!(r#"{{"from":"{from}","to":"{to}","branch":"refs/heads/main","at":"{from}"}}"#);
    write(root, ".git/ferry/move.json", &note);
    write(root, "n", "1\n2\n3\n4\n5\n6\n7 MINE\n");
    change(&repo).sync(&server.net(), &request()).unwrap();
    assert_eq!(
        server.show("main:n").unwrap().trim_end(),
        "1 THEIRS\n2\n3\n4\n5\n6\n7 MINE"
    );
}

/// Made on Linux, cloned where the two are one file: nothing is taken out
/// on the server.
#[test]
fn two_spellings_of_one_name_both_stay_on_the_server() {
    let server = Server::start(false);
    server.seed(&[("z", "z\n")]);
    let bare = server.bare();
    write(&bare, "blob", "text\n");
    let blob = git(&bare, &["hash-object", "-w", "blob"]);
    let raw = git2::Repository::open(&bare).unwrap();
    let mut tree = raw.treebuilder(None).unwrap();
    for name in ["README", "readme"] {
        tree.insert(name, blob.parse().unwrap(), 0o100_644).unwrap();
    }
    let tree = tree.write().unwrap().to_string();
    let commit = git(&bare, &["commit-tree", &tree, "-m", "both"]);
    git(&bare, &["update-ref", "refs/heads/main", &commit]);
    let repo = server.cloned("mine");
    assert_eq!(repo.status().unwrap().changes, []);
    let one_file = repo.root().join("ReadMe").exists();
    // An edit of either is one that Sync cannot carry, and it says so.
    write(repo.root(), "README", "edited\n");
    let blocked = repo.status().unwrap().blocked;
    assert_eq!(blocked, one_file.then_some("git.names.same"));
    let synced = change(&repo).sync(&server.net(), &request());
    if one_file {
        assert_eq!(code(synced), "git.names.same");
    } else {
        synced.unwrap();
    }
    let names = git(&bare, &["ls-tree", "--name-only", "main"]);
    assert!(names.contains("README") && names.contains("readme"));
}

/// The repository was given the address of a new, empty one.
#[test]
fn a_new_empty_server_gets_the_first_push() {
    let (server, repo) = seeded();
    let fresh = server.create("fresh.git");
    let address = Address::parse(&server.url().replace("notes", "fresh"))
        .unwrap()
        .address;
    repo.set_remote(&address).unwrap();
    let net = Net::new(
        address,
        None,
        None,
        server.runtime.handle().clone(),
        CancellationToken::new(),
        Arc::new(|_| {}),
    )
    .unwrap();
    change(&repo).sync(&net, &request()).unwrap();
    let ours = git(repo.root(), &["rev-parse", "HEAD"]);
    assert_eq!(git(&fresh, &["rev-parse", "main"]), ours);
    let merge = git(repo.root(), &["config", "branch.main.merge"]);
    assert_eq!(merge, "refs/heads/main");
    // Known from now on: emptied, it does not get it back.
    git(&fresh, &["update-ref", "-d", "refs/heads/main"]);
    let synced = change(&repo).sync(&net, &request());
    assert_eq!(code(synced), "git.remote.emptied");
}

/// Somebody took the history off the server, perhaps for what was in it.
#[test]
fn an_emptied_server_does_not_get_its_history_back() {
    let (server, repo) = seeded();
    let bare = server.bare();
    git(&bare, &["update-ref", "-d", "refs/heads/main"]);
    write(repo.root(), "a.txt", "mine\n");
    for _ in 0..2 {
        let changing = change(&repo);
        let net = server.net();
        assert_eq!(code(changing.sync(&net, &request())), "git.remote.emptied");
        let away = changing.push_to_new_branch(&net, "away", &request());
        assert_eq!(code(away), "git.remote.emptied");
    }
    // Saving the same address again is no change of it.
    let same = Address::parse(&server.url()).unwrap().address;
    repo.set_remote(&same).unwrap();
    // Nor does a branch made since go there.
    let changing = change(&repo);
    changing
        .create_branch("later", None, true, &|_, _| {})
        .unwrap();
    let synced = changing.sync(&server.net(), &request());
    assert_eq!(code(synced), "git.remote.emptied");
    assert_eq!(git(&bare, &["branch"]), "");
    assert_eq!(read(repo.root(), "a.txt"), "mine\n");
    // A person who says "push" is taken at their word, and then all is
    // as usual.
    changing.switch("main", &|_, _| {}).unwrap();
    changing.push(&server.net()).unwrap();
    changing.sync(&server.net(), &request()).unwrap();
    assert_eq!(server.show("main:a.txt").as_deref(), Some("mine\n"));
}

/// The same for a repository Ferry did not clone, whose own fetch is the
/// first to find the server empty.
#[test]
fn an_emptied_server_is_noticed_for_a_repository_that_was_added() {
    let (server, repo) = seeded();
    let root = server.dir.path().join("made-by-git");
    let into = root.to_str().unwrap();
    git(repo.root(), &["clone", "-q", &server.url(), into]);
    Repo::adopt(&root).unwrap();
    git(&server.bare(), &["update-ref", "-d", "refs/heads/main"]);
    let added = Repo::open(&root).unwrap();
    let synced = change(&added).sync(&server.net(), &request());
    assert_eq!(code(synced), "git.remote.emptied");
}

/// A submodule names a server of its own; nobody asks it anything.
#[test]
fn a_submodule_is_not_fetched() {
    let server = Server::start(false);
    let modules = format!(
        "[submodule \"m\"]\n\tpath = m\n\turl = {}\n",
        server.url().replace("notes", "elsewhere")
    );
    server.seed(&[(".gitmodules", &modules)]);
    let repo = server.cloned("mine");
    change(&repo).sync(&server.net(), &request()).unwrap();
    assert!(!repo.root().join("m/.git").exists());
}

/// Trees that would write into `.git` or outside.
#[test]
fn a_hostile_repository_writes_nothing_where_it_should_not() {
    for name in [".git", ".GIT", "git~1", ".g\u{200c}it", ".."] {
        let server = Server::start(false);
        server.seed(&[("z", "z\n")]);
        let bare = server.bare();
        let raw = git2::Repository::open(&bare).unwrap();
        let odb = raw.odb().unwrap();
        let blob = odb.write(git2::ObjectType::Blob, b"[evil]\n").unwrap();
        let mut inner = b"100644 pwn\0".to_vec();
        inner.extend(blob.as_bytes());
        let inner = odb.write(git2::ObjectType::Tree, &inner).unwrap();
        let mut tree = format!("40000 {name}\0").into_bytes();
        tree.extend(inner.as_bytes());
        let tree = odb.write(git2::ObjectType::Tree, &tree).unwrap();
        let commit = git(&bare, &["commit-tree", &tree.to_string(), "-m", "bad"]);
        git(&bare, &["update-ref", "refs/heads/main", &commit]);
        let home = server.dir.path().join("home");
        fs::create_dir_all(&home).unwrap();
        let made = clone(&server.net(), &home.join("mine"), &CloneOptions::default());
        assert!(made.is_err(), "{name:?} was taken");
        assert_eq!(fs::read_dir(&home).unwrap().count(), 0, "{name:?}");
    }
}

/// Ferry in a process of its own, which ends at the moment before libgit2
/// says that `.git/shallow` is written: with the lock there.
#[test]
fn a_fetch_that_is_cut_off() {
    let (Ok(root), Ok(url)) = (
        std::env::var("FERRY_GIT_CUT_ROOT"),
        std::env::var("FERRY_GIT_CUT_URL"),
    ) else {
        return;
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let lock = Path::new(&root).join(".git/shallow.lock");
    let net = Net::new(
        Address::parse(&url).unwrap().address,
        None,
        None,
        runtime.handle().clone(),
        CancellationToken::new(),
        Arc::new(move |at| {
            if at.phase == Phase::Receiving && at.total > 0 && at.done == at.total {
                fs::write(&lock, "").unwrap();
                std::process::abort();
            }
        }),
    )
    .unwrap();
    let _ = Repo::change(Path::new(&root)).unwrap().fetch(&net);
}

/// Until 0.13.1 no Sync that had something to receive ever succeeded again:
/// the lock stayed, and Ferry said that another program was at work.
#[test]
fn a_sync_goes_on_after_a_fetch_that_was_cut_off() {
    let (server, repo) = seeded();
    elsewhere(&server, "new.txt", "new\n");
    let ended = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_fetch_that_is_cut_off"])
        .env("FERRY_GIT_CUT_ROOT", repo.root())
        .env("FERRY_GIT_CUT_URL", server.url())
        .output()
        .unwrap();
    assert!(!ended.status.success());
    let lock = repo.root().join(".git/shallow.lock");
    assert!(lock.exists(), "it was not cut off");
    // What was received went with it.
    let report = change(&repo).sync(&server.net(), &request()).unwrap();
    assert_eq!(report.pulled, 1);
    assert!(!lock.exists());
    assert_eq!(read(repo.root(), "new.txt"), "new\n");
    assert!(!repo.root().join(".git/ferry/writing-shallow").exists());
    assert_sound(repo.root());
}
