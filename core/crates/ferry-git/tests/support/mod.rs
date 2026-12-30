//! A git server on this device, and the real `git` to compare with.
//!
//! The server is `git http-backend`, git's own, behind a small HTTP front
//! that can also misbehave. `git` is run without the configuration of
//! whoever runs the tests, so no sign-in of theirs is ever used.

#![allow(dead_code, unreachable_pub, clippy::unwrap_used, clippy::expect_used)]

#[path = "github.rs"]
pub mod support_github;

use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use ferry_git::{
    Address, Changing, CloneOptions, Credentials, Identity, Net, Repo, SyncRequest, Watcher,
};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::io::AsyncWriteExt;
use tokio::runtime::Runtime;
use tokio_util::sync::CancellationToken;

pub const USER: &str = "anna";
/// Looked for in every file and message afterwards.
pub const TOKEN: &str = "tok-3f9a7c-never-written";

/// How the front behaves.
#[derive(Debug, Clone, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// Answers every request with a web page.
    Page,
    /// Answers every request with a status.
    Status(u16),
    /// Says the repository is somewhere else.
    Redirect(String),
    /// Takes the request and never answers.
    Silent,
    /// Refuses this one service's exchange with a status.
    Refuse(&'static str, u16),
}

type BeforePush = Box<dyn FnMut() + Send>;

struct Shared {
    root: PathBuf,
    sign_in: Option<(String, String)>,
    mode: Mutex<Mode>,
    before_push: Mutex<Option<BeforePush>>,
    requests: AtomicU32,
    /// The `Authorization` headers seen, to show where a token went.
    seen: Mutex<Vec<Option<String>>>,
}

pub struct Server {
    pub dir: tempfile::TempDir,
    pub runtime: Runtime,
    port: u16,
    shared: Arc<Shared>,
}

