//! `ferry repo` end to end, against git's own server on this machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

const USER: &str = "anna";
const TOKEN: &str = "tok-3f9a7c-never-written";
/// `anna:tok-3f9a7c-never-written`, as a browser would send it.
const SIGN_IN: &str = "Basic YW5uYTp0b2stM2Y5YTdjLW5ldmVyLXdyaXR0ZW4=";

/// `git http-backend` behind a front of the standard library's: this crate
/// may not use the crate that has the fuller one (ARCHITECTURE §4).
struct Server {
    dir: tempfile::TempDir,
    port: u16,
}

impl Server {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        git(
            dir.path(),
            &["init", "-q", "--bare", "-b", "main", "notes.git"],
        );
        let bare = dir.path().join("notes.git");
        git(&bare, &["config", "http.receivepack", "true"]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let root = dir.path().to_owned();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let root = root.clone();
                std::thread::spawn(move || serve(stream, &root));
            }
        });
        Self { dir, port }
    }

    fn bare(&self) -> PathBuf {
        self.dir.path().join("notes.git")
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/notes.git", self.port)
    }

    fn show(&self, spec: &str) -> String {
        git(&self.bare(), &["show", spec])
    }

    /// A commit by somebody else.
    fn commit(&self, path: &str, text: &str) {
        let work = tempfile::tempdir().unwrap();
        git(
            work.path(),
            &["clone", "-q", self.bare().to_str().unwrap(), "w"],
        );
        let w = work.path().join("w");
        std::fs::write(w.join(path), text).unwrap();
        git(&w, &["add", "-A"]);
        git(&w, &["commit", "-qm", "elsewhere"]);
        git(&w, &["push", "-q", "origin", "HEAD:main"]);
    }
}

