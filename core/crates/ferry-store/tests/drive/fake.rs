//! A fake Google Drive: an in-memory tree that speaks enough of Drive's v3
//! API, over real HTTP, for the backend to be run against it.
//!
//! **What this proves and what it does not.** The fake is written from
//! Google's documentation by the same hands as the client. Passing against
//! it proves the client is consistent with this project's reading of the
//! API: that requests are well-formed, that every documented answer is
//! handled, that the store's contract holds on top. It cannot prove the
//! reading is right. `make test-drive` runs the same suite against Google.
//!
//! The fake is strict where a real client bug would otherwise hide: an
//! unknown search, a piece of an upload that does not start where the last
//! one ended, a piece that is not a multiple of 256 KiB, or a request with
//! no valid token is refused, and a permanent delete is counted as a
//! violation (SPEC §8.5: Ferry only ever trashes).
//!
//! It behaves like Drive where Drive is awkward: duplicate names are
//! allowed, `name =` ignores case, pages can be short, Google documents
//! have no bytes, and a change feed reports only the latest state of each
//! file.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use md5::{Digest, Md5};
use serde_json::{Value, json};
use wiremock::matchers::any;
use wiremock::{Match, Mock, MockServer, Request, Respond, ResponseTemplate};

pub const FOLDER: &str = "application/vnd.google-apps.folder";
pub const SHORTCUT: &str = "application/vnd.google-apps.shortcut";
pub const DOCUMENT: &str = "application/vnd.google-apps.document";
pub const ROOT_ID: &str = "0AFakeMyDriveRootUk9PVA";
const PIECE_UNIT: u64 = 256 * 1024;

#[derive(Clone, Debug)]
pub struct FakeFile {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub parent: Option<String>,
    pub content: Vec<u8>,
    pub modified_ms: i64,
    pub created_ms: i64,
    pub revision: u64,
    pub version: u64,
    pub trashed: bool,
    pub owned: bool,
    pub shortcut_target: Option<String>,
}

impl FakeFile {
    fn is_folder(&self) -> bool {
        self.mime == FOLDER
    }

    fn has_bytes(&self) -> bool {
        !self.mime.starts_with("application/vnd.google-apps.")
    }

