//! What needs no server: moving the working copy, status, staging,
//! discarding, branches, history and differences. `git` itself makes the
//! repositories.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use proptest::prelude::*;

use crate::place::testing::{AT_CUT, COPIED, CUT, Cut, INDEX, MEANWHILE, NO_EXCHANGE, OPEN};
use crate::{ChangeKind, FileDiffState, Identity, LineKind, Repo, Scope, Situation};

fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(folder)
        // Its own work in the background holds the index (SPEC §27).
        .args(["-c", "gc.auto=0", "-c", "maintenance.auto=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Git")
        .env("GIT_AUTHOR_EMAIL", "git@example.invalid")
        .env("GIT_COMMITTER_NAME", "Git")
        .env("GIT_COMMITTER_EMAIL", "git@example.invalid")
        .output()
        .expect("git is needed for these tests");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join(path)).unwrap()
}

fn all(list: &[&str]) -> Vec<String> {
    list.iter().map(|&path| path.to_owned()).collect()
}

fn me() -> Identity {
    Identity {
        name: "Anna".to_owned(),
        email: "anna@example.invalid".to_owned(),
    }
}

/// A repository with a commit on `main` and another on `side`.
fn two_branches(main: &[(&str, &str)], side: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    for (branch, files) in [("main", main), ("side", side)] {
        if branch == "side" {
            git(root, &["switch", "-qc", "side"]);
            git(root, &["rm", "-qr", "--ignore-unmatch", "."]);
        }
        for (path, text) in files {
            write(root, path, text);
        }
        git(root, &["add", "-A"]);
        git(root, &["commit", "-qm", branch, "--allow-empty"]);
    }
    git(root, &["switch", "-q", "main"]);
    dir
}

/// A copy of a folder, which is quicker than making a repository again.
fn copied(from: &Path) -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let to = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                fs::create_dir(&to).unwrap();
                copy(&entry.path(), &to);
            } else {
                fs::copy(entry.path(), &to).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    copy(from, dir.path());
    dir
}

const NO_WORD: crate::place::Files<'static> = &|_, _| {};

#[test]
fn a_switch_moves_files_folders_links_and_modes() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = two_branches(
        &[
            ("a", "main\n"),
            ("only-main/x", "x\n"),
            ("thing", "a file\n"),
        ],
        &[
            ("a", "side\n"),
            ("only-side/y", "y\n"),
            ("thing/inside", "a folder\n"),
        ],
    );
    let root = dir.path();
    git(root, &["switch", "-q", "side"]);
    symlink("a", root.join("link")).unwrap();
    write(root, "run.sh", "#!/bin/sh\n");
    fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "links"]);
    git(root, &["switch", "-q", "main"]);
    let repo = Repo::change(root).unwrap();
    for _ in 0..2 {
        repo.switch("side", NO_WORD).unwrap();
        assert_eq!(git(root, &["status", "--porcelain"]), "");
        assert_eq!(read(root, "a"), "side\n");
        assert_eq!(read(root, "thing/inside"), "a folder\n");
        assert!(!root.join("only-main").exists());
        assert_eq!(fs::read_link(root.join("link")).unwrap(), Path::new("a"));
        let mode = fs::metadata(root.join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o100, 0o100);
        repo.switch("main", NO_WORD).unwrap();
        assert_eq!(git(root, &["status", "--porcelain"]), "");
        assert_eq!(read(root, "thing"), "a file\n");
        assert!(!root.join("only-side").exists());
    }
    git(root, &["fsck"]);
}

/// macOS and Android's shared storage take both spellings for one file.
#[test]
fn a_switch_that_only_changes_the_case_of_a_name_keeps_the_file() {
    for change in ["one\n", "two\n"] {
        let dir = two_branches(
            &[("readme.md", "one\n"), ("docs/deep/a.txt", "a\n")],
            &[("README.md", change), ("Docs/deep/a.txt", "a\n")],
        );
        let root = dir.path();
        let repo = Repo::change(root).unwrap();
        for (branch, readme, docs, text) in [
            ("side", "README.md", "Docs", change),
            ("main", "readme.md", "docs", "one\n"),
        ] {
            repo.switch(branch, &|_, _| {}).unwrap();
            assert_eq!(read(root, readme), text, "{branch}");
            assert_eq!(read(root, &format!("{docs}/deep/a.txt")), "a\n");
            assert_eq!(git(root, &["status", "--porcelain"]), "", "{branch}");
            let names: Vec<String> = fs::read_dir(root)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            assert!(names.iter().any(|name| name == readme), "{names:?}");
            assert!(names.iter().any(|name| name == docs), "{names:?}");
        }
        write(root, "readme.md", "mine\n");
        assert_eq!(
            repo.switch("side", &|_, _| {}).unwrap_err().code(),
            Some("git.switch.changes")
        );
        assert_eq!(read(root, "readme.md"), "mine\n");
    }
}

#[test]
fn a_switch_never_loses_a_change() {
    let dir = two_branches(
        &[("a", "main\n"), ("same", "same\n"), ("gone", "gone\n")],
        &[
            ("a", "side\n"),
            ("same", "same\n"),
            ("fresh", "side\n"),
            ("dir/f", "side\n"),
        ],
    );
    let root = dir.path();
    let refused = |what: &str, path: &str| {
        let before = git(root, &["status", "--porcelain", "--ignored"]);
        let repo = Repo::change(root).unwrap();
        let error = repo.switch("side", NO_WORD).unwrap_err();
        assert_eq!(error.code(), Some("git.switch.changes"), "{what}");
        assert!(error.to_string().contains(path), "{what}: {error}");
        assert_eq!(git(root, &["status", "--porcelain", "--ignored"]), before);
        assert_eq!(repo.branch_name().as_deref(), Some("main"));
    };
    write(root, "a", "edited\n");
    refused("an edited file", "a");
    git(root, &["add", "a"]);
    refused("a staged file", "a");
    git(root, &["restore", "--staged", "--worktree", "a"]);
    write(root, "gone", "edited\n");
    refused("an edited file that the other branch does not have", "gone");
    git(root, &["restore", "gone"]);
    write(root, "fresh", "mine\n");
    refused("a new file", "fresh");
    write(root, ".git/info/exclude", "fresh\ndir\n");
    refused("an ignored file", "fresh");
    fs::remove_file(root.join("fresh")).unwrap();
    write(root, "dir", "mine\n");
    refused("a file where a folder goes", "dir");
    fs::remove_file(root.join("dir")).unwrap();
    // A link where a folder goes would lead out of the working copy.
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("dir")).unwrap();
    refused("a link where a folder goes", "dir");
    fs::remove_file(root.join("dir")).unwrap();
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);

    // What is not in the way comes along, and a file that already holds
    // the other version is no obstacle.
    write(root, "same", "edited\n");
    write(root, "unknown", "mine\n");
    write(root, "a", "side\n");
    Repo::change(root).unwrap().switch("side", NO_WORD).unwrap();
    assert_eq!(read(root, "same"), "edited\n");
    assert_eq!(read(root, "unknown"), "mine\n");
    assert_eq!(read(root, "fresh"), "side\n");
    assert_eq!(git(root, &["status", "--porcelain"]), " M same\n?? unknown");
}

#[test]
fn a_tree_cannot_write_outside_or_into_git() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    write(root, "a", "a\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "one"]);
    let blob = git(root, &["hash-object", "-w", "a"]);
    let raw = git2::Repository::open(root).unwrap();
    for name in [".git", ".GIT", "..", ".g\u{200c}it"] {
        // Built by hand: git itself refuses to make such a tree.
        let id = git2::Oid::from_str(&blob).unwrap();
        let mut inner = b"100644 config\0".to_vec();
        inner.extend(id.as_bytes());
        let odb = raw.odb().unwrap();
        let inner = odb.write(git2::ObjectType::Tree, &inner).unwrap();
        let mut tree = format!("40000 {name}\0").into_bytes();
        tree.extend(inner.as_bytes());
        let tree = odb.write(git2::ObjectType::Tree, &tree).unwrap();
        let commit = git(root, &["commit-tree", &tree.to_string(), "-m", "bad"]);
        git(root, &["update-ref", "refs/heads/bad", &commit]);
        // Off Apple's systems the first opening adds core.protectHFS.
        Repo::change(root).unwrap();
        let config = read(root, ".git/config");
        assert!(Repo::change(root).unwrap().switch("bad", NO_WORD).is_err());
        assert_eq!(read(root, ".git/config"), config);
        assert_eq!(read(root, "a"), "a\n");
        assert!(!root.parent().unwrap().join("config").exists());
    }
}

#[test]
fn a_move_cut_off_anywhere_is_finished_by_the_next_call() {
    let main: &[(&str, &str)] = &[
        ("a", "main\n"),
        ("b/c", "main\n"),
        ("d", "main\n"),
        ("e", "same\n"),
    ];
    let side: &[(&str, &str)] = &[
        ("a", "side\n"),
        ("b", "side\n"),
        ("d/x", "side\n"),
        ("e", "same\n"),
        ("f", "side\n"),
    ];
    let mut cuts = vec![
        (Cut::AfterNote, 0),
        (Cut::AfterIndex, 0),
        (Cut::AfterBranch, 0),
    ];
    cuts.extend((0..6).map(|n| (Cut::Between, n)));
    cuts.extend((0..2).map(|n| (Cut::Out, n)));
    cuts.push((Cut::BeforeLast, 0));
    let mut ways = cuts.iter().map(|cut| (false, *cut)).collect::<Vec<_>>();
    ways.extend(cuts.iter().map(|cut| (true, *cut)));
    ways.extend([(false, (Cut::Staged, 0)), (true, (Cut::Looked, 0))]);
    for (no_exchange, cut) in ways {
        NO_EXCHANGE.with(|on| on.set(no_exchange));
        let dir = two_branches(main, side);
        let root = dir.path();
        write(root, "e", "my edit\n");
        write(root, "new", "my file\n");
        let repo = Repo::change(root).unwrap();
        CUT.with(|at| at.set(Some(cut)));
        repo.switch("side", NO_WORD).unwrap_err();
        // As a process that ended: the mark stays, and so does a lock.
        std::mem::forget(repo);
        write(root, ".git/ferry/writing-index", "");
        write(root, ".git/index.lock", "");
        // The process held a lock which ended with it. This one lives, so
        // the test opens what a new process would.
        fs::rename(
            root.join(".git/ferry/lock"),
            root.join(".git/ferry/lock-of-the-dead"),
        )
        .unwrap();
        let repo = Repo::change(root).unwrap_or_else(|error| panic!("{cut:?}: {error}"));
        assert_eq!(repo.branch_name().as_deref(), Some("side"), "{cut:?}");
        assert_eq!(
            git(root, &["status", "--porcelain"]),
            " M e\n?? new",
            "{cut:?}"
        );
        assert_eq!(read(root, "b"), "side\n");
        assert_eq!(read(root, "e"), "my edit\n");
        assert!(!root.join(".git/ferry/move.json").exists());
        assert!(!root.join(".git/ferry/ready").exists());
        assert!(!root.join(".git/ferry/making").exists());
        assert!(!root.join(".git/ferry/moved-out").exists());
        assert!(repo.given_back().is_empty(), "{cut:?}");
    }
    NO_EXCHANGE.with(|on| on.set(false));
}

/// A switch from `main` to `side` that a process which ended had begun: its
/// mark is there, and nobody holds its lock.
fn cut_switch(cut: (Cut, u32)) -> tempfile::TempDir {
    let main = [
        ("a", "main\n"),
        ("b", "main\n"),
        ("c", "main\n"),
        ("gone", "main\n"),
        ("same", "same\n"),
    ];
    let side = [
        ("a", "side\n"),
        ("b", "side\n"),
        ("c", "side\n"),
        ("new", "side\n"),
        ("same", "same\n"),
    ];
    let dir = two_branches(&main, &side);
    let repo = Repo::change(dir.path()).unwrap();
    CUT.with(|at| at.set(Some(cut)));
    repo.switch("side", NO_WORD).unwrap_err();
    drop(repo);
    write(dir.path(), ".git/ferry/running", "");
    dir
}

/// Every moment a cut leaves a note at.
const CUTS: [(Cut, u32); 6] = [
    (Cut::AfterNote, 0),
    (Cut::Between, 0),
    (Cut::Between, 2),
    (Cut::BeforeLast, 0),
    (Cut::AfterIndex, 0),
    (Cut::AfterBranch, 0),
];

/// The files, the index and what is checked out.
fn everything(root: &Path) -> (BTreeMap<String, String>, String, String) {
    let files = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != ".git")
        .map(|name| (name.clone(), read(root, &name)))
        .collect();
    let index = git(root, &["ls-files", "-s"]);
    (files, index, read(root, ".git/HEAD"))
}

fn made_at(path: &Path, before: std::time::Duration) {
    let file = fs::File::options().write(true).open(path).unwrap();
    let at = std::time::SystemTime::now() - before;
    file.set_modified(at).unwrap();
}

/// On an exFAT drive a Mac lists such names in another spelling than it
/// removes them by (SPEC §27). With `TMPDIR` there this is the real thing.
#[test]
fn a_move_of_accented_names_is_finished_too() {
    for cut in CUTS {
        for no_exchange in [false, true] {
            NO_EXCHANGE.with(|on| on.set(no_exchange));
            let dir = two_branches(
                &[
                    ("caf\u{e9}", "main\n"),
                    ("d\u{e9}j\u{e0}/vu\u{e9}", "main\n"),
                    ("gone\u{e9}", "main\n"),
                ],
                &[
                    ("caf\u{e9}", "side\n"),
                    ("d\u{e9}j\u{e0}/vu\u{e9}", "side\n"),
                    ("new\u{e9}", "side\n"),
                ],
            );
            let root = dir.path();
            let repo = Repo::change(root).unwrap();
            CUT.with(|at| at.set(Some(cut)));
            repo.switch("side", NO_WORD).unwrap_err();
            drop(repo);
            assert_eq!(Repo::finish_cut_off(root).unwrap(), Some(0), "{cut:?}");
            let repo = Repo::open(root).unwrap();
            assert_eq!(repo.branch_name().as_deref(), Some("side"), "{cut:?}");
            assert_eq!(repo.changes().unwrap(), [], "{cut:?}");
            assert_eq!(read(root, "caf\u{e9}"), "side\n");
            assert!(!root.join("gone\u{e9}").exists(), "{cut:?}");
            for left in ["ready", "making", "moved-out"] {
                let left = root.join(".git/ferry").join(left);
                assert!(!left.exists(), "{cut:?} {left:?}");
            }
        }
    }
    NO_EXCHANGE.with(|on| on.set(false));
}

/// Its editor is open, say: `git commit` holds the index until that closes.
#[test]
fn a_lock_of_another_git_is_not_taken_away() {
    let minutes = |n: u64| std::time::Duration::from_secs(n * 60);
    for lock in ["index.lock", "HEAD.lock"] {
        for age in [0, 20, 24 * 60] {
            let dir = cut_switch((Cut::Between, 1));
            let root = dir.path();
            let lock = root.join(".git").join(lock);
            fs::write(&lock, "its new index").unwrap();
            made_at(&lock, minutes(age));
            made_at(&root.join(".git/ferry/running"), minutes(2 * age + 1));
            let before = everything(root);
            assert_eq!(Repo::finish_cut_off(root).unwrap(), None);
            assert_eq!(fs::read_to_string(&lock).unwrap(), "its new index");
            assert_eq!(everything(root), before);
            assert!(root.join(".git/ferry/move.json").exists());
            assert!(root.join(".git/ferry/running").exists());
            // Nor by a change, while there may be somebody at the editor.
            if lock.ends_with("index.lock") && age < 60 {
                let error = Repo::change(root).unwrap_err();
                assert_eq!(error.code(), Some("git.busy"));
                assert!(error.to_string().contains(crate::UNMARKED), "{error}");
                assert_eq!(fs::read_to_string(&lock).unwrap(), "its new index");
                fs::remove_file(&lock).unwrap();
            }
            if lock.exists() {
                Repo::change(root).unwrap();
                assert!(!lock.exists());
            } else {
                assert_eq!(Repo::finish_cut_off(root).unwrap(), Some(0));
            }
            assert_eq!(read(root, "b"), "side\n");
            assert_eq!(git(root, &["status", "--porcelain"]), "");
            assert!(!root.join(".git/ferry/running").exists());
        }
    }
}

/// The locks a dead Ferry left are for the next change to remove, and it
/// has to know that they are a dead Ferry's.
#[test]
fn a_look_leaves_the_locks_of_a_dead_ferry_to_the_next_change() {
    let dir = cut_switch((Cut::Between, 1));
    let root = dir.path();
    let lock = root.join(".git/refs/heads/main.lock");
    fs::write(&lock, "").unwrap();
    assert_eq!(Repo::finish_cut_off(root).unwrap(), Some(0));
    assert!(lock.exists());
    let repo = Repo::change(root).unwrap();
    assert!(!lock.exists());
    assert_eq!(repo.branch_name().as_deref(), Some("side"));
}

/// A fetch that was cut off leaves `shallow.lock`, and with it there no fetch
/// that receives something succeeds. Ferry's own goes at the next change,
/// anybody's after an hour, also when that change is not the next one.
#[test]
fn a_lock_of_a_fetch_that_was_cut_off_goes() {
    let second = std::time::Duration::from_secs(1);
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    let (lock, mark) = (
        root.join(".git/shallow.lock"),
        root.join(".git/ferry/writing-shallow"),
    );
    drop(Repo::change(root).unwrap());
    // How old the lock is, how old the mark, and whether the lock goes.
    for (locked, marked, goes) in [
        (20, Some(21), true),
        // Another git's: from before the mark, or long after Ferry's end.
        (20, Some(19), false),
        (20, Some(60), false),
        (20, None, false),
        (50 * 60, None, false),
        (61 * 60, None, true),
    ] {
        fs::write(&lock, "").unwrap();
        made_at(&lock, locked * second);
        if let Some(marked) = marked {
            fs::write(&mark, "here").unwrap();
            made_at(&mark, marked * second);
        }
        assert_eq!(Repo::finish_cut_off(root).unwrap(), None);
        assert!(lock.exists(), "a look removes none");
        drop(Repo::change(root).unwrap());
        assert_eq!(lock.exists(), !goes, "{locked} {marked:?}");
        assert!(!mark.exists());
    }
}

/// libgit2 asks how long a file is, and reads it later. Another app saves or
/// deletes it in between: `a` is so long that there is time for that.
#[test]
fn a_file_that_changes_under_a_look_is_looked_at_again() {
    type Look = fn(&Repo) -> crate::error::Result<bool>;
    let acts: [fn(&Path); 2] = [
        |file| fs::write(file, "").unwrap(),
        |file| fs::remove_file(file).unwrap(),
    ];
    for act in acts {
        let dir = two_branches(&[("a", "a\n"), ("b", "text\n")], &[("a", "side\n")]);
        let root = dir.path();
        let long = fs::File::create(root.join("a")).unwrap();
        long.set_len(100_000_000).unwrap();
        let looks: [Look; 4] = [
            |repo| Ok(repo.raw_status()?.iter().any(|(path, _)| path == "b")),
            |repo| Ok(repo.changes()?.iter().any(|change| change.path == "b")),
            |repo| Ok(repo.marks("")?.iter().any(|(name, _)| name == "b")),
            |repo| {
                let (files, _) = repo.diff_files(&crate::Scope::WorkingCopy)?;
                Ok(files.iter().any(|file| file.path == "b"))
            },
        ];
        for look in looks {
            fs::write(root.join("b"), "text\n").unwrap();
            forget_stamps(root);
            let repo = Repo::open(root).unwrap();
            let file = root.join("b");
            let other = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(25));
                act(&file);
            });
            let found = look(&repo);
            other.join().unwrap();
            assert!(found.unwrap());
        }
    }
}

