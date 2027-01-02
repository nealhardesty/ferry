//! Files by the computer's own commands, where it has no file server at all
//! (SPEC §8.12, ARCHITECTURE §7.10).
//!
//! | File | What it holds |
//! |---|---|
//! | `mod.rs` | The shells in use, questions and answers, and everything but content that goes there |
//! | `script.rs` | What is said to a shell |
//! | `tools.rs` | What the computer's programs can do, and reading what they print |
//! | `listing.rs` | Reading a listing |
//! | `put.rs` | Content that goes there |
//!
//! A few shells stay open and answer one question after another, so that a
//! question costs one round trip and the one or two programs it needs, and
//! not a sign-in to a new shell.
//!
//! **Content never goes to a shell that reads commands.** A small file is a
//! word inside its command ([`quote::text`]). A larger one goes to `scp` or
//! `cat`, which has taken the shell's place on a channel of its own.

mod listing;
mod put;
mod script;
mod tools;

use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use futures_util::FutureExt as _;
use russh::Channel;
use russh::client::Msg;
use russh_sftp::protocol::FileAttributes;
use tokio::sync::Semaphore;

pub(super) use self::listing::Walking;
use self::tools::{Style, Tools};
use super::config::SshConfig;
use super::files::{Answer, Cause, No};
use super::line::{Heard, Line, MOST_CHATTER, before, find, lost};
use super::quote::{self, word};
use super::session::{Facts, FilesWay, Link, Tie};
use super::ways::to_begin;
use crate::body::ByteStream;
use crate::error::{Error, Reason, Result};
use crate::layer::still_moving;
use crate::path::RelPath;

/// How many questions are asked at a time. OpenSSH allows ten channels on a
/// connection, and terminals want some.
const QUESTIONS_AT_ONCE: usize = 4;
/// How many files of some size go there at a time, each on a channel.
const FILES_AT_ONCE: usize = 3;
/// A part of a file up to this is fetched as one answer.
const ONE_ANSWER: u64 = 1024 * 1024;
/// The piece `dd` counts in.
const PIECE: u64 = 64 * 1024;
/// How long a command may go on that only shows that it lives.
const LONG: Duration = Duration::from_secs(10 * 60);

/// How long a command may take that goes through `size` bytes.
fn time_for(size: u64) -> Duration {
    LONG + Duration::from_secs(size / (1024 * 1024))
}

/// An answer: what was printed, the status and the message.
struct Reply {
    out: Bytes,
    status: u32,
    text: String,
}

impl Reply {
    fn well(self) -> Answer<Bytes> {
        if self.status == 0 {
            Ok(self.out)
        } else {
            Err(No::Told(Cause::of(&self.text)))
        }
    }
}

/// A part of an answer that is read as it comes.
enum Said {
    Piece(Bytes),
    End {
        status: u32,
        text: String,
    },
    /// The shell ended without an answer.
    Gone,
}

/// One shell that waits for questions.
struct Worker {
    line: Line,
    mark: Arc<str>,
    number: u32,
    /// What came and was not read yet.
    held: BytesMut,
    /// How long the command may only show that it lives.
    limit: Duration,
    moved: Instant,
}

impl Worker {
    async fn begin(&mut self, body: &str, limit: Option<Duration>) -> Result<()> {
        self.number = self.number.wrapping_add(1);
        self.limit = limit.unwrap_or_default();
        self.moved = Instant::now();
        let question = script::question(self.number, body, limit.is_some());
        self.line.send(Bytes::from(question)).await
    }

    /// Waits for more. `false` when nothing more comes.
    async fn more(&mut self) -> Result<bool> {
        loop {
            match self.line.hear().await? {
                Heard::Data(data) => {
                    self.moved = Instant::now();
                    still_moving();
                    self.held.extend_from_slice(&data);
                    return Ok(true);
                }
                // A sign of life from a command that takes long.
                Heard::Aside => {
                    if !self.limit.is_zero() && self.moved.elapsed() > self.limit {
                        return Err(Error::timeout(self.limit));
                    }
                    still_moving();
                }
                Heard::Status(_) => {}
                Heard::Refused | Heard::End => return Ok(false),
            }
        }
    }

