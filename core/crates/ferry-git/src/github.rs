//! GitHub: signing in, listing repositories, pull requests (SPEC §11.4).
//!
//! Plain REST over the client the stores use. Ferry needs a dozen calls;
//! a GitHub library would bring its own client, TLS choices and some
//! forty crates for them (ARCHITECTURE §7.9).
//!
//! Everything GitHub answers is somebody else's text. Fields Ferry can do
//! without are optional, and what is shown is cut to a length.

use std::time::Duration;

use ferry_store::backend::net::{TlsOptions, client_error};
use reqwest::header::{ACCEPT, HeaderMap, USER_AGENT};
use reqwest::{Method, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Error, Kind, Result};
use crate::history::{Hunk, Line, LineKind};
use crate::status::ChangeKind;

/// How many items a page asks for.
const PAGE: u32 = 50;
/// How many comments of each kind are read, at most.
const COMMENTS: usize = 300;
/// How long an answer may take, whole.
const PATIENCE: Duration = Duration::from_secs(30);
/// The largest answer read.
const ANSWER: usize = 16 * 1024 * 1024;

/// Where GitHub is. Tests put a stand-in there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The site: `https://github.com`.
    pub site: String,
    /// Its API: `https://api.github.com`.
    pub api: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            site: "https://github.com".to_owned(),
            api: "https://api.github.com".to_owned(),
        }
    }
}

/// A code for the user to type in at GitHub.
#[derive(Clone)]
pub struct DeviceCode {
    /// The code to show.
    pub user_code: String,
    /// Where to type it.
    pub verification_url: String,
    /// How long it lasts.
    pub expires_in: Duration,
    /// How long to wait between two questions.
    pub interval: Duration,
    device_code: Zeroizing<String>,
}

impl std::fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Whoever has either code can finish the sign-in.
        f.write_str("DeviceCode(***)")
    }
}

/// What GitHub says about a sign-in under way.
pub enum Poll {
    /// The user has not answered. Ask again after this long.
    Waiting(Duration),
    /// The token.
    Granted(Zeroizing<String>),
}

impl std::fmt::Debug for Poll {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Waiting(more) => write!(f, "Waiting({more:?})"),
            Self::Granted(_) => f.write_str("Granted(***)"),
        }
    }
}

/// Who a token belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// The account's number, which never changes.
    pub id: u64,
    /// Its login name.
    pub login: String,
    /// The person's name.
    pub name: Option<String>,
}

impl User {
    /// The address GitHub offers in place of a real one. Commits made with
    /// it are shown as this account's.
    #[must_use]
    pub fn no_reply_address(&self) -> String {
        format!("{}+{}@users.noreply.github.com", self.id, self.login)
    }
}

/// A page, and the number of the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    /// The items.
    pub items: Vec<T>,
    /// The next page's number.
    pub next: Option<u32>,
}

/// A repository on GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// `owner/name`.
    pub full_name: String,
    /// What it is about.
    pub description: Option<String>,
    /// Where to clone it from.
    pub clone_url: String,
    /// Its page.
    pub web_url: String,
    /// Not everybody can see it.
    pub is_private: bool,
    /// It is a copy of another.
    pub is_fork: bool,
    /// It can only be read.
    pub is_archived: bool,
    /// The account may push to it.
    pub can_push: bool,
    /// Its default branch.
    pub default_branch: String,
    /// Its size, as GitHub reckons it.
    pub size_bytes: u64,
    /// The last push, in Unix milliseconds.
    pub pushed_ms: Option<i64>,
}

/// Which pull requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Open ones.
    Open,
    /// Closed and merged ones.
    Closed,
    /// All.
    All,
}

/// Where a pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Open.
    Open,
    /// Open, and not ready.
    Draft,
    /// Merged.
    Merged,
    /// Closed without being merged.
    Closed,
}

/// A pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    /// Its number.
    pub number: i64,
    /// Its title.
    pub title: String,
    /// Who opened it.
    pub author: String,
    /// Where it stands.
    pub state: State,
    /// The branch it is from; `owner:branch` when that is in a fork.
    pub head: String,
    /// The branch it is for.
    pub base: String,
    /// When it was opened, in Unix milliseconds.
    pub created_ms: i64,
    /// When it last changed.
    pub updated_ms: i64,
    /// Its page.
    pub web_url: String,
}