/// It goes on for longer than Ferry looks again: said plainly, as somebody
/// else's work, and never as a fault.
#[test]
fn a_file_that_is_never_still_makes_it_busy() {
    for text in [
        "error reading file for hashing",
        "could not read (expected 5 bytes, read 0)",
        "file changed before we could read it",
    ] {
        let error = git2::Error::new(git2::ErrorCode::GenericError, git2::ErrorClass::Os, text);
        let mut looks = 0;
        let done: Result<(), _> = crate::status::look_at_files(|| {
            looks += 1;
            Err(crate::Error::from(git2::Error::new(
                error.code(),
                error.class(),
                error.message(),
            )))
        });
        assert_eq!(done.unwrap_err().code(), Some("git.busy"));
        assert!(looks > 3);
    }
}

/// Git holds `shallow.lock` through a whole fetch, and Ferry makes none of
/// the others.
#[test]
fn a_change_removes_only_locks_ferry_can_have_made() {
    let minute = std::time::Duration::from_secs(60);
    let dir = cut_switch((Cut::Between, 1));
    let root = dir.path();
    let git_folder = root.join(".git");
    let theirs = ["shallow.lock", "gc.pid.lock", "ORIG_HEAD.lock"];
    let ours = [
        "HEAD.lock",
        "packed-refs.lock",
        "config.lock",
        "FETCH_HEAD.lock",
        "refs/heads/side.lock",
    ];
    for name in theirs.iter().chain(&ours) {
        fs::write(git_folder.join(name), "").unwrap();
        made_at(&git_folder.join(name), minute);
    }
    made_at(&git_folder.join("ferry/running"), 2 * minute);
    Repo::change(root).unwrap();
    for name in theirs {
        assert!(git_folder.join(name).exists(), "{name}");
    }
    for name in ours {
        assert!(!git_folder.join(name).exists(), "{name}");
    }
    // Its own fetch may have been cut off: not for ever.
    write(root, ".git/ferry/running", "");
    made_at(&git_folder.join("ferry/running"), 90 * minute);
    made_at(&git_folder.join("shallow.lock"), 80 * minute);
    Repo::change(root).unwrap();
    assert!(!git_folder.join("shallow.lock").exists());
}

/// The files of a repository whose index does not know what they look like.
fn unrefreshed() -> tempfile::TempDir {
    let names: Vec<String> = (0..200).map(|n| format!("f{n}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&name[..], "text\n")).collect();
    let dir = two_branches(&files, &[("a", "side\n")]);
    forget_stamps(dir.path());
    dir
}

/// As after a move, which writes only what each file holds.
fn forget_stamps(root: &Path) {
    git(root, &["read-tree", "--empty"]);
    git(root, &["read-tree", "HEAD"]);
}

fn size_in_index(root: &Path, path: &str) -> u32 {
    let index = git2::Index::open(&root.join(".git/index")).unwrap();
    index.get_path(Path::new(path), 0).unwrap().file_size
}

/// Ended at any moment, it leaves no lock that nobody can tell is Ferry's.
#[cfg(unix)]
#[test]
fn a_refresh_never_holds_the_index_without_a_mark() {
    use std::os::unix::fs::MetadataExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = unrefreshed();
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    let done = AtomicBool::new(false);
    // Not while git itself writes the index, below.
    let is_ferrys = AtomicBool::new(false);
    let unmarked = std::thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let lock = root.join(".git/index.lock");
            let mark = root.join(".git/ferry/writing-index");
            let held = || {
                let ino = fs::symlink_metadata(&lock).ok()?.ino();
                is_ferrys.load(Ordering::SeqCst).then_some(ino)
            };
            let mut unmarked = 0;
            while !done.load(Ordering::Relaxed) {
                let first = held();
                if first.is_some() && !mark.exists() && held() == first {
                    unmarked += 1;
                }
            }
            unmarked
        });
        for _ in 0..40 {
            is_ferrys.store(true, Ordering::SeqCst);
            repo.refresh();
            is_ferrys.store(false, Ordering::SeqCst);
            assert_eq!(size_in_index(root, "f7"), 5);
            forget_stamps(root);
        }
        done.store(true, Ordering::Relaxed);
        watch.join().unwrap()
    });
    assert_eq!(unmarked, 0);
    let left: Vec<_> = fs::read_dir(root.join(".git/ferry"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains("index"))
        .collect();
    assert_eq!(left, Vec::<String>::new());
}

/// What another git stages while Ferry works on the index, and what only
/// the index has of it.
fn stage_theirs(root: &Path) {
    write(root, "theirs", "only staged\n");
    git(root, &["add", "theirs"]);
    fs::remove_file(root.join("theirs")).unwrap();
}

/// Ferry reads the index, reads files, and writes the index: what another
/// git staged in between must be in it.
#[test]
fn what_another_git_stages_meanwhile_is_kept() {
    type Act = fn(&Path);
    let acts: [(&str, Act, &str); 4] = [
        (
            "stage",
            |root| Repo::change(root).unwrap().stage(&all(&["a"])).unwrap(),
            "M  a",
        ),
        (
            "unstage",
            |root| {
                git(root, &["add", "a"]);
                Repo::change(root).unwrap().unstage(&all(&["a"])).unwrap();
            },
            " M a",
        ),
        (
            "discard",
            |root| {
                let repo = Repo::change(root).unwrap();
                repo.discard(&all(&["a"]), 1).unwrap();
            },
            "",
        ),
        (
            "switch",
            |root| {
                fs::write(root.join("a"), "main\n").unwrap();
                Repo::change(root).unwrap().switch("side", NO_WORD).unwrap();
            },
            "",
        ),
    ];
    for (what, act, wanted) in acts {
        let dir = two_branches(
            &[("a", "main\n"), ("b", "main\n")],
            &[("a", "main\n"), ("b", "side\n")],
        );
        let root = dir.path();
        write(root, "a", "changed\n");
        if what == "discard" {
            git(root, &["add", "a"]);
        }
        INDEX.with(|hook| hook.set(Some(stage_theirs)));
        act(root);
        assert!(INDEX.with(std::cell::Cell::take).is_none(), "{what}");
        assert_eq!(git(root, &["show", ":theirs"]), "only staged", "{what}");
        let status = git(root, &["status", "--porcelain"]);
        let ours: Vec<&str> = status
            .lines()
            .filter(|line| !line.ends_with(" theirs"))
            .collect();
        assert_eq!(ours.join("\n"), wanted.trim_end(), "{what}");
    }
}

/// A file changed at the moment the index was written shows as changed only
/// because it is as new as the index. Staging another must not hide it.
#[test]
fn staging_one_file_hides_no_change_of_another() {
    let dir = two_branches(&[("a", "main\n"), ("b", "main\n")], &[("c", "side\n")]);
    let root = dir.path();
    git(root, &["config", "core.trustctime", "false"]);
    git(root, &["update-index", "--refresh"]);
    let same = fs::metadata(root.join("b")).unwrap().modified().unwrap();
    let as_old = |path: &str| {
        let file = fs::File::options().write(true).open(root.join(path));
        file.unwrap().set_modified(same).unwrap();
    };
    write(root, "b", "MAIN\n");
    as_old("b");
    as_old(".git/index");
    write(root, "a", "changed\n");
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.changes().unwrap().len(), 2);
    repo.stage(&all(&["a"])).unwrap();
    let changed: Vec<_> = repo
        .changes()
        .unwrap()
        .into_iter()
        .map(|change| (change.path, change.staged.is_some()))
        .collect();
    assert_eq!(changed, [("a".to_owned(), true), ("b".to_owned(), false)]);
}

/// One that never stops is not waited for.
#[test]
fn a_git_that_goes_on_changing_the_index_makes_it_busy() {
    fn again(root: &Path) {
        let n = fs::read_dir(root).unwrap().count();
        write(root, &format!("n{n}"), "x\n");
        git(root, &["add", &format!("n{n}")]);
        INDEX.with(|hook| hook.set(Some(again)));
    }
    let dir = two_branches(&[("a", "main\n")], &[("b", "side\n")]);
    let root = dir.path();
    write(root, "a", "changed\n");
    let repo = Repo::change(root).unwrap();
    INDEX.with(|hook| hook.set(Some(again)));
    let error = repo.stage(&all(&["a"])).map(drop).unwrap_err();
    INDEX.with(|hook| hook.set(None));
    assert_eq!(error.code(), Some("git.busy"));
    assert!(!git(root, &["status", "--porcelain"]).contains("M  a"));
    // It holds the lock for good.
    write(root, ".git/index.lock", "its");
    let error = repo.stage(&all(&["a"])).map(drop).unwrap_err();
    assert_eq!(error.code(), Some("git.busy"));
    assert_eq!(read(root, ".git/index.lock"), "its");
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    repo.stage(&all(&["a"])).unwrap();
    assert_eq!(git(root, &["show", ":a"]), "changed");
}

/// Discarding keeps what was staged when it began, and puts the commit's
/// version in the index. One staged after that was not kept, so it stays.
#[test]
fn what_is_staged_during_a_discard_is_not_lost() {
    let dir = two_branches(&[("d/a", "main\n"), ("d/b", "main\n")], &[("c", "side\n")]);
    let root = dir.path();
    write(root, "d/a", "changed\n");
    write(root, "d/b", "changed\n");
    git(root, &["add", "."]);
    MEANWHILE.with(|act| {
        act.set(Some(|root| {
            let was = read(root, "d/a");
            write(root, "d/a", "only staged\n");
            git(root, &["add", "d/a"]);
            fs::write(root.join("d/a"), was).unwrap();
            write(root, "d/theirs", "only staged\n");
            git(root, &["add", "d/theirs"]);
            fs::remove_file(root.join("d/theirs")).unwrap();
        }));
    });
    let repo = Repo::change(root).unwrap();
    repo.discard(&all(&["d"]), 1).unwrap();
    assert_eq!(git(root, &["show", ":d/a"]), "only staged");
    assert_eq!(git(root, &["show", ":d/theirs"]), "only staged");
    assert_eq!(git(root, &["show", ":d/b"]), "main");
    assert_eq!(read(root, "d/b"), "main\n");
}

/// It only costs space, and goes with the next change.
#[test]
fn a_copy_of_the_index_that_was_left_goes_with_the_next_change() {
    let dir = two_branches(&[("a", "main\n")], &[("b", "side\n")]);
    let root = dir.path();
    let left = ["refreshed-index", "refreshed-index.lock"];
    for name in left {
        write(root, &format!(".git/ferry/{name}"), "x");
    }
    drop(Repo::change(root).unwrap());
    for name in left {
        assert!(!root.join(".git/ferry").join(name).exists(), "{name}");
    }
}

/// Ended while it has the lock: the next change knows whose that is.
#[test]
fn the_lock_of_a_refresh_that_was_cut_off_is_removed() {
    let dir = unrefreshed();
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    CUT.with(|at| at.set(Some((Cut::Refreshing, 0))));
    // Reading the files takes a while.
    MEANWHILE.with(|act| {
        act.set(Some(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }));
    });
    repo.refresh();
    drop(repo);
    write(root, ".git/ferry/running", "");
    let minute = std::time::Duration::from_secs(60);
    made_at(&root.join(".git/ferry/running"), minute);
    assert!(root.join(".git/index.lock").exists());
    Repo::change(root).unwrap().refresh();
    assert!(!root.join(".git/index.lock").exists());
    assert_eq!(size_in_index(root, "f7"), 5);
}

/// It never puts an older index over a newer one.
#[test]
fn a_refresh_gives_way_to_another_git() {
    let dir = unrefreshed();
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    MEANWHILE.with(|act| {
        act.set(Some(|root| {
            write(root, "theirs", "staged meanwhile\n");
            git(root, &["add", "theirs"]);
        }));
    });
    repo.refresh();
    assert_eq!(git(root, &["show", ":theirs"]), "staged meanwhile");
    assert_eq!(size_in_index(root, "f7"), 0);
    // It has the lock: nothing is waited for, and nothing changes.
    let lock = root.join(".git/index.lock");
    let before = fs::read(root.join(".git/index")).unwrap();
    fs::write(&lock, "its").unwrap();
    repo.refresh();
    assert_eq!(fs::read_to_string(&lock).unwrap(), "its");
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), before);
    fs::remove_file(&lock).unwrap();
    repo.refresh();
    assert_eq!(size_in_index(root, "f7"), 5);
    assert_eq!(git(root, &["status", "--porcelain"]), "A  theirs");
}

/// Saved with the same length and the same time while the refresh runs: git
/// reads a file again when it is as new as the index, so the index must not
/// be newer than the look.
#[test]
fn a_file_saved_during_a_refresh_shows() {
    fn save(root: &Path, text: &str, at: std::time::SystemTime) {
        write(root, "f7", text);
        let file = fs::File::options().write(true).open(root.join("f7"));
        file.unwrap().set_modified(at).unwrap();
    }
    let dir = unrefreshed();
    let root = dir.path();
    git(root, &["config", "core.trustctime", "false"]);
    let repo = Repo::change(root).unwrap();
    // As on a disk with a coarse clock, and with many files to read: saved
    // after the look began, read, and saved again before the index is there.
    MEANWHILE.with(|act| {
        act.set(Some(|root| {
            save(root, "text\n", std::time::SystemTime::now());
            std::thread::sleep(std::time::Duration::from_millis(100));
            MEANWHILE.with(|act| {
                act.set(Some(|root| {
                    let file = fs::metadata(root.join("f7")).unwrap();
                    save(root, "TEXT\n", file.modified().unwrap());
                }));
            });
        }));
    });
    repo.refresh();
    assert_eq!(size_in_index(root, "f8"), 5);
    let changed = repo.changes().unwrap();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].path, "f7");
}

/// Android's files get the time of a coarser clock than the system's. By that
/// one a file saved after the refresh began would seem saved before it.
#[test]
fn a_refresh_goes_by_the_clock_of_the_files() {
    let dir = unrefreshed();
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    // The clock of this disk is behind.
    COPIED.with(|act| {
        act.set(Some(|copy| {
            made_at(copy, std::time::Duration::from_secs(5));
        }));
    });
    let began = std::time::SystemTime::now();
    repo.refresh();
    assert_eq!(size_in_index(root, "f8"), 5);
    let index = fs::metadata(root.join(".git/index")).unwrap();
    let behind = began.duration_since(index.modified().unwrap()).unwrap();
    assert!(behind.as_secs() >= 4, "{behind:?}");
}

fn remember(root: &Path, known: u64) -> crate::Result<u64> {
    Repo::remember_files(root, known, || Some(()))
}

/// As a sync of the folder leaves it: the same contents, in new files.
fn write_again(root: &Path) {
    for n in 0..200 {
        let (file, new) = (root.join(format!("f{n}")), root.join("new.tmp"));
        fs::copy(&file, &new).unwrap();
        made_at(&new, std::time::Duration::from_secs(60 + n));
        fs::rename(&new, &file).unwrap();
    }
}

/// Files that were written again are read at every look, until the index knows
/// what they look like. It learns that once, and nothing else changes.
#[test]
fn the_index_remembers_files_that_were_written_again() {
    // What a look reads of one small file, by that count.
    const ONE: std::ops::Range<u64> = 65_000..66_000;
    let dir = unrefreshed();
    let root = dir.path();
    Repo::change(root).unwrap().refresh();
    let index = || fs::read(root.join(".git/index")).unwrap();
    let staged = git(root, &["ls-files", "-s"]);
    let before = index();
    // A few are not worth it.
    assert_eq!(remember(root, 0).unwrap(), 0);
    write(root, "f1", "mine\n");
    assert_eq!(remember(root, 0).unwrap(), 0);
    assert!(index() == before);

    write_again(root);
    assert!(ONE.contains(&remember(root, 0).unwrap()));
    assert!(index() != before);
    assert_eq!(git(root, &["ls-files", "-s"]), staged);
    let changes = Repo::open(root).unwrap().changes().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "f1");
    assert_eq!(fs::read_dir(root.join(".git/ferry")).unwrap().count(), 2);

    // Files that have really changed stay much, and it is not done again.
    for n in 0..150 {
        write(root, &format!("f{n}"), "edited\n");
    }
    let much = remember(root, 0).unwrap();
    assert!((150 * ONE.start..150 * ONE.end).contains(&much));
    let after = index();
    assert_eq!(remember(root, much).unwrap(), much);
    assert!(index() == after);

    // One large file is worth it, too.
    write(root, "f1", &"large\n".repeat(2_000_000));
    git(root, &["add", "-A"]);
    Repo::change(root).unwrap().refresh();
    let after = index();
    made_at(&root.join("f1"), std::time::Duration::from_secs(60));
    assert_eq!(remember(root, 0).unwrap(), 0);
    assert!(index() != after);
}

/// After whatever Ferry did, the next look reads only what has changed.
#[test]
fn a_change_leaves_nothing_for_the_next_look_to_read() {
    fn reads(root: &Path) -> u64 {
        Repo::open(root).unwrap().unremembered().unwrap()
    }
    type Act<'a> = &'a dyn Fn(&crate::Changing);
    let one = |name: &str| vec![name.to_owned()];
    let done: [(&str, Act<'_>); 5] = [
        ("stage", &|repo| repo.stage(&one("f1")).unwrap()),
        ("unstage", &|repo| repo.unstage(&one("f2")).unwrap()),
        ("discard", &|repo| {
            drop(repo.discard(&one("f1"), 1).unwrap())
        }),
        ("commit", &|repo| {
            assert!(repo.commit("two", Some(&me())).is_ok())
        }),
        ("stage all", &|repo| repo.stage(&[]).unwrap()),
    ];
    for (name, act) in done {
        let dir = unrefreshed();
        let root = dir.path();
        write(root, "f1", "mine\n");
        write(root, "f2", "staged\n");
        git(root, &["add", "f2"]);
        write_again(root);
        assert!(reads(root) > 190 * 65_536, "{name}");
        act(&Repo::change(root).unwrap());
        // One that was changed or put back may be read.
        assert!(reads(root) <= 3 * 66_000, "{name}");
    }
    // A switch that a look finishes puts every file in place.
    let names: Vec<String> = (0..200).map(|n| format!("f{n}")).collect();
    let of = |text| -> Vec<(&str, &str)> { names.iter().map(|name| (&name[..], text)).collect() };
    let dir = two_branches(&of("main\n"), &of("side\n"));
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    CUT.with(|at| at.set(Some((Cut::Between, 20))));
    repo.switch("side", NO_WORD).unwrap_err();
    drop(repo);
    assert_eq!(Repo::finish_cut_off(root).unwrap(), Some(0));
    assert_eq!(read(root, "f7"), "side\n");
    assert_eq!(reads(root), 0);
}

/// It is only a help, so it gives way to everybody.
#[test]
fn remembering_files_gives_way_to_whoever_is_at_work() {
    let index = |root: &Path| fs::read(root.join(".git/index")).unwrap();
    let refused = |root: &Path| {
        let before = index(root);
        let error = remember(root, 0).unwrap_err();
        assert_eq!(error.code(), Some("git.busy"));
        assert!(index(root) == before);
    };
    let dir = unrefreshed();
    let root = dir.path();
    for lock in [".git/index.lock", ".git/HEAD.lock"] {
        write(root, lock, "another git's");
        refused(root);
        assert_eq!(read(root, lock), "another git's");
        fs::remove_file(root.join(lock)).unwrap();
    }
    for begun in [".git/MERGE_HEAD", ".git/ferry/move.json"] {
        write(root, begun, &git(root, &["rev-parse", "side"]));
        refused(root);
        fs::remove_file(root.join(begun)).unwrap();
    }
    // Ferry's own change goes on while it reads, and it leaves that alone.
    let held = Repo::change(root).unwrap();
    refused(root);
    drop(held);
    // Another git stages something meanwhile.
    INDEX.with(|act| {
        act.set(Some(|root| {
            write(root, "f3", "staged\n");
            git(root, &["add", "f3"]);
        }));
    });
    assert!(remember(root, 0).is_err());
    assert_eq!(git(root, &["show", ":f3"]), "staged");
    // Cut off with the lock: the next change knows whose it is, and clears up.
    forget_stamps(root);
    CUT.with(|cut| cut.set(Some((Cut::Refreshing, 0))));
    remember(root, 0).unwrap_err();
    assert!(root.join(".git/index.lock").exists());
    write(root, ".git/ferry/running", "");
    made_at(
        &root.join(".git/ferry/running"),
        std::time::Duration::from_secs(1),
    );
    write(root, ".git/ferry/looked-index", "half");
    Repo::change(root).unwrap();
    assert!(!root.join(".git/index.lock").exists());
    assert!(!root.join(".git/ferry/looked-index").exists());
}

/// A person's change comes first: what only helps the next look asks before it
/// takes hold, and not at all where somebody was cut off.
#[test]
fn remembering_files_keeps_nobody_from_a_change() {
    let dir = unrefreshed();
    let root = dir.path();
    let index = || fs::read(root.join(".git/index")).unwrap();
    let before = index();
    let refused = |done: crate::Result<u64>| {
        assert_eq!(done.unwrap_err().code(), Some("git.busy"));
        assert!(index() == before);
    };
    refused(Repo::remember_files(root, 0, || None::<()>));
    // Cut off before it begins, and while it reads.
    let running = root.join(".git/ferry/running");
    write(root, ".git/ferry/running", "");
    COPIED.with(|act| act.set(Some(|_| panic!("the files are read for nothing"))));
    refused(remember(root, 0));
    fs::remove_file(&running).unwrap();
    COPIED.with(|act| {
        act.set(Some(|copy| {
            fs::write(copy.with_file_name("running"), "").unwrap();
        }));
    });
    refused(remember(root, 0));
    assert!(running.exists());
    Repo::change(root).unwrap();
    remember(root, 0).unwrap();
    assert!(index() != before);
}

/// Another process of Ferry's may hold the repository for a moment only.
#[test]
fn a_change_waits_a_moment_for_another_process() {
    let dir = two_branches(&[("a", "main\n")], &[]);
    let root = dir.path();
    drop(Repo::change(root).unwrap());
    let lock = root.join(".git/ferry/lock");
    let held = crate::Lock::take(&lock).unwrap().unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            told.recv().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(held);
        });
        tell.send(()).unwrap();
        Repo::change(root).unwrap();
    });
    // Not for ever.
    let _held = crate::Lock::take(&lock).unwrap().unwrap();
    assert_eq!(Repo::change(root).unwrap_err().code(), Some("git.busy"));
}