    fn json(&self) -> Value {
        let mut out = json!({
            "kind": "drive#file",
            "id": self.id,
            "name": self.name,
            "mimeType": self.mime,
            "parents": self.parent.iter().collect::<Vec<_>>(),
            "modifiedTime": rfc3339(self.modified_ms),
            "createdTime": rfc3339(self.created_ms),
            "version": self.version.to_string(),
            "trashed": self.trashed,
            "ownedByMe": self.owned,
            "webViewLink": format!("https://drive.google.com/file/d/{}/view", self.id),
            "capabilities": {
                "canEdit": true,
                "canTrash": self.owned,
                "canDownload": self.has_bytes(),
                "canAddChildren": self.is_folder(),
            },
        });
        let map = out.as_object_mut().unwrap();
        if self.has_bytes() {
            map.insert("size".into(), json!(self.content.len().to_string()));
            map.insert(
                "md5Checksum".into(),
                json!(hex(&Md5::digest(&self.content))),
            );
            map.insert(
                "headRevisionId".into(),
                json!(format!("0B{}rev{:06}", self.id, self.revision)),
            );
        }
        if let Some(target) = &self.shortcut_target {
            map.insert(
                "shortcutDetails".into(),
                json!({"targetId": target, "targetMimeType": "application/pdf"}),
            );
        }
        out
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Milliseconds since 1970 as Drive writes them.
pub fn rfc3339(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let frac = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{frac:03}Z",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

/// Parses what `rfc3339` writes (and nothing looser).
pub fn parse_rfc3339(text: &str) -> Option<i64> {
    let n = |a: usize, b: usize| text.get(a..b)?.parse::<i64>().ok();
    if text.len() != 24 || !text.ends_with('Z') {
        return None;
    }
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (hh, mm, ss, ms) = (n(11, 13)?, n(14, 16)?, n(17, 19)?, n(20, 23)?);
    let yy = if m <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy.rem_euclid(400);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + hh * 3600 + mm * 60 + ss) * 1000 + ms)
}

struct Session {
    existing: Option<String>,
    metadata: Value,
    declared: Option<u64>,
    received: Vec<u8>,
    done: Option<String>,
}

/// A failure to inject, once, into the next request that matches.
#[derive(Clone, Debug)]
pub enum Fault {
    /// Answer with this status and reason instead of doing the work.
    Status {
        method: &'static str,
        /// The request path must contain this.
        path: &'static str,
        status: u16,
        reason: &'static str,
        retry_after: Option<u64>,
    },
    /// The next piece of a resumable upload: keep only its first `keep`
    /// bytes, then fail with 503, as a server that fell over mid-piece.
    PartialPiece { keep: u64 },
    /// The next piece of a resumable upload: keep its first `keep` bytes,
    /// then drop the connection with no answer at all.
    DroppedPiece { keep: u64 },
    /// The next request to an upload session finds it expired.
    SessionGone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logged {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body_len: usize,
}

impl Logged {
    pub fn query(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

pub struct State {
    pub files: BTreeMap<String, FakeFile>,
    next_id: u64,
    clock_ms: i64,
    /// (sequence, file ID, removed for good).
    changes: Vec<(u64, String, bool)>,
    change_seq: u64,
    sessions: HashMap<String, Session>,
    next_session: u64,
    base: String,
    faults: Vec<Fault>,
    pub log: Vec<Logged>,
    valid_tokens: HashSet<String>,
    pub refresh_token: Option<String>,
    tokens_issued: u64,
    pub token_refreshes: u64,
    pub revoked: Vec<String>,
    /// Calls to `files.delete`. Ferry must never make one.
    pub permanent_deletes: u64,
    /// Never return more than this many items per page, whatever was asked.
    pub max_page: Option<usize>,
    /// Put an empty page with a token before the real first page of each
    /// search, as Drive sometimes does.
    pub empty_first_page: bool,
    /// Make a search over several parents return nothing, as Drive has
    /// been seen to.
    pub break_multi_parent_search: bool,
    /// Ignore `Range` on downloads and send the whole file with a 200.
    pub ignore_range: bool,
    pub quota_limit: Option<u64>,
    /// The picture Drive drew of a file, by file ID. A file with none
    /// says `hasThumbnail: false` and carries no link.
    pub thumbnails: HashMap<String, Vec<u8>>,
    /// A thumbnail link to hand out in place of the fake's own, by file
    /// ID: a link that has expired, or one that leads somewhere else.
    pub thumbnail_links: HashMap<String, String>,
}

/// The fake. Clone it freely; every clone is the same Drive.
#[derive(Clone)]
pub struct FakeDrive {
    state: Arc<Mutex<State>>,
}

struct Drops(FakeDrive);

impl Match for Drops {
    fn matches(&self, request: &Request) -> bool {
        let state = self.0.lock();
        request.method.as_str() == "PUT"
            && request.url.path().starts_with("/upload/session/")
            && !is_status_question(request)
            && matches!(state.faults.first(), Some(Fault::DroppedPiece { .. }))
    }
}

#[derive(Debug)]
struct Dropped;

impl std::fmt::Display for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the fake dropped the connection")
    }
}

impl std::error::Error for Dropped {}

fn is_status_question(request: &Request) -> bool {
    header(request, "content-range").is_some_and(|range| range.starts_with("bytes */"))
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.headers.get(name).and_then(|v| v.to_str().ok())
}

fn error(status: u16, reason: &str, message: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({
        "error": {
            "code": status,
            "message": message,
            "errors": [{"domain": "global", "reason": reason, "message": message}],
        }
    }))
}

fn ok(value: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(value)
}

impl FakeDrive {
    /// Starts a server with an empty Drive behind it.
    pub async fn start() -> (Self, MockServer) {
        let server = crate::own_server().await;
        let fake = Self {
            state: Arc::new(Mutex::new(State {
                files: BTreeMap::new(),
                next_id: 1,
                clock_ms: 1_800_000_000_000,
                changes: Vec::new(),
                change_seq: 100,
                sessions: HashMap::new(),
                next_session: 1,
                base: server.uri(),
                faults: Vec::new(),
                log: Vec::new(),
                valid_tokens: HashSet::new(),
                refresh_token: Some("1//fake-refresh-token".to_owned()),
                tokens_issued: 0,
                token_refreshes: 0,
                revoked: Vec::new(),
                permanent_deletes: 0,
                max_page: None,
                empty_first_page: false,
                break_multi_parent_search: false,
                ignore_range: false,
                quota_limit: Some(15 * 1024 * 1024 * 1024),
                thumbnails: HashMap::new(),
                thumbnail_links: HashMap::new(),
            })),
        };
        fake.lock().files.insert(
            ROOT_ID.to_owned(),
            FakeFile {
                id: ROOT_ID.to_owned(),
                name: "My Drive".to_owned(),
                mime: FOLDER.to_owned(),
                parent: None,
                content: Vec::new(),
                modified_ms: 1_700_000_000_000,
                created_ms: 1_700_000_000_000,
                revision: 0,
                version: 1,
                trashed: false,
                owned: true,
                shortcut_target: None,
            },
        );
        let dropper = fake.clone();
        Mock::given(Drops(fake.clone()))
            .respond_with_err(move |request: &Request| {
                dropper.drop_piece(request);
                Dropped
            })
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(any())
            .respond_with(fake.clone())
            .with_priority(5)
            .mount(&server)
            .await;
        (fake, server)
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    // ----- What a test does to the Drive behind the client's back -----

    pub fn inject(&self, fault: Fault) {
        self.lock().faults.push(fault);
    }

    /// Makes every access token handed out so far worthless.
    pub fn expire_access_tokens(&self) {
        self.lock().valid_tokens.clear();
    }

    /// Makes the refresh token worthless: the user revoked access.
    pub fn revoke_grant(&self) {
        let mut state = self.lock();
        state.refresh_token = None;
        state.valid_tokens.clear();
    }

    pub fn add(&self, parent: &str, name: &str, mime: &str, content: &[u8]) -> String {
        let mut state = self.lock();
        state.create(parent, name, mime, content.to_vec(), None)
    }

    /// Gives a file the picture Drive would have drawn of it.
    pub fn set_thumbnail(&self, id: &str, picture: &[u8]) {
        self.lock()
            .thumbnails
            .insert(id.to_owned(), picture.to_vec());
    }

    pub fn add_folder(&self, parent: &str, name: &str) -> String {
        self.add(parent, name, FOLDER, b"")
    }

    pub fn add_shortcut(&self, parent: &str, name: &str, target: &str) -> String {
        let id = self.add(parent, name, SHORTCUT, b"");
        self.lock().files.get_mut(&id).unwrap().shortcut_target = Some(target.to_owned());
        id
    }

    pub fn set_modified(&self, id: &str, ms: i64) {
        self.lock().files.get_mut(id).unwrap().modified_ms = ms;
    }

    pub fn set_created(&self, id: &str, ms: i64) {
        self.lock().files.get_mut(id).unwrap().created_ms = ms;
    }

    pub fn set_owned(&self, id: &str, owned: bool) {
        self.lock().files.get_mut(id).unwrap().owned = owned;
    }

    /// Someone else renames or moves an item.
    pub fn rename(&self, id: &str, name: &str, parent: Option<&str>) {
        let mut state = self.lock();
        let file = state.files.get_mut(id).unwrap();
        file.name = name.to_owned();
        if let Some(parent) = parent {
            file.parent = Some(parent.to_owned());
        }
        state.touch(id);
    }

    /// Someone else moves an item to the trash.
    pub fn trash(&self, id: &str) {
        let mut state = self.lock();
        state.files.get_mut(id).unwrap().trashed = true;
        state.touch(id);
    }

    /// Someone else deletes an item for good.
    pub fn purge(&self, id: &str) {
        let mut state = self.lock();
        state.files.remove(id);
        state.note_change(id, true);
    }

    pub fn file(&self, id: &str) -> Option<FakeFile> {
        self.lock().files.get(id).cloned()
    }

    /// Every item that is not in the trash, by name.
    pub fn named(&self, name: &str) -> Vec<FakeFile> {
        self.lock()
            .files
            .values()
            .filter(|f| f.name == name && !f.trashed)
            .cloned()
            .collect()
    }

    pub fn trashed(&self) -> Vec<FakeFile> {
        self.lock()
            .files
            .values()
            .filter(|f| f.trashed)
            .cloned()
            .collect()
    }

    pub fn log(&self) -> Vec<Logged> {
        self.lock().log.clone()
    }

    pub fn clear_log(&self) {
        self.lock().log.clear();
    }

    /// How many requests since the log was last cleared went to `path`.
    pub fn count(&self, method: &str, path_contains: &str) -> usize {
        self.lock()
            .log
            .iter()
            .filter(|l| l.method == method && l.path.contains(path_contains))
            .count()
    }

    fn drop_piece(&self, request: &Request) {
        let mut state = self.lock();
        state.record(request);
        let Some(Fault::DroppedPiece { keep }) = state.faults.first().cloned() else {
            return;
        };
        state.faults.remove(0);
        let id = request
            .url
            .path()
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_owned();
        if let Some(session) = state.sessions.get_mut(&id) {
            let keep = usize::try_from(keep).unwrap().min(request.body.len());
            session.received.extend_from_slice(&request.body[..keep]);
        }
    }
}

impl State {
    fn now(&mut self) -> i64 {
        self.clock_ms += 1_000;
        self.clock_ms
    }