    async fn next(&mut self) -> Result<Said> {
        let end = script::end_of(&self.mark, self.number);
        loop {
            match find(&self.held, end.as_bytes()) {
                Some(0) => break,
                Some(at) => return Ok(Said::Piece(self.held.split_to(at).freeze())),
                None => {
                    let sure = before(&self.held, end.as_bytes());
                    if sure > 0 {
                        return Ok(Said::Piece(self.held.split_to(sure).freeze()));
                    }
                }
            }
            if !self.more().await? {
                return Ok(Said::Gone);
            }
        }
        // The status and the message, which stand at the end.
        let very_end = script::very_end_of(&self.mark, self.number);
        let at = loop {
            if let Some(at) = find(&self.held, very_end.as_bytes()) {
                break at;
            }
            if !self.more().await? {
                return Ok(Said::Gone);
            }
        };
        let ending = self.held.split_to(at + very_end.len());
        let ending = String::from_utf8_lossy(&ending[end.len()..at]);
        let (status, text) = ending.split_once('\n').unwrap_or((&ending, ""));
        let status = status
            .trim()
            .parse()
            .map_err(|_| Error::unreachable("the computer's answer makes no sense"))?;
        Ok(Said::End {
            status,
            text: text.to_owned(),
        })
    }

    async fn reply(&mut self) -> Result<Reply> {
        let mut out = BytesMut::new();
        loop {
            match self.next().await? {
                Said::Piece(piece) => out.extend_from_slice(&piece),
                Said::End { status, text } => {
                    return Ok(Reply {
                        out: out.freeze(),
                        status,
                        text,
                    });
                }
                Said::Gone => return Err(ended()),
            }
        }
    }

    /// Whether the shell is still there, as far as is known.
    fn is_there(&mut self) -> bool {
        loop {
            match self.line.hear_at_all().now_or_never() {
                None => return true,
                Some(Ok(Heard::Aside)) => {}
                Some(_) => return false,
            }
        }
    }
}

fn ended() -> Error {
    Error::unreachable("the computer ended the shell")
}

/// The computer's shells, and what is known of its programs.
pub(super) struct Shell {
    link: Weak<Link>,
    patience: Duration,
    mark: Arc<str>,
    /// Where paths begin, without a slash at the end.
    base: String,
    tools: Tools,
    /// Said to each new shell.
    opening: Bytes,
    idle: Mutex<Vec<Worker>>,
    turns: Arc<Semaphore>,
    sinks: Mutex<Vec<put::Sink>>,
    files: Arc<Semaphore>,
    /// `scp` is there and does not work.
    no_scp: OnceLock<()>,
    tie: Tie,
}