/// libgit2 writes what it saw of the files to the index after any look, unless
/// told not to. A look changes nothing, and whoever is ended while libgit2
/// writes leaves a lock that nobody can tell is Ferry's.
#[test]
fn a_look_never_writes_the_index() {
    let dir = unrefreshed();
    let root = dir.path();
    let index = || fs::read(root.join(".git/index")).unwrap();
    let before = index();
    let look = |repo: &Repo| {
        assert!(repo.status().unwrap().changes.is_empty());
        assert!(repo.changes().unwrap().is_empty());
        assert!(repo.marks("").unwrap().is_empty());
        for scope in [Scope::WorkingCopy, Scope::Unstaged, Scope::Staged] {
            assert!(repo.diff_files(&scope).unwrap().0.is_empty());
        }
        assert!(
            repo.discard_preview(&["f1".into()])
                .unwrap()
                .changed
                .is_empty()
        );
        assert!(index() == before);
    };
    look(&Repo::open(root).unwrap());
    let repo = Repo::change(root).unwrap();
    look(&repo);
    repo.refresh();
    assert!(index() != before);
}

/// What the log is told when the lock of a cut-off Ferry has no mark.
#[test]
fn a_lock_without_a_mark_is_described() {
    let dir = cut_switch((Cut::Between, 1));
    let root = dir.path();
    let second = std::time::Duration::from_secs(1);
    let mut ended = Command::new("true").spawn().unwrap();
    ended.wait().unwrap();
    let ended = ended.id().to_string();
    let own = std::process::id().to_string();
    fs::write(root.join(".git/index.lock"), "").unwrap();
    for (process, words) in [
        (ended.as_str(), "has ended"),
        (own.as_str(), "is this one"),
        ("", "is not known"),
        ("-1", "is not known"),
    ] {
        write(root, ".git/ferry/running", process);
        made_at(&root.join(".git/ferry/running"), 60 * second);
        made_at(&root.join(".git/index.lock"), 20 * second);
        let error = Repo::change(root).unwrap_err().to_string();
        assert!(error.starts_with("git.busy"), "{error}");
        assert!(error.contains("0 bytes"), "{error}");
        assert!(error.contains(" after the change"), "{error}");
        assert!(error.ends_with(words), "{error}");
        assert!(!error.contains(root.to_str().unwrap()), "{error}");
    }
    // Who holds it says so for the next one.
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    let repo = Repo::change(root).unwrap();
    assert_eq!(read(root, ".git/ferry/running"), own);
    drop(repo);
    // Nobody was cut off: another git is at work, and that is all.
    fs::write(root.join(".git/index.lock"), "").unwrap();
    let error = Repo::change(root).unwrap_err().to_string();
    assert!(!error.contains(crate::UNMARKED), "{error}");
}

/// 0.9.0 ended a move that a later Ferry had begun: it knows the note, and
/// not `moved-out`. What is in there is the other branch's, not an edit.
#[test]
fn files_an_older_ferry_left_out_are_no_edits() {
    let dir = cut_switch((Cut::BeforeLast, 0));
    let root = dir.path();
    fs::remove_file(root.join(".git/ferry/move.json")).unwrap();
    git(root, &["reset", "-q"]);
    git(root, &["checkout", "-qf", "side"]);
    write(root, ".git/ferry/moved-out/c", "an edit\n");
    assert!(root.join(".git/ferry/moved-out/a").exists());
    assert!(root.join(".git/ferry/moved-out/gone").exists());
    let repo = Repo::change(root).unwrap();
    assert_eq!(read(root, "a"), "side\n");
    assert_eq!(read(root, "b"), "side\n");
    assert!(!root.join("gone").exists());
    // What no commit has is somebody's.
    assert_eq!(read(root, "c"), "an edit\n");
    assert_eq!(git(root, &["status", "--porcelain"]), " M c");
    assert_eq!(repo.given_back().len(), 1);
    assert!(!root.join(".git/ferry/moved-out").exists());
}

/// The other branch's version of a file that somebody deleted is no edit of
/// this one: put back, the next Sync would commit it.
#[test]
fn a_file_of_another_branch_does_not_come_back_for_a_deleted_one() {
    for (deleted, unstaged) in [(true, false), (false, false), (false, true)] {
        let dir = cut_switch((Cut::BeforeLast, 0));
        let root = dir.path();
        fs::remove_file(root.join(".git/ferry/move.json")).unwrap();
        git(root, &["reset", "-q"]);
        git(root, &["checkout", "-qf", "side"]);
        assert_eq!(read(root, ".git/ferry/moved-out/a"), "main\n");
        if !deleted {
            // This branch's own version: Ferry may have taken it out.
            write(root, ".git/ferry/moved-out/a", "side\n");
        }
        fs::remove_file(root.join("a")).unwrap();
        if unstaged {
            // Only the commit has it.
            git(root, &["rm", "-q", "--cached", "a"]);
        }
        let repo = Repo::change(root).unwrap();
        assert_eq!(root.join("a").exists(), !deleted);
        let changed = match (deleted, unstaged) {
            (true, _) => " D a",
            (_, true) => "D  a\n?? a",
            _ => "",
        };
        assert_eq!(git(root, &["status", "--porcelain"]), changed);
        assert!(repo.given_back().is_empty());
        assert!(!root.join(".git/ferry/moved-out").exists());
    }
}

/// A discard has no note. On a drive where two files cannot change places it
/// takes the edit out first, and that may be just what another branch has.
#[test]
fn a_discard_that_was_cut_off_deletes_no_file() {
    for cut in [Cut::Out, Cut::Looked] {
        for edit in ["side\n", "my edit\n"] {
            let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
            let root = dir.path();
            write(root, "a", edit);
            let repo = Repo::change(root).unwrap();
            NO_EXCHANGE.with(|on| on.set(true));
            CUT.with(|at| at.set(Some((cut, 0))));
            repo.discard(&["a".to_owned()], 1).unwrap_err();
            NO_EXCHANGE.with(|on| on.set(false));
            drop(repo);
            assert!(!root.join("a").exists());
            write(root, ".git/ferry/running", "");
            // Whoever holds it without finishing anything leaves it at that.
            drop(Repo::hold(root).unwrap());
            Repo::change(root).unwrap();
            assert_eq!(read(root, "a"), edit, "{cut:?}");
            assert!(!root.join(".git/ferry/running").exists());
        }
    }
}

/// The exception for a discard is for one that was cut off just now: not for
/// one that ended long ago, nor for an older one than the last.
#[test]
fn a_file_that_was_once_discarded_stays_deleted() {
    for (cut_off, discards) in [(false, 1), (true, 2)] {
        let dir = two_branches(&[("a", "main\n"), ("b", "b\n")], &[("a", "side\n")]);
        let root = dir.path();
        let repo = Repo::change(root).unwrap();
        write(root, "a", "side\n");
        repo.discard(&["a".to_owned()], 1).unwrap().unwrap();
        if discards == 2 {
            write(root, "b", "edit\n");
            repo.discard(&["b".to_owned()], 2).unwrap().unwrap();
        }
        drop(repo);
        // As 0.9.0 leaves it, and then somebody deletes the file.
        write(root, ".git/ferry/moved-out/a", "side\n");
        fs::remove_file(root.join("a")).unwrap();
        if cut_off {
            write(root, ".git/ferry/running", "");
        }
        Repo::change(root).unwrap();
        assert_eq!(git(root, &["status", "--porcelain"]), " D a");
        assert!(!root.join(".git/ferry/moved-out").exists());
    }
}

/// `git commit` in a terminal while Ferry switches. Ferry cannot go on, and
/// the other branch's files are no changes for the next Sync to commit.
#[test]
fn a_commit_during_a_switch_leaves_nothing_of_the_other_branch() {
    for cut in CUTS {
        if cut.0 == Cut::AfterBranch {
            continue;
        }
        for looks in [true, false] {
            for commits in ["one file", "nothing", "all", "the other branch"] {
                let what = format!("{cut:?} looks {looks}, commits {commits}");
                let dir = cut_switch(cut);
                let root = dir.path();
                match commits {
                    "one file" => {
                        write(root, "same", "mine\n");
                        git(root, &["commit", "-qm", "mine", "--only", "same"]);
                    }
                    "nothing" => drop(git(root, &["commit", "-qm", "m", "--allow-empty", "-o"])),
                    "all" => drop(git(root, &["commit", "-qam", "m", "--allow-empty"])),
                    // Somebody else moves the branch that Ferry goes to.
                    _ => {
                        let tree = git(root, &["rev-parse", "side^{tree}"]);
                        let next = git(root, &["commit-tree", &tree, "-p", "side", "-m", "n"]);
                        git(root, &["update-ref", "refs/heads/side", &next]);
                    }
                }
                let head = git(root, &["rev-parse", "HEAD"]);
                if looks {
                    assert_eq!(Repo::finish_cut_off(root).unwrap(), Some(0), "{what}");
                } else {
                    Repo::change(root).unwrap();
                }
                assert_eq!(git(root, &["rev-parse", "HEAD"]), head, "{what}");
                assert_eq!(git(root, &["branch", "--show-current"]), "main", "{what}");
                assert_eq!(git(root, &["status", "--porcelain"]), "", "{what}");
                if commits == "all" {
                    continue;
                }
                assert_eq!(read(root, "a"), "main\n", "{what}");
                assert_eq!(read(root, "gone"), "main\n", "{what}");
                assert!(!root.join("new").exists(), "{what}");
                assert!(!root.join(".git/ferry/move.json").exists(), "{what}");
            }
        }
    }
}

/// A file that such a commit changed is as it was committed, and an edit since
/// then stays.
#[test]
fn what_was_committed_or_edited_during_a_switch_is_kept() {
    for looks in [true, false] {
        let dir = cut_switch((Cut::Between, 2));
        let root = dir.path();
        // `c` comes last and is not switched yet.
        assert_eq!(read(root, "c"), "main\n");
        write(root, "c", "committed\n");
        git(root, &["commit", "-qm", "mine", "--only", "c"]);
        write(root, "a", "edited\n");
        if looks {
            Repo::finish_cut_off(root).unwrap().unwrap();
        } else {
            Repo::change(root).unwrap();
        }
        assert_eq!(read(root, "c"), "committed\n");
        assert_eq!(read(root, "a"), "edited\n");
        assert_eq!(git(root, &["status", "--porcelain"]), " M a");
    }
}

/// A pull arrives, Ferry ends, and somebody commits on top of it: that is no
/// reason to undo anything.
#[test]
fn a_commit_after_a_move_had_arrived_undoes_nothing() {
    let dir = cut_switch((Cut::AfterBranch, 0));
    let root = dir.path();
    let main = git(root, &["rev-parse", "main"]);
    let side = git(root, &["rev-parse", "side"]);
    // As a pull that brings `main` to where `side` is, which is after it.
    let note = serde_json::json!({
        "from": main, "to": side, "branch": "refs/heads/main", "at": main, "on": "main",
    });
    write(root, ".git/ferry/move.json", &note.to_string());
    git(root, &["update-ref", "refs/heads/main", &side]);
    git(root, &["checkout", "-qf", "main"]);
    write(root, "a", "mine\n");
    git(root, &["commit", "-qam", "mine"]);
    // Back as the pull brought it, and that is an edit.
    write(root, "a", "side\n");
    Repo::change(root).unwrap();
    assert_eq!(read(root, "a"), "side\n");
    assert_eq!(git(root, &["status", "--porcelain"]), " M a");
}

/// The files are discarded and kept before the index is written: that is told
/// also when another git never lets go of the index.
#[test]
fn a_discard_says_what_it_kept_though_the_index_is_busy() {
    fn again(root: &Path) {
        let n = fs::read_to_string(root.join("theirs")).map_or(0, |text| text.len());
        write(root, "theirs", &"x".repeat(n + 1));
        git(root, &["add", "theirs"]);
        INDEX.with(|act| act.set(Some(again)));
    }
    let dir = two_branches(&[("a", "main\n")], &[]);
    let root = dir.path();
    write(root, "a", "mine\n");
    git(root, &["add", "a"]);
    let repo = Repo::change(root).unwrap();
    INDEX.with(|act| act.set(Some(again)));
    let kept = repo.discard(&["a".to_owned()], 7).unwrap().unwrap();
    INDEX.with(Cell::take);
    assert_eq!(kept.files, ["a"]);
    assert_eq!(read(root, "a"), "main\n");
    assert_eq!(repo.still_staged().unwrap().code(), Some("git.busy"));
    assert_eq!(git(root, &["show", ":a"]), "mine");
    // Once more, now that nobody is in the way.
    repo.discard(&["a".to_owned()], 8).unwrap();
    assert!(repo.still_staged().is_none());
    assert_eq!(git(root, &["show", ":a"]), "main");
}

/// `git add`, and then the file as it was: only the index has that version.
#[test]
fn what_was_staged_after_the_cut_is_kept() {
    for cut in CUTS {
        for path in ["b", "new", "gone"] {
            for looks in [true, false] {
                let dir = cut_switch(cut);
                let root = dir.path();
                let was = fs::read(root.join(path)).ok();
                write(root, path, "only staged\n");
                git(root, &["add", path]);
                match was {
                    Some(was) => fs::write(root.join(path), was).unwrap(),
                    None => fs::remove_file(root.join(path)).unwrap(),
                }
                if looks {
                    Repo::finish_cut_off(root).unwrap().unwrap();
                } else {
                    Repo::change(root).unwrap();
                }
                let what = format!("{cut:?} {path}");
                let staged = git(root, &["show", &format!(":{path}")]);
                assert_eq!(staged, "only staged", "{what}");
                assert_eq!(git(root, &["branch", "--show-current"]), "main", "{what}");
                assert!(!root.join(".git/ferry/move.json").exists(), "{what}");
                let changed = git(root, &["status", "--porcelain"]);
                assert_eq!(changed.lines().count(), 1, "{what}: {changed}");
            }
        }
    }
}

/// HEAD, and what another git began, are not Ferry's to move.
#[test]
fn what_another_git_began_after_the_cut_is_left_to_it() {
    for cut in CUTS {
        for (begun, code) in [
            ("switch", None),
            ("detach", None),
            ("merge", Some("git.state.merge")),
            ("conflict", Some("git.state.conflicts")),
        ] {
            let what = format!("{cut:?} {begun}");
            let dir = cut_switch(cut);
            let root = dir.path();
            let base = git(root, &["rev-parse", "HEAD"]);
            match begun {
                "switch" => drop(git(root, &["switch", "-qc", "mine"])),
                "detach" => drop(git(root, &["checkout", "-q", "--detach"])),
                "merge" => {
                    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
                    let third = git(root, &["commit-tree", &tree, "-p", &base, "-m", "third"]);
                    // As `git merge --no-commit` leaves it, which would not
                    // begin once the index is the other branch's.
                    write(root, ".git/MERGE_HEAD", &format!("{third}\n"));
                }
                _ => {
                    // As `git stash pop` leaves it.
                    let id = git(root, &["rev-parse", "HEAD:b"]);
                    let lines: String = (1..=3)
                        .map(|stage| format!("100644 {id} {stage}\tb\n"))
                        .collect();
                    let mut child = Command::new("git")
                        .current_dir(root)
                        .args(["update-index", "--index-info"])
                        .stdin(std::process::Stdio::piped())
                        .spawn()
                        .unwrap();
                    let none = format!("0 {} 0\tb\n", "0".repeat(40));
                    let mut input = child.stdin.take().unwrap();
                    std::io::Write::write_all(&mut input, (none + &lines).as_bytes()).unwrap();
                    drop(input);
                    assert!(child.wait().unwrap().success());
                }
            }
            let before = everything(root);
            for _ in 0..2 {
                assert_eq!(Repo::finish_cut_off(root).unwrap(), None, "{what}");
            }
            assert_eq!(everything(root), before, "{what}");
            let changed = Repo::change(root).map(drop);
            assert_eq!(read(root, ".git/HEAD"), before.2, "{what}");
            if let Some(code) = code {
                assert_eq!(changed.unwrap_err().code(), Some(code), "{what}");
                assert_eq!(everything(root), before, "{what}");
                assert!(root.join(".git/ferry/move.json").exists(), "{what}");
                // It was ended with a commit: that stays, and what the folder
                // has of the other branch besides is no change of anybody's.
                if begun == "merge" {
                    git(root, &["commit", "-qm", "merged"]);
                    let merged = git(root, &["rev-parse", "HEAD"]);
                    Repo::change(root).unwrap();
                    assert_eq!(git(root, &["rev-parse", "main"]), merged, "{what}");
                    assert_eq!(read(root, ".git/HEAD"), before.2, "{what}");
                    assert_eq!(git(root, &["status", "--porcelain"]), "", "{what}");
                    assert!(!root.join(".git/ferry/move.json").exists(), "{what}");
                }
            } else {
                changed.unwrap();
                assert_eq!(git(root, &["status", "--porcelain"]), "", "{what}");
                assert_eq!(git(root, &["rev-parse", "HEAD"]), base, "{what}");
                assert_eq!(read(root, "b"), "main\n", "{what}");
            }
        }
    }
}