    fn note_change(&mut self, id: &str, removed: bool) {
        // Drive reports the latest state of each file, once.
        self.changes.retain(|(_, changed, _)| changed != id);
        self.change_seq += 1;
        self.changes.push((self.change_seq, id.to_owned(), removed));
    }

    fn touch(&mut self, id: &str) {
        if let Some(file) = self.files.get_mut(id) {
            file.version += 1;
        }
        self.note_change(id, false);
    }

    fn create(
        &mut self,
        parent: &str,
        name: &str,
        mime: &str,
        content: Vec<u8>,
        modified: Option<i64>,
    ) -> String {
        let id = format!("1Fake{:08}xYz", self.next_id);
        self.next_id += 1;
        let now = self.now();
        self.files.insert(
            id.clone(),
            FakeFile {
                id: id.clone(),
                name: name.to_owned(),
                mime: mime.to_owned(),
                parent: Some(parent.to_owned()),
                content,
                modified_ms: modified.unwrap_or(now),
                created_ms: now,
                revision: 1,
                version: 1,
                trashed: false,
                owned: true,
                shortcut_target: None,
            },
        );
        // A folder's own modified time moves when its contents do.
        if let Some(folder) = self.files.get_mut(parent) {
            folder.modified_ms = now;
        }
        self.note_change(&id, false);
        id
    }

    fn record(&mut self, request: &Request) {
        self.log.push(Logged {
            method: request.method.to_string(),
            path: request.url.path().to_owned(),
            query: request
                .url
                .query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect(),
            headers: request
                .headers
                .iter()
                .filter_map(|(k, v)| Some((k.to_string(), v.to_str().ok()?.to_owned())))
                .collect(),
            body_len: request.body.len(),
        });
    }

    fn resolve<'a>(&self, id: &'a str) -> &'a str {
        if id == "root" { ROOT_ID } else { id }
    }

    /// Is the item, or any folder above it, in the trash?
    fn in_trash(&self, id: &str) -> bool {
        let mut at = Some(id.to_owned());
        while let Some(current) = at {
            match self.files.get(&current) {
                Some(file) if file.trashed => return true,
                Some(file) => at = file.parent.clone(),
                None => return false,
            }
        }
        false
    }

    fn file_json(&self, id: &str) -> Value {
        let mut value = self.files[id].json();
        if self.in_trash(id) {
            value["trashed"] = json!(true);
        }
        value
    }
}

/// A search, parsed. Only the forms Drive documents and Ferry sends.
#[derive(Debug, PartialEq)]
enum Term {
    InParents(Vec<String>),
    Name(String),
    Trashed(bool),
}