/// Where a check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    /// Not finished.
    Running,
    /// Passed.
    Passed,
    /// Failed.
    Failed,
    /// Skipped, or it has no opinion.
    Skipped,
}

/// A check of a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Its name.
    pub name: String,
    /// Where it stands.
    pub state: CheckState,
    /// What it says.
    pub summary: Option<String>,
    /// Its page.
    pub web_url: Option<String>,
}

/// A pull request, read whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    /// What the list shows.
    pub pull_request: PullRequest,
    /// Its description, in Markdown.
    pub body: String,
    /// How many commits.
    pub commits: u32,
    /// How many files.
    pub changed_files: u32,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// Whether it can be merged. `None`: GitHub has not worked it out.
    pub mergeable: Option<bool>,
    /// Its checks. `None`: the token may not read them.
    pub checks: Option<Vec<Check>>,
}

/// A comment, on the whole or on a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Its number.
    pub id: i64,
    /// Who wrote it.
    pub author: String,
    /// Its text, in Markdown.
    pub body: String,
    /// When, in Unix milliseconds.
    pub created_ms: i64,
    /// The file it is about.
    pub path: Option<String>,
    /// The line it is about.
    pub line: Option<u32>,
    /// Its page.
    pub web_url: String,
}

/// A file a pull request changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path.
    pub path: String,
    /// Where it was.
    pub old_path: Option<String>,
    /// How it changed.
    pub kind: ChangeKind,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// The changes; `None` when GitHub gives none: not text, or too much.
    pub hunks: Option<Vec<Hunk>>,
}

/// A pull request to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Draft {
    /// Its title.
    pub title: String,
    /// Its description.
    pub body: String,
    /// The branch it is from.
    pub head: String,
    /// The branch it is for.
    pub base: String,
    /// Whether it is not ready yet.
    pub draft: bool,
}

/// GitHub, with or without a token.
#[derive(Clone)]
pub struct GitHub {
    client: reqwest::Client,
    at: Endpoints,
    token: Option<Zeroizing<String>>,
}

impl std::fmt::Debug for GitHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GitHub({})", self.at.api)
    }
}

// ------------------------------------------------------- what it answers