/// The same while Ferry is still at it.
#[test]
fn what_another_git_does_during_a_switch_is_kept() {
    for staged in [false, true] {
        let dir = two_branches(
            &[("a", "main\n"), ("b", "main\n")],
            &[("a", "side\n"), ("b", "side\n")],
        );
        let root = dir.path();
        let repo = Repo::change(root).unwrap();
        let error = repo
            .switch("side", &|done, total| {
                if done < total {
                } else if staged {
                    write(root, "b", "only staged\n");
                    git(root, &["add", "b"]);
                    write(root, "b", "side\n");
                } else {
                    git(root, &["switch", "-qc", "mine"]);
                }
            })
            .unwrap_err();
        assert_eq!(error.code(), Some("git.switch.changes"));
        assert_eq!(read(root, "a"), "main\n");
        assert_eq!(read(root, "b"), "main\n");
        let on = if staged { "main" } else { "mine" };
        assert_eq!(repo.branch_name().as_deref(), Some(on));
        if staged {
            assert_eq!(git(root, &["show", ":b"]), "only staged");
        } else {
            assert_eq!(git(root, &["status", "--porcelain"]), "");
        }
    }
}

/// Ferry 0.9.0 and older ones did not write down where it began. HEAD may have
/// been put where it is by somebody: a look leaves it, a change undoes the
/// move and leaves HEAD.
#[test]
fn an_older_note_does_not_move_head() {
    let dir = cut_switch((Cut::Between, 2));
    let root = dir.path();
    let note = root.join(".git/ferry/move.json");
    let text = fs::read_to_string(&note).unwrap();
    assert!(text.contains(r#","on":"main""#), "{text}");
    fs::write(&note, text.replace(r#","on":"main""#, "")).unwrap();
    let before = everything(root);
    assert_eq!(Repo::finish_cut_off(root).unwrap(), None);
    assert_eq!(everything(root), before);
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.branch_name().as_deref(), Some("main"));
    assert_eq!(git(root, &["status", "--porcelain"]), "");
    assert!(!note.exists());
}

/// By a person, or by a sync of the folder, which would spread its return.
#[test]
fn a_file_deleted_after_the_cut_stays_deleted() {
    for cut in CUTS {
        for no_exchange in [false, true] {
            NO_EXCHANGE.with(|on| on.set(no_exchange));
            for folder in [false, true] {
                let dir = cut_switch(cut);
                let root = dir.path();
                fs::remove_file(root.join("b")).unwrap();
                if folder {
                    fs::create_dir(root.join("b")).unwrap();
                }
                Repo::finish_cut_off(root).unwrap().unwrap();
                let what = format!("{cut:?} {no_exchange} {folder}");
                assert!(!root.join("b").is_file(), "{what}");
                assert_eq!(git(root, &["status", "--porcelain"]), " D b", "{what}");
                assert_eq!(git(root, &["branch", "--show-current"]), "main", "{what}");
                assert_eq!(read(root, "gone"), "main\n", "{what}");
            }
        }
    }
    NO_EXCHANGE.with(|on| on.set(false));
}

/// One that only the new branch has may be missing because it was deleted
/// or because its turn had not come: it is there again (SPEC §11.2).
#[test]
fn a_new_file_deleted_after_the_cut_is_there_again() {
    let dir = cut_switch((Cut::BeforeLast, 0));
    let root = dir.path();
    fs::remove_file(root.join("new")).unwrap();
    Repo::finish_cut_off(root).unwrap().unwrap();
    assert_eq!(read(root, "new"), "side\n");
    assert_eq!(git(root, &["branch", "--show-current"]), "side");
}

#[cfg(unix)]
#[test]
fn ferrys_own_folder_is_not_a_link() {
    let dir = cut_switch((Cut::Between, 0));
    let root = dir.path();
    let outside = tempfile::tempdir().unwrap();
    let theirs = outside.path().join("ferry");
    fs::rename(root.join(".git/ferry"), &theirs).unwrap();
    write(&theirs, "making/precious", "x");
    std::os::unix::fs::symlink(&theirs, root.join(".git/ferry")).unwrap();
    let before = everything(root);
    assert_eq!(Repo::finish_cut_off(root).unwrap(), None);
    let error = Repo::change(root).unwrap_err();
    assert_eq!(error.code(), Some("git.open.unsupported"));
    assert_eq!(everything(root), before);
    assert_eq!(read(&theirs, "making/precious"), "x");
    assert!(theirs.join("move.json").exists());
}

#[test]
fn a_note_that_names_no_branch_is_a_damaged_one() {
    for name in [
        "refs/tags/v",
        "refs/remotes/origin/main",
        "refs/heads/../../x",
        "HEAD",
        "config",
        "",
    ] {
        let dir = cut_switch((Cut::Between, 0));
        let root = dir.path();
        let note = root.join(".git/ferry/move.json");
        let text = fs::read_to_string(&note).unwrap();
        fs::write(&note, text.replace("refs/heads/side", name)).unwrap();
        let before = (everything(root), git(root, &["for-each-ref"]));
        for error in [
            Repo::finish_cut_off(root).unwrap_err(),
            Repo::change(root).unwrap_err(),
        ] {
            assert_eq!(error.code(), Some("git.corrupt"), "{name}");
        }
        assert_eq!((everything(root), git(root, &["for-each-ref"])), before);
    }
}

/// What of a text is in the files of a working copy, `.git` left out.
/// The files whose names have a text in them, by their paths.
fn named(root: &Path, text: &str) -> Vec<String> {
    let all = git(root, &["ls-files", "-co"]);
    let mut found: Vec<String> = all
        .lines()
        .filter(|path| path.contains(text))
        .map(str::to_owned)
        .collect();
    found.sort();
    found
}

fn files_with(folder: &Path, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with(".git") {
                found.extend(files_with(&path, text));
            }
        } else if fs::read_to_string(&path).is_ok_and(|all| all.contains(text)) {
            found.push(path.to_string_lossy().into_owned());
        }
    }
    found
}

/// Another program saves a file while a switch is under way, and then
/// Ferry's process ends. Whatever the moment and however it saves, the next
/// call has the edit in the working copy.
#[test]
fn an_edit_in_flight_when_the_process_ends_is_kept_whatever_the_moment() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Save {
        /// Before the file leaves, and after it was listed.
        JustBefore,
        /// Into the file it has had open since before.
        HeldOpen,
        /// By its name, at the cut.
        InPlace,
        /// Beside, and then renamed over it, at the cut.
        ByRename,
    }
    let points = [
        (Cut::Preparing, 2),
        (Cut::AfterNote, 1),
        (Cut::Staged, 2),
        (Cut::Out, 2),
        (Cut::Looked, 2),
        (Cut::Between, 3),
        (Cut::BeforeLast, 1),
        (Cut::AfterIndex, 1),
        (Cut::AfterBranch, 1),
    ];
    let mut tried = 0;
    let made = two_branches(
        &[("a", "main\n"), ("b", "main\n"), ("folder/gone", "main\n")],
        &[("a", "side\n"), ("b", "side\n")],
    );
    for file in ["a", "folder/gone"] {
        for save in [
            Save::JustBefore,
            Save::HeldOpen,
            Save::InPlace,
            Save::ByRename,
        ] {
            for no_exchange in [false, true] {
                for (cut, times) in points {
                    // The file has been let go by then: a program that still
                    // has it open writes to nothing. This is the window.
                    let gone = matches!(cut, Cut::AfterIndex | Cut::AfterBranch);
                    if save == Save::HeldOpen && gone {
                        continue;
                    }
                    for n in 0..times {
                        let dir = copied(made.path());
                        let root = dir.path();
                        let place = root.join(file);
                        let repo = Repo::change(root).unwrap();
                        NO_EXCHANGE.with(|on| on.set(no_exchange));
                        CUT.with(|at| at.set(Some((cut, n))));
                        match save {
                            Save::JustBefore if file == "a" => {
                                MEANWHILE.with(|act| {
                                    act.set(Some(|root| write(root, "a", "my save\n")))
                                });
                            }
                            Save::JustBefore => MEANWHILE.with(|act| {
                                act.set(Some(|root| write(root, "folder/gone", "my save\n")))
                            }),
                            Save::HeldOpen => {
                                let open =
                                    fs::OpenOptions::new().append(true).open(&place).unwrap();
                                OPEN.with(|held| held.replace(Some(open)));
                            }
                            Save::InPlace | Save::ByRename => {
                                let beside = root.join(".git/beside");
                                AT_CUT.with(|act| {
                                    act.set(Some(Box::new(move || {
                                        let _ = fs::create_dir_all(place.parent().unwrap());
                                        if save == Save::InPlace {
                                            fs::write(&place, "my save\n").unwrap();
                                        } else {
                                            fs::write(&beside, "my save\n").unwrap();
                                            fs::rename(&beside, &place).unwrap();
                                        }
                                    })));
                                });
                            }
                        }
                        let what = format!("{file} {save:?} {cut:?} {n} {no_exchange}");
                        // Not every way passes every point.
                        let _ = repo.switch("side", NO_WORD);
                        let reached = CUT.with(std::cell::Cell::take).is_none();
                        MEANWHILE.with(std::cell::Cell::take);
                        AT_CUT.with(std::cell::Cell::take);
                        OPEN.with(std::cell::RefCell::take);
                        drop(repo);
                        NO_EXCHANGE.with(|on| on.set(false));
                        let repo =
                            Repo::change(root).unwrap_or_else(|error| panic!("{what}: {error}"));
                        assert!(!root.join(".git/ferry/moved-out").exists(), "{what}");
                        assert!(!root.join(".git/ferry/move.json").exists(), "{what}");
                        if !reached && matches!(save, Save::InPlace | Save::ByRename) {
                            continue;
                        }
                        tried += 1;
                        let text = if save == Save::HeldOpen {
                            "written late"
                        } else {
                            "my save"
                        };
                        assert_eq!(
                            files_with(root, text).len(),
                            1,
                            "{what}: {:?}",
                            repo.given_back()
                        );
                        // Nothing is lost of the branches either.
                        assert_eq!(git(root, &["show", "main:a"]), "main", "{what}");
                        assert_eq!(git(root, &["show", "side:a"]), "side", "{what}");
                    }
                }
            }
        }
    }
    assert!(tried > 80, "only {tried} moments were reached");
}

fn now_at(repo: &Repo) -> Vec<String> {
    let all = repo.given_back();
    all.into_iter().map(|one| one.now_at).collect()
}

/// 0.8.0 and 0.8.1 moved a file to `out` before they looked at it, and
/// exchanged one that was put back with `back-0`. Its name is not known.
#[test]
fn an_edit_an_older_ferry_left_without_its_name_is_given_back() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    write(root, ".git/ferry/out", "my edit\n");
    write(root, ".git/ferry/back-0", "mai");
    let repo = Repo::change(root).unwrap();
    let mut kept = [
        read(root, "File kept by Ferry"),
        read(root, "File kept by Ferry 2"),
    ];
    kept.sort();
    assert_eq!(kept, ["mai", "my edit\n"]);
    assert_eq!(repo.given_back().len(), 2);
    assert!(repo.given_back().iter().all(|one| one.path.is_empty()));
    drop(repo);
    // What a commit has needs no second copy.
    write(root, ".git/ferry/out", "main\n");
    let repo = Repo::change(root).unwrap();
    assert!(!root.join(".git/ferry/out").exists());
    assert_eq!(repo.given_back().len(), 2);
}

/// A name that has no room for what Ferry adds, in letters of two bytes.
#[test]
fn an_edit_with_a_very_long_name_goes_beside_it() {
    let names = ["x".repeat(250), format!("{}.md", "é".repeat(110))];
    for name in names {
        let dir = two_branches(&[(&name, "main\n")], &[(&name, "side\n")]);
        let root = dir.path();
        for (n, edit) in ["my edit\n", "another\n"].into_iter().enumerate() {
            write(root, &format!(".git/ferry/moved-out/{name}"), edit);
            write(root, &name, "a newer one\n");
            let repo = Repo::change(root).unwrap();
            assert_eq!(read(root, &name), "a newer one\n");
            let told = now_at(&repo);
            assert_eq!(told.len(), n + 1);
            assert_eq!(read(root, &told[n]), edit);
            assert!(told[n].contains(" (kept by Ferry)"));
            assert_eq!(told[n].ends_with(".md"), name.ends_with(".md"));
        }
    }
}

/// Nothing is said that is not so: not while the file is on its way, and
/// not of one that went elsewhere.
#[test]
fn what_is_said_about_a_file_is_so() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    write(root, ".git/ferry/moved-out/a", "first\n");
    write(root, "a", "newer\n");
    CUT.with(|at| at.set(Some((Cut::GivingBack, 0))));
    Repo::change(root).unwrap_err();
    assert_eq!(read(root, ".git/ferry/moved-out/a"), "first\n");
    assert!(Repo::open(root).unwrap().given_back().is_empty());
    // The newer one is gone, so there is room where the file was.
    git(root, &["checkout", "-q", "--", "a"]);
    let shown = Repo::change(root).unwrap().given_back();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].now_at, "a");
    // Another of the same path, while a person reads about the first.
    git(root, &["checkout", "-q", "--", "a"]);
    write(root, ".git/ferry/moved-out/a", "second\n");
    let repo = Repo::change(root).unwrap();
    repo.given_back_seen(&shown).unwrap();
    assert_eq!(repo.given_back().len(), 1);
    drop(repo);
    // And one that goes beside it: both are said.
    write(root, ".git/ferry/moved-out/a", "third\n");
    let repo = Repo::change(root).unwrap();
    assert_eq!(now_at(&repo), ["a", "a (kept by Ferry)"]);
    fs::remove_file(root.join("a (kept by Ferry)")).unwrap();
    assert_eq!(now_at(&repo), ["a"]);
}

/// The list is a file in the folder: what it says need not come from Ferry.
#[test]
fn a_list_that_ferry_did_not_write_does_no_harm() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    let list = ".git/ferry/given-back.json";
    let entry =
        |path: &str, now_at: &str| format!(r#"{{"path":"{path}","now_at":"{now_at}","at_ms":1}}"#);
    let bad = [
        entry("../x", "a"),
        entry("a", "../../x"),
        entry("a", "/etc/hosts"),
        entry("a", ".git/config"),
        entry("a", ".GIT/config"),
        entry("a", ""),
    ];
    write(root, list, &format!("[{}]", bad.join(",")));
    assert!(Repo::open(root).unwrap().given_back().is_empty());
    write(root, list, &format!("[{}]", entry("a", "a")));
    assert_eq!(Repo::open(root).unwrap().given_back().len(), 1);
    let long = vec![entry("a", "a"); 200_000].join(",");
    write(root, list, &format!("[{long}]"));
    assert!(Repo::open(root).unwrap().given_back().is_empty());
    write(root, ".git/ferry/moved-out/a", "my edit\n");
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.given_back().len(), 1);
    assert_eq!(read(root, "a"), "my edit\n");
}

/// Files are written as the `.gitattributes` they come with say, not those
/// that were there before, and git sees nothing to commit.
#[test]
fn a_switch_writes_files_as_the_new_attributes_say() {
    type Files = &'static [(&'static str, &'static str)];
    const CRLF: &str = "* text eol=crlf\n";
    const MAIN: Files = &[("a", "main 1\nmain 2\n"), ("deep/b", "main\n")];
    const SIDE: Files = &[("a", "side 1\nside 2\n"), ("deep/b", "side\n")];
    // At the top, further down, and removed.
    let cases: [(Files, Files); 3] = [
        (
            &[(".gitattributes", CRLF)],
            &[(".gitattributes", "# nothing\n")],
        ),
        (
            &[("deep/.gitattributes", "# nothing\n")],
            &[("deep/.gitattributes", CRLF)],
        ),
        (&[(".gitattributes", CRLF)], &[]),
    ];
    let files = |root: &Path| ["a", "deep/b"].map(|file| fs::read(root.join(file)).unwrap());
    for (main, side) in cases {
        let dir = two_branches(&[main, MAIN].concat(), &[side, SIDE].concat());
        let root = dir.path();
        for to in ["side", "main"] {
            Repo::change(root).unwrap().switch(to, NO_WORD).unwrap();
            let ferrys = files(root);
            assert_eq!(git(root, &["status", "--porcelain"]), "", "{to} {main:?}");
            // What git itself makes of the same commit.
            for file in ["a", "deep/b"] {
                fs::remove_file(root.join(file)).unwrap();
            }
            git(root, &["checkout", "-q", "--", "."]);
            assert_eq!(ferrys, files(root), "{to} {main:?}");
        }
    }
}

/// A discard writes files as the `.gitattributes` say that are there after
/// it, as `git checkout` does: the committed ones if they come back too,
/// and the edited ones if they stay.
#[test]
fn a_discard_writes_files_as_the_attributes_after_it_say() {
    let (crlf, none) = ("* text eol=crlf\n", "# nothing\n");
    let files = |attributes: &'static str| {
        [
            (".gitattributes", attributes),
            ("a", "one\ntwo\n"),
            ("deep/b", "one\ntwo\n"),
        ]
    };
    for (committed, edited) in [(none, crlf), (crlf, none)] {
        for all in [true, false] {
            for deep in [false, true] {
                let dir = two_branches(&files(committed), &[]);
                let root = dir.path();
                // New, and further down.
                let changed = if deep {
                    "deep/.gitattributes"
                } else {
                    ".gitattributes"
                };
                write(root, changed, edited);
                write(root, "a", "edit\n");
                write(root, "deep/b", "edit\n");
                let paths = if all {
                    vec![String::new()]
                } else {
                    vec!["a".to_owned(), "deep/b".to_owned()]
                };
                let what = format!("{committed:?} all={all} deep={deep}");
                Repo::change(root).unwrap().discard(&paths, 1).unwrap();
                let shown = git(root, &["status", "--porcelain"]);
                if all {
                    assert_eq!(shown, "", "{what}");
                }
                let read = || ["a", "deep/b"].map(|file| fs::read(root.join(file)).unwrap());
                let ferrys = read();
                for file in ["a", "deep/b"] {
                    fs::remove_file(root.join(file)).unwrap();
                }
                git(root, &["checkout", "-q", "--", "a", "deep/b"]);
                assert_eq!(ferrys, read(), "{what}");
            }
        }
    }
}

/// A `.gitattributes` that was deleted and is not put back counts as it is
/// staged, which is what git does.
#[test]
fn a_discard_goes_by_the_staged_attributes_while_the_file_is_gone() {
    let (crlf, none) = ("* text eol=crlf\n", "# nothing\n");
    for (committed, staged) in [(none, crlf), (crlf, none), (crlf, crlf)] {
        let main = [(".gitattributes", committed), ("a", "one\ntwo\n")];
        let dir = two_branches(&main, &[]);
        let root = dir.path();
        write(root, ".gitattributes", staged);
        git(root, &["add", ".gitattributes"]);
        fs::remove_file(root.join(".gitattributes")).unwrap();
        write(root, "a", "edit\n");
        Repo::change(root)
            .unwrap()
            .discard(&all(&["a"]), 1)
            .unwrap();
        let ferrys = fs::read(root.join("a")).unwrap();
        fs::remove_file(root.join("a")).unwrap();
        git(root, &["checkout", "-q", "--", "a"]);
        assert_eq!(ferrys, fs::read(root.join("a")).unwrap(), "{committed:?}");
    }
}