fn parse_query(q: &str) -> Option<Vec<Term>> {
    let mut tokens: Vec<String> = Vec::new();
    let mut chars = q.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            ' ' => {
                chars.next();
            }
            '(' | ')' | '=' => {
                tokens.push(c.to_string());
                chars.next();
            }
            '\'' => {
                chars.next();
                let mut text = String::from("'");
                loop {
                    match chars.next()? {
                        '\\' => text.push(chars.next()?),
                        '\'' => break,
                        other => text.push(other),
                    }
                }
                tokens.push(text);
            }
            _ => {
                let mut word = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_alphanumeric() {
                        word.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if word.is_empty() {
                    return None;
                }
                tokens.push(word);
            }
        }
    }
    let quoted = |t: &String| t.strip_prefix('\'').map(str::to_owned);
    let mut terms = Vec::new();
    let mut i = 0;
    let mut expect_and = false;
    while i < tokens.len() {
        if expect_and {
            if tokens[i] != "and" {
                return None;
            }
            i += 1;
            expect_and = false;
            continue;
        }
        if tokens[i] == "(" {
            let mut parents = Vec::new();
            i += 1;
            loop {
                parents.push(quoted(tokens.get(i)?)?);
                if tokens.get(i + 1)? != "in" || tokens.get(i + 2)? != "parents" {
                    return None;
                }
                i += 3;
                match tokens.get(i)?.as_str() {
                    "or" => i += 1,
                    ")" => {
                        i += 1;
                        break;
                    }
                    _ => return None,
                }
            }
            terms.push(Term::InParents(parents));
        } else if let Some(id) = quoted(&tokens[i]) {
            if tokens.get(i + 1)? != "in" || tokens.get(i + 2)? != "parents" {
                return None;
            }
            terms.push(Term::InParents(vec![id]));
            i += 3;
        } else if tokens[i] == "name" {
            if tokens.get(i + 1)? != "=" {
                return None;
            }
            terms.push(Term::Name(quoted(tokens.get(i + 2)?)?));
            i += 3;
        } else if tokens[i] == "trashed" {
            if tokens.get(i + 1)? != "=" {
                return None;
            }
            terms.push(Term::Trashed(match tokens.get(i + 2)?.as_str() {
                "true" => true,
                "false" => false,
                _ => return None,
            }));
            i += 3;
        } else {
            return None;
        }
        expect_and = true;
    }
    (!terms.is_empty() && expect_and).then_some(terms)
}

/// Splits a `multipart/related` upload into its metadata and its bytes.
fn split_multipart(content_type: &str, body: &[u8]) -> Option<(Value, Vec<u8>)> {
    let boundary = content_type.split("boundary=").nth(1)?.trim_matches('"');
    let open = format!("--{boundary}\r\n").into_bytes();
    let middle = format!("\r\n--{boundary}\r\n").into_bytes();
    let close = format!("\r\n--{boundary}--").into_bytes();
    let find = |hay: &[u8], needle: &[u8], from: usize| {
        hay[from..]
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|p| p + from)
    };
    if !body.starts_with(&open) {
        return None;
    }
    let head_end = find(body, b"\r\n\r\n", open.len())?;
    let json_end = find(body, &middle, head_end + 4)?;
    let metadata: Value = serde_json::from_slice(&body[head_end + 4..json_end]).ok()?;
    let media_head_end = find(body, b"\r\n\r\n", json_end + middle.len())?;
    // The closing boundary is the last one: the bytes may contain anything.
    let tail = body.len().checked_sub(close.len() + 2)?;
    let close_at = if body[tail..].starts_with(&close) {
        tail
    } else {
        body.len()
            .checked_sub(close.len())
            .filter(|&at| body[at..] == close[..])?
    };
    Some((metadata, body[media_head_end + 4..close_at].to_vec()))
}

impl Respond for FakeDrive {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut state = self.lock();
        state.record(request);
        let method = request.method.as_str().to_owned();
        let path = request.url.path().to_owned();
        let query: HashMap<String, String> = request
            .url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        // Sign-in needs no token.
        if path == "/token" {
            return state.token(request);
        }
        if path == "/revoke" {
            let form: HashMap<String, String> = url_form(&request.body).into_iter().collect();
            let token = form.get("token").cloned().unwrap_or_default();
            if state.refresh_token.as_deref() == Some(token.as_str()) {
                state.refresh_token = None;
                state.valid_tokens.clear();
                state.revoked.push(token);
                return ResponseTemplate::new(200).set_body_json(json!({}));
            }
            return ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_token"}));
        }

        // An injected failure for this request?
        let injected = state.faults.iter().position(|fault| match fault {
            Fault::Status {
                method: m, path: p, ..
            } => *m == method && path.contains(p),
            _ => false,
        });
        if let Some(at) = injected
            && let Fault::Status {
                status,
                reason,
                retry_after,
                ..
            } = state.faults.remove(at)
        {
            let mut response = error(status, reason, "injected by the test");
            if let Some(seconds) = retry_after {
                response = response.insert_header("Retry-After", seconds.to_string());
            }
            return response;
        }

        // Everything else needs a token that is still good.
        let bearer = header(request, "authorization").and_then(|v| v.strip_prefix("Bearer "));
        // An upload session's address is itself the permission: a request
        // to it needs no token, but a token that is sent must be good.
        let authorized = match bearer {
            Some(token) => state.valid_tokens.contains(token),
            None => path.starts_with("/upload/session/"),
        };
        if !authorized {
            return error(401, "authError", "Invalid Credentials");
        }

