//! A stand-in for GitHub: its sign-in page's endpoints and the part of
//! its REST API that Ferry uses, written from GitHub's published
//! descriptions. No test talks to GitHub with a client ID or a token.

#![allow(dead_code, unreachable_pub, clippy::unwrap_used, clippy::expect_used)]

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use ferry_git::github::Endpoints;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

pub const CLIENT: &str = "stand-in-client";
pub const GITHUB_TOKEN: &str = "gho_stand-in-never-written";
const HEAD: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";

#[derive(Debug, Default)]
pub struct Script {
    /// What each question about a device code is answered.
    pub polls: VecDeque<Value>,
    /// Every request is over the limit.
    pub limited: bool,
    /// The token may not read checks.
    pub no_checks: bool,
    /// Everything fails.
    pub broken: bool,
    /// The token was taken back.
    pub revoked: bool,
    /// What was asked for: `GET /user`.
    pub asked: Vec<String>,
    /// The forms and bodies that came.
    pub bodies: Vec<String>,
    /// Pull requests opened.
    pub opened: Vec<Value>,
}

#[derive(Clone)]
pub struct StandIn {
    pub script: Arc<Mutex<Script>>,
    pub url: String,
}

impl StandIn {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let script: Arc<Mutex<Script>> = Arc::default();
        let stand_in = Self {
            script: Arc::clone(&script),
            url,
        };
        let serving = stand_in.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let serving = serving.clone();
                tokio::spawn(async move {
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(
                            TokioIo::new(stream),
                            service_fn(move |request| {
                                let serving = serving.clone();
                                async move { serving.answer(request).await }
                            }),
                        )
                        .await;
                });
            }
        });
        stand_in
    }

    pub fn endpoints(&self) -> Endpoints {
        Endpoints {
            site: self.url.clone(),
            api: format!("{}/api", self.url),
        }
    }

    pub fn set(&self, change: impl FnOnce(&mut Script)) {
        change(&mut self.script.lock().unwrap());
    }

    async fn answer(
        &self,
        request: Request<Incoming>,
    ) -> Result<Response<Full<Bytes>>, Infallible> {
        let method = request.method().to_string();
        let path = request.uri().path().to_owned();
        let query = request.uri().query().unwrap_or_default().to_owned();
        let bearer = request
            .headers()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::to_owned);
        let body = request.into_body().collect().await.unwrap().to_bytes();
        let body = String::from_utf8(body.to_vec()).unwrap();
        let mut script = self.script.lock().unwrap();
        script.asked.push(format!("{method} {path}"));
        script.bodies.push(body.clone());
        let reply = |status: u16, value: Value| {
            Ok(Response::builder()
                .status(status)
                .header("content-type", "application/json")
                .body(Full::new(Bytes::from(value.to_string())))
                .unwrap())
        };
        if script.broken {
            return reply(502, json!({}));
        }
        if script.limited {
            return Ok(Response::builder()
                .status(403)
                .header("x-ratelimit-remaining", "0")
                .body(Full::new(Bytes::from_static(
                    br#"{"message":"API rate limit exceeded"}"#,
                )))
                .unwrap());
        }
        if method == "POST" && path == "/login/device/code" {
            if !body.contains(&format!("client_id={}", CLIENT.replace('-', "%2D"))) {
                return reply(404, json!({ "error": "Not Found" }));
            }
            return reply(
                200,
                json!({
                    "device_code": "device-code-never-shown",
                    "user_code": "WDJB-MJHT",
                    "verification_uri": format!("{}/login/device", self.url),
                    "expires_in": 900,
                    "interval": 1
                }),
            );
        }
        if method == "POST" && path == "/login/oauth/access_token" {
            let next = script
                .polls
                .pop_front()
                .unwrap_or_else(|| json!({ "error": "authorization_pending" }));
            return reply(200, next);
        }
        // From here on it is the API.
        let signed_in = bearer.as_deref() == Some(GITHUB_TOKEN) && !script.revoked;
        if bearer.is_some() && !signed_in {
            return reply(401, json!({ "message": "Bad credentials" }));
        }
        let path = path.strip_prefix("/api").unwrap_or(&path).to_owned();
        let asked = |name: &str| {
            query
                .split('&')
                .find_map(|part| part.strip_prefix(&format!("{name}=")))
                .map(str::to_owned)
        };
        let page: usize = asked("page").and_then(|n| n.parse().ok()).unwrap_or(1);
        let per_page: usize = asked("per_page").and_then(|n| n.parse().ok()).unwrap_or(30);
        let paged = |all: Vec<Value>| {
            let from = (page - 1) * per_page;
            let more = all.len() > from + per_page;
            let items: Vec<Value> = all.into_iter().skip(from).take(per_page).collect();
            let mut response = Response::builder().status(200);
            if more {
                response = response.header(
                    "link",
                    format!(
                        "<{}/api{path}?page={}>; rel=\"next\", <{}/x>; rel=\"last\"",
                        self.url,
                        page + 1,
                        self.url
                    ),
                );
            }
            Ok(response
                .body(Full::new(Bytes::from(Value::Array(items).to_string())))
                .unwrap())
        };
        match (method.as_str(), path.as_str()) {
            ("GET", "/user") if signed_in => reply(
                200,
                json!({ "id": 583_231, "login": "Ada", "name": "Ada L.", "email": null }),
            ),
            ("GET", "/user/repos") if signed_in => paged(
                (0..120)
                    .map(|n| repository(&format!("ada/repo-{n}")))
                    .collect(),
            ),
            ("GET", "/user" | "/user/repos") => {
                reply(401, json!({ "message": "Requires authentication" }))
            }
            ("GET", "/repos/ada/notes") => reply(200, repository("ada/notes")),
            ("GET", "/repos/ada/notes/pulls") => {
                let mut all: Vec<Value> = script.opened.clone();
                all.push(pull(7, "side", "open"));
                all.extend((10..70).map(|n| pull(n, &format!("old-{n}"), "closed")));
                match asked("state").as_deref() {
                    Some("all") => {}
                    state => all.retain(|pull| pull["state"].as_str() == state),
                }
                if let Some(head) = asked("head") {
                    let head = head.replace("%3A", ":").replace("%2D", "-");
                    all.retain(|pull| pull["head"]["label"].as_str() == Some(&head));
                }
                paged(all)
            }
            ("POST", "/repos/ada/notes/pulls") => {
                if !signed_in {
                    return reply(403, json!({ "message": "Must have push access" }));
                }
                let asked: Value = serde_json::from_str(&body).unwrap();
                let head = asked["head"].as_str().unwrap().to_owned();
                if head == "side" {
                    return reply(
                        422,
                        json!({
                            "message": "Validation Failed",
                            "errors": [{ "message": "A pull request already exists for ada:side." }]
                        }),
                    );
                }
                if head == "main" {
                    return reply(
                        422,
                        json!({
                            "message": "Validation Failed",
                            "errors": [{ "message": "No commits between main and main" }]
                        }),
                    );
                }
                let mut opened = pull(100, &head, "open");
                opened["title"] = asked["title"].clone();
                opened["body"] = asked["body"].clone();
                opened["draft"] = asked["draft"].clone();
                script.opened.push(opened.clone());
                reply(201, opened)
            }
            ("GET", "/repos/ada/notes/pulls/7") => reply(200, pull(7, "side", "open")),
            ("GET", "/repos/ada/notes/pulls/7/files") => paged(vec![
                json!({ "filename": "a.txt", "status": "modified", "additions": 1, "deletions": 1,
                        "patch": "@@ -1 +1 @@\n-one\n+two" }),
                json!({ "filename": "new.png", "status": "added", "additions": 0, "deletions": 0 }),
                json!({ "filename": "b/c.txt", "previous_filename": "c.txt", "status": "renamed",
                        "additions": 0, "deletions": 0 }),
            ]),
            ("GET", "/repos/ada/notes/issues/7/comments") => paged(vec![json!({
                "id": 1, "user": { "login": "bob" }, "body": "Looks good",
                "created_at": "2026-12-02T10:00:00Z", "html_url": "https://github.com/x#1"
            })]),
            ("GET", "/repos/ada/notes/pulls/7/comments") => paged(vec![json!({
                "id": 2, "user": null, "body": "Here?", "path": "a.txt", "line": null,
                "original_line": 1, "created_at": "2026-12-01T10:00:00Z",
                "html_url": "https://github.com/x#2"
            })]),
            ("GET", "/repos/ada/notes/pulls/7/reviews") => paged(vec![
                json!({ "id": 3, "user": { "login": "cy" }, "body": "", "state": "APPROVED",
                        "submitted_at": "2026-12-03T10:00:00Z", "html_url": "https://github.com/x#3" }),
                json!({ "id": 4, "user": { "login": "cy" }, "body": "One thing",
                        "submitted_at": "2026-12-04T10:00:00Z", "html_url": "https://github.com/x#4" }),
            ]),
            ("GET", path) if path == format!("/repos/ada/notes/commits/{HEAD}/check-runs") => {
                if script.no_checks {
                    return reply(
                        403,
                        json!({ "message": "Resource not accessible by personal access token" }),
                    );
                }
                let run = |name: &str, status: &str, conclusion: Value| {
                    json!({ "name": name, "status": status, "conclusion": conclusion,
                            "html_url": "https://github.com/run", "output": { "title": null } })
                };
                reply(
                    200,
                    json!({ "total_count": 3, "check_runs": [
                        run("build", "completed", json!("success")),
                        run("test", "in_progress", Value::Null),
                        run("lint", "completed", json!("timed_out")),
                    ] }),
                )
            }
            ("GET", path) if path == format!("/repos/ada/notes/commits/{HEAD}/status") => reply(
                200,
                json!({ "state": "success", "statuses": [
                    { "context": "legacy", "state": "success", "description": "ok",
                      "target_url": null }
                ] }),
            ),
            _ => reply(404, json!({ "message": "Not Found" })),
        }
    }
}

fn repository(name: &str) -> Value {
    json!({
        "full_name": name, "description": null, "private": true, "fork": false,
        "archived": false, "clone_url": format!("https://github.com/{name}.git"),
        "html_url": format!("https://github.com/{name}"), "default_branch": "main",
        "size": 12, "pushed_at": "2026-12-01T00:00:00Z",
        "permissions": { "admin": false, "push": true, "pull": true }
    })
}

fn pull(number: i64, head: &str, state: &str) -> Value {
    json!({
        "number": number, "title": format!("Change {number}"), "user": { "login": "ada" },
        "state": state, "draft": false, "merged_at": null, "body": "Words",
        "head": { "ref": head, "label": format!("ada:{head}"), "sha": HEAD,
                  "repo": { "full_name": "ada/notes" } },
        "base": { "ref": "main", "label": "ada:main", "sha": HEAD,
                  "repo": { "full_name": "ada/notes" } },
        "created_at": "2026-12-01T00:00:00Z", "updated_at": "2026-12-02T00:00:00Z",
        "html_url": format!("https://github.com/ada/notes/pull/{number}"),
        "commits": 2, "changed_files": 3, "additions": 1, "deletions": 1, "mergeable": null
    })
}