/// Only what git itself does to line ends is not taken for an edit while a
/// move that changes `.gitattributes` is finished: not another byte of a
/// binary file, and not the end of one line.
#[test]
fn an_edit_with_a_return_in_it_is_kept_when_attributes_change() {
    let cases: [(&str, &[u8], &[u8], bool); 5] = [
        ("x.bin", b"\x00\x01\n\x02", b"\x00\r\x01\r\n\x02", true),
        ("x.txt", b"a\nb\n", b"a\r\nb\n", true),
        ("x.txt", b"a\nb\n", b"a\rb\n", true),
        ("x.txt", b"ab", b"a\rb", true),
        // The one that cannot be told from what git wrote.
        ("x.txt", b"a\nb\n", b"a\r\nb\r\n", false),
    ];
    for (name, committed, edit, is_kept) in cases {
        for cut in [(Cut::AfterNote, 0), (Cut::Between, 0)] {
            let text = std::str::from_utf8(committed).unwrap();
            let dir = two_branches(
                &[(".gitattributes", "*.bin binary\n"), (name, text)],
                &[(".gitattributes", "*.bin binary\n# 2\n"), (name, "side")],
            );
            let root = dir.path();
            CUT.with(|at| at.set(Some(cut)));
            Repo::change(root)
                .unwrap()
                .switch("side", NO_WORD)
                .unwrap_err();
            fs::write(root.join(name), edit).unwrap();
            Repo::change(root).unwrap();
            let kept = fs::read_dir(root)
                .unwrap()
                .filter_map(|entry| fs::read(entry.unwrap().path()).ok())
                .any(|content| content == edit);
            assert_eq!(kept, is_kept, "{name} {edit:?} {cut:?}");
        }
    }
}

/// The folder of an edit has become a link meanwhile: the edit stays in the
/// repository.
#[cfg(unix)]
#[test]
fn an_edit_is_not_given_back_through_a_link() {
    let elsewhere = tempfile::tempdir().unwrap();
    fs::create_dir(elsewhere.path().join("inner")).unwrap();
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    if std::os::unix::fs::symlink(elsewhere.path(), root.join("d")).is_err() {
        #[allow(clippy::print_stderr)]
        let () = eprintln!("SKIPPED: this file system has no links");
        return;
    }
    write(root, ".git/ferry/moved-out/d/c", "my edit\n");
    write(root, ".git/ferry/moved-out/d/inner/e", "another\n");
    let repo = Repo::change(root).unwrap();
    let mut told = now_at(&repo);
    told.sort();
    assert_eq!(told, ["c (kept by Ferry)", "e (kept by Ferry)"]);
    assert_eq!(read(root, "c (kept by Ferry)"), "my edit\n");
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 1);
    assert_eq!(
        fs::read_dir(elsewhere.path().join("inner"))
            .unwrap()
            .count(),
        0
    );
}

/// A folder nobody may look into, or only by a name one knows already. Git
/// says its files are gone, and they are not.
#[test]
fn a_folder_that_is_shut_is_not_committed_as_deleted() {
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o311, 0o000] {
        let main = [("a", "main\n"), ("p/d/f", "main\n"), ("p/d/g", "main\n")];
        let dir = two_branches(&main, &[("a", "side\n")]);
        let root = dir.path();
        write(root, "a", "my edit\n");
        let had = git(root, &["ls-files", "-s"]);
        let may = |mode| {
            fs::set_permissions(root.join("p/d"), fs::Permissions::from_mode(mode)).unwrap();
        };
        may(mode);
        if fs::read_dir(root.join("p/d")).is_ok() {
            #[allow(clippy::print_stderr)]
            let () = eprintln!("SKIPPED: nothing can be shut here");
            return;
        }
        let repo = Repo::change(root).unwrap();
        let staged = repo.stage(&[]).unwrap_err();
        let previewed = repo.discard_preview(&all(&[""]));
        let discarded = repo.discard(&all(&[""]), 1);
        let switched = repo.switch("side", NO_WORD);
        may(0o755);
        assert_eq!(staged.code(), Some("git.commit.unreadable"), "{mode:o}");
        assert!(previewed.is_err() && discarded.is_err() && switched.is_err());
        assert_eq!(git(root, &["ls-files", "-s"]), had, "{mode:o}");
        assert_eq!(read(root, "a"), "my edit\n");
        assert_eq!(git(root, &["status", "--porcelain"]), " M a", "{mode:o}");
    }
}

/// What Ferry stages is what `git add` stages: the content after the
/// attributes, the mode, and the spelling.
#[test]
fn ferry_stages_what_git_stages() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let attributes = [
        "",
        "* text=auto\n",
        "* text eol=crlf\n",
        "*.txt -text\n",
        "*.c ident\n",
        "* text=auto eol=lf\n*.bin binary\n",
    ];
    let settings = [
        ("core.autocrlf", "true"),
        ("core.autocrlf", "input"),
        ("core.filemode", "false"),
        ("core.symlinks", "false"),
        ("core.ignorecase", "true"),
    ];
    let texts: [(&str, &[u8]); 6] = [
        ("a.txt", b"one\r\ntwo\r\n"),
        ("mixed.txt", b"one\r\ntwo\n"),
        ("x.c", b"/* $Id: old $ */\nint x;\n"),
        ("b.bin", b"\0one\r\n\xff"),
        ("empty", b""),
        ("Deep/er/new.txt", b"new\r\n"),
    ];
    let mut links = true;
    for (i, before) in attributes.into_iter().enumerate() {
        for (j, after) in attributes.into_iter().enumerate() {
            // Each setting with several pairs; all with all takes a minute.
            let (name, value) = settings[(i + j) % settings.len()];
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            git(root, &["init", "-q", "-b", "main"]);
            write(root, ".gitattributes", before);
            for (path, text) in &texts[..5] {
                write(root, path, "");
                fs::write(root.join(path), text).unwrap();
            }
            write(root, "run.sh", "#!/bin/sh\n");
            write(root, "plain.sh", "#!/bin/sh\n");
            write(root, "deep/old.txt", "old\n");
            let may = |path: &str, mode| {
                let _ = fs::set_permissions(root.join(path), fs::Permissions::from_mode(mode));
            };
            may("run.sh", 0o755);
            links &= symlink("a.txt", root.join("link")).is_ok();
            links &= symlink("nowhere", root.join("becomes")).is_ok();
            git(root, &["add", "-A"]);
            git(root, &["commit", "-qm", "one"]);
            git(root, &["config", name, value]);
            // Where `Deep` and `deep` are one, the folder is spelled otherwise
            // on the disk than in the index. Where they are two, git says so,
            // but for a copied repository, which has a test of its own.
            if root.join("DEEP").exists() {
                fs::rename(root.join("deep"), root.join("Deep")).unwrap();
            } else {
                git(root, &["config", "core.ignorecase", "false"]);
            }
            // Everything is another now.
            write(root, "Deep/.gitattributes", after);
            write(root, ".gitattributes", after);
            for (path, text) in texts {
                write(root, path, "");
                fs::write(root.join(path), [text, b"more\r\n"].concat()).unwrap();
            }
            write(root, "run.sh", "#!/bin/sh\nmore\n");
            may("run.sh", 0o644);
            may("plain.sh", 0o755);
            if links {
                fs::remove_file(root.join("link")).unwrap();
                symlink("x.c", root.join("link")).unwrap();
                fs::remove_file(root.join("becomes")).unwrap();
                write(root, "becomes", "a file\r\n");
                symlink("Deep", root.join("folder")).unwrap();
            }
            Repo::change(root).unwrap().stage(&[]).unwrap();
            let ferrys = git(root, &["ls-files", "-s"]);
            // What Ferry noted of the files is right too.
            let shown = git(root, &["diff", "--name-only"]);
            let what = format!("{before:?} {after:?} {name}={value}");
            // The library's own way, which goes by the whole path.
            git(root, &["reset", "-q"]);
            let library = git2::Repository::open(root).unwrap();
            let mut index = library.index().unwrap();
            for line in ferrys.lines() {
                let path = line.split_once('\t').unwrap().1;
                index.add_path(Path::new(path)).unwrap();
            }
            index.write().unwrap();
            assert_eq!(ferrys, git(root, &["ls-files", "-s"]), "{what}");
            // git itself. The library leaves the line endings of a file that
            // was a link as they are, and git does not.
            let but_becomes = |all: &str| {
                all.lines()
                    .filter(|line| !line.ends_with("\tbecomes"))
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            git(root, &["reset", "-q"]);
            git(root, &["add", "-A"]);
            let gits = git(root, &["ls-files", "-s"]);
            assert_eq!(but_becomes(&ferrys), but_becomes(&gits), "{what}");
            assert_eq!(shown, git(root, &["diff", "--name-only"]), "{what}");
        }
    }
    if !links {
        #[allow(clippy::print_stderr)]
        let () = eprintln!("SKIPPED in part: this file system has no links");
    }
}

/// A repository copied from a Mac or Windows says that `Deep` and `deep` are
/// one, on a disk where they are two. With both folders there, Ferry stages
/// what git does. With one, spelled otherwise than in the index, git takes
/// `deep/old.txt` out and does not put `Deep/old.txt` in; Ferry keeps it.
#[test]
fn a_repository_copied_to_a_disk_that_minds_case_loses_no_file() {
    for renamed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q", "-b", "main"]);
        write(root, "deep/old.txt", "old\n");
        write(root, "a", "one\n");
        git(root, &["add", "-A"]);
        git(root, &["commit", "-qm", "one"]);
        if root.join("DEEP").exists() {
            #[allow(clippy::print_stderr)]
            let () = eprintln!("SKIPPED: this disk does not mind case");
            return;
        }
        git(root, &["config", "core.ignorecase", "true"]);
        if renamed {
            fs::rename(root.join("deep"), root.join("Deep")).unwrap();
        }
        write(root, "Deep/new.txt", "new\n");
        write(root, "Deep/er/new.txt", "new\n");
        write(root, "a", "two\n");
        Repo::change(root).unwrap().stage(&[]).unwrap();
        assert_eq!(
            git(root, &["ls-files"]),
            "a\ndeep/er/new.txt\ndeep/new.txt\ndeep/old.txt",
            "renamed: {renamed}"
        );
        assert_eq!(git(root, &["show", ":deep/old.txt"]), "old");
        assert_eq!(git(root, &["show", ":deep/new.txt"]), "new");
        if !renamed {
            let ferrys = git(root, &["ls-files", "-s"]);
            git(root, &["reset", "-q"]);
            git(root, &["add", "-A"]);
            assert_eq!(ferrys, git(root, &["ls-files", "-s"]));
        }
    }
}

/// A folder whose names all begin with a letter beyond ASCII, on a disk that
/// does not mind case. Android's own comparison on x86_64 took such a file for
/// deleted and new, and no branch could be switched (ARCHITECTURE §7.9).
#[test]
fn a_name_beyond_ascii_is_no_change() {
    let main = [("a", "main\n"), ("Folder/deep/Ünïcode.txt", "main\n")];
    let side = [("a", "side\n"), ("Folder/deep/Ünïcode.txt", "side\n")];
    let dir = two_branches(&main, &side);
    let root = dir.path();
    git(root, &["config", "core.ignorecase", "true"]);
    let shown = || Repo::open(root).unwrap().status().unwrap().changes;
    assert_eq!(shown(), []);
    Repo::change(root).unwrap().switch("side", NO_WORD).unwrap();
    assert_eq!(read(root, "Folder/deep/Ünïcode.txt"), "side\n");
    write(root, "Folder/deep/Ünïcode.txt", "my edit\n");
    let changes = shown();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].unstaged, Some(crate::ChangeKind::Modified));
    let repo = Repo::change(root).unwrap();
    repo.discard(&all(&[""]), 1).unwrap();
    assert_eq!(read(root, "Folder/deep/Ünïcode.txt"), "side\n");
    assert_eq!(shown(), []);
}

/// Between the look and the reading the folder is moved away and linked.
#[test]
fn nothing_behind_a_link_is_staged() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("repo");
    write(root, "d/f", "main\n");
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "main"]);
    write(root, "d/f", "my edit\n");
    write(root, "d/new", "new\n");
    let had = git(root, &["ls-files", "-s"]);
    MEANWHILE.with(|act| {
        act.set(Some(|root| {
            let moved = root.with_file_name("moved");
            fs::rename(root.join("d"), &moved).unwrap();
            // Without links the folder is gone, which is as good here.
            let _ = std::os::unix::fs::symlink(&moved, root.join("d"));
        }));
    });
    let repo = Repo::change(root).unwrap();
    repo.stage(&[]).unwrap();
    assert_eq!(git(root, &["ls-files", "-s"]), had);
}

/// The system may hand over a folder by a link to it.
#[test]
fn a_repository_is_opened_through_a_link_to_it() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let place = tempfile::tempdir().unwrap();
    let link = place.path().join("link");
    if std::os::unix::fs::symlink(dir.path(), &link).is_err() {
        #[allow(clippy::print_stderr)]
        let () = eprintln!("SKIPPED: this file system has no links");
        return;
    }
    let repo = Repo::change(&link).unwrap();
    repo.switch("side", NO_WORD).unwrap();
    assert_eq!(read(dir.path(), "a"), "side\n");
    fs::remove_dir_all(dir.path()).unwrap();
    assert!(Repo::open(&link).is_err());
}

/// `main` has a folder `d`, and `side` a link of that name to a folder that
/// holds the same files: one of the repository, or one outside it. `None`:
/// this file system has no links.
fn folder_and_link(outside: bool) -> Option<(tempfile::TempDir, std::path::PathBuf)> {
    let top = tempfile::tempdir().unwrap();
    let root = top.path().join("repo");
    let target = if outside { "../other" } else { "e" };
    for (path, text) in [
        ("a", "main\n"),
        ("z", "main\n"),
        ("d/f", "same\n"),
        ("d/in/g", "same too\n"),
    ] {
        write(&root, path, text);
    }
    write(&root, &format!("{target}/f"), "same\n");
    write(&root, &format!("{target}/in/g"), "same too\n");
    write(&root, &format!("{target}/own"), "only here\n");
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "main"]);
    git(&root, &["switch", "-qc", "side"]);
    fs::remove_dir_all(root.join("d")).unwrap();
    if std::os::unix::fs::symlink(target, root.join("d")).is_err() {
        #[allow(clippy::print_stderr)]
        let () = eprintln!("SKIPPED: this file system has no links");
        return None;
    }
    write(&root, "a", "side\n");
    write(&root, "z", "side\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "side"]);
    let target = root.join(target);
    Some((top, target))
}

fn is_whole(target: &Path) {
    for (path, text) in [
        ("f", "same\n"),
        ("in/g", "same too\n"),
        ("own", "only here\n"),
    ] {
        assert_eq!(read(target, path), text, "{path}");
    }
}

/// A switch makes a folder a link, or a link a folder, and Ferry ends at any
/// point of it. What is behind the link is not the repository's `d/f`, also
/// when it holds the same.
#[test]
fn a_switch_that_ends_touches_nothing_behind_a_link() {
    for outside in [false, true] {
        for to in ["side", "main"] {
            for no_exchange in [false, true] {
                for nth in 0..6 {
                    let Some((top, target)) = folder_and_link(outside) else {
                        return;
                    };
                    let root = &top.path().join("repo");
                    if to == "side" {
                        git(root, &["switch", "-q", "main"]);
                    }
                    NO_EXCHANGE.with(|off| off.set(no_exchange));
                    CUT.with(|at| at.set(Some((Cut::Between, nth))));
                    let _ = Repo::change(root).unwrap().switch(to, NO_WORD);
                    CUT.with(|at| at.set(None));
                    let what = format!("{outside} {to} {no_exchange} {nth}");
                    let repo = Repo::change(root).unwrap();
                    NO_EXCHANGE.with(|off| off.set(false));
                    is_whole(&target);
                    assert_eq!(repo.branch_name().as_deref(), Some(to), "{what}");
                    assert!(repo.given_back().is_empty(), "{what}");
                    assert_eq!(git(root, &["status", "--porcelain"]), "", "{what}");
                }
            }
        }
    }
}

/// The same switch, and another program's save of the last file stops it: all
/// of it is undone, the link too.
#[test]
fn a_switch_between_a_folder_and_a_link_is_undone_whole() {
    for outside in [false, true] {
        for to in ["side", "main"] {
            let Some((top, target)) = folder_and_link(outside) else {
                return;
            };
            let root = &top.path().join("repo");
            if to == "side" {
                git(root, &["switch", "-q", "main"]);
            }
            MEANWHILE.with(|act| act.set(Some(|root| write(root, "z", "my edit\n"))));
            let error = Repo::change(root).unwrap().switch(to, NO_WORD);
            assert_eq!(error.unwrap_err().code(), Some("git.switch.changes"));
            is_whole(&target);
            assert_eq!(read(root, "z"), "my edit\n");
            assert_eq!(
                git(root, &["status", "--porcelain"]),
                " M z",
                "{outside} {to}"
            );
        }
    }
}

/// Between the look and the work somebody moves the folder away and puts a
/// link to it in its place. Its files are theirs now.
#[test]
fn a_folder_that_was_moved_and_linked_is_left_alone() {
    for discard in [false, true] {
        for no_exchange in [false, true] {
            if folder_and_link(false).is_none() {
                return;
            }
            let top = tempfile::tempdir().unwrap();
            let root = &top.path().join("repo");
            for (path, text) in [("a", "main\n"), ("d/f", "same\n"), ("d/g", "main\n")] {
                write(root, path, text);
            }
            git(root, &["init", "-q", "-b", "main"]);
            git(root, &["add", "-A"]);
            git(root, &["commit", "-qm", "main"]);
            git(root, &["switch", "-qc", "side"]);
            git(root, &["rm", "-q", "d/f"]);
            write(root, "d/g", "side\n");
            git(root, &["commit", "-qam", "side"]);
            git(root, &["switch", "-q", "main"]);
            if discard {
                write(root, "d/g", "my edit\n");
                write(root, "d/new", "my file\n");
            }
            NO_EXCHANGE.with(|off| off.set(no_exchange));
            MEANWHILE.with(|act| {
                act.set(Some(|root| {
                    let moved = root.with_file_name("moved");
                    fs::rename(root.join("d"), &moved).unwrap();
                    std::os::unix::fs::symlink(&moved, root.join("d")).unwrap();
                }));
            });
            let repo = Repo::change(root).unwrap();
            if discard {
                let _ = repo.discard(&all(&[""]), 1);
            } else {
                assert!(repo.switch("side", NO_WORD).is_err());
                assert_eq!(read(root, "a"), "main\n");
            }
            NO_EXCHANGE.with(|off| off.set(false));
            let moved = top.path().join("moved");
            assert_eq!(read(&moved, "f"), "same\n");
            if discard {
                assert_eq!(read(&moved, "g"), "my edit\n");
                assert_eq!(read(&moved, "new"), "my file\n");
            } else {
                assert_eq!(read(&moved, "g"), "main\n");
            }
        }
    }
}