        let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
        match (method.as_str(), segments.as_slice()) {
            ("GET", ["drive", "v3", "about"]) => {
                let used: u64 = state.files.values().map(|f| f.content.len() as u64).sum();
                let mut quota =
                    json!({"usage": used.to_string(), "usageInDrive": used.to_string()});
                if let Some(limit) = state.quota_limit {
                    quota["limit"] = json!(limit.to_string());
                }
                ok(json!({
                    "storageQuota": quota,
                    "user": {"displayName": "Fake Tester", "emailAddress": "tester@example.com"},
                }))
            }
            ("GET", ["drive", "v3", "files"]) => state.list(&query),
            ("GET", ["drive", "v3", "changes", "startPageToken"]) => {
                ok(json!({"startPageToken": (state.change_seq + 1).to_string()}))
            }
            ("GET", ["drive", "v3", "changes"]) => state.list_changes(&query),
            ("GET", ["drive", "v3", "files", id]) => {
                let id = state.resolve(id).to_owned();
                if !state.files.contains_key(&id) {
                    return error(404, "notFound", &format!("File not found: {id}."));
                }
                if query.get("alt").map(String::as_str) == Some("media") {
                    return state.download(&id, header(request, "range"));
                }
                // The picture's link is given only to whoever asks for it
                // by name, as Drive gives any field.
                if query
                    .get("fields")
                    .is_some_and(|fields| fields.contains("thumbnailLink"))
                {
                    let link = state.thumbnail_links.get(&id).cloned().or_else(|| {
                        state
                            .thumbnails
                            .contains_key(&id)
                            .then(|| format!("{}/thumb/{id}=s220", state.base))
                    });
                    let mut answer = json!({"hasThumbnail": link.is_some()});
                    if let Some(link) = link {
                        answer["thumbnailLink"] = json!(link);
                    }
                    return ok(answer);
                }
                ok(state.file_json(&id))
            }
            // A thumbnail link: the file's ID, then the size asked for.
            ("GET", ["thumb", link]) => {
                let id = link.split_once("=s").map_or(*link, |(id, _)| id);
                match state.thumbnails.get(id) {
                    Some(picture) => {
                        ResponseTemplate::new(200).set_body_raw(picture.clone(), "image/jpeg")
                    }
                    None => ResponseTemplate::new(404).set_body_string("Not Found"),
                }
            }
            ("POST", ["drive", "v3", "files"]) => {
                let Ok(metadata) = serde_json::from_slice::<Value>(&request.body) else {
                    return error(400, "parseError", "Parse Error");
                };
                match state.create_from(&metadata, Vec::new()) {
                    Ok(id) => ok(state.file_json(&id)),
                    Err(response) => response,
                }
            }
            ("PATCH", ["drive", "v3", "files", id]) => {
                let id = (*id).to_owned();
                let Ok(metadata) = serde_json::from_slice::<Value>(&request.body) else {
                    return error(400, "parseError", "Parse Error");
                };
                state.update(&id, &metadata, &query)
            }
            ("POST", ["drive", "v3", "files", id, "copy"]) => {
                let Some(source) = state.files.get(*id).cloned() else {
                    return error(404, "notFound", "File not found.");
                };
                if source.is_folder() {
                    return error(403, "cannotCopyFolder", "Folders cannot be copied.");
                }
                let metadata: Value = serde_json::from_slice(&request.body).unwrap_or(json!({}));
                let parent = metadata["parents"][0]
                    .as_str()
                    .map(str::to_owned)
                    .or(source.parent.clone())
                    .unwrap_or_else(|| ROOT_ID.to_owned());
                let name = metadata["name"].as_str().unwrap_or(&source.name).to_owned();
                let modified = metadata["modifiedTime"].as_str().and_then(parse_rfc3339);
                let copy = state.create(&parent, &name, &source.mime, source.content, modified);
                ok(state.file_json(&copy))
            }
            ("DELETE", ["drive", "v3", "files", _]) => {
                // Ferry never deletes for good (SPEC §8.5).
                state.permanent_deletes += 1;
                error(
                    403,
                    "ferryMustNeverDeleteForGood",
                    "files.delete was called",
                )
            }
            ("POST", ["upload", "drive", "v3", "files"]) => {
                state.begin_upload(request, &query, None)
            }
            ("PATCH", ["upload", "drive", "v3", "files", id]) => {
                let id = (*id).to_owned();
                if !state.files.contains_key(&id) {
                    return error(404, "notFound", "File not found.");
                }
                state.begin_upload(request, &query, Some(id))
            }
            ("PUT", ["upload", "session", id]) => state.piece(id, request),
            ("DELETE", ["upload", "session", id]) => {
                state.sessions.remove(*id);
                ResponseTemplate::new(499)
            }
            _ => error(404, "notFound", &format!("the fake has no {method} {path}")),
        }
    }
}

fn url_form(body: &[u8]) -> Vec<(String, String)> {
    reqwest::Url::parse(&format!("http://x/?{}", String::from_utf8_lossy(body)))
        .map(|url| {
            url.query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        })
        .unwrap_or_default()
}