#[derive(Deserialize)]
struct WireUser {
    id: u64,
    login: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct WireLogin {
    login: String,
}

#[derive(Deserialize, Default)]
struct WirePermissions {
    #[serde(default)]
    push: bool,
}

#[derive(Deserialize)]
struct WireRepository {
    full_name: String,
    description: Option<String>,
    clone_url: String,
    html_url: String,
    #[serde(default)]
    private: bool,
    #[serde(default)]
    fork: bool,
    #[serde(default)]
    archived: bool,
    permissions: Option<WirePermissions>,
    default_branch: Option<String>,
    #[serde(default)]
    size: u64,
    pushed_at: Option<String>,
}

#[derive(Deserialize)]
struct WireRepoName {
    full_name: String,
}

#[derive(Deserialize)]
struct WireSide {
    #[serde(rename = "ref")]
    name: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    sha: String,
    /// Absent when the fork was deleted.
    repo: Option<WireRepoName>,
}

#[derive(Deserialize)]
struct WirePull {
    number: i64,
    title: String,
    user: Option<WireLogin>,
    state: String,
    #[serde(default)]
    draft: bool,
    merged_at: Option<String>,
    head: WireSide,
    base: WireSide,
    created_at: String,
    updated_at: String,
    html_url: String,
    body: Option<String>,
    #[serde(default)]
    commits: u32,
    #[serde(default)]
    changed_files: u32,
    #[serde(default)]
    additions: u32,
    #[serde(default)]
    deletions: u32,
    mergeable: Option<bool>,
}

#[derive(Deserialize)]
struct WireComment {
    id: i64,
    user: Option<WireLogin>,
    body: Option<String>,
    /// A review calls it `submitted_at`.
    #[serde(alias = "submitted_at")]
    created_at: Option<String>,
    path: Option<String>,
    line: Option<u32>,
    original_line: Option<u32>,
    html_url: String,
}

#[derive(Deserialize)]
struct WireFile {
    filename: String,
    previous_filename: Option<String>,
    status: String,
    #[serde(default)]
    additions: u32,
    #[serde(default)]
    deletions: u32,
    patch: Option<String>,
}

#[derive(Deserialize)]
struct WireOutput {
    title: Option<String>,
}

#[derive(Deserialize)]
struct WireRun {
    name: String,
    status: String,
    conclusion: Option<String>,
    html_url: Option<String>,
    output: Option<WireOutput>,
}

#[derive(Deserialize)]
struct WireRuns {
    check_runs: Vec<WireRun>,
}

#[derive(Deserialize)]
struct WireStatus {
    context: String,
    state: String,
    description: Option<String>,
    target_url: Option<String>,
}

#[derive(Deserialize)]
struct WireStatuses {
    statuses: Vec<WireStatus>,
}

#[derive(Deserialize)]
struct WireRefused {
    message: Option<String>,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct WireDevice {
    device_code: Option<String>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: Option<u64>,
    interval: Option<u64>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct WireToken {
    access_token: Option<String>,
    error: Option<String>,
    interval: Option<u64>,
}

fn odd() -> Error {
    Error::new(Kind::Unsupported, "github.unavailable")
}

fn login(user: Option<WireLogin>) -> String {
    // GitHub's own stand-in for an account that was deleted.
    user.map_or_else(|| "ghost".to_owned(), |user| user.login)
}

/// Text to show, cut to a length.
fn cut(text: Option<String>, most: usize) -> String {
    let mut text = text.unwrap_or_default();
    if let Some((at, _)) = text.char_indices().nth(most) {
        text.truncate(at);
        text.push('…');
    }
    text
}

/// `2026-12-28T21:15:00Z` as Unix milliseconds. GitHub always writes it
/// so. 0 when it is not that.
fn time(text: &str) -> i64 {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let read = || {
        if text.len() < 20 || !text.ends_with('Z') {
            return None;
        }
        let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
        // Days since 1970, by counting from 1 March.
        let (y, m) = if month > 2 {
            (year, month - 3)
        } else {
            (year - 1, month + 9)
        };
        let days = 365 * y + y.div_euclid(4) - y.div_euclid(100)
            + y.div_euclid(400)
            + (153 * m + 2) / 5
            + day
            - 1
            - 719_468;
        Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000)
    };
    read().unwrap_or(0)
}

/// Whether the answer's `Link` header names a next page.
fn has_next(headers: &HeaderMap) -> bool {
    headers
        .get_all(reqwest::header::LINK)
        .iter()
        .filter_map(|link| link.to_str().ok())
        .any(|link| link.contains("rel=\"next\""))
}

impl From<WireRepository> for Repository {
    fn from(wire: WireRepository) -> Self {
        Self {
            description: wire
                .description
                .filter(|text| !text.is_empty())
                .map(|text| cut(Some(text), 500)),
            clone_url: wire.clone_url,
            web_url: wire.html_url,
            is_private: wire.private,
            is_fork: wire.fork,
            is_archived: wire.archived,
            can_push: wire.permissions.unwrap_or_default().push,
            default_branch: wire.default_branch.unwrap_or_else(|| "main".to_owned()),
            size_bytes: wire.size.saturating_mul(1024),
            pushed_ms: wire.pushed_at.as_deref().map(time),
            full_name: wire.full_name,
        }
    }
}

impl From<WirePull> for PullRequest {
    fn from(wire: WirePull) -> Self {
        let state = if wire.merged_at.is_some() {
            State::Merged
        } else if wire.state == "closed" {
            State::Closed
        } else if wire.draft {
            State::Draft
        } else {
            State::Open
        };
        let same = match (&wire.head.repo, &wire.base.repo) {
            (Some(head), Some(base)) => head.full_name == base.full_name,
            _ => false,
        };
        Self {
            number: wire.number,
            title: cut(Some(wire.title), 500),
            author: login(wire.user),
            state,
            head: if same {
                wire.head.name
            } else {
                wire.head.label.unwrap_or(wire.head.name)
            },
            base: wire.base.name,
            created_ms: time(&wire.created_at),
            updated_ms: time(&wire.updated_at),
            web_url: wire.html_url,
        }
    }
}

impl From<WireComment> for Comment {
    fn from(wire: WireComment) -> Self {
        Self {
            id: wire.id,
            author: login(wire.user),
            body: cut(wire.body, 100_000),
            created_ms: wire.created_at.as_deref().map_or(0, time),
            line: wire.line.or(wire.original_line),
            path: wire.path,
            web_url: wire.html_url,
        }
    }
}

impl From<WireFile> for File {
    fn from(wire: WireFile) -> Self {
        Self {
            kind: match wire.status.as_str() {
                "added" | "copied" => ChangeKind::Added,
                "removed" => ChangeKind::Deleted,
                "renamed" => ChangeKind::Renamed,
                _ => ChangeKind::Modified,
            },
            path: wire.filename,
            old_path: wire.previous_filename,
            added: wire.additions,
            removed: wire.deletions,
            hunks: wire.patch.as_deref().map(read_hunks),
        }
    }
}

/// Reads the hunks of a unified diff, which is how GitHub sends one.
fn read_hunks(patch: &str) -> Vec<Hunk> {
    // "-12,5": where, and how many; one when it does not say.
    fn range(text: &str) -> Option<(u32, u32)> {
        let text = text.get(1..)?;
        match text.split_once(',') {
            Some((start, lines)) => Some((start.parse().ok()?, lines.parse().ok()?)),
            None => Some((text.parse().ok()?, 1)),
        }
    }
    fn begin(line: &str) -> Option<Hunk> {
        let (ranges, heading) = line.strip_prefix("@@ ")?.split_once(" @@")?;
        let (old, new) = ranges.split_once(' ')?;
        let ((old_start, old_lines), (new_start, new_lines)) = (range(old)?, range(new)?);
        let heading = heading.trim();
        Some(Hunk {
            old_start,
            old_lines,
            new_start,
            new_lines,
            heading: (!heading.is_empty()).then(|| heading.to_owned()),
            lines: Vec::new(),
        })
    }
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut old, mut new) = (0, 0);
    for line in patch.lines() {
        if let Some(hunk) = begin(line) {
            (old, new) = (hunk.old_start, hunk.new_start);
            hunks.push(hunk);
            continue;
        }
        let Some(hunk) = hunks.last_mut() else {
            continue;
        };
        let mut chars = line.chars();
        let kind = match chars.next() {
            Some('+') => LineKind::Added,
            Some('-') => LineKind::Removed,
            Some('\\') => continue,
            _ => LineKind::Same,
        };
        let read = Line {
            kind,
            old: (kind != LineKind::Added).then_some(old),
            new: (kind != LineKind::Removed).then_some(new),
            text: chars.as_str().to_owned(),
        };
        old = old.saturating_add(u32::from(read.old.is_some()));
        new = new.saturating_add(u32::from(read.new.is_some()));
        hunk.lines.push(read);
    }
    hunks
}

fn run_state(run: &WireRun) -> CheckState {
    if run.status != "completed" {
        return CheckState::Running;
    }
    match run.conclusion.as_deref() {
        Some("success") => CheckState::Passed,
        Some("neutral" | "skipped" | "stale") => CheckState::Skipped,
        _ => CheckState::Failed,
    }
}

/// A path segment, or a value in a query.
fn escaped(text: &str) -> String {
    percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC).to_string()
}