/// The note of a move is damaged, so nothing will finish it. The edits that
/// wait are put beside their places, once each however often Ferry comes by
/// and wherever it ends, and told of until they were read, once.
#[test]
fn edits_that_wait_for_a_move_nothing_can_finish_are_put_beside_once() {
    for note in ["", "{\"from\":"] {
        for cut in [None, Some(Cut::GivingBack), Some(Cut::Beside)] {
            let main = [("a", "main\n"), ("b", "main\n"), ("d/c", "main\n")];
            let dir = two_branches(&main, &[("a", "side\n")]);
            let root = dir.path();
            let waiting = [("a", "my edit\n"), ("b", "main\n"), ("d/c", "another\n")];
            for (path, text) in waiting {
                write(root, &format!(".git/ferry/moved-out/{path}"), text);
            }
            write(root, ".git/ferry/move.json", note);
            CUT.with(|at| at.set(cut.map(|cut| (cut, 1))));
            let mut seen = Vec::new();
            for run in 0..4 {
                let error = Repo::change(root).map(drop).unwrap_err();
                let ended = run == 0 && cut.is_some();
                assert_eq!(error.code() == Some("git.corrupt"), !ended, "{cut:?} {run}");
                let told = Repo::open(root).unwrap().given_back();
                if !ended && run < 2 {
                    let mut now: Vec<_> = told.iter().map(|one| one.now_at.clone()).collect();
                    now.sort();
                    assert_eq!(now, ["a (kept by Ferry)", "d/c (kept by Ferry)"], "{cut:?}");
                    seen = told;
                    if run == 1 {
                        // It is read, and one of them is thrown away.
                        Repo::hold(root).unwrap().given_back_seen(&seen).unwrap();
                        fs::remove_file(root.join("a (kept by Ferry)")).unwrap();
                    }
                } else if run >= 2 {
                    assert!(told.is_empty(), "{cut:?} {run}");
                }
            }
            assert_eq!(seen.len(), 2);
            assert_eq!(named(root, "kept by"), ["d/c (kept by Ferry)"], "{cut:?}");
            for (path, text) in main {
                assert_eq!(read(root, path), text);
            }
            for (path, text) in waiting {
                assert_eq!(read(root, &format!(".git/ferry/moved-out/{path}")), text);
            }
            // Another edit of the same file is another file.
            write(root, ".git/ferry/moved-out/d/c", "a third\n");
            Repo::change(root).unwrap_err();
            assert_eq!(read(root, "d/c (kept by Ferry) 2"), "a third\n");
        }
    }
}

/// One that is read-only is copied like any other, and one that cannot be
/// read keeps none of the others from its place.
#[test]
fn a_file_that_is_read_only_keeps_no_other_from_its_place() {
    use std::os::unix::fs::PermissionsExt;
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    for path in ["a", "b", "c"] {
        write(root, &format!(".git/ferry/moved-out/{path}"), "my edit\n");
    }
    write(root, ".git/ferry/move.json", "");
    let may = |path: &str, mode| {
        let file = root.join(".git/ferry/moved-out").join(path);
        fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
    };
    may("a", 0o444);
    may("b", 0);
    let can_be_read = fs::read(root.join(".git/ferry/moved-out/b")).is_ok();
    let error = Repo::change(root).map(drop).unwrap_err();
    if !can_be_read {
        // Neither root nor a file system without permissions.
        assert_ne!(error.code(), Some("git.corrupt"));
        assert_eq!(
            named(root, "kept by"),
            ["a (kept by Ferry)", "c (kept by Ferry)"]
        );
    }
    may("b", 0o644);
    for _ in 0..2 {
        let error = Repo::change(root).map(drop).unwrap_err();
        assert_eq!(error.code(), Some("git.corrupt"));
        assert_eq!(named(root, "kept by").len(), 3);
    }
}

/// The folder of the repository can be written to and not listed: that is
/// an error, and it ends.
#[test]
fn a_repository_that_cannot_be_opened_does_not_hang() {
    use std::os::unix::fs::PermissionsExt;
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path().to_owned();
    write(&root, ".git/ferry/moved-out/a", "my edit\n");
    write(&root, ".git/ferry/move.json", "");
    let may = |mode| fs::set_permissions(&root, fs::Permissions::from_mode(mode)).unwrap();
    may(0o300);
    let (tell, told) = std::sync::mpsc::channel();
    let there = root.clone();
    std::thread::spawn(move || tell.send(Repo::change(&there).is_err()));
    let ended = told.recv_timeout(std::time::Duration::from_secs(60));
    may(0o755);
    assert_eq!(ended, Ok(true));
    Repo::change(&root).unwrap_err();
    assert_eq!(read(&root, "a (kept by Ferry)"), "my edit\n");
}

/// There is no room for the copy: nothing of it is beside, and the error
/// says why.
#[test]
fn an_edit_that_cannot_be_copied_leaves_nothing_half_written() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    write(root, ".git/ferry/moved-out/a", "my edit\n");
    write(root, ".git/ferry/move.json", "");
    // Stands for a full disk: the copy cannot be written.
    write(root, ".git/ferry/again-waited.json/in-the-way", "");
    let error = Repo::change(root).map(drop).unwrap_err();
    assert_ne!(error.code(), Some("git.corrupt"));
    assert!(named(root, "kept by").is_empty());
    assert!(Repo::open(root).unwrap().given_back().is_empty());
    fs::remove_dir_all(root.join(".git/ferry/again-waited.json")).unwrap();
    Repo::change(root).unwrap_err();
    assert_eq!(read(root, "a (kept by Ferry)"), "my edit\n");
}

/// A move that changes `.gitattributes` is cut off: files written before
/// and after that differ in how lines end, and none of them is an edit.
#[test]
fn a_change_of_line_ends_is_no_edit() {
    let (crlf, none) = ("* text eol=crlf\n", "# nothing\n");
    for (main, side) in [(crlf, none), (none, crlf)] {
        for no_exchange in [false, true] {
            for cut in [
                (Cut::AfterNote, 0),
                (Cut::Between, 0),
                (Cut::Between, 1),
                (Cut::Between, 2),
                (Cut::BeforeLast, 0),
            ] {
                let dir = two_branches(
                    &[(".gitattributes", main), ("a", "main\n"), ("b", "main\n")],
                    &[(".gitattributes", side), ("a", "side\n"), ("b", "side\n")],
                );
                let root = dir.path();
                NO_EXCHANGE.with(|on| on.set(no_exchange));
                CUT.with(|at| at.set(Some(cut)));
                let what = format!("{main:?} {cut:?} {no_exchange}");
                Repo::change(root)
                    .unwrap()
                    .switch("side", NO_WORD)
                    .unwrap_err();
                let repo = Repo::change(root).unwrap();
                assert_eq!(repo.branch_name().as_deref(), Some("side"), "{what}");
                assert!(repo.given_back().is_empty(), "{what}");
                assert_eq!(named(root, "kept by").len(), 0, "{what}");
                assert_eq!(read(root, "a").trim_end(), "side", "{what}");
                assert_eq!(read(root, "b").trim_end(), "side", "{what}");
            }
        }
    }
    NO_EXCHANGE.with(|on| on.set(false));
}

/// What a person deleted the end of holds the beginning of the committed
/// file, as a half-written one does.
#[test]
fn an_edit_that_is_the_beginning_of_the_file_is_an_edit() {
    let main = "one\ntwo\nthree\n";
    let dir = two_branches(&[("a", main), ("b", main)], &[("a", "x\n"), ("b", "x\n")]);
    let root = dir.path();
    write(root, ".git/ferry/moved-out/a", "one\n");
    write(root, ".git/ferry/moved-out/b", "");
    let repo = Repo::change(root).unwrap();
    assert_eq!(read(root, "a"), "one\n");
    assert_eq!(read(root, "b"), "");
    let mut told = now_at(&repo);
    told.sort();
    assert_eq!(told, ["a", "b"]);
}

/// 0.8.0 or 0.8.1 ended during a switch or a discard: an edit may be with
/// the files it had prepared, some of which may be half-written. With a note
/// and without one, nothing takes the place of another file.
#[test]
fn an_edit_an_older_ferry_left_with_the_prepared_files_is_given_back() {
    let attributes = "*.c ident\n";
    let main = "// $Id$\nint main;\n";
    let side = "// $Id$\nint side;\n";
    let files = |a: &'static str, code: &'static str| {
        [
            (".gitattributes", attributes),
            ("a", a),
            ("b", a),
            ("d/c", a),
            ("e", a),
            ("x.c", code),
        ]
    };
    for is_noted in [true, false] {
        let dir = two_branches(&files("main\n", main), &files("side\n", side));
        let root = dir.path();
        let repo = Repo::change(root).unwrap();
        CUT.with(|at| at.set(Some((Cut::AfterNote, 0))));
        repo.switch("side", NO_WORD).unwrap_err();
        drop(repo);
        // Where the older one had them.
        let (ready, new) = (root.join(".git/ferry/ready"), root.join(".git/ferry/new"));
        fs::rename(&ready, &new).unwrap();
        fs::rename(new.join("a"), root.join("a")).unwrap();
        write(&new, "a", "my edit\n");
        write(&new, "b", "sid");
        write(&new, "d/c", "");
        // Git fills in what stands for `$Id$`, so half of it is nowhere the
        // beginning of what a commit has.
        let code = read(&new, "x.c");
        assert!(code.contains("$Id: "));
        write(&new, "x.c", &code[..code.len() - 6]);
        let (branch, is) = if is_noted {
            ("side", "side\n")
        } else {
            fs::remove_file(root.join(".git/ferry/move.json")).unwrap();
            git(root, &["checkout", "-q", "--", "a"]);
            ("main", "main\n")
        };

        let repo = Repo::change(root).unwrap();
        assert_eq!(repo.branch_name().as_deref(), Some(branch));
        for file in ["a", "b", "d/c", "e"] {
            assert_eq!(read(root, file), is, "{file} {is_noted}");
        }
        assert_eq!(read(root, "a (kept by Ferry)"), "my edit\n");
        assert_eq!(read(root, "b (kept by Ferry)"), "sid");
        assert_eq!(read(root, "d/c (kept by Ferry)"), "");
        assert!(read(root, "x (kept by Ferry).c").starts_with("// $Id: "));
        // One that is whole, of a branch, is nobody's edit.
        assert_eq!(now_at(&repo).len(), 4);
        assert!(!new.exists() && !ready.exists());
        // None of what git has is changed.
        let status = git(root, &["status", "--porcelain"]);
        assert!(
            status.lines().all(|line| line.starts_with("??")),
            "{status}"
        );
    }
}

/// The note of a move that was cut off is there and cannot be read: nothing
/// is touched, or half a move would be committed. The same for the branch.
#[cfg(unix)]
#[test]
#[allow(clippy::print_stderr)]
fn a_note_that_cannot_be_read_stops_everything() {
    use std::os::unix::fs::PermissionsExt;
    let of = |mode| fs::Permissions::from_mode(mode);
    let kinds = ["damaged", "empty", "no permission", "the branch"];
    for kind in kinds {
        let main = [("a", "main\n"), ("b", "main\n")];
        let dir = two_branches(&main, &[("a", "side\n"), ("b", "side\n")]);
        let root = dir.path();
        let repo = Repo::change(root).unwrap();
        CUT.with(|at| at.set(Some((Cut::Between, 0))));
        repo.switch("side", NO_WORD).unwrap_err();
        drop(repo);
        write(root, ".git/ferry/moved-out/b", "my edit\n");
        let note = root.join(".git/ferry/move.json");
        let tip = root.join(".git/refs/heads/side");
        let text = fs::read_to_string(&note).unwrap();
        let shut = match kind {
            "damaged" => {
                fs::write(&note, &text[..text.len() / 2]).unwrap();
                None
            }
            "empty" => {
                fs::write(&note, "").unwrap();
                None
            }
            "no permission" => Some(&note),
            _ => Some(&tip),
        };
        if let Some(shut) = shut {
            fs::set_permissions(shut, of(0o000)).unwrap();
            if fs::read(shut).is_ok() {
                eprintln!("SKIPPED {kind}: this file system has no permissions");
                continue;
            }
        }
        for _ in 0..2 {
            let error = Repo::change(root).map(drop).unwrap_err();
            if shut.is_none() {
                assert_eq!(error.code(), Some("git.corrupt"), "{kind}");
            }
            assert!(note.exists(), "{kind}");
            assert_eq!(read(root, "a"), "side\n", "{kind}");
            assert_eq!(read(root, "b"), "main\n", "{kind}");
            assert!(root.join(".git/ferry/ready/b").exists(), "{kind}");
        }
        // It can be read again: the move ends, and the edit is there.
        if let Some(shut) = shut {
            fs::set_permissions(shut, of(0o644)).unwrap();
        } else {
            fs::write(&note, &text).unwrap();
        }
        let repo = Repo::change(root).unwrap();
        assert!(!note.exists(), "{kind}");
        assert_eq!(read(root, "b"), "my edit\n", "{kind}");
        assert_eq!(repo.branch_name().as_deref(), Some("main"), "{kind}");
        assert_eq!(read(root, "a"), "main\n", "{kind}");
    }
}

/// Ferry ends, is started again, and ends again while it recovers. Whatever
/// the two moments, no file is damaged, and an edit is there once.
/// `FERRY_GIT_ALL=1` tries every pair, which takes minutes.
#[test]
fn ending_twice_damages_nothing_and_keeps_an_edit() {
    let points = [
        (Cut::Preparing, 3),
        (Cut::AfterNote, 1),
        (Cut::Staged, 2),
        (Cut::Out, 3),
        (Cut::Looked, 2),
        (Cut::Between, 4),
        (Cut::BeforeLast, 1),
        (Cut::AfterIndex, 1),
        (Cut::AfterBranch, 1),
    ];
    let all = points.map(|(cut, times)| (0..times).map(move |n| (cut, n)));
    let all: Vec<(Cut, u32)> = all.into_iter().flatten().collect();
    let main = [("a", "main a\n"), ("b", "main b\n"), ("d/x", "main x\n")];
    let side = [("a", "side a\n"), ("b", "side b\n"), ("d", "side d\n")];
    let mut tried = 0;
    let made = two_branches(&main, &side);
    let step = if std::env::var_os("FERRY_GIT_ALL").is_some() {
        1
    } else {
        7
    };
    let mut pair = 0;
    for no_exchange in [false, true] {
        for first in &all {
            for second in &all {
                for edited in [None, Some("a"), Some("b")] {
                    pair += 1;
                    if !u32::is_multiple_of(pair, step) {
                        continue;
                    }
                    let dir = copied(made.path());
                    let root = dir.path();
                    NO_EXCHANGE.with(|on| on.set(no_exchange));
                    CUT.with(|at| at.set(Some(*first)));
                    let file = edited.map(|edited| root.join(edited));
                    if let Some(file) = file {
                        AT_CUT.with(|act| {
                            act.set(Some(Box::new(move || {
                                fs::write(file, "my edit\n").unwrap()
                            })));
                        });
                    }
                    let _ = Repo::change(root).unwrap().switch("side", NO_WORD);
                    AT_CUT.with(std::cell::Cell::take);
                    if CUT.with(std::cell::Cell::take).is_some() {
                        continue;
                    }
                    CUT.with(|at| at.set(Some(*second)));
                    let _ = Repo::change(root).map(drop);
                    CUT.with(std::cell::Cell::take);
                    let what = format!("{first:?} {second:?} {edited:?} {no_exchange}");
                    let repo = Repo::change(root).unwrap_or_else(|error| panic!("{what}: {error}"));
                    tried += 1;
                    let on = repo.branch_name().unwrap();
                    let whole = if on == "main" { &main[..] } else { &side[..] };
                    for (path, content) in whole {
                        if edited != Some(*path) {
                            assert_eq!(read(root, path), *content, "{what}");
                        }
                    }
                    let edits = files_with(root, "my edit");
                    assert_eq!(edits.len(), usize::from(edited.is_some()), "{what}");
                    let status = git(root, &["status", "--porcelain", "-uall"]);
                    for line in status.lines() {
                        assert!(line.starts_with([' ', '?']), "staged: {what}: {status}");
                        assert_eq!(edited, line.get(3..), "{what}: {status}");
                    }
                }
            }
        }
    }
    NO_EXCHANGE.with(|on| on.set(false));
    assert!(tried > 1000 / step, "only {tried} pairs were reached");
}

/// What the test below starts, to end it.
#[test]
fn a_process_to_end() {
    let Some(root) = std::env::var_os("FERRY_GIT_END") else {
        return;
    };
    let word = std::env::var("FERRY_GIT_END_HOW").unwrap();
    NO_EXCHANGE.with(|on| on.set(word.contains("apart")));
    let repo = Repo::change(Path::new(&root)).unwrap();
    if word.contains("switch") {
        let on_main = repo.branch_name().as_deref() == Some("main");
        let _ = repo.switch(if on_main { "side" } else { "main" }, NO_WORD);
    }
}

/// Ferry's process is ended for real, at random moments of a switch and
/// again of the recovery, while files are saved in place and by a rename.
/// The last save of each is there afterwards, and no other file is damaged.
/// `FERRY_GIT_ROUNDS` for more of them.
#[test]
#[allow(clippy::print_stderr)]
fn saves_are_kept_when_the_process_is_ended_again_and_again() {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    use std::time::{Duration, Instant};
    let rounds: u32 = std::env::var("FERRY_GIT_ROUNDS")
        .ok()
        .and_then(|rounds| rounds.parse().ok())
        .unwrap_or(12);
    let of = |branch: &str| -> Vec<(String, String)> {
        let text = |n| format!("{branch} {n}\n").repeat(if n % 4 == 0 { 4000 } else { 1 });
        (0..24).map(|n| (format!("f{n}"), text(n))).collect()
    };
    let (main, side) = (of("main"), of("side"));
    let borrowed = |all: &'_ [(String, String)]| -> Vec<(&'static str, &'static str)> {
        all.iter()
            .map(|(path, text)| (&*path.clone().leak(), &*text.clone().leak()))
            .collect()
    };
    let dir = two_branches(&borrowed(&main), &borrowed(&side));
    let root = dir.path();
    let start = |how: &str| {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "local_tests::a_process_to_end"])
            .env("FERRY_GIT_END", root)
            .env("FERRY_GIT_END_HOW", how)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap()
    };
    let began = Instant::now();
    start("switch").wait().unwrap();
    start("switch").wait().unwrap();
    let usual = began.elapsed() / 2;
    let hasher = RandomState::new();
    let part = |round: u32, what: u32| -> Duration {
        let dice = u32::try_from(hasher.hash_one((round, what)) % 1200).unwrap();
        usual * dice / 1000
    };
    let (mut lost, mut damaged, mut ended) = (Vec::new(), Vec::new(), 0);
    for round in 0..rounds {
        let way = if round % 4 > 1 { "apart" } else { "" };
        let at = Instant::now();
        let mut ferry = start(&format!("switch {way}"));
        let (saves, end) = (part(round, 0), part(round, 1));
        let save = |n: u32| {
            let text = format!("saved {round} {n}\n");
            let file = root.join(format!("f{n}"));
            if (round + n).is_multiple_of(2) {
                fs::write(file, &text).unwrap();
            } else {
                let beside = root.join(".git/beside");
                fs::write(&beside, &text).unwrap();
                fs::rename(beside, file).unwrap();
            }
            text
        };
        let sleep_until = |when: Duration| std::thread::sleep(when.saturating_sub(at.elapsed()));
        let mut saved = Vec::new();
        if saves < end {
            sleep_until(saves);
            saved.extend([1, 8, 23].map(save));
        }
        sleep_until(end);
        // A round in four is not ended.
        if round % 4 != 3 {
            let _ = ferry.kill();
            ended += 1;
        }
        ferry.wait().unwrap();
        if saves >= end {
            saved.extend([1, 8, 23].map(save));
        }
        for again in 0..2 {
            let mut ferry = start(way);
            std::thread::sleep(part(round, 2 + again));
            let _ = ferry.kill();
            ferry.wait().unwrap();
        }
        drop(Repo::change(root).unwrap());
        for text in &saved {
            if files_with(root, text).len() != 1 {
                lost.push((round, text.clone()));
            }
        }
        for ((path, main), (_, side)) in main.iter().zip(&side) {
            let now = read(root, path);
            if now != *main && now != *side && !saved.contains(&now) {
                damaged.push((round, path.clone(), now.len()));
            }
        }
        git(root, &["reset", "-q", "--hard"]);
        git(root, &["clean", "-fdq"]);
    }
    eprintln!("{rounds} rounds, {ended} ended in the switch, usual {usual:?}");
    assert!(
        lost.is_empty() && damaged.is_empty(),
        "lost {lost:?}, damaged {damaged:?}"
    );
}