impl State {
    fn token(&mut self, request: &Request) -> ResponseTemplate {
        let form: HashMap<String, String> = url_form(&request.body).into_iter().collect();
        let refusal = |code: &str, description: &str| {
            ResponseTemplate::new(400)
                .set_body_json(json!({"error": code, "error_description": description}))
        };
        match form.get("grant_type").map(String::as_str) {
            Some("refresh_token") => {
                if form.get("refresh_token") != self.refresh_token.as_ref()
                    || self.refresh_token.is_none()
                {
                    return refusal("invalid_grant", "Token has been expired or revoked.");
                }
                self.token_refreshes += 1;
            }
            Some("authorization_code") => {
                if form.get("code").map(String::as_str) != Some("4/fake-authorization-code")
                    || form.get("code_verifier").is_none_or(|v| v.len() < 43)
                {
                    return refusal("invalid_grant", "Bad Request");
                }
                self.refresh_token = Some("1//fake-refresh-token".to_owned());
            }
            _ => return refusal("unsupported_grant_type", "Invalid grant_type"),
        }
        self.tokens_issued += 1;
        let access = format!("ya29.fake-access-{}", self.tokens_issued);
        self.valid_tokens.insert(access.clone());
        let mut answer = json!({
            "access_token": access,
            "expires_in": 3599,
            "scope": "https://www.googleapis.com/auth/drive",
            "token_type": "Bearer",
        });
        if form.get("grant_type").map(String::as_str) == Some("authorization_code") {
            answer["refresh_token"] = json!(self.refresh_token);
        }
        ok(answer)
    }

    fn list(&mut self, query: &HashMap<String, String>) -> ResponseTemplate {
        let Some(terms) = query.get("q").and_then(|q| parse_query(q)) else {
            return error(
                400,
                "invalid",
                "Invalid Value (the fake does not know this search)",
            );
        };
        let multi_parent = terms
            .iter()
            .any(|term| matches!(term, Term::InParents(parents) if parents.len() > 1));
        let mut found: Vec<&FakeFile> = self
            .files
            .values()
            .filter(|file| {
                terms.iter().all(|term| match term {
                    Term::InParents(parents) => {
                        file.parent.as_ref().is_some_and(|p| parents.contains(p))
                    }
                    // Drive's `=` on names is not exact: it ignores case.
                    Term::Name(name) => file.name.to_lowercase() == name.to_lowercase(),
                    Term::Trashed(wanted) => self.in_trash(&file.id) == *wanted,
                })
            })
            .collect();
        if multi_parent && self.break_multi_parent_search {
            found.clear();
        }
        let asked: usize = query
            .get("pageSize")
            .and_then(|n| n.parse().ok())
            .unwrap_or(100);
        let size = asked.min(self.max_page.unwrap_or(1000)).clamp(1, 1000);
        let (offset, primed) = match query.get("pageToken").map(String::as_str) {
            None => (0, false),
            Some(token) => match token.strip_prefix("~!!~page-").and_then(|n| n.parse().ok()) {
                Some(offset) => (offset, true),
                None => return error(400, "invalid", "Invalid Value (page token)"),
            },
        };
        if self.empty_first_page && !primed {
            return ok(
                json!({"files": [], "nextPageToken": "~!!~page-0", "incompleteSearch": false}),
            );
        }
        let page: Vec<Value> = found
            .iter()
            .skip(offset)
            .take(size)
            .map(|file| self.file_json(&file.id))
            .collect();
        let mut answer =
            json!({"kind": "drive#fileList", "incompleteSearch": false, "files": page});
        if offset + size < found.len() {
            answer["nextPageToken"] = json!(format!("~!!~page-{}", offset + size));
        }
        ok(answer)
    }

    fn list_changes(&mut self, query: &HashMap<String, String>) -> ResponseTemplate {
        let Some(from) = query.get("pageToken").and_then(|t| t.parse::<u64>().ok()) else {
            return error(400, "invalid", "Invalid Value (page token)");
        };
        let size: usize = query
            .get("pageSize")
            .and_then(|n| n.parse().ok())
            .unwrap_or(100)
            .min(self.max_page.unwrap_or(1000))
            .clamp(1, 1000);
        let pending: Vec<(u64, String, bool)> = self
            .changes
            .iter()
            .filter(|(seq, _, _)| *seq >= from)
            .cloned()
            .collect();
        let page: Vec<Value> = pending
            .iter()
            .take(size)
            .map(|(_, id, removed)| {
                let mut change = json!({
                    "kind": "drive#change", "changeType": "file", "fileId": id, "removed": removed,
                });
                if !removed && self.files.contains_key(id) {
                    change["file"] = self.file_json(id);
                }
                change
            })
            .collect();
        let mut answer = json!({"kind": "drive#changeList", "changes": page});
        if pending.len() > size {
            answer["nextPageToken"] = json!((pending[size].0).to_string());
        } else {
            answer["newStartPageToken"] = json!((self.change_seq + 1).to_string());
        }
        ok(answer)
    }