impl Server {
    /// A server with one empty repository, `notes.git`.
    pub fn start(sign_in: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let shared = Arc::new(Shared {
            root: dir.path().to_owned(),
            sign_in: sign_in.then(|| (USER.to_owned(), TOKEN.to_owned())),
            mode: Mutex::default(),
            before_push: Mutex::default(),
            requests: AtomicU32::new(0),
            seen: Mutex::default(),
        });
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let serving = Arc::clone(&shared);
        runtime.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let serving = Arc::clone(&serving);
                tokio::spawn(async move {
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(
                            TokioIo::new(stream),
                            service_fn(move |request| answer(Arc::clone(&serving), request)),
                        )
                        .await;
                });
            }
        });
        let server = Self {
            dir,
            runtime,
            port,
            shared,
        };
        server.create("notes.git");
        server
    }

    pub fn create(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        git(
            self.dir.path(),
            &["init", "-q", "--bare", "-b", "main", name],
        );
        git(&path, &["config", "http.receivepack", "true"]);
        git(&path, &["config", "uploadpack.allowFilter", "true"]);
        path
    }

    pub fn bare(&self) -> PathBuf {
        self.dir.path().join("notes.git")
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/notes.git", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn behave(&self, mode: Mode) {
        *self.shared.mode.lock().unwrap() = mode;
    }

    pub fn before_push(&self, act: impl FnMut() + Send + 'static) {
        *self.shared.before_push.lock().unwrap() = Some(Box::new(act));
    }

    pub fn requests(&self) -> u32 {
        self.shared.requests.load(Ordering::SeqCst)
    }

    pub fn authorizations(&self) -> Vec<Option<String>> {
        self.shared.seen.lock().unwrap().clone()
    }

    pub fn net(&self) -> Net {
        self.net_as(
            self.credentials(),
            CancellationToken::new(),
            Arc::new(|_| {}),
        )
    }

    pub fn credentials(&self) -> Option<Credentials> {
        self.shared
            .sign_in
            .as_ref()
            .map(|(user, token)| Credentials::new(user, token))
    }

    pub fn net_as(
        &self,
        credentials: Option<Credentials>,
        cancel: CancellationToken,
        watcher: Watcher,
    ) -> Net {
        Net::new(
            Address::parse(&self.url()).unwrap().address,
            credentials,
            None,
            self.runtime.handle().clone(),
            cancel,
            watcher,
        )
        .unwrap()
    }

    /// Puts commits on the server by way of a clone of git's own.
    pub fn seed(&self, files: &[(&str, &str)]) {
        let work = tempfile::tempdir().unwrap();
        git(
            work.path(),
            &["clone", "-q", self.bare().to_str().unwrap(), "w"],
        );
        let w = work.path().join("w");
        for (path, text) in files {
            write(&w, path, text);
        }
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-qm", "seed"]);
        git(&w, &["push", "-q", "origin", "HEAD:main"]);
    }

    /// A clone by Ferry.
    pub fn cloned(&self, name: &str) -> Repo {
        ferry_git::clone(
            &self.net(),
            &self.dir.path().join(name),
            &CloneOptions::default(),
        )
        .unwrap()
    }

    /// A file of a branch, as the server has it.
    pub fn show(&self, spec: &str) -> Option<String> {
        let output = run(&self.bare(), &["show", spec]);
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

async fn answer(
    shared: Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let plain = |status: u16, text: &str| {
        Ok(Response::builder()
            .status(status)
            .header("content-type", "text/plain")
            .body(Full::new(Bytes::copy_from_slice(text.as_bytes())))
            .unwrap())
    };
    shared.requests.fetch_add(1, Ordering::SeqCst);
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let authorization = header("authorization");
    shared.seen.lock().unwrap().push(authorization.clone());
    let path = request.uri().path().to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    let mode = shared.mode.lock().unwrap().clone();
    match mode {
        Mode::Normal => {}
        Mode::Page => {
            return Ok(Response::builder()
                .header("content-type", "text/html")
                .body(Full::new(Bytes::from_static(b"<html>Sign in</html>")))
                .unwrap());
        }
        Mode::Status(status) => return plain(status, "the server's own words"),
        Mode::Redirect(to) => {
            return Ok(Response::builder()
                .status(301)
                .header("location", format!("{to}/info/refs?{query}"))
                .body(Full::default())
                .unwrap());
        }
        Mode::Silent => {
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
        Mode::Refuse(service, status) => {
            if path.ends_with(service) {
                return plain(status, "refused here");
            }
        }
    }
    if let Some((user, token)) = &shared.sign_in {
        let wanted = format!("Basic {}", base64(format!("{user}:{token}").as_bytes()));
        if authorization.as_deref() != Some(wanted.as_str()) {
            return plain(401, "Unauthorized");
        }
    }
    let (method, content_type, encoding) = (
        request.method().to_string(),
        header("content-type").unwrap_or_default(),
        header("content-encoding").unwrap_or_default(),
    );
    let Ok(body) = request.into_body().collect().await else {
        return plain(400, "the request was cut off");
    };
    let body = body.to_bytes();
    if path.ends_with("/git-receive-pack") {
        let act = shared.before_push.lock().unwrap().take();
        if let Some(act) = act {
            tokio::task::spawn_blocking(act).await.unwrap();
        }
    }
    let mut backend = tokio::process::Command::new("git")
        .arg("http-backend")
        .env("GIT_PROJECT_ROOT", &shared.root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("REMOTE_USER", USER)
        .env("REMOTE_ADDR", "127.0.0.1")
        .env("PATH_INFO", &path)
        .env("QUERY_STRING", &query)
        .env("REQUEST_METHOD", &method)
        .env("CONTENT_TYPE", &content_type)
        .env("HTTP_CONTENT_ENCODING", &encoding)
        .env("CONTENT_LENGTH", body.len().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = backend.stdin.take().unwrap();
    let feeding = tokio::spawn(async move {
        let _ = input.write_all(&body).await;
    });
    let output = backend.wait_with_output().await.unwrap().stdout;
    let _ = feeding.await;
    let end = output
        .windows(4)
        .position(|four| four == b"\r\n\r\n")
        .unwrap_or(output.len());
    let mut response = Response::builder();
    for line in String::from_utf8_lossy(&output[..end]).lines() {
        let Some((name, value)) = line.split_once(": ") else {
            continue;
        };
        if name.eq_ignore_ascii_case("status") {
            response = response.status(value[..3].parse::<u16>().unwrap());
        } else {
            response = response.header(name, value);
        }
    }
    let rest = output.get(end + 4..).unwrap_or_default().to_vec();
    Ok(response.body(Full::new(Bytes::from(rest))).unwrap())
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let mut bits = 0u32;
        for n in 0..3 {
            bits = bits << 8 | u32::from(three.get(n).copied().unwrap_or(0));
        }
        for n in 0..4 {
            if n <= three.len() {
                text.push(char::from(LETTERS[(bits >> (18 - 6 * n) & 63) as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Runs git, as nobody in particular.
pub fn run(folder: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(folder)
        .args(["-c", "core.fsync=none", "-c", "gc.auto=0"])
        .args(["-c", "maintenance.auto=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("GIT_AUTHOR_NAME", "Git")
        .env("GIT_AUTHOR_EMAIL", "git@example.invalid")
        .env("GIT_COMMITTER_NAME", "Git")
        .env("GIT_COMMITTER_EMAIL", "git@example.invalid")
        .output()
        .expect("git is needed for these tests")
}

/// Runs git, which must succeed.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let output = run(folder, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

pub fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

pub fn anna() -> Identity {
    Identity {
        name: "Anna".to_owned(),
        email: "anna@example.invalid".to_owned(),
    }
}

pub fn request() -> SyncRequest {
    SyncRequest {
        identity: Some(anna()),
        message: Arc::new(|files| format!("Update from test: {files} files")),
    }
}

pub fn change(repo: &Repo) -> Changing {
    Repo::change(repo.root()).unwrap()
}

/// Whether git finds the repository whole and the files as committed.
pub fn assert_sound(root: &Path) {
    git(root, &["fsck", "--no-dangling", "--no-progress"]);
    assert_eq!(git(root, &["status", "--porcelain"]), "", "{root:?}");
}