impl Shell {
    /// Opens the first shell. `None` when this computer's commands are not
    /// enough, or it gives no shell.
    pub(super) async fn open(
        link: &Arc<Link>,
        config: &SshConfig,
        tie: Tie,
    ) -> Result<Option<Self>> {
        let patience = config.response_timeout;
        let mark: Arc<str> = format!("~{}{}~", super::unique(), super::unique()).into();
        let manners = script::manners(&mark);
        let channel = link.channel(patience).await?;
        let opening = Bytes::from(manners.clone());
        let Some(mut first) = start(channel, &mark, opening, to_begin(config)).await? else {
            return Ok(None);
        };
        first.line.be_patient(patience);
        // Everything is asked at once, and answered one after another.
        let where_is = format!(
            "b={}\nf_cd() {{ cd \"$b\" && pwd -P; }}\n\
             if [ -d \"$b\" ]; then f_out f_cd; [ \"$s\" -eq 0 ] || e='Permission denied'\n\
             elif [ -e \"$b\" ]; then s=1; e='Not a directory'\n\
             else s=1; e='No such file or directory'; fi",
            word(&config.base())
        );
        let mut all = String::new();
        let from = first.number;
        let bodies = || std::iter::once(where_is.as_str()).chain(tools::QUESTIONS);
        for (number, body) in (from + 1..).zip(bodies()) {
            all.push_str(&script::question(number, body, false));
        }
        first.line.send(Bytes::from(all)).await?;
        let mut answers = Vec::with_capacity(tools::QUESTIONS.len());
        for _ in bodies() {
            first.number += 1;
            answers.push(first.reply().await?);
        }
        let found = answers.remove(0);
        let heard: Vec<tools::Heard<'_>> = answers
            .iter()
            .map(|reply| tools::Heard {
                out: &reply.out,
                text: &reply.text,
                status: reply.status,
            })
            .collect();
        let Some(tools) = Tools::read(&heard) else {
            return Ok(None);
        };
        let base = match found.well() {
            Ok(path) => path,
            Err(No::Told(Cause::Missing | Cause::NotAFolder)) => {
                return Err(Error::not_found(
                    "the folder where paths begin is not there",
                ));
            }
            Err(No::Lost(error)) => return Err(error),
            Err(_) => {
                return Err(Error::permission(
                    "the computer does not let this account into the folder where paths begin",
                ));
            }
        };
        let base = std::str::from_utf8(base.strip_suffix(b"\n").unwrap_or(&base))
            .ok()
            .filter(|path| path.starts_with('/'))
            .ok_or_else(|| Error::unsupported("the computer did not say where its folders are"))?
            .trim_end_matches('/')
            .to_owned();
        let functions = script::functions(&tools);
        first.line.send(Bytes::from(functions.clone())).await?;
        Ok(Some(Self {
            link: Arc::downgrade(link),
            patience,
            mark,
            base,
            tools,
            opening: Bytes::from(manners + &functions),
            idle: Mutex::new(vec![first]),
            turns: Arc::new(Semaphore::new(QUESTIONS_AT_ONCE)),
            sinks: Mutex::default(),
            files: Arc::new(Semaphore::new(FILES_AT_ONCE)),
            no_scp: OnceLock::new(),
            tie,
        }))
    }

    pub(super) fn base(&self) -> &str {
        &self.base
    }

    pub(super) fn facts(&self) -> Facts {
        let times = self.tools.style != Style::LsPlain;
        Facts::new(true, self.tools.copies, self.tools.room)
            .with_times(times, times && self.tools.touch.is_some())
            .with_way(FilesWay::Commands)
    }

    pub(super) fn is_alive(&self) -> bool {
        self.link.upgrade().is_some_and(|link| !link.is_closed())
    }

    /// An error of the line. After silence the connection is not used again.
    fn failed(&self, error: Error) -> Error {
        if error.reason() == Some(Reason::Timeout) {
            self.tie.retire();
            Error::unreachable("the computer stopped answering").with_reason(Reason::Timeout)
        } else {
            error
        }
    }

    fn lost(&self, error: Error) -> No {
        No::Lost(self.failed(error))
    }

    // ---- the shells -------------------------------------------------------------

    /// A shell that waits, or a new one.
    async fn worker(&self) -> Result<Worker> {
        if let Some(worker) = self.waiting() {
            return Ok(worker);
        }
        let link = self.link.upgrade().ok_or_else(lost)?;
        let instead = || {
            let sinks = self.sinks.lock();
            sinks.unwrap_or_else(PoisonError::into_inner).clear();
            self.waiting()
        };
        match link.channel_or(self.patience, instead).await? {
            Err(worker) => Ok(worker),
            Ok(channel) => start(channel, &self.mark, self.opening.clone(), self.patience)
                .await?
                .ok_or_else(|| Error::unreachable("the computer starts no more shells")),
        }
    }

    fn waiting(&self) -> Option<Worker> {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(mut worker) = idle.pop() {
            if worker.is_there() {
                return Some(worker);
            }
        }
        None
    }