impl GitHub {
    /// GitHub at `at`, asked as the owner of `token` or as nobody.
    ///
    /// # Errors
    ///
    /// When the client cannot be made.
    pub fn new(at: Endpoints, token: Option<String>) -> Result<Self> {
        Ok(Self {
            client: ferry_store::backend::net::client(&TlsOptions::new())?,
            at,
            token: token.map(Zeroizing::new),
        })
    }

    /// The same GitHub, asked as the owner of `token`.
    #[must_use]
    pub fn with_token(&self, token: &str) -> Self {
        Self {
            token: Some(Zeroizing::new(token.trim().to_owned())),
            ..self.clone()
        }
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<(HeaderMap, Vec<u8>)> {
        let answered = tokio::time::timeout(PATIENCE, async {
            let mut answer: Response = request.send().await.map_err(|e| client_error(&e))?;
            let (status, headers) = (answer.status(), answer.headers().clone());
            let mut body = Vec::new();
            while let Some(piece) = answer.chunk().await.map_err(|e| client_error(&e))? {
                body.extend_from_slice(&piece);
                if body.len() > ANSWER {
                    return Err(odd().saying("the answer is too large"));
                }
            }
            Ok((status, headers, body))
        })
        .await
        .map_err(|_| {
            Error::from(
                ferry_store::Error::unreachable("GitHub did not answer in time")
                    .with_reason(ferry_store::Reason::Timeout),
            )
        })??;
        let (status, headers, body) = answered;
        if status.is_success() {
            return Ok((headers, body));
        }
        Err(self.refused(status, &headers, &body))
    }

    fn refused(&self, status: StatusCode, headers: &HeaderMap, body: &[u8]) -> Error {
        let said = serde_json::from_slice::<WireRefused>(body)
            .ok()
            .map(|refused| {
                let mut said = refused.message.unwrap_or_default();
                for error in refused.errors {
                    let more = match &error {
                        serde_json::Value::String(text) => Some(text.as_str()),
                        other => other.get("message").and_then(|text| text.as_str()),
                    };
                    if let Some(more) = more {
                        said.push_str(": ");
                        said.push_str(more);
                    }
                }
                cut(Some(said), 500)
            })
            .filter(|said| !said.is_empty())
            .unwrap_or_else(|| status.to_string());
        let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
        let limited = status == StatusCode::TOO_MANY_REQUESTS
            || (status == StatusCode::FORBIDDEN
                && (header("x-ratelimit-remaining") == Some("0")
                    || header("retry-after").is_some()));
        let error = match status {
            _ if limited => Error::new(Kind::Quota, "github.rate-limited"),
            StatusCode::UNAUTHORIZED => Error::new(Kind::Auth, "github.token.refused"),
            StatusCode::FORBIDDEN => Error::new(Kind::Permission, "github.permission"),
            StatusCode::NOT_FOUND | StatusCode::GONE => {
                Error::new(Kind::NotFound, "github.not-found")
            }
            StatusCode::UNPROCESSABLE_ENTITY => {
                let lower = said.to_lowercase();
                Error::new(
                    if lower.contains("already exists") {
                        Kind::Conflict
                    } else {
                        Kind::Unsupported
                    },
                    if lower.contains("already exists") {
                        "github.pull-request.exists"
                    } else if lower.contains("no commits between") {
                        "github.pull-request.nothing"
                    } else {
                        "github.pull-request.refused"
                    },
                )
            }
            _ if status.is_server_error() => {
                return ferry_store::Error::unreachable(format!("GitHub answered {status}")).into();
            }
            _ => odd(),
        };
        error.saying(said)
    }

    fn api(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let request = self
            .client
            .request(method, format!("{}{path}", self.at.api))
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header(USER_AGENT, "Ferry");
        match &self.token {
            Some(token) => request.bearer_auth(token.as_str()),
            None => request,
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<(T, bool)> {
        let (headers, body) = self.send(self.api(Method::GET, path)).await?;
        let read = serde_json::from_slice(&body).map_err(|error| odd().saying(error))?;
        Ok((read, has_next(&headers)))
    }

    async fn page<W: DeserializeOwned, T: From<W>>(
        &self,
        path: &str,
        page: u32,
    ) -> Result<Page<T>> {
        let page = page.max(1);
        let (items, more): (Vec<W>, bool) = self
            .get(&format!("{path}per_page={PAGE}&page={page}"))
            .await?;
        Ok(Page {
            items: items.into_iter().map(T::from).collect(),
            next: more.then_some(page + 1),
        })
    }

    /// Pages from the first on, until `most` items. `true`: there were
    /// more.
    async fn all<W: DeserializeOwned, T: From<W>>(
        &self,
        path: &str,
        most: usize,
    ) -> Result<(Vec<T>, bool)> {
        let (mut items, mut at) = (Vec::new(), 1);
        loop {
            let mut page = self.page::<W, T>(path, at).await?;
            items.append(&mut page.items);
            match page.next {
                Some(_) if items.len() >= most => return Ok((items, true)),
                Some(next) => at = next,
                None => return Ok((items, false)),
            }
        }
    }

    // ------------------------------------------------------ signing in

    async fn form<T: DeserializeOwned>(&self, path: &str, fields: &[(&str, &str)]) -> Result<T> {
        let body = fields
            .iter()
            .map(|(name, value)| format!("{name}={}", escaped(value)))
            .collect::<Vec<_>>()
            .join("&");
        let request = self
            .client
            .post(format!("{}{path}", self.at.site))
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, "Ferry")
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(body);
        let (_, body) = self.send(request).await?;
        // The text of the failure could hold a piece of the answer.
        serde_json::from_slice(&body).map_err(|_| odd())
    }

    /// Begins GitHub's device flow (RFC 8628).
    ///
    /// # Errors
    ///
    /// `Unsupported`, `github.sign-in.unavailable`, when GitHub does not know
    /// the client or the app has the flow turned off.
    pub async fn begin_device_flow(&self, client_id: &str, scopes: &str) -> Result<DeviceCode> {
        let answer: WireDevice = self
            .form(
                "/login/device/code",
                &[("client_id", client_id), ("scope", scopes)],
            )
            .await
            .map_err(|error| match error.code() {
                Some("github.not-found") => {
                    Error::new(Kind::Unsupported, "github.sign-in.unavailable")
                }
                _ => error,
            })?;
        if let Some(error) = answer.error {
            return Err(Error::new(Kind::Unsupported, "github.sign-in.unavailable").saying(error));
        }
        let (Some(device_code), Some(user_code), Some(verification_url)) = (
            answer.device_code,
            answer.user_code,
            answer.verification_uri,
        ) else {
            return Err(odd());
        };
        // The app opens this address: it must be GitHub's.
        if !verification_url.starts_with(&format!("{}/", self.at.site)) {
            return Err(odd());
        }
        Ok(DeviceCode {
            user_code,
            verification_url,
            expires_in: Duration::from_secs(answer.expires_in.unwrap_or(900).min(3600)),
            interval: Duration::from_secs(answer.interval.unwrap_or(5).clamp(1, 60)),
            device_code: Zeroizing::new(device_code),
        })
    }

    /// Asks once whether the user has entered the code.
    ///
    /// # Errors
    ///
    /// `Auth`: `github.sign-in.denied`, `github.sign-in.expired`.
    pub async fn poll_device_flow(&self, client_id: &str, code: &DeviceCode) -> Result<Poll> {
        let answer: WireToken = self
            .form(
                "/login/oauth/access_token",
                &[
                    ("client_id", client_id),
                    ("device_code", code.device_code.as_str()),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ],
            )
            .await?;
        if let Some(token) = answer.access_token.filter(|token| !token.is_empty()) {
            return Ok(Poll::Granted(Zeroizing::new(token)));
        }
        match answer.error.as_deref() {
            Some("authorization_pending") => Ok(Poll::Waiting(code.interval)),
            // RFC 8628 §3.5: five seconds more than before.
            Some("slow_down") => {
                Ok(Poll::Waiting(answer.interval.map_or(
                    code.interval + Duration::from_secs(5),
                    |seconds| Duration::from_secs(seconds.clamp(1, 120)),
                )))
            }
            Some("access_denied") => Err(Error::new(Kind::Auth, "github.sign-in.denied")),
            Some("expired_token" | "incorrect_device_code") => {
                Err(Error::new(Kind::Auth, "github.sign-in.expired"))
            }
            Some(other) => Err(Error::new(Kind::Unsupported, "github.sign-in.unavailable")
                .saying(cut(Some(other.to_owned()), 100))),
            None => Err(odd()),
        }
    }

    /// Whose token this is.
    ///
    /// # Errors
    ///
    /// `Auth`, `github.token.refused`, when GitHub does not take the token.
    pub async fn user(&self) -> Result<User> {
        let (user, _): (WireUser, _) = self.get("/user").await?;
        Ok(User {
            id: user.id,
            login: user.login,
            name: user.name.filter(|name| !name.trim().is_empty()),
        })
    }

    // ---------------------------------------------------- repositories

    /// The account's repositories, last pushed first, or the ones whose
    /// names match.
    ///
    /// # Errors
    ///
    /// As every call.
    pub async fn repositories(&self, query: Option<&str>, page: u32) -> Result<Page<Repository>> {
        let Some(query) = query.map(str::trim).filter(|query| !query.is_empty()) else {
            return self
                .page::<WireRepository, _>("/user/repos?sort=pushed&", page)
                .await;
        };
        // GitHub's own search finds neither what was shared with the
        // account nor, with some tokens, what is private. So the list is
        // read and searched here; it is a few hundred at most for nearly
        // everybody.
        let (all, _): (Vec<Repository>, _) = self
            .all::<WireRepository, _>("/user/repos?sort=pushed&", 1_000)
            .await?;
        let query = query.to_lowercase();
        let page = page.max(1);
        let size = usize::try_from(PAGE).unwrap_or(50);
        let skip = usize::try_from(page - 1).unwrap_or(0).saturating_mul(size);
        let mut found = all.into_iter().filter(|repository| {
            repository.full_name.to_lowercase().contains(&query)
                || repository
                    .description
                    .as_ref()
                    .is_some_and(|text| text.to_lowercase().contains(&query))
        });
        let items: Vec<Repository> = found.by_ref().skip(skip).take(size).collect();
        Ok(Page {
            next: found.next().map(|_| page + 1),
            items,
        })
    }

    /// One repository, `owner/name`.
    ///
    /// # Errors
    ///
    /// `NotFound`, `github.not-found`, also when the token may not see it.
    pub async fn repository(&self, name: &str) -> Result<Repository> {
        let (wire, _): (WireRepository, _) = self.get(&format!("/repos/{name}")).await?;
        Ok(wire.into())
    }

    // --------------------------------------------------- pull requests

    /// The pull requests of a repository, last changed first.
    ///
    /// # Errors
    ///
    /// As every call.
    pub async fn pull_requests(
        &self,
        name: &str,
        filter: Filter,
        page: u32,
    ) -> Result<Page<PullRequest>> {
        let state = match filter {
            Filter::Open => "open",
            Filter::Closed => "closed",
            Filter::All => "all",
        };
        self.page::<WirePull, _>(
            &format!("/repos/{name}/pulls?state={state}&sort=updated&direction=desc&"),
            page,
        )
        .await
    }

    /// One pull request with its description and checks.
    ///
    /// # Errors
    ///
    /// As every call.
    pub async fn pull_request(&self, name: &str, number: i64) -> Result<Detail> {
        let (mut wire, _): (WirePull, _) =
            self.get(&format!("/repos/{name}/pulls/{number}")).await?;
        let checks = match self.checks(name, &wire.head.sha).await {
            Ok(checks) => Some(checks),
            // A fine-grained token has a permission of its own for these.
            Err(error)
                if matches!(error.code(), Some("github.permission" | "github.not-found")) =>
            {
                None
            }
            Err(error) => return Err(error),
        };
        Ok(Detail {
            body: cut(wire.body.take(), 200_000),
            commits: wire.commits,
            changed_files: wire.changed_files,
            added: wire.additions,
            removed: wire.deletions,
            mergeable: wire.mergeable,
            checks,
            pull_request: wire.into(),
        })
    }

    async fn checks(&self, name: &str, commit: &str) -> Result<Vec<Check>> {
        if commit.is_empty() || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(Vec::new());
        }
        let base = format!("/repos/{name}/commits/{commit}");
        let (runs, _): (WireRuns, _) = self.get(&format!("{base}/check-runs?per_page=100")).await?;
        let (statuses, _): (WireStatuses, _) =
            self.get(&format!("{base}/status?per_page=100")).await?;
        let runs = runs.check_runs.into_iter().map(|run| Check {
            state: run_state(&run),
            name: run.name,
            summary: run
                .output
                .and_then(|output| output.title)
                .filter(|title| !title.is_empty())
                .map(|title| cut(Some(title), 300)),
            web_url: run.html_url,
        });
        let statuses = statuses.statuses.into_iter().map(|status| Check {
            state: match status.state.as_str() {
                "success" => CheckState::Passed,
                "pending" => CheckState::Running,
                _ => CheckState::Failed,
            },
            name: status.context,
            summary: status
                .description
                .filter(|text| !text.is_empty())
                .map(|text| cut(Some(text), 300)),
            web_url: status.target_url.filter(|url| !url.is_empty()),
        });
        Ok(runs.chain(statuses).collect())
    }

    /// The comments of a pull request, oldest first: on the whole, on its
    /// lines, and what reviews say. `true`: there are more than were read.
    ///
    /// # Errors
    ///
    /// As every call.
    pub async fn comments(&self, name: &str, number: i64) -> Result<(Vec<Comment>, bool)> {
        let mut comments: Vec<Comment> = Vec::new();
        let mut truncated = false;
        for path in [
            format!("/repos/{name}/issues/{number}/comments?"),
            format!("/repos/{name}/pulls/{number}/comments?"),
            format!("/repos/{name}/pulls/{number}/reviews?"),
        ] {
            let (mut some, more) = self.all::<WireComment, Comment>(&path, COMMENTS).await?;
            comments.append(&mut some);
            truncated |= more;
        }
        // An approval without a word is a review with an empty text.
        comments.retain(|comment| !comment.body.trim().is_empty());
        comments.sort_by_key(|comment| (comment.created_ms, comment.id));
        Ok((comments, truncated))
    }

    /// The files a pull request changes.
    ///
    /// # Errors
    ///
    /// As every call.
    pub async fn files(&self, name: &str, number: i64, page: u32) -> Result<Page<File>> {
        self.page::<WireFile, _>(&format!("/repos/{name}/pulls/{number}/files?"), page)
            .await
    }

    /// The open pull request from a branch of the repository itself.
    ///
    /// # Errors
    ///
    /// As every call.
    pub async fn open_pull_request_of(
        &self,
        name: &str,
        branch: &str,
    ) -> Result<Option<PullRequest>> {
        let owner = name.split('/').next().unwrap_or_default();
        let head = escaped(&format!("{owner}:{branch}"));
        let page: Page<PullRequest> = self
            .page::<WirePull, _>(&format!("/repos/{name}/pulls?state=open&head={head}&"), 1)
            .await?;
        // An unknown `head` is ignored by GitHub, which then lists all.
        Ok(page.items.into_iter().find(|found| found.head == branch))
    }

    /// Opens a pull request.
    ///
    /// # Errors
    ///
    /// `Conflict`, `github.pull-request.exists`; `Unsupported`,
    /// `github.pull-request.nothing` and `github.pull-request.refused`,
    /// the last with GitHub's words.
    pub async fn open_pull_request(&self, name: &str, draft: &Draft) -> Result<PullRequest> {
        let body = serde_json::to_vec(draft).map_err(Error::internal)?;
        let request = self
            .api(Method::POST, &format!("/repos/{name}/pulls"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body);
        let (_, body) = self.send(request).await?;
        let wire: WirePull = serde_json::from_slice(&body).map_err(|error| odd().saying(error))?;
        Ok(wire.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_read() {
        assert_eq!(time("1970-01-01T00:00:00Z"), 0);
        assert_eq!(time("2000-02-29T12:34:56Z"), 951_827_696_000);
        assert_eq!(time("2026-12-28T00:00:00Z"), 1_798_416_000_000);
        assert_eq!(time("yesterday"), 0);
        assert_eq!(time("2026-12-28T00:00:00+01:00"), 0);
        assert_eq!(time("日本語日本語日本語日Z"), 0);
    }

    #[test]
    fn a_patch_is_read_into_hunks() {
        let hunks = read_hunks(
            "@@ -1,3 +1,4 @@ fn main() {\n one\n-two\n+2\n+2.5\n three\n@@ -9 +10 @@\n-x\n+y\n\\ No newline at end of file",
        );
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].heading.as_deref(), Some("fn main() {"));
        let numbers: Vec<_> = hunks[0].lines.iter().map(|l| (l.old, l.new)).collect();
        assert_eq!(
            numbers,
            [
                (Some(1), Some(1)),
                (Some(2), None),
                (None, Some(2)),
                (None, Some(3)),
                (Some(3), Some(4))
            ]
        );
        assert_eq!((hunks[1].old_lines, hunks[1].new_start), (1, 10));
        assert_eq!(hunks[1].lines.len(), 2);
    }

    #[test]
    fn nothing_secret_is_printed() {
        let github = GitHub::new(Endpoints::default(), Some("hunter2".to_owned())).unwrap();
        assert!(!format!("{github:?}").contains("hunter2"));
        let granted = Poll::Granted(Zeroizing::new("hunter2".to_owned()));
        assert!(!format!("{granted:?}").contains("hunter2"));
    }

    #[test]
    fn the_no_reply_address_has_the_accounts_number() {
        let user = User {
            id: 583_231,
            login: "octocat".to_owned(),
            name: None,
        };
        assert_eq!(
            user.no_reply_address(),
            "583231+octocat@users.noreply.github.com"
        );
    }
}