    fn download(&self, id: &str, range: Option<&str>) -> ResponseTemplate {
        let file = &self.files[id];
        if !file.has_bytes() {
            return error(
                403,
                "fileNotDownloadable",
                "Only files with binary content can be downloaded. Use Export with Docs Editors files.",
            );
        }
        let size = file.content.len() as u64;
        let Some(range) = range.filter(|_| !self.ignore_range) else {
            return ResponseTemplate::new(200)
                .set_body_raw(file.content.clone(), "application/octet-stream");
        };
        let parsed = range.strip_prefix("bytes=").and_then(|spec| {
            let (first, last) = spec.split_once('-')?;
            let first: u64 = first.parse().ok()?;
            let last: Option<u64> = if last.is_empty() {
                None
            } else {
                Some(last.parse().ok()?)
            };
            Some((first, last))
        });
        let Some((first, last)) = parsed else {
            return error(400, "badRequest", "Bad Range");
        };
        if first >= size {
            return ResponseTemplate::new(416)
                .insert_header("Content-Range", format!("bytes */{size}"));
        }
        let last = last.unwrap_or(size - 1).min(size - 1);
        ResponseTemplate::new(206)
            .insert_header("Content-Range", format!("bytes {first}-{last}/{size}"))
            .set_body_raw(
                file.content[first as usize..=last as usize].to_vec(),
                "application/octet-stream",
            )
    }

    fn create_from(
        &mut self,
        metadata: &Value,
        content: Vec<u8>,
    ) -> Result<String, ResponseTemplate> {
        let Some(name) = metadata["name"].as_str() else {
            return Err(error(400, "badRequest", "a new file needs a name"));
        };
        let parent = metadata["parents"][0]
            .as_str()
            .unwrap_or(ROOT_ID)
            .to_owned();
        let parent = self.resolve(&parent).to_owned();
        if !self.files.get(&parent).is_some_and(FakeFile::is_folder) {
            return Err(error(
                404,
                "notFound",
                &format!("File not found: {parent}."),
            ));
        }
        let mime = metadata["mimeType"]
            .as_str()
            .unwrap_or("application/octet-stream");
        let modified = match metadata.get("modifiedTime") {
            None => None,
            Some(text) => match text.as_str().and_then(parse_rfc3339) {
                Some(ms) => Some(ms),
                None => return Err(error(400, "invalid", "Invalid Value (modifiedTime)")),
            },
        };
        Ok(self.create(&parent, name, mime, content, modified))
    }

    fn update(
        &mut self,
        id: &str,
        metadata: &Value,
        query: &HashMap<String, String>,
    ) -> ResponseTemplate {
        let Some(file) = self.files.get(id).cloned() else {
            return error(404, "notFound", &format!("File not found: {id}."));
        };
        if metadata["trashed"].as_bool() == Some(true) && !file.owned {
            // Only the owner can trash a file.
            return error(
                403,
                "insufficientFilePermissions",
                "The user does not have sufficient permissions for this file.",
            );
        }
        if let Some(parent) = query.get("addParents") {
            if !self.files.get(parent).is_some_and(FakeFile::is_folder) {
                return error(404, "notFound", &format!("File not found: {parent}."));
            }
            if query.get("removeParents") != file.parent.as_ref() {
                return error(
                    403,
                    "cannotAddParent",
                    "A file can only have one parent: removeParents must name the current one.",
                );
            }
        }
        let modified = match metadata.get("modifiedTime") {
            None => None,
            Some(text) => match text.as_str().and_then(parse_rfc3339) {
                Some(ms) => Some(ms),
                None => return error(400, "invalid", "Invalid Value (modifiedTime)"),
            },
        };
        let entry = self.files.get_mut(id).unwrap();
        if let Some(name) = metadata["name"].as_str() {
            entry.name = name.to_owned();
        }
        if let Some(trashed) = metadata["trashed"].as_bool() {
            entry.trashed = trashed;
        }
        if let Some(ms) = modified {
            entry.modified_ms = ms;
        }
        if let Some(parent) = query.get("addParents") {
            entry.parent = Some(parent.clone());
        }
        self.touch(id);
        ok(self.file_json(id))
    }

    /// Stores uploaded bytes as a new file or as new content of an old one.
    fn store(
        &mut self,
        existing: Option<&str>,
        metadata: &Value,
        content: Vec<u8>,
    ) -> Result<String, ResponseTemplate> {
        match existing {
            None => self.create_from(metadata, content),
            Some(id) => {
                let modified = metadata["modifiedTime"].as_str().and_then(parse_rfc3339);
                let now = self.now();
                let Some(file) = self.files.get_mut(id) else {
                    return Err(error(404, "notFound", "File not found."));
                };
                file.content = content;
                file.revision += 1;
                file.modified_ms = modified.unwrap_or(now);
                self.touch(id);
                Ok(id.to_owned())
            }
        }
    }

    fn begin_upload(
        &mut self,
        request: &Request,
        query: &HashMap<String, String>,
        existing: Option<String>,
    ) -> ResponseTemplate {
        match query.get("uploadType").map(String::as_str) {
            Some("multipart") => {
                let content_type = header(request, "content-type").unwrap_or("");
                let Some((metadata, content)) = split_multipart(content_type, &request.body) else {
                    return error(400, "badContent", "Malformed multipart body.");
                };
                if content.len() > 5 * 1024 * 1024 {
                    return error(413, "uploadTooLarge", "Use a resumable upload.");
                }
                match self.store(existing.as_deref(), &metadata, content) {
                    Ok(id) => ok(self.file_json(&id)),
                    Err(response) => response,
                }
            }
            Some("resumable") => {
                let metadata: Value = if request.body.is_empty() {
                    json!({})
                } else {
                    match serde_json::from_slice(&request.body) {
                        Ok(metadata) => metadata,
                        Err(_) => return error(400, "parseError", "Parse Error"),
                    }
                };
                if existing.is_none() && metadata["name"].as_str().is_none() {
                    return error(400, "badRequest", "a new file needs a name");
                }
                let id = format!("AEnB2U-fake-session-{}", self.next_session);
                self.next_session += 1;
                self.sessions.insert(
                    id.clone(),
                    Session {
                        existing,
                        metadata,
                        declared: header(request, "x-upload-content-length")
                            .and_then(|n| n.parse().ok()),
                        received: Vec::new(),
                        done: None,
                    },
                );
                ResponseTemplate::new(200)
                    .insert_header("Location", format!("{}/upload/session/{id}", self.base))
            }
            _ => error(
                400,
                "badRequest",
                "the fake knows multipart and resumable uploads",
            ),
        }
    }

