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
    // `main`, also from where a run that was killed had got to.
    for n in 0.. {
        let report = changing.sync(&net, &request()).unwrap();
        if report.outcome() == Outcome::Conflict {
            let name = std::env::var("FERRY_GIT_WORKER_EXIT").unwrap();
            changing
                .push_to_new_branch(&net, &format!("{name}-{n}"), &request())
                .unwrap();
        } else if changing.branch_name().as_deref() == Some("main") {
            break;
        }
        changing.switch("main", &|_, _| {}).unwrap();
    }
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

/// Changes something. `side` keeps the two devices mostly apart; now and
/// then both touch the same file, or a file takes a folder's place.
fn edit(dice: &mut Dice, root: &Path, side: &str, step: u32) {
    for n in 0..=dice.roll(3) {
        let name = match dice.roll(12) {
            0 => "shared.txt".to_owned(),
            1 | 2 => format!("{side}/deep/{}.txt", dice.roll(3)),
            3 => format!("{side}/deep"),
            _ => format!("{side}-{}.txt", dice.roll(4)),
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

struct Devices {
    server: Server,
    phone: PathBuf,
    desk: PathBuf,
    /// The server's branch, as last seen.
    tip: String,
    /// How long a sync takes when nobody kills it.
    usual: Duration,
    kills: u32,
}

impl Devices {
    /// Ferry syncs. `kill`: after this long, whatever it is doing.
    fn phone_syncs(&mut self, step: u32, kill: Option<Duration>) {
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
        if let Some(kill) = kill {
            std::thread::sleep(kill);
            // SIGKILL: no handler, no destructor.
            let _ = worker.kill();
        }
        let output = worker.wait_with_output().unwrap();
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
        let now = files(&self.phone);
        for (path, content) in before {
            if now.get(path) == Some(content) {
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
    };
    for step in 0..14 {
        if dice.roll(3) > 0 {
            let phone = devices.phone.clone();
            edit(&mut dice, &phone, "phone", step);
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
        devices.phone_syncs(step, kill);
    }
    // Nobody is killed any more: everything settles.
    devices.phone_syncs(100, None);
    devices.desk_pushes();
    devices.phone_syncs(101, None);
    let state = git(
        &devices.phone,
        &["log", "--all", "--oneline", "--graph", "--decorate"],
    );
    let branch = git(&devices.phone, &["branch", "--show-current"]);
    assert_eq!(branch, "main", "{state}");
    assert_eq!(files(&devices.phone), files(&devices.desk));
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