/// Ferry ended, and both an edit in its own folder and a newer file in that
/// place are somebody's: neither replaces the other.
#[test]
fn an_edit_whose_place_is_taken_goes_beside_it() {
    let dir = two_branches(&[("notes.md", "main\n")], &[("notes.md", "side\n")]);
    let root = dir.path();
    write(root, ".git/ferry/moved-out/notes.md", "my edit\n");
    write(root, "notes.md", "a newer one\n");
    let repo = Repo::change(root).unwrap();
    assert_eq!(read(root, "notes.md"), "a newer one\n");
    assert_eq!(read(root, "notes (kept by Ferry).md"), "my edit\n");
    assert_eq!(now_at(&repo), ["notes (kept by Ferry).md"]);
    assert_eq!(repo.given_back()[0].path, "notes.md");
    assert_eq!(repo.gave_back(), 1);
    drop(repo);
    // And once more: the name beside is taken as well.
    write(root, ".git/ferry/moved-out/notes.md", "another edit\n");
    drop(Repo::change(root).unwrap());
    assert_eq!(read(root, "notes (kept by Ferry).md"), "my edit\n");
    assert_eq!(read(root, "notes (kept by Ferry) 2.md"), "another edit\n");
    // It is said until somebody has read it, and what came since stays.
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.gave_back(), 0);
    assert_eq!(now_at(&repo).len(), 2);
    repo.given_back_seen(&repo.given_back()[..1]).unwrap();
    drop(repo);
    let repo = Repo::open(root).unwrap();
    assert_eq!(now_at(&repo), ["notes (kept by Ferry) 2.md"]);
    // What a commit has needs no second copy.
    write(root, ".git/ferry/moved-out/notes.md", "main\n");
    drop(Repo::change(root).unwrap());
    assert_eq!(files_with(root, "main").len(), 0);
}

/// Everything goes back, so that the edit is one to the old commit: on the
/// new one it would take out what others changed in the same file.
#[test]
fn a_file_edited_after_the_cut_is_kept_and_everything_goes_back() {
    for cut in [(Cut::AfterNote, 0), (Cut::Between, 0), (Cut::Between, 2)] {
        let dir = two_branches(
            &[
                ("a", "main\n"),
                ("b", "main\n"),
                ("c", "main\n"),
                ("d", "d\n"),
            ],
            &[
                ("a", "side\n"),
                ("b", "side\n"),
                ("e/f", "side\n"),
                ("d", "d\n"),
            ],
        );
        let root = dir.path();
        let repo = Repo::change(root).unwrap();
        CUT.with(|at| at.set(Some(cut)));
        repo.switch("side", NO_WORD).unwrap_err();
        drop(repo);
        write(root, "b", "edited since\n");
        let repo = Repo::change(root).unwrap();
        assert_eq!(repo.branch_name().as_deref(), Some("main"));
        assert_eq!(read(root, "a"), "main\n");
        assert_eq!(read(root, "b"), "edited since\n");
        assert_eq!(read(root, "c"), "main\n");
        assert_eq!(git(root, &["status", "--porcelain"]), " M b", "{cut:?}");
        assert!(!root.join(".git/ferry/move.json").exists());
    }
}

/// The process ends while an edited file is out to be looked at.
#[test]
fn a_file_that_was_out_when_the_process_ended_comes_back() {
    let dir = two_branches(&[("a/gone", "main\n"), ("b", "main\n")], &[("b", "side\n")]);
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    CUT.with(|at| at.set(Some((Cut::Out, 0))));
    repo.switch("side", NO_WORD).unwrap_err();
    assert!(!root.join("a/gone").exists());
    // It was saved just before it was moved.
    write(root, ".git/ferry/moved-out/a/gone", "edited\n");
    drop(repo);
    let repo = Repo::change(root).unwrap();
    assert_eq!(read(root, "a/gone"), "edited\n");
    assert_eq!(repo.branch_name().as_deref(), Some("main"));
    assert_eq!(git(root, &["status", "--porcelain"]), " M a/gone");
    assert!(!root.join(".git/ferry/moved-out").exists());
}

/// A file of the user's that is what the other branch has, by chance.
#[test]
fn a_file_that_was_there_before_stays_when_everything_goes_back() {
    for cut in [false, true] {
        let dir = two_branches(
            &[("m", "main\n"), ("z", "main\n")],
            &[("a", "same\n"), ("m", "same\n"), ("z", "side\n")],
        );
        let root = dir.path();
        write(root, "a", "same\n");
        write(root, "m", "same\n");
        let repo = Repo::change(root).unwrap();
        if cut {
            CUT.with(|at| at.set(Some((Cut::Between, 1))));
        } else {
            MEANWHILE.with(|act| act.set(Some(|root| write(root, "z", "just saved\n"))));
        }
        repo.switch("side", NO_WORD).unwrap_err();
        drop(repo);
        write(root, "z", "just saved\n");
        Repo::change(root).unwrap();
        assert_eq!(read(root, "a"), "same\n");
        assert_eq!(read(root, "m"), "same\n");
        assert_eq!(read(root, "z"), "just saved\n");
        assert_eq!(git(root, &["branch", "--show-current"]), "main");
    }
}

/// The same with no cut: a file saved while the others are looked at.
#[test]
fn a_file_edited_during_the_look_is_kept_and_everything_goes_back() {
    let dir = two_branches(
        &[("a", "main\n"), ("b", "main\n")],
        &[("a", "side\n"), ("b", "side\n")],
    );
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    MEANWHILE.with(|act| act.set(Some(|root| write(root, "b", "just saved\n"))));
    let error = repo.switch("side", NO_WORD).unwrap_err();
    assert_eq!(error.code(), Some("git.switch.changes"));
    assert_eq!(repo.branch_name().as_deref(), Some("main"));
    assert_eq!(read(root, "a"), "main\n");
    assert_eq!(read(root, "b"), "just saved\n");
    assert_eq!(git(root, &["status", "--porcelain"]), " M b");
}

/// Another program saves the file at some moment of a switch, a later one
/// each time. Android's shared storage cannot make two files change
/// places, and a save between a look and a rename was lost there
/// (`FERRY_GIT_ROUNDS=2000` finds it).
#[test]
fn a_save_at_any_moment_of_a_switch_is_kept() {
    let rounds: u32 = std::env::var("FERRY_GIT_ROUNDS")
        .ok()
        .and_then(|rounds| rounds.parse().ok())
        .unwrap_or(40);
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    let began = std::time::Instant::now();
    Repo::change(root).unwrap().switch("side", NO_WORD).unwrap();
    Repo::change(root).unwrap().switch("main", NO_WORD).unwrap();
    let usual = began.elapsed() / 2;
    let mut lost = Vec::new();
    for round in 0..rounds {
        let saved = format!("saved {round}\n");
        let on = Repo::open(root).unwrap().branch_name().unwrap();
        let to = if on == "main" { "side" } else { "main" };
        NO_EXCHANGE.with(|off| off.set(round % 4 > 1));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(usual * (round * 7 % 100) / 100);
                // In place, or beside and then renamed over it.
                if round % 2 == 0 {
                    fs::write(root.join("a"), &saved).unwrap();
                } else {
                    let beside = root.join(".git/beside");
                    fs::write(&beside, &saved).unwrap();
                    fs::rename(&beside, root.join("a")).unwrap();
                }
            });
            let _ = Repo::change(root).unwrap().switch(to, NO_WORD);
        });
        if read(root, "a") != saved {
            lost.push(round);
        }
        git(root, &["checkout", "-q", "--", "a"]);
    }
    NO_EXCHANGE.with(|off| off.set(false));
    assert!(lost.is_empty(), "{} of {rounds}: {lost:?}", lost.len());
}

/// Another program opened a file before the switch and writes to it when it
/// has left already: one that was removed, and one that was replaced.
#[test]
fn a_file_written_to_after_it_was_taken_out_is_kept_and_everything_goes_back() {
    NO_EXCHANGE.with(|on| on.set(true));
    for late in ["gone", "replaced"] {
        let dir = two_branches(
            &[("a", "main\n"), ("gone", "main\n"), ("replaced", "main\n")],
            &[("a", "side\n"), ("replaced", "side\n")],
        );
        let root = dir.path();
        let open = fs::OpenOptions::new()
            .append(true)
            .open(root.join(late))
            .unwrap();
        OPEN.with(|file| file.replace(Some(open)));
        let error = Repo::change(root)
            .unwrap()
            .switch("side", NO_WORD)
            .unwrap_err();
        assert_eq!(error.code(), Some("git.switch.changes"), "{late}");
        assert_eq!(read(root, late), "main\nwritten late\n");
        assert_eq!(git(root, &["branch", "--show-current"]), "main");
        assert_eq!(git(root, &["status", "--porcelain"]), format!(" M {late}"));
        assert!(!root.join(".git/ferry/moved-out").exists());
    }
    NO_EXCHANGE.with(|on| on.set(false));
}

#[cfg(unix)]
#[test]
fn an_edit_that_cannot_be_read_after_the_cut_is_kept() {
    use std::os::unix::fs::PermissionsExt;
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    CUT.with(|at| at.set(Some((Cut::AfterNote, 0))));
    repo.switch("side", NO_WORD).unwrap_err();
    drop(repo);
    write(root, "a", "edited since\n");
    fs::set_permissions(root.join("a"), fs::Permissions::from_mode(0o000)).unwrap();
    let _ = Repo::change(root);
    fs::set_permissions(root.join("a"), fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(read(root, "a"), "edited since\n");
}

#[test]
fn what_got_in_the_way_after_the_cut_is_kept_and_the_move_still_ends() {
    let dir = two_branches(
        &[("a", "main\n"), ("b/c", "main\n"), ("d", "main\n")],
        &[("a", "main\n"), ("b", "side\n"), ("d", "side\n")],
    );
    let root = dir.path();
    let repo = Repo::change(root).unwrap();
    CUT.with(|at| at.set(Some((Cut::Between, 0))));
    repo.switch("side", NO_WORD).unwrap_err();
    drop(repo);
    // The folder that was to be a file has something new in it.
    write(root, "b/mine", "mine\n");
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.branch_name().as_deref(), Some("main"));
    assert_eq!(read(root, "b/mine"), "mine\n");
    assert_eq!(read(root, "b/c"), "main\n");
    assert_eq!(read(root, "d"), "main\n");
    assert_eq!(git(root, &["status", "--porcelain"]), "?? b/mine");
    assert!(!root.join(".git/ferry/move.json").exists());
}

#[test]
fn a_change_git_was_told_not_to_see_is_not_lost() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
        let root = dir.path();
        git(root, &["update-index", flag, "a"]);
        write(root, "a", "my edit\n");
        let error = Repo::change(root)
            .unwrap()
            .switch("side", NO_WORD)
            .unwrap_err();
        assert_eq!(error.code(), Some("git.switch.changes"), "{flag}");
        assert_eq!(read(root, "a"), "my edit\n");
    }
}

#[test]
fn what_is_only_staged_is_not_lost_by_a_switch() {
    let dir = two_branches(&[("a", "main\n"), ("b", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    write(root, "a", "staged only\n");
    git(root, &["add", "a"]);
    write(root, "a", "side\n");
    let switch = || Repo::change(root).unwrap().switch("side", NO_WORD);
    assert_eq!(switch().unwrap_err().code(), Some("git.switch.changes"));
    assert_eq!(git(root, &["show", ":a"]), "staged only");
    git(root, &["reset", "-q", "--hard"]);
    write(root, "b", "staged only\n");
    git(root, &["add", "b"]);
    fs::remove_file(root.join("b")).unwrap();
    assert_eq!(switch().unwrap_err().code(), Some("git.switch.changes"));
    assert_eq!(git(root, &["show", ":b"]), "staged only");
}

/// Where both spellings are files of their own, one of them the user's.
#[test]
fn a_new_file_with_another_spelling_is_not_written_over() {
    let dir = two_branches(&[("README", "one\n")], &[("Readme", "one\n")]);
    let root = dir.path();
    write(root, "Readme", "my own\n");
    if read(root, "README") == "my own\n" {
        #[allow(clippy::print_stderr)]
        let () = eprintln!("SKIPPED: this file system takes both spellings for one file");
        return;
    }
    let error = Repo::change(root)
        .unwrap()
        .switch("side", NO_WORD)
        .unwrap_err();
    assert_eq!(error.code(), Some("git.switch.changes"));
    assert_eq!(read(root, "Readme"), "my own\n");
}

#[test]
fn a_file_where_another_repository_was_is_not_written_over() {
    let dir = two_branches(&[("z", "z\n")], &[("z", "z\n"), ("lib", "side\n")]);
    let root = dir.path();
    let nowhere = "160000,1111111111111111111111111111111111111111,lib";
    git(root, &["update-index", "--add", "--cacheinfo", nowhere]);
    git(root, &["commit", "-qm", "a submodule"]);
    let _ = fs::remove_dir_all(root.join("lib"));
    write(root, "lib", "my file\n");
    Repo::change(root)
        .unwrap()
        .switch("side", NO_WORD)
        .unwrap_err();
    assert_eq!(read(root, "lib"), "my file\n");
}

/// A folder without files is nothing to git, so the file is gone.
#[test]
fn a_file_that_became_an_empty_folder_is_deleted() {
    let dir = two_branches(&[("a", "main\n"), ("b", "b\n")], &[("b", "b\n")]);
    let root = dir.path();
    fs::remove_file(root.join("a")).unwrap();
    fs::create_dir(root.join("a")).unwrap();
    let repo = Repo::change(root).unwrap();
    repo.switch("side", NO_WORD).unwrap();
    repo.switch("main", NO_WORD).unwrap();
    assert_eq!(read(root, "a"), "main\n");
    fs::remove_file(root.join("a")).unwrap();
    fs::create_dir(root.join("a")).unwrap();
    repo.stage(&[]).unwrap();
    repo.commit("words", Some(&me())).unwrap();
    assert_eq!(git(root, &["ls-files"]), "b");
    assert_eq!(repo.changes().unwrap(), []);
}

/// A link beside a folder that differs from it only in case: on some file
/// systems the folder's files would go where the link leads.
#[cfg(unix)]
#[test]
fn a_link_is_never_followed_out_of_the_folder() {
    for target in ["../..", "out", ".git"] {
        let dir = two_branches(&[("z", "z\n")], &[]);
        let root = dir.path();
        fs::create_dir(root.join("out")).unwrap();
        let raw = git2::Repository::open(root).unwrap();
        let odb = raw.odb().unwrap();
        let write_object = |kind, bytes: &[u8]| odb.write(kind, bytes).unwrap();
        let blob = write_object(git2::ObjectType::Blob, b"[evil]\n");
        let link = write_object(git2::ObjectType::Blob, target.as_bytes());
        let mut inner = b"100644 config\0".to_vec();
        inner.extend(blob.as_bytes());
        let inner = write_object(git2::ObjectType::Tree, &inner);
        let mut tree = b"120000 A\0".to_vec();
        tree.extend(link.as_bytes());
        tree.extend(b"40000 a\0");
        tree.extend(inner.as_bytes());
        let tree = write_object(git2::ObjectType::Tree, &tree).to_string();
        let commit = git(root, &["commit-tree", &tree, "-m", "bad"]);
        git(root, &["update-ref", "refs/heads/bad", &commit]);
        // Off Apple's systems the first opening adds core.protectHFS.
        Repo::change(root).unwrap();
        let config = read(root, ".git/config");
        let _ = Repo::change(root).unwrap().switch("bad", NO_WORD);
        assert_eq!(read(root, ".git/config"), config);
        assert!(!root.join("out/config").exists());
        assert!(!root.parent().unwrap().join("config").exists());
        Repo::change(root).unwrap();
    }
}

/// How long a commit takes with everything on the disk before it counts.
#[test]
#[ignore = "a measurement: run by hand with --ignored --nocapture"]
#[allow(clippy::print_stderr)]
fn measure_a_commit_of_a_thousand_files() {
    let dir = two_branches(&[("z", "z\n")], &[]);
    let root = dir.path();
    for n in 0..1000 {
        write(root, &format!("d{}/{n}.md", n % 20), &format!("note {n}\n"));
    }
    let repo = Repo::change(root).unwrap();
    let began = std::time::Instant::now();
    repo.stage(&[]).unwrap();
    repo.commit("words", Some(&me())).unwrap();
    eprintln!("a commit of 1000 files: {:?}", began.elapsed());
}

/// The queue and an ordinary sync write beside a file, then change places
/// (SPEC §6.6). A Sync in that moment sees no change of anybody's.
#[test]
fn a_file_ferry_is_replacing_is_neither_deleted_nor_new() {
    let dir = two_branches(&[("note.md", "mine\n"), ("gone", "gone\n")], &[]);
    let root = dir.path();
    fs::rename(root.join("note.md"), root.join(".note.md.~old-job12")).unwrap();
    write(root, ".note.md.~tmp-7", "half wri");
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.changes().unwrap(), []);
    assert_eq!(repo.marks("").unwrap(), []);
    assert_eq!(repo.has_work().ok(), Some(true), "a commit never pushed");
    fs::remove_file(root.join("gone")).unwrap();
    repo.stage(&[]).unwrap();
    assert_eq!(git(root, &["diff", "--cached", "--name-status"]), "D\tgone");
}

/// A commit from Linux can hold two files that are one name here.
#[test]
fn two_spellings_that_are_one_file_here_are_left_alone() {
    let dir = two_branches(&[("readme", "lower\n")], &[]);
    let root = dir.path();
    write(root, "blob", "upper\n");
    let blob = git(root, &["hash-object", "-w", "blob"]);
    fs::remove_file(root.join("blob")).unwrap();
    git(root, &["config", "core.ignorecase", "false"]);
    let entry = format!("100644,{blob},README");
    git(root, &["update-index", "--add", "--cacheinfo", &entry]);
    git(root, &["commit", "-qm", "both"]);
    git(root, &["config", "core.ignorecase", "true"]);
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.changes().unwrap(), []);
    write(root, "z", "new\n");
    repo.stage(&[]).unwrap();
    // The commit would hold only one of the two.
    let error = repo.commit("words", Some(&me())).unwrap_err();
    assert_eq!(error.code(), Some("git.names.same"));
    assert_eq!(git(root, &["log", "--format=%s"]), "both\nmain");
    // Nor is one of the two written over the other.
    drop(repo);
    git(root, &["branch", "both"]);
    git(root, &["reset", "-q", "--hard", "HEAD^"]);
    // Taking one away, git took the file of both.
    git(root, &["checkout", "-q", "--", "readme"]);
    let error = Repo::change(root)
        .unwrap()
        .switch("both", NO_WORD)
        .unwrap_err();
    assert_eq!(error.code(), Some("git.names.same"));
    assert_eq!(read(root, "readme"), "lower\n");
}

#[test]
fn a_damaged_branch_is_not_taken_for_an_empty_repository() {
    let dir = two_branches(&[("a", "main\n")], &[]);
    let root = dir.path();
    write(root, ".git/refs/heads/main", "");
    write(root, "a", "edit\n");
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.situation(), Situation::Other);
    repo.stage(&[]).unwrap_err();
    repo.commit("words", Some(&me())).unwrap_err();
    assert_eq!(read(root, "a"), "edit\n");
}

#[test]
fn a_repository_somebody_else_holds_is_left_alone() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    write(root, ".git/index.lock", "");
    assert_eq!(Repo::change(root).unwrap_err().code(), Some("git.busy"));
    assert!(root.join(".git/index.lock").exists());
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    let held = Repo::change(root).unwrap();
    assert_eq!(Repo::change(root).unwrap_err().code(), Some("git.busy"));
    drop(held);
    Repo::change(root).unwrap();
}