    fn incomplete(received: usize) -> ResponseTemplate {
        let response = ResponseTemplate::new(308);
        if received == 0 {
            response
        } else {
            response.insert_header("Range", format!("bytes=0-{}", received - 1))
        }
    }

    fn piece(&mut self, id: &str, request: &Request) -> ResponseTemplate {
        if matches!(self.faults.first(), Some(Fault::SessionGone)) {
            self.faults.remove(0);
            self.sessions.remove(id);
        }
        if !self.sessions.contains_key(id) {
            return error(404, "notFound", "Upload session not found.");
        }
        let Some(range) = header(request, "content-range").and_then(|r| r.strip_prefix("bytes "))
        else {
            return error(400, "badRequest", "a piece needs a Content-Range");
        };
        let Some((span, total)) = range.split_once('/') else {
            return error(400, "badRequest", "Bad Content-Range");
        };
        let total: Option<u64> = if total == "*" {
            None
        } else {
            match total.parse() {
                Ok(total) => Some(total),
                Err(_) => return error(400, "badRequest", "Bad Content-Range total"),
            }
        };
        let session = self.sessions.get(id).unwrap();
        if let (Some(declared), Some(total)) = (session.declared, total)
            && declared != total
        {
            return error(
                400,
                "badRequest",
                "the total is not the one the session declared",
            );
        }
        if let Some(done) = &session.done {
            // Asked again after finishing: the file.
            return ok(self.file_json(&done.clone()));
        }
        if span != "*" {
            let parsed = span
                .split_once('-')
                .and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?)));
            let Some((first, last)) = parsed else {
                return error(400, "badRequest", "Bad Content-Range span");
            };
            let length = last + 1 - first;
            if first != session.received.len() as u64 {
                return error(
                    400,
                    "badRequest",
                    &format!(
                        "the piece starts at {first} but {} bytes are held",
                        session.received.len()
                    ),
                );
            }
            if length != request.body.len() as u64 {
                return error(
                    400,
                    "badRequest",
                    "the piece is not as long as its range says",
                );
            }
            let is_last = total == Some(last + 1);
            if !is_last && length % PIECE_UNIT != 0 {
                return error(
                    400,
                    "badRequest",
                    "every piece but the last must be a multiple of 256 KiB",
                );
            }
            if let Some(Fault::PartialPiece { keep }) = self.faults.first().cloned() {
                self.faults.remove(0);
                let keep = usize::try_from(keep).unwrap().min(request.body.len());
                let session = self.sessions.get_mut(id).unwrap();
                session.received.extend_from_slice(&request.body[..keep]);
                return error(503, "backendError", "Backend Error");
            }
            self.sessions
                .get_mut(id)
                .unwrap()
                .received
                .extend_from_slice(&request.body);
        }
        let session = self.sessions.get(id).unwrap();
        let received = session.received.len();
        if total != Some(received as u64) {
            return Self::incomplete(received);
        }
        let (existing, metadata, content) = (
            session.existing.clone(),
            session.metadata.clone(),
            session.received.clone(),
        );
        match self.store(existing.as_deref(), &metadata, content) {
            Ok(file) => {
                let session = self.sessions.get_mut(id).unwrap();
                session.done = Some(file.clone());
                session.received = Vec::new();
                ok(self.file_json(&file))
            }
            Err(response) => response,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fake_reads_the_searches_ferry_sends() {
        assert_eq!(
            parse_query("'abc' in parents and trashed = false"),
            Some(vec![
                Term::InParents(vec!["abc".into()]),
                Term::Trashed(false)
            ])
        );
        assert_eq!(
            parse_query(r"'p' in parents and name = 'it\'s a \\ name' and trashed = false"),
            Some(vec![
                Term::InParents(vec!["p".into()]),
                Term::Name(r"it's a \ name".into()),
                Term::Trashed(false),
            ])
        );
        assert_eq!(
            parse_query("('a' in parents or 'b' in parents) and trashed = false"),
            Some(vec![
                Term::InParents(vec!["a".into(), "b".into()]),
                Term::Trashed(false)
            ])
        );
        for unknown in [
            "",
            "name contains 'x'",
            "'a' in parents and",
            "'a' in parents trashed = false",
            "fullText contains 'x'",
        ] {
            assert_eq!(parse_query(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn times_round_trip() {
        for ms in [0, 1_800_000_000_123, 951_782_400_000, -1] {
            assert_eq!(parse_rfc3339(&rfc3339(ms)), Some(ms));
        }
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
    }

    #[test]
    fn multipart_bodies_split() {
        let body = b"--B\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{\"name\":\"a\"}\r\n--B\r\nContent-Type: text/plain\r\n\r\nhello\r\n--B--\r\n";
        let (metadata, content) = split_multipart("multipart/related; boundary=B", body).unwrap();
        assert_eq!(metadata["name"], "a");
        assert_eq!(content, b"hello");
    }
}