    /// Ends the shells and receivers that wait for nothing.
    pub(super) fn let_go(&self) {
        let idle = self.idle.lock();
        idle.unwrap_or_else(PoisonError::into_inner).clear();
        let sinks = self.sinks.lock();
        sinks.unwrap_or_else(PoisonError::into_inner).clear();
    }

    fn give_back(&self, worker: Worker) {
        let mut idle = self.idle.lock().unwrap_or_else(PoisonError::into_inner);
        if idle.len() < QUESTIONS_AT_ONCE {
            idle.push(worker);
        }
    }

    /// Asks, and waits for the whole answer. `limit` is for what may take
    /// longer than a request may be silent.
    async fn ask(&self, body: &str, limit: Option<Duration>) -> Answer<Reply> {
        let _turn = self.turns.acquire().await;
        let asked = async {
            let mut worker = self.worker().await?;
            worker.begin(body, limit).await?;
            let reply = worker.reply().await?;
            self.give_back(worker);
            Ok(reply)
        };
        asked.await.map_err(|error| self.lost(error))
    }

    async fn tell(&self, body: &str) -> Answer<()> {
        self.ask(body, None).await?.well().map(drop)
    }

    // ---- what is there ----------------------------------------------------------

    /// What is at a path and at the folders above it, from the top, without
    /// following a link. Below the first that is not there nothing is looked
    /// at.
    pub(super) async fn look_down(
        &self,
        way: &[String],
    ) -> Answer<Vec<Answer<Option<FileAttributes>>>> {
        let mut body = String::from("f_way");
        for place in way {
            body.push(' ');
            body.push_str(&word(place));
        }
        for _ in 0..10 {
            let out = self.ask(&body, None).await?.well()?;
            let mut found = self.looked(&out);
            let whole = found.len() >= way.len();
            // What was not there and then was came in that moment, and what
            // is below it was not looked at.
            if whole || matches!(found.last(), Some(Ok(None) | Err(_))) {
                found.resize_with(way.len(), || Ok(None));
                return Ok(found);
            }
        }
        Err(No::Told(Cause::Unknown))
    }

    /// Reads what `f_all` and `f_one` say.
    fn looked(&self, out: &[u8]) -> Vec<Answer<Option<FileAttributes>>> {
        let style = self.tools.style;
        let mut found = Vec::new();
        let mut rest = out;
        while let Some(at) = find(rest, self.mark.as_bytes()) {
            rest = &rest[at + self.mark.len()..];
            let ends = find(rest, self.mark.as_bytes()).unwrap_or(rest.len());
            let Some((&letter, said)) = rest[..ends].split_first() else {
                continue;
            };
            match letter {
                b'a' => found.extend(
                    said.split(|&byte| byte == b'\n')
                        .filter_map(|line| style.line(line))
                        .map(|(attrs, _)| Ok(Some(attrs))),
                ),
                b'y' => found.push(style.first(said).map(Some).ok_or(No::Told(Cause::Unknown))),
                _ => found.push(match Cause::of(&String::from_utf8_lossy(said)) {
                    Cause::Missing | Cause::NotAFolder => Ok(None),
                    cause => Err(No::Told(cause)),
                }),
            }
        }
        found
    }

    pub(super) async fn look(&self, wire: &str) -> Answer<Option<FileAttributes>> {
        let way = [wire.to_owned()];
        self.look_down(&way).await?.pop().unwrap_or(Ok(None))
    }

    /// As [`look`](Self::look), following links.
    pub(super) async fn look_through(&self, wire: &str) -> Answer<Option<FileAttributes>> {
        // What is behind a link to a folder is the folder's own ".".
        let inside = self
            .look(&format!("{}/.", wire.trim_end_matches('/')))
            .await;
        match inside {
            Ok(None) => self.look(wire).await,
            found => found,
        }
    }

    /// The names in a folder with what they are.
    pub(super) async fn read_folder(
        self: &Arc<Self>,
        wire: &str,
    ) -> Answer<Vec<(Vec<u8>, FileAttributes)>> {
        let mut walking = self.start_walk(wire, false).await?;
        let mut all = Vec::new();
        while let Some(batch) = walking.next().await? {
            all.extend(batch);
        }
        Ok(all)
    }