#[test]
fn stage_unstage_commit_and_status() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.situation(), Situation::NoCommits);
    write(root, "a", "one\n");
    write(root, "dir/b", "one\n");
    write(root, ".sync-trash/2026/x", "not part of the work\n");
    repo.stage(&all(&["dir"])).unwrap();
    let changes = repo.changes().unwrap();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(changes[0].untracked && changes[0].path == "a");
    assert_eq!(changes[1].staged, Some(ChangeKind::Added));
    repo.unstage(&[]).unwrap();
    assert!(
        repo.changes()
            .unwrap()
            .iter()
            .all(|change| change.staged.is_none())
    );
    assert_eq!(
        repo.commit("x", Some(&me())).unwrap_err().code(),
        Some("git.commit.nothing")
    );
    repo.stage(&[]).unwrap();
    assert_eq!(
        repo.commit("  ", Some(&me())).unwrap_err().code(),
        Some("git.commit.message")
    );
    assert_eq!(
        repo.commit("x", None).unwrap_err().code(),
        Some("git.identity.missing")
    );
    repo.commit("first\n\nmore", Some(&me())).unwrap();
    assert_eq!(repo.changes().unwrap(), []);
    fs::rename(root.join("a"), root.join("moved")).unwrap();
    repo.stage(&[]).unwrap();
    let changes = repo.changes().unwrap();
    assert_eq!(changes[0].staged, Some(ChangeKind::Renamed));
    assert_eq!(changes[0].old_path.as_deref(), Some("a"));
    repo.unstage(&[]).unwrap();
    fs::remove_file(root.join("dir/b")).unwrap();
    let kinds: BTreeMap<_, _> = repo
        .changes()
        .unwrap()
        .into_iter()
        .map(|change| (change.path, change.unstaged))
        .collect();
    assert_eq!(kinds["a"], Some(ChangeKind::Deleted));
    assert_eq!(kinds["dir/b"], Some(ChangeKind::Deleted));
    assert_eq!(kinds["moved"], Some(ChangeKind::Added));
}

#[test]
fn a_repository_inside_is_never_staged() {
    let dir = two_branches(&[("a", "main\n")], &[]);
    let root = dir.path();
    fs::create_dir(root.join("inner")).unwrap();
    git(&root.join("inner"), &["init", "-q", "-b", "main"]);
    write(root, "inner/x", "x\n");
    git(&root.join("inner"), &["add", "-A"]);
    git(&root.join("inner"), &["commit", "-qm", "inner"]);
    let repo = Repo::change(root).unwrap();
    assert_eq!(repo.changes().unwrap(), []);
    repo.stage(&[]).unwrap();
    assert_eq!(git(root, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn a_large_file_storage_file_is_refused() {
    let dir = two_branches(&[(".gitattributes", "*.psd filter=lfs -text\n")], &[]);
    let root = dir.path();
    write(root, "a.psd", "pixels\n");
    let repo = Repo::change(root).unwrap();
    let error = repo.stage(&[]).unwrap_err();
    assert_eq!(error.code(), Some("git.commit.lfs"));
    assert_eq!(git(root, &["diff", "--cached", "--name-only"]), "");
}

#[test]
fn what_is_discarded_can_come_back() {
    let dir = two_branches(
        &[("a", "one\r\ntwo\n"), ("b", "b\n"), ("gone", "gone\n")],
        &[],
    );
    let root = dir.path();
    git(root, &["config", "core.autocrlf", "input"]);
    write(root, "a", "edited\r\nmixed\n");
    write(root, "new/file", "new\n");
    write(root, "b", "staged\n");
    git(root, &["add", "b"]);
    fs::remove_file(root.join("gone")).unwrap();
    write(root, "untouched", "stays\n");
    let repo = Repo::change(root).unwrap();
    assert_eq!(
        repo.discard(&[], 1).unwrap_err().code(),
        Some("git.discard.nothing")
    );
    let paths = all(&["a", "b", "new", "gone"]);
    let preview = repo.discard_preview(&paths).unwrap();
    assert_eq!(preview.changed, ["a", "b"]);
    assert_eq!(preview.new_files, ["new/file"]);
    assert_eq!(preview.restored, ["gone"]);
    let kept = repo.discard(&paths, 1000).unwrap().unwrap();
    assert_eq!(kept.files, ["a", "b", "new/file"]);
    assert_eq!(git(root, &["status", "--porcelain"]), "?? untouched");
    assert!(!root.join("new").exists());
    assert_eq!(read(root, "gone"), "gone\n");
    // Something else is there by now; it is kept in its turn.
    write(root, "a", "later\n");
    let back = repo.restore_discarded(&kept.id, 2000).unwrap();
    assert_eq!(back.len(), 3);
    assert_eq!(read(root, "a"), "edited\r\nmixed\n");
    assert_eq!(read(root, "b"), "staged\n");
    assert_eq!(read(root, "new/file"), "new\n");
    let list = repo.discarded().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!((list[0].at_ms, list[0].files.clone()), (2000, all(&["a"])));
    git(root, &["gc", "-q", "--prune=now"]);
    repo.restore_discarded(&list[0].id, 3000).unwrap();
    assert_eq!(read(root, "a"), "later\n");
    repo.forget_discarded(2500).unwrap();
    assert_eq!(repo.discarded().unwrap().len(), 1);
    assert_eq!(
        repo.restore_discarded(&kept.id, 1).unwrap_err().code(),
        Some("git.discard.missing")
    );
}

/// Staged, then edited further: three versions, and only the last commit's
/// is kept by git.
#[test]
fn what_was_staged_comes_back_after_a_discard_too() {
    let dir = two_branches(&[("a", "main\n"), ("b", "main\n")], &[]);
    let root = dir.path();
    for path in ["a", "b"] {
        write(root, path, "staged\n");
        git(root, &["add", path]);
    }
    write(root, "a", "in the folder\n");
    fs::remove_file(root.join("b")).unwrap();
    let repo = Repo::change(root).unwrap();
    let kept = repo.discard(&all(&["a", "b"]), 1000).unwrap().unwrap();
    assert_eq!(kept.files, ["a", "b"]);
    assert_eq!(git(root, &["status", "--porcelain"]), "");
    let list = repo.discarded().unwrap();
    assert_eq!(list.len(), 2);
    repo.restore_discarded(&kept.id, 2000).unwrap();
    assert_eq!(read(root, "a"), "in the folder\n");
    assert_eq!(read(root, "b"), "staged\n");
    let other = list.iter().find(|other| other.id != kept.id).unwrap();
    assert_eq!(repo.restore_discarded(&other.id, 3000).unwrap(), ["a"]);
    assert_eq!(read(root, "a"), "staged\n");
}

/// Saved while the discard was under way: neither version is lost.
#[test]
fn an_edit_during_a_discard_or_a_restore_stays() {
    let dir = two_branches(&[("a", "main\n"), ("b", "main\n")], &[]);
    let root = dir.path();
    for path in ["a", "b", "new"] {
        write(root, path, "first\n");
    }
    let repo = Repo::change(root).unwrap();
    let again = |root: &Path| {
        write(root, "a", "again, longer\n");
        write(root, "new", "again, longer\n");
    };
    MEANWHILE.with(|act| act.set(Some(again)));
    let paths = all(&["a", "b", "new"]);
    let kept = repo.discard(&paths, 1000).unwrap().unwrap();
    assert_eq!(kept.files, ["a", "b", "new"]);
    assert_eq!(read(root, "a"), "again, longer\n");
    assert_eq!(read(root, "b"), "main\n");
    assert_eq!(read(root, "new"), "again, longer\n");
    MEANWHILE.with(|act| act.set(Some(|root| write(root, "b", "just saved\n"))));
    let written = repo.restore_discarded(&kept.id, 2000).unwrap();
    assert_eq!(written, ["a", "new"]);
    assert_eq!(read(root, "b"), "just saved\n");
    assert_eq!(read(root, "a"), "first\n");
}

#[cfg(unix)]
#[test]
fn a_discard_copes_with_folders_and_links() {
    let dir = two_branches(&[("a", "main\n"), ("k", "k\n")], &[]);
    let root = dir.path();
    fs::remove_file(root.join("a")).unwrap();
    write(root, "a/x", "mine\n");
    write(root, "k", "edit\n");
    let repo = Repo::change(root).unwrap();
    let kept = repo.discard(&all(&["a", "k"]), 1).unwrap().unwrap();
    assert_eq!(kept.files, ["k", "a/x"]);
    assert_eq!(git(root, &["status", "--porcelain"]), "");
    // Restored over a link: where that led is kept as well.
    fs::remove_file(root.join("k")).unwrap();
    std::os::unix::fs::symlink("only-i-know", root.join("k")).unwrap();
    let error = repo.restore_discarded(&kept.id, 2);
    assert!(error.is_err() || read(root, "k") == "edit\n");
    let link = repo
        .discarded()
        .unwrap()
        .into_iter()
        .find(|it| it.at_ms == 2);
    repo.restore_discarded(&link.unwrap().id, 3).unwrap();
    assert_eq!(
        fs::read_link(root.join("k")).unwrap(),
        Path::new("only-i-know")
    );
}

#[test]
fn branches_are_made_listed_and_named_well() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let repo = Repo::change(dir.path()).unwrap();
    for (name, code) in [
        ("side", "git.branch.exists"),
        ("SIDE", "git.branch.exists"),
        ("a..b", "git.branch.invalid"),
        ("", "git.branch.invalid"),
        ("-x", "git.branch.invalid"),
        ("HEAD", "git.branch.invalid"),
    ] {
        let error = repo.create_branch(name, None, false, NO_WORD).unwrap_err();
        assert_eq!(error.code(), Some(code), "{name}");
    }
    repo.create_branch("from-side", Some("side"), true, NO_WORD)
        .unwrap();
    assert_eq!(read(dir.path(), "a"), "side\n");
    let (branches, total) = repo.branches(0, 2).unwrap();
    assert_eq!((branches.len(), total), (2, 3));
    assert!(branches[0].is_current && branches[0].name == "from-side");
    assert_eq!(
        repo.switch("nowhere", NO_WORD).unwrap_err().code(),
        Some("git.branch.missing")
    );
}

#[test]
fn a_commit_on_no_branch_is_not_left_behind() {
    let dir = two_branches(&[("a", "main\n")], &[("a", "side\n")]);
    let root = dir.path();
    git(root, &["checkout", "-q", "--detach"]);
    Repo::change(root).unwrap().switch("side", NO_WORD).unwrap();
    git(root, &["checkout", "-q", "--detach"]);
    write(root, "a", "nowhere\n");
    git(root, &["commit", "-qam", "nowhere"]);
    let repo = Repo::change(root).unwrap();
    assert_eq!(
        repo.switch("main", NO_WORD).unwrap_err().code(),
        Some("git.state.detached")
    );
    // A branch made here holds it, and then it may be left.
    repo.create_branch("rescued", None, true, NO_WORD).unwrap();
    repo.switch("main", NO_WORD).unwrap();
}

#[test]
fn history_is_paged_and_filtered() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    let repo = Repo::open(root).unwrap();
    assert!(
        repo.history(None, None, None, 5)
            .unwrap()
            .commits
            .is_empty()
    );
    for n in 0..7 {
        write(
            root,
            if n % 2 == 0 { "even" } else { "odd/x" },
            &n.to_string(),
        );
        git(root, &["add", "-A"]);
        let date = format!("2026-01-01T00:00:0{n}Z");
        let output = Command::new("git")
            .current_dir(root)
            .args(["-c", "user.name=G", "-c", "user.email=g@example.invalid"])
            .args(["commit", "-qm", &format!("c{n}\n\nbody {n}")])
            .env("GIT_COMMITTER_DATE", &date)
            .env("GIT_AUTHOR_DATE", &date)
            .status()
            .unwrap();
        assert!(output.success());
    }
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = repo.history(None, None, after.as_deref(), 3).unwrap();
        seen.extend(page.commits.iter().map(|commit| commit.summary.clone()));
        // A commit made while somebody reads does not shift the pages.
        if after.is_none() {
            write(root, "late", "late");
            git(root, &["add", "-A"]);
            git(root, &["commit", "-qm", "late"]);
        }
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(seen, ["c6", "c5", "c4", "c3", "c2", "c1", "c0"]);
    let odd = repo.history(None, Some("odd"), None, 50).unwrap();
    let odd: Vec<_> = odd
        .commits
        .iter()
        .map(|commit| commit.summary.as_str())
        .collect();
    assert_eq!(odd, ["c5", "c3", "c1"]);
    let one = repo.commit_details("main~0").unwrap_err();
    assert_eq!(one.code(), Some("git.branch.missing"));
    let details = repo.commit_details("main").unwrap();
    assert_eq!((details.summary.as_str(), details.pushed), ("late", false));
}

#[test]
fn differences_are_lines_or_say_why_not() {
    let dir = two_branches(&[("a", "1\n2\n3\n"), ("old", "same content here\n")], &[]);
    let root = dir.path();
    write(root, "a", "1\ntwo\n3\n4\n");
    write(root, "new", "x\n");
    fs::write(root.join("bin"), [0, 1, 2, 0]).unwrap();
    write(root, "big", &"long line\n".repeat(200_000));
    let repo = Repo::change(root).unwrap();
    let (files, total) = repo.diff_files(&Scope::WorkingCopy).unwrap();
    assert_eq!(total, 4);
    let a = files.iter().find(|file| file.path == "a").unwrap();
    assert_eq!(
        (a.kind, a.added, a.removed),
        (ChangeKind::Modified, Some(2), Some(1))
    );
    let diff = repo.diff_file(&Scope::Unstaged, "a", 3).unwrap();
    assert_eq!(
        (diff.state, diff.added, diff.removed),
        (FileDiffState::Different, 2, 1)
    );
    let lines: Vec<_> = diff.hunks[0]
        .lines
        .iter()
        .map(|line| (line.kind, line.old, line.new, line.text.as_str()))
        .collect();
    assert_eq!(lines[1], (LineKind::Removed, Some(2), None, "2"));
    assert_eq!(lines[2], (LineKind::Added, None, Some(2), "two"));
    let state = |path| repo.diff_file(&Scope::WorkingCopy, path, 3).unwrap().state;
    assert_eq!(state("bin"), FileDiffState::NotText);
    assert_eq!(state("big"), FileDiffState::TooLarge);
    assert_eq!(state("old"), FileDiffState::Same);
    assert_eq!(
        repo.diff_file(&Scope::WorkingCopy, "new", 3).unwrap().added,
        1
    );
    fs::rename(root.join("old"), root.join("renamed")).unwrap();
    repo.stage(&all(&["old", "renamed", "a"])).unwrap();
    let id = repo.commit("two", Some(&me())).unwrap().to_string();
    let (files, _) = repo.diff_files(&Scope::Commit(id.clone())).unwrap();
    let renamed = files.iter().find(|file| file.path == "renamed").unwrap();
    assert_eq!(renamed.old_path.as_deref(), Some("old"));
    assert_eq!(repo.diff_file(&Scope::Commit(id), "a", 3).unwrap().added, 2);
    let first = git(root, &["rev-parse", "main~1"]);
    assert_eq!(repo.diff_files(&Scope::Commit(first)).unwrap().1, 2);
}

#[test]
fn what_is_not_an_ordinary_repository_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let code = |path: &Path| Repo::open(path).unwrap_err().code().unwrap();
    assert_eq!(code(root), "git.open.not-a-repository");
    assert_eq!(code(&root.join("nowhere")), "git.repo.missing");
    git(root, &["init", "-q", "--bare", "bare.git"]);
    assert_eq!(code(&root.join("bare.git")), "git.open.not-a-repository");
    git(root, &["init", "-q", "-b", "main", "a"]);
    git(root, &["init", "-q", "-b", "main", "victim"]);
    let a = root.join("a");
    git(&a, &["commit", "-q", "--allow-empty", "-m", "x"]);
    git(&a, &["worktree", "add", "-q", "../linked"]);
    assert_eq!(code(&root.join("linked")), "git.open.unsupported");
    // A folder inside a repository is not one.
    fs::create_dir(a.join("inside")).unwrap();
    assert_eq!(code(&a.join("inside")), "git.open.not-a-repository");
    let victim = root.join("victim");
    git(&a, &["config", "core.worktree", victim.to_str().unwrap()]);
    assert_eq!(code(&a), "git.open.unsupported");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, ..ProptestConfig::default() })]

    /// Whatever two branches hold, and wherever the move is cut off, it
    /// ends where `git switch` would, with an unrelated edit kept.
    #[test]
    fn a_switch_ends_where_gits_does(
        main in prop::collection::btree_map("[ab](/[ab]){0,2}", "[xy]{0,2}", 0..5),
        side in prop::collection::btree_map("[ab](/[ab]){0,2}", "[xy]{0,2}", 0..5),
        cut in prop::option::of(0u32..8),
    ) {
        // A path cannot be a file and a folder at once.
        let sane = |files: &BTreeMap<String, String>| -> Vec<(String, String)> {
            files
                .iter()
                .filter(|(path, _)| !files.keys().any(|other| other.starts_with(&format!("{path}/"))))
                .map(|(path, text)| (path.clone(), text.clone()))
                .collect()
        };
        let (main, side) = (sane(&main), sane(&side));
        let as_str = |files: &[(String, String)]| -> Vec<(String, String)> { files.to_vec() };
        let main = as_str(&main);
        let side = as_str(&side);
        let borrow = |files: &'_ [(String, String)]| -> Vec<(&'static str, &'static str)> {
            files
                .iter()
                .map(|(path, text)| (&*path.clone().leak(), &*text.clone().leak()))
                .collect()
        };
        let dir = two_branches(&borrow(&main), &borrow(&side));
        let root = dir.path();
        write(root, "unrelated", "mine\n");
        let repo = Repo::change(root).unwrap();
        CUT.with(|at| at.set(cut.map(|n| (Cut::Between, n))));
        let went = repo.switch("side", NO_WORD);
        CUT.with(|at| at.set(None));
        drop(repo);
        if went.is_err() {
            Repo::change(root).unwrap();
        }
        prop_assert_eq!(git(root, &["status", "--porcelain"]), "?? unrelated");
        prop_assert_eq!(git(root, &["symbolic-ref", "HEAD"]), "refs/heads/side");
        for (path, text) in &side {
            prop_assert_eq!(&read(root, path), text);
        }
    }
}

/// Commits made by a program have the same second often.
#[test]
fn a_commit_comes_before_its_parents_when_both_have_the_same_second() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    let mut wanted = Vec::new();
    for n in 0..8 {
        let summary = format!("commit {n}");
        let done = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=Git",
                "-c",
                "user.email=git@example.invalid",
            ])
            .args(["commit", "-q", "--allow-empty", "-m", &summary])
            .env("GIT_AUTHOR_DATE", "1767000000 +0000")
            .env("GIT_COMMITTER_DATE", "1767000000 +0000")
            .status()
            .unwrap();
        assert!(done.success());
        wanted.insert(0, summary);
    }
    let shown: Vec<String> = Repo::open(root)
        .unwrap()
        .history(None, None, None, 100)
        .unwrap()
        .commits
        .into_iter()
        .map(|commit| commit.summary)
        .collect();
    assert_eq!(shown, wanted);
}

/// The window that is left: between the last look at a file and its removal.
#[test]
#[ignore = "a measurement: run by hand with --ignored --nocapture"]
#[allow(clippy::print_stdout)]
fn measure_the_window_after_the_last_look() {
    let dir = tempfile::tempdir().unwrap();
    let mut took = Vec::new();
    for n in 0..2000 {
        let file = dir.path().join(format!("file-{n}"));
        fs::write(&file, "text\n").unwrap();
        let began = std::time::Instant::now();
        assert!(crate::spot::stamp(&file).is_some());
        fs::remove_file(&file).unwrap();
        took.push(began.elapsed());
    }
    took.sort_unstable();
    println!(
        "median {:?}, 99 in 100 under {:?}, longest {:?}",
        took[1000], took[1980], took[1999]
    );
}
