//! Against a real server over HTTPS, with a certificate it signed itself:
//! `make git-stores-up`, then `make test-git`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use ferry_git::{Address, CloneOptions, Credentials, Identity, Net, Outcome, Repo, SyncRequest};
use ferry_store::Reason;
use ferry_store::backend::net::fetch_certificate;
use tokio_util::sync::CancellationToken;

struct Bench {
    url: String,
    user: String,
    token: String,
    pin: String,
    runtime: tokio::runtime::Runtime,
    dir: tempfile::TempDir,
}

impl Bench {
    fn new(repo: &str) -> Self {
        let setting = |name: &str| {
            std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set: use make test-git"))
        };
        let (base, user, token) = (
            setting("FERRY_TEST_GIT_URL"),
            setting("FERRY_TEST_GIT_USER"),
            setting("FERRY_TEST_GIT_TOKEN"),
        );
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let name = format!("{repo}-{}", std::process::id());
        let pin = runtime.block_on(async {
            let made = reqwest::Client::builder()
                .danger_accept_invalid_certs(true)
                .build()
                .unwrap()
                .post(format!("{base}/api/v1/user/repos"))
                .header("authorization", format!("token {token}"))
                .header("content-type", "application/json")
                .body(format!(
                    r#"{{"name":"{name}","private":true,"auto_init":true,"default_branch":"main"}}"#
                ))
                .send()
                .await
                .unwrap();
            assert_eq!(made.status().as_u16(), 201);
            let seen = fetch_certificate(&base).await.unwrap();
            seen.fingerprint.to_string()
        });
        Self {
            url: format!("{base}/{user}/{name}.git"),
            user,
            token,
            pin,
            runtime,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn net(&self, token: Option<&str>, pin: Option<&str>) -> Net {
        Net::new(
            Address::parse(&self.url).unwrap().address,
            token.map(|token| Credentials::new(&self.user, token)),
            pin,
            self.runtime.handle().clone(),
            CancellationToken::new(),
            Arc::new(|_| {}),
        )
        .unwrap()
    }

    fn signed_in(&self) -> Net {
        self.net(Some(&self.token), Some(&self.pin))
    }

    fn clone(&self, name: &str, options: &CloneOptions) -> std::path::PathBuf {
        let path = self.dir.path().join(name);
        ferry_git::clone(&self.signed_in(), &path, options).unwrap();
        path
    }

    /// The server's branches, as git sees them.
    fn heads(&self) -> String {
        let output = Command::new("git")
            .current_dir(self.dir.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["-c", "http.sslVerify=false"])
            .arg("ls-remote")
            .arg(self.url.replace(
                "https://",
                &format!("https://{}:{}@", self.user, self.token),
            ))
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    }
}

fn request() -> SyncRequest {
    SyncRequest {
        identity: Some(Identity {
            name: "Anna".into(),
            email: "anna@example.invalid".into(),
        }),
        message: Arc::new(|files| format!("{files} files")),
    }
}

fn sync(bench: &Bench, folder: &Path) -> ferry_git::Report {
    Repo::change(folder)
        .unwrap()
        .sync(&bench.signed_in(), &request())
        .unwrap()
}

#[test]
#[ignore = "needs the git server: make git-stores-up, make test-git"]
fn only_the_pinned_certificate_and_the_right_token_get_in() {
    let bench = Bench::new("trust");
    let error = bench.net(Some(&bench.token), None).test().unwrap_err();
    let untrusted = |error: &ferry_git::Error| {
        matches!(error, ferry_git::Error::Net(error)
            if error.reason() == Some(Reason::UntrustedCertificate))
    };
    assert!(untrusted(&error), "{error:?}");
    let other = "00".repeat(32);
    let error = bench
        .net(Some(&bench.token), Some(&other))
        .test()
        .unwrap_err();
    assert!(untrusted(&error), "{error:?}");
    let error = bench
        .net(Some("wrong"), Some(&bench.pin))
        .test()
        .unwrap_err();
    assert_eq!(error.code(), Some("git.auth"), "{error:?}");
    let error = bench.net(None, Some(&bench.pin)).test().unwrap_err();
    assert_eq!(error.code(), Some("git.auth"), "{error:?}");
    assert_eq!(bench.signed_in().test().unwrap(), ["main"]);
}

#[test]
#[ignore = "needs the git server: make git-stores-up, make test-git"]
fn two_devices_sync_conflict_and_leave_by_a_branch() {
    let bench = Bench::new("sync");
    let one = bench.clone("one", &CloneOptions::default());
    let two = bench.clone("two", &CloneOptions::default());
    std::fs::write(one.join("a.txt"), "one\n").unwrap();
    assert_eq!(sync(&bench, &one).pushed, 1);
    std::fs::write(two.join("b.txt"), "two\n").unwrap();
    let report = sync(&bench, &two);
    assert_eq!((report.pulled, report.pushed), (1, 1));
    assert_eq!(std::fs::read_to_string(two.join("a.txt")).unwrap(), "one\n");
    // More than a megabyte goes out in chunks.
    let noise: Vec<u8> = (0..3_000_000_u32)
        .map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes()[3])
        .collect();
    std::fs::write(two.join("large"), &noise).unwrap();
    assert_eq!(sync(&bench, &two).pushed, 1);
    assert_eq!(sync(&bench, &one).pulled, 2);
    assert_eq!(std::fs::read(one.join("large")).unwrap(), noise);
    // Both change the same line.
    std::fs::write(one.join("a.txt"), "first\n").unwrap();
    std::fs::write(two.join("a.txt"), "second\n").unwrap();
    sync(&bench, &one);
    let before = bench.heads();
    assert_eq!(sync(&bench, &two).outcome(), Outcome::Conflict);
    assert_eq!(bench.heads(), before);
    Repo::change(&two)
        .unwrap()
        .push_to_new_branch(&bench.signed_in(), "mine", &request())
        .unwrap();
    let after = bench.heads();
    assert!(after.contains("refs/heads/mine"));
    let main = |heads: &str| {
        heads
            .lines()
            .find(|line| line.ends_with("refs/heads/main"))
            .map(str::to_owned)
    };
    assert_eq!(main(&after), main(&before));
}

#[test]
#[ignore = "needs the git server: make git-stores-up, make test-git"]
fn a_shallow_clone_is_deepened() {
    let bench = Bench::new("deep");
    let full = bench.clone("full", &CloneOptions::default());
    for n in 0..5 {
        std::fs::write(full.join("n"), n.to_string()).unwrap();
        sync(&bench, &full);
    }
    let shallow = bench.clone(
        "shallow",
        &CloneOptions {
            depth: Some(2),
            ..CloneOptions::default()
        },
    );
    let repo = Repo::change(&shallow).unwrap();
    let count = || repo.history(None, None, None, 50).unwrap().commits.len();
    assert_eq!(count(), 2);
    repo.deepen(&bench.signed_in(), Some(2)).unwrap();
    assert_eq!(count(), 4);
    repo.deepen(&bench.signed_in(), None).unwrap();
    assert_eq!(count(), 6);
}