    /// Everything below a folder, each folder before what is in it, with
    /// paths from that folder.
    pub(super) async fn walk(self: &Arc<Self>, wire: &str) -> Answer<Walking> {
        self.start_walk(wire, true).await
    }

    // ---- changes ----------------------------------------------------------------

    pub(super) async fn make_folder(&self, wire: &str) -> Answer<()> {
        self.tell(&format!("f_run mkdir {}", word(wire))).await
    }

    pub(super) async fn remove_folder(&self, wire: &str) -> Answer<()> {
        self.tell(&format!("f_run rmdir {}", word(wire))).await
    }

    pub(super) async fn remove_file(&self, wire: &str) -> Answer<()> {
        // With nothing to ask, rm does not ask.
        self.tell(&format!("f_run rm {}", word(wire))).await
    }

    /// Renames, and is refused when the new name is taken, or on another
    /// disk.
    pub(super) async fn rename(&self, from: &str, to: &str) -> Answer<()> {
        let folder = |path: &str| {
            let end = path.rfind('/').unwrap_or(0);
            word(if end == 0 { "/" } else { &path[..end] })
        };
        let (here, there) = (folder(from), folder(to));
        let go = format!("f_move {} {}", word(from), word(to));
        let body = if here == there {
            go
        } else {
            format!(
                "if [ \"$(f_disk {here})\" = \"$(f_disk {there})\" ]; then {go}\n\
                 else s=1; e='Cross-device link'; fi"
            )
        };
        self.ask(&body, Some(LONG)).await?.well().map(drop)
    }

    /// Gives a finished temporary file a name, and is refused when that is
    /// taken.
    pub(super) async fn place(&self, temp: &str, to: &str) -> Answer<()> {
        self.tell(&format!("f_place {} {}", word(temp), word(to)))
            .await
    }

    /// Puts a finished temporary file in an old one's place, in one step.
    pub(super) async fn replace(&self, temp: &str, to: &str) -> Answer<()> {
        self.tell(&format!("f_over {} {}", word(temp), word(to)))
            .await
    }

    pub(super) async fn set_modified(&self, wire: &str, modified: u32) -> Answer<()> {
        let Some(touch) = self.tools.touch else {
            return Err(No::Told(Cause::NotOffered));
        };
        self.tell(&format!("f_run {} {}", touch.command(modified), word(wire)))
            .await
    }

    /// All, used and free, in bytes.
    pub(super) async fn room(&self, wire: &str) -> Answer<(u64, u64, u64)> {
        let out = self
            .ask(&format!("f_out df -Pk {}", word(wire)), None)
            .await?
            .well()?;
        tools::room(&out).ok_or(No::Told(Cause::Unknown))
    }

    pub(super) async fn remove_leftover(&self, wire: String) {
        let gone = self.tell(&format!("f_run rm -f {}", word(&wire))).await;
        if let Err(No::Lost(_)) = gone {
            self.tie.leave_behind(wire);
        }
    }

    // ---- content that comes here ------------------------------------------------

