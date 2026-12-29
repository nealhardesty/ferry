//! The Sync button under random use: two devices edit, commit and push,
//! one of them Ferry in a process of its own that is killed at random
//! moments, the other `git` itself.
//!
//! After every step:
//!
//! * the server's branch holds everything it held before: its history was
//!   added to, never replaced;
//! * every version of a file that was in Ferry's folder before a sync is
//!   still in the folder, or in a commit that a branch holds;
//! * git finds the repository whole.
//!
//! All the while a third program saves files in Ferry's folder. Names
//! change their case, a branch is made that follows another name, and one
//! that belongs to a second remote: what is on those is never on `main`,
//! and nothing is ever sent to the second remote.
//!
//! At the end both devices sync until quiet and have the same files.
//!
//! `FERRY_GIT_SCENARIOS` sets how many, `FERRY_GIT_SEED` runs one again.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ferry_git::{Address, Net, Outcome, Repo};
use support::{Server, git, request, run};
use tokio_util::sync::CancellationToken;

/// A small generator, so that a run can be had again from its seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % sides
    }
}

/// One sync in this process. The scenario starts the test program again
/// with these set, so that it can be killed.
#[test]
fn worker() {
    let (Ok(root), Ok(url)) = (
        std::env::var("FERRY_GIT_WORKER_ROOT"),
        std::env::var("FERRY_GIT_WORKER_URL"),
    ) else {
        return;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let net = Net::new(
        Address::parse(&url).unwrap().address,
        None,
        None,
        runtime.handle().clone(),
        CancellationToken::new(),
        Arc::new(|_| {}),
    )
    .unwrap();
    let changing = Repo::change(Path::new(&root)).unwrap();
    // What a person does: sync; take the way out of a conflict; go back to
    // `main`, also from where a run that was killed had got to. While
    // another program saves files, some of it is refused and tried again.
    let again = |error: ferry_git::Error| {
        let code = error.code().unwrap_or("network").to_owned();
        assert!(
            [
                "git.pull.changes",
                "git.push.behind",
                "git.switch.changes",
                "git.remote.other",
                // It became shorter while it was read.
                "git.commit.unreadable"
            ]
            .contains(&code.as_str()),
            "{error:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
        code
    };
    let nothing = |_, _| {};
    for n in 0..200 {
        let on_main = changing.branch_name().as_deref() == Some("main");
        match changing.sync(&net, &request()) {
            Ok(report) if report.outcome() == Outcome::Conflict => {
                let name = std::env::var("FERRY_GIT_WORKER_EXIT").unwrap();
                if let Err(error) =
                    changing.push_to_new_branch(&net, &format!("{name}-{n}"), &request())
                {
                    again(error);
                    continue;
                }
            }
            Ok(_) if on_main => return,
            Ok(_) => {}
            Err(error) => {
                if again(error) != "git.remote.other" {
                    continue;
                }
                // It stays on the device: committed, and left.
                changing.stage(&[]).unwrap();
                if let Err(error) = changing.commit("for the fork", request().identity.as_ref()) {
                    assert_eq!(error.code(), Some("git.commit.nothing"));
                }
            }
        }
        if let Err(error) = changing.switch("main", &nothing) {
            again(error);
        }
    }
    panic!("it never came to rest");
}

/// Every file of a working copy.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, folder: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().unwrap() == ".git" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let name = path.strip_prefix(root).unwrap();
                files.insert(name.to_str().unwrap().to_owned(), fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found);
    found
}

/// The spelling a name has on the disk, if it is there in any.
fn spelled(root: &Path, name: &str) -> String {
    let (folder, file) = name.rsplit_once('/').map_or(("", name), |(a, b)| (a, b));
    let known = fs::read_dir(root.join(folder)).ok().and_then(|entries| {
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .find(|other| other.eq_ignore_ascii_case(file))
    });
    match (known, folder) {
        (None, _) => name.to_owned(),
        (Some(known), "") => known,
        (Some(known), folder) => format!("{folder}/{known}"),
    }
}

/// Changes something. `side` keeps the two devices mostly apart; now and
/// then both touch the same file, a file takes a folder's place, or a name
/// changes its case.
fn edit(dice: &mut Dice, root: &Path, side: &str, step: u32) {
    for n in 0..=dice.roll(3) {
        let name = match dice.roll(12) {
            0 => "shared.txt".to_owned(),
            1 | 2 => format!("{side}/deep/{}.txt", dice.roll(3)),
            3 => format!("{side}/deep"),
            4 => {
                let old = spelled(root, &format!("{side}-{}.txt", dice.roll(4)));
                let new = if old.starts_with(side) {
                    old.to_uppercase()
                } else {
                    old.to_lowercase()
                };
                // git does not notice by itself where case is ignored.
                let _ = run(root, &["mv", &old, &new]);
                continue;
            }
            _ => spelled(root, &format!("{side}-{}.txt", dice.roll(4))),
        };
        let path = root.join(&name);
        if dice.roll(4) == 0 {
            if path.is_dir() {
                fs::remove_dir_all(&path).unwrap();
            } else {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        if path.is_dir() {
            fs::remove_dir_all(&path).unwrap();
        }
        let parent = path.parent().unwrap();
        if parent.is_file() {
            fs::remove_file(parent).unwrap();
        }
        fs::create_dir_all(parent).unwrap();
        fs::write(
            &path,
            format!("{side} {step} {n}\n{}\n", dice.roll(u64::MAX)),
        )
        .unwrap();
    }
}

/// Another program, saving files while a sync is under way. Returns the
/// last content it gave each.
fn meddle(seed: u64, root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut dice = Dice(seed);
    let mut saved = BTreeMap::new();
    for n in 0..dice.roll(12) {
        std::thread::sleep(Duration::from_millis(dice.roll(60)));
        // Some it alone knows, and some the devices change too.
        let name = match dice.roll(6) {
            0 => "shared.txt".to_owned(),
            1 => "desk-0.txt".to_owned(),
            2 => "notes.txt".to_owned(),
            other => format!("phone-{}.txt", other % 4),
        };
        let name = spelled(root, &name);
        let content = format!("meddled {n} {}\n", dice.roll(u64::MAX)).into_bytes();
        let path = root.join(&name);
        // In place, or beside and then renamed over it, as editors do.
        let done = if dice.roll(2) == 0 {
            fs::write(&path, &content)
        } else {
            let beside = root.join(".git").join("meddler");
            fs::write(&beside, &content).and_then(|()| fs::rename(&beside, &path))
        };
        if done.is_ok() {
            saved.insert(name.to_lowercase(), content);
        }
    }
    saved
}

struct Devices {
    server: Server,
    phone: PathBuf,
    desk: PathBuf,
    /// The server's branch, as last seen.
    tip: String,
    /// How long a sync takes when nobody kills it.
    usual: Duration,
    kills: u32,
    /// The second remote, which is never to hear of anything.
    fork: PathBuf,
}

impl Devices {
    /// Ferry syncs. `kill`: after this long, whatever it is doing.
    /// `meddler`: the seed of the program that saves files meanwhile.
    fn phone_syncs(&mut self, step: u32, kill: Option<Duration>, meddler: Option<u64>) {
        let before = files(&self.phone);
        let began = Instant::now();
        let mut worker = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "worker", "--nocapture"])
            .env("FERRY_GIT_WORKER_ROOT", &self.phone)
            .env("FERRY_GIT_WORKER_URL", self.server.url())
            .env("FERRY_GIT_WORKER_EXIT", format!("away-{step}"))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let meddler = meddler.map(|seed| {
            let phone = self.phone.clone();
            std::thread::spawn(move || meddle(seed, &phone))
        });
        if let Some(kill) = kill {
            std::thread::sleep(kill);
            // SIGKILL: no handler, no destructor.
            let _ = worker.kill();
        }
        let output = worker.wait_with_output().unwrap();
        let saved = meddler.map(|it| it.join().unwrap()).unwrap_or_default();
        if kill.is_none() {
            assert!(
                output.status.success(),
                "step {step}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            self.usual = began.elapsed();
        } else if !output.status.success() {
            self.kills += 1;
        }
        // What the other program wrote over is its own doing.
        let before = before
            .into_iter()
            .filter(|(path, _)| !saved.contains_key(&path.to_lowercase()))
            .chain(saved.clone())
            .collect();
        self.check(step, &before);
    }

    fn check(&mut self, step: u32, before: &BTreeMap<String, Vec<u8>>) {
        // A push the server is still working on after its client is gone.
        let bare = self.server.bare();
        let tip = git(&bare, &["rev-parse", "main"]);
        assert!(
            run(&bare, &["merge-base", "--is-ancestor", &self.tip, &tip])
                .status
                .success(),
            "step {step}: the server's history was replaced"
        );
        self.tip = tip;
        assert_eq!(git(&self.fork, &["branch"]), "", "step {step}: the fork");
        let on_server = git(&bare, &["ls-tree", "-r", "--name-only", "main"]);
        assert!(!on_server.contains("aside-"), "step {step}: {on_server}");
        let now = files(&self.phone);
        for (path, content) in before {
            if now.values().any(|now| now == content) {
                continue;
            }
            let id = git_hash(&self.phone, content);
            let held = git(
                &self.phone,
                &[
                    "log",
                    "--all",
                    "--format=",
                    "--raw",
                    "--no-abbrev",
                    "--find-object",
                    &id,
                ],
            )
            .contains(&id);
            assert!(held, "step {step}: a version of {path} is gone");
        }
        // A process that was killed leaves its lock on a reference, which
        // git takes for a bad one. The next holder removes it.
        let whole = run(&self.phone, &["fsck", "--no-dangling", "--no-progress"]);
        let trouble: Vec<String> = String::from_utf8_lossy(&whole.stderr)
            .lines()
            .filter(|line| !line.is_empty() && !line.contains(".lock: badRefContent"))
            .map(str::to_owned)
            .collect();
        assert!(trouble.is_empty(), "step {step}: {trouble:?}");
    }

    /// The other device commits, and pulls and pushes as people do.
    fn desk_pushes(&mut self) {
        git(&self.desk, &["add", "-A"]);
        let _ = run(&self.desk, &["commit", "-qm", "desk"]);
        if run(&self.desk, &["pull", "-q", "--rebase"])
            .status
            .success()
        {
            let _ = run(&self.desk, &["push", "-q"]);
        } else {
            let _ = run(&self.desk, &["rebase", "--abort"]);
            git(&self.desk, &["reset", "-q", "--hard", "origin/main"]);
        }
        self.tip = git(&self.server.bare(), &["rev-parse", "main"]);
    }
}

fn git_hash(root: &Path, content: &[u8]) -> String {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), content).unwrap();
    git(root, &["hash-object", file.path().to_str().unwrap()])
}