fn serve(stream: TcpStream, root: &Path) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut stream = stream;
    let mut line = || {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        Some(line.trim_end().to_owned())
    };
    let request = line()?;
    let mut words = request.split(' ');
    let (method, target) = (words.next()?.to_owned(), words.next()?.to_owned());
    let mut headers = Vec::new();
    loop {
        let header = line()?;
        let Some((name, value)) = header.split_once(':') else {
            break;
        };
        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
    }
    let header = |name: &str| {
        headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    let mut body = Vec::new();
    if header("transfer-encoding") == "chunked" {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size).ok()?;
            let size = u64::from_str_radix(size.trim(), 16).ok()?;
            reader.by_ref().take(size).read_to_end(&mut body).ok()?;
            reader.read_line(&mut String::new()).ok()?;
            if size == 0 {
                break;
            }
        }
    } else {
        let size = header("content-length").parse().unwrap_or(0);
        reader.by_ref().take(size).read_to_end(&mut body).ok()?;
    }
    if header("authorization") != SIGN_IN {
        let refusal = "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        return stream.write_all(refusal.as_bytes()).ok();
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let mut backend = Command::new("git")
        .arg("http-backend")
        .env("GIT_PROJECT_ROOT", root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("REMOTE_USER", USER)
        .env("REMOTE_ADDR", "127.0.0.1")
        .env("PATH_INFO", path)
        .env("QUERY_STRING", query)
        .env("REQUEST_METHOD", method)
        .env("CONTENT_TYPE", header("content-type"))
        .env("HTTP_CONTENT_ENCODING", header("content-encoding"))
        .env("CONTENT_LENGTH", body.len().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = backend.stdin.take()?;
    std::thread::spawn(move || input.write_all(&body));
    let output = backend.wait_with_output().ok()?.stdout;
    // The backend's own first line may be a status; without one it is 200.
    let text = String::from_utf8_lossy(&output[..output.len().min(20)]).into_owned();
    let status = text
        .strip_prefix("Status: ")
        .map_or("200", |rest| &rest[..3]);
    let head = format!("HTTP/1.1 {status} x\r\nconnection: close\r\n");
    stream.write_all(head.as_bytes()).ok()?;
    stream.write_all(&output).ok()
}

/// The real git, without the settings of whoever runs the tests.
fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(folder)
        .args([
            "-c",
            "user.name=Git",
            "-c",
            "user.email=git@example.invalid",
        ])
        .args(["-c", "gc.auto=0", "-c", "maintenance.auto=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

fn write(root: &Path, path: &str, text: &str) {
    std::fs::write(root.join(path), text).unwrap();
}

struct Bench {
    dir: tempfile::TempDir,
}

impl Bench {
    fn ran(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ferry"))
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.dir.path())
            .env("FERRY_DATA_DIR", self.dir.path().join("data"))
            .env("FERRY_SECRETS", "file")
            .env("FERRY_ACCOUNT_TOKEN", TOKEN)
            .output()
            .unwrap()
    }

    #[track_caller]
    fn exits(&self, status: i32, args: &[&str]) -> String {
        let output = self.ran(args);
        let (out, err) = (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        );
        assert_eq!(output.status.code(), Some(status), "{args:?}\n{out}\n{err}");
        assert!(!format!("{out}{err}").contains(TOKEN), "{args:?}");
        format!("{out}{err}")
    }

    #[track_caller]
    fn ok(&self, args: &[&str]) -> String {
        self.exits(0, args)
    }

    #[track_caller]
    fn json(&self, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        serde_json::from_str(&self.ok(&args)).unwrap()
    }
}

#[test]
fn a_repository_from_clone_to_the_way_out_of_a_conflict() {
    let server = Server::start();
    server.commit("a.txt", "one\n");
    let bench = Bench {
        dir: tempfile::tempdir().unwrap(),
    };
    assert!(bench.ok(&["repo", "list"]).contains("no repositories"));
    bench.exits(3, &["repo", "clone", &server.url(), "--user", "nobody"]);
    let repo = bench.json(&["repo", "clone", &server.url(), "--user", USER]);
    let root = Path::new(repo["path"].as_str().unwrap()).to_owned();
    write(&root, "a.txt", "two\n");
    // Nobody to commit as yet, and nothing is lost by finding out.
    let refused = bench.ran(&["repo", "sync", "notes"]);
    assert!(String::from_utf8_lossy(&refused.stderr).contains("needs a name and an email"));
    assert_eq!(read(&root, "a.txt"), "two\n");
    let who = ["--author", "Anna", "--email", "anna@example.invalid"];
    bench.ok(&[&["repo", "set", "notes", "--auto", "every:60"][..], &who].concat());
    let list = bench.json(&["repo", "list"]);
    assert_eq!(list[0]["auto_sync"]["every"]["minutes"], 60);
    assert!(bench.ok(&["repo", "status", "notes"]).contains(" M a.txt"));
    assert!(
        bench
            .ok(&["repo", "diff", "notes", "a.txt"])
            .contains("-one\n+two")
    );
    assert!(
        bench
            .ok(&["repo", "sync", "notes", "-m", "words"])
            .contains("pushed 1 commit")
    );
    assert_eq!(server.show("main:a.txt"), "two\n");
    assert!(bench.ok(&["repo", "log", "notes"]).contains("words"));

    write(&root, "a.txt", "wrong\n");
    assert!(
        bench
            .ok(&["repo", "discard", "notes", "a.txt"])
            .contains("nothing was done")
    );
    assert_eq!(read(&root, "a.txt"), "wrong\n");
    let kept = bench.json(&["repo", "discard", "notes", "a.txt", "--yes"]);
    assert_eq!(read(&root, "a.txt"), "two\n");
    bench.ok(&["repo", "restore", "notes", kept["id"].as_str().unwrap()]);
    assert_eq!(read(&root, "a.txt"), "wrong\n");

    server.commit("a.txt", "theirs\n");
    let conflict = bench.exits(20, &["repo", "sync", "notes"]);
    assert!(conflict.contains("a.txt") && conflict.contains("push-to-new-branch"));
    assert_eq!(server.show("main:a.txt"), "theirs\n");
    bench.ok(&["repo", "push-to-new-branch", "notes", "--name", "mine"]);
    assert_eq!(server.show("mine:a.txt"), "wrong\n");
    bench.ok(&["repo", "switch", "notes", "main"]);
    assert_eq!(read(&root, "a.txt"), "theirs\n");
    bench.exits(2, &["repo", "set", "notes", "--auto", "sometimes"]);
    assert!(bench.ok(&["github", "about"]).contains("repo"));
    bench.ok(&["repo", "remove", "notes"]);
    assert_eq!(read(&root, "a.txt"), "theirs\n");
}