    /// Streams `from..to` of a file.
    pub(super) async fn read(
        self: &Arc<Self>,
        wire: &str,
        from: u64,
        to: u64,
        path: RelPath,
    ) -> Answer<ByteStream> {
        let first = from / PIECE;
        let body = if from == 0 && to - from > ONE_ANSWER / 2 {
            format!("f_out cat {}", word(wire))
        } else {
            // In whole pieces, which any dd finds without reading up to
            // them. What is too much at either end is cut off here.
            format!(
                "f_out dd if={} bs={PIECE} skip={first} count={}",
                word(wire),
                to.div_ceil(PIECE) - first
            )
        };
        let too_early = from - first * PIECE;
        let too_early = if body.starts_with("f_out cat") {
            0
        } else {
            usize::try_from(too_early).unwrap_or(0)
        };
        if to - from <= ONE_ANSWER {
            let mut out = self.ask(&body, None).await?.well()?;
            let wanted = usize::try_from(to - from).unwrap_or(usize::MAX);
            let _ = out.split_to(too_early.min(out.len()));
            out.truncate(wanted);
            if out.len() < wanted {
                return Err(No::Lost(became_shorter(&path)));
            }
            return Ok(Box::pin(futures_util::stream::iter(
                (!out.is_empty()).then_some(Ok(out)),
            )));
        }
        // It may take as long as its reader likes, so it takes no turn from
        // the questions.
        let began = async {
            let mut worker = self.worker().await?;
            worker.begin(&body, None).await?;
            Ok(worker)
        };
        let worker = began.await.map_err(|error| self.lost(error))?;
        let reading = Reading {
            shell: Arc::clone(self),
            worker: Some(worker),
            skip: too_early,
            left: to - from,
            path,
        };
        Ok(Box::pin(futures_util::stream::try_unfold(
            reading,
            |mut reading| async move { Ok(reading.piece().await?.map(|piece| (piece, reading))) },
        )))
    }
}

fn became_shorter(path: &RelPath) -> Error {
    Error::conflict("the file became shorter while it was read")
        .with_reason(Reason::VersionMismatch)
        .with_path(path)
}

/// A file being read. Let go of half-way, its channel is closed.
struct Reading {
    shell: Arc<Shell>,
    worker: Option<Worker>,
    skip: usize,
    left: u64,
    path: RelPath,
}

impl Reading {
    async fn piece(&mut self) -> Result<Option<Bytes>> {
        /// A file that grows meanwhile is not read to its end.
        const TOO_MUCH: u64 = 4 * 1024 * 1024;
        let mut more = 0;
        loop {
            let Some(worker) = &mut self.worker else {
                return Ok(None);
            };
            let said = worker
                .next()
                .await
                .map_err(|error| self.shell.failed(error).or_path(&self.path))?;
            match said {
                Said::Gone => return Err(ended().with_path(&self.path)),
                Said::Piece(mut piece) => {
                    let skipped = self.skip.min(piece.len());
                    self.skip -= skipped;
                    let _ = piece.split_to(skipped);
                    let wanted = usize::try_from(self.left).unwrap_or(usize::MAX);
                    more += piece.len().saturating_sub(wanted) as u64;
                    piece.truncate(wanted);
                    self.left -= piece.len() as u64;
                    if !piece.is_empty() {
                        return Ok(Some(piece));
                    }
                    if more > TOO_MUCH {
                        self.worker = None;
                    }
                }
                Said::End { status, text } => {
                    if let Some(worker) = self.worker.take() {
                        self.shell.give_back(worker);
                    }
                    if status != 0 {
                        return Err(Cause::of(&text)
                            .error("read this file")
                            .with_path(&self.path));
                    }
                    if self.left > 0 {
                        return Err(became_shorter(&self.path));
                    }
                }
            }
        }
    }
}

/// Starts a shell and tells it `opening`. `None` when the computer gives
/// none.
async fn start(
    channel: Channel<Msg>,
    mark: &Arc<str>,
    opening: Bytes,
    patience: Duration,
) -> Result<Option<Worker>> {
    let line = Line::on(channel, quote::PLAIN_SHELL.to_owned(), patience).await?;
    let mut worker = Worker {
        line,
        mark: Arc::clone(mark),
        number: 0,
        held: BytesMut::new(),
        limit: Duration::ZERO,
        moved: Instant::now(),
    };
    worker.line.send(opening).await?;
    // What start-up files print stands before the first answer.
    worker.begin(":", None).await?;
    let mut chatter = 0;
    loop {
        match worker.next().await? {
            Said::Piece(piece) => {
                chatter += piece.len();
                if chatter > MOST_CHATTER {
                    return Ok(None);
                }
            }
            Said::End { .. } => return Ok(Some(worker)),
            Said::Gone => return Ok(None),
        }
    }
}