fn play(seed: u64) -> u32 {
    eprintln!("scenario FERRY_GIT_SEED={seed}");
    let mut dice = Dice(seed);
    let server = Server::start(false);
    server.seed(&[
        ("shared.txt", "start\n"),
        ("phone-0.txt", "start\n"),
        ("desk-0.txt", "start\n"),
    ]);
    let phone = server.cloned("phone").root().to_owned();
    let fork = server.create("fork.git");
    let address = server.url().replace("notes.git", "fork.git");
    git(&phone, &["remote", "add", "fork", &address]);
    git(
        server.dir.path(),
        &["clone", "-q", server.bare().to_str().unwrap(), "desk"],
    );
    let desk = server.dir.path().join("desk");
    let tip = git(&server.bare(), &["rev-parse", "main"]);
    let mut devices = Devices {
        server,
        phone,
        desk,
        tip,
        usual: Duration::from_millis(400),
        kills: 0,
        fork,
    };
    for step in 0..14 {
        if dice.roll(3) > 0 {
            let phone = devices.phone.clone();
            edit(&mut dice, &phone, "phone", step);
            // On a branch of its own, made the way that is easily pushed
            // to the wrong place.
            let aside = format!("aside-{step}");
            let made = match dice.roll(8) {
                0 => run(&phone, &["checkout", "-qb", &aside, "origin/main"]),
                1 => run(&phone, &["checkout", "-qb", &aside]),
                _ => run(&phone, &["status"]),
            };
            let on = git(&phone, &["branch", "--show-current"]);
            if made.status.success() && on == aside {
                fs::write(phone.join(format!("{aside}.txt")), format!("{aside}\n")).unwrap();
                if run(&phone, &["config", &format!("branch.{aside}.merge")])
                    .status
                    .success()
                {
                    assert_eq!(
                        git(&phone, &["config", &format!("branch.{aside}.merge")]),
                        "refs/heads/main"
                    );
                } else {
                    let of = format!("branch.{aside}.remote");
                    git(&phone, &["config", &of, "fork"]);
                }
            }
        }
        if dice.roll(3) > 0 {
            let desk = devices.desk.clone();
            edit(&mut dice, &desk, "desk", step);
            devices.desk_pushes();
        }
        let kill = (dice.roll(3) > 0).then(|| {
            let most = u64::try_from(devices.usual.as_millis()).unwrap().max(50);
            Duration::from_millis(dice.roll(most))
        });
        let meddler = (dice.roll(2) == 0).then(|| dice.roll(u64::MAX));
        devices.phone_syncs(step, kill, meddler);
    }
    // Nobody is killed any more: everything settles.
    devices.phone_syncs(100, None, None);
    devices.desk_pushes();
    devices.phone_syncs(101, None, None);
    let state = git(
        &devices.phone,
        &["log", "--all", "--oneline", "--graph", "--decorate"],
    );
    let branch = git(&devices.phone, &["branch", "--show-current"]);
    assert_eq!(branch, "main", "{state}");
    // Which spelling of a name is on the disk is each device's own where
    // case is ignored.
    let same = |root: &Path| -> BTreeMap<String, Vec<u8>> {
        files(root)
            .into_iter()
            .map(|(path, content)| (path.to_lowercase(), content))
            .collect()
    };
    assert_eq!(same(&devices.phone), same(&devices.desk));
    assert_eq!(git(&devices.phone, &["status", "--porcelain"]), "");
    assert_eq!(
        git(&devices.phone, &["rev-parse", "HEAD"]),
        git(&devices.server.bare(), &["rev-parse", "main"])
    );
    assert!(!devices.phone.join(".git/ferry/running").exists());
    git(&devices.phone, &["fsck", "--no-dangling", "--no-progress"]);
    devices.kills
}

#[test]
fn nothing_is_lost_whatever_happens() {
    if let Ok(seed) = std::env::var("FERRY_GIT_SEED") {
        play(seed.parse().unwrap());
        return;
    }
    let count: u64 = std::env::var("FERRY_GIT_SCENARIOS")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(4);
    let first = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_micros(),
    )
    .unwrap();
    let kills: u32 = (0..count).map(|n| play(first + n)).sum();
    eprintln!("{count} scenarios, {kills} syncs killed");
}
