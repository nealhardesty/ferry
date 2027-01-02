//! A computer over SSH: its files and a terminal (SPEC §8.12,
//! ARCHITECTURE §7.10).
//!
//! [`SshServer`] is one computer, signed in to once. Every location on it
//! is an [`SshStore`] over the same connection, and so is every terminal
//! ([`SshServer::terminal`]).
//!
//! | File | What it holds |
//! |---|---|
//! | `config.rs` | What is needed to connect |
//! | `keys.rs` | The computer's key and the person's own |
//! | `session.rs` | Connecting, the key check, signing in, coming back |
//! | `ways.rs` | The ways to the files, and taking the first that works |
//! | `files.rs` | The SFTP channel |
//! | `shell/` | Files by the computer's own commands |
//! | `line.rs` | A channel on which a program runs |
//! | `cause.rs` | Why a command failed, from what it says |
//! | `mosh.rs` | Starting `mosh-server`, and reading what it answers |
//! | `quote.rs` | The one place where a path becomes part of a command |
//! | `terminal.rs` | The channel of a terminal |
//! | `tmux.rs` | Sessions that last: what `tmux` is asked and answers |
//!
//! # What SFTP version 3 leaves open, and what is done about it
//!
//! * **A rename does not replace.** OpenSSH's `posix-rename` does, in one
//!   step, and is used where the server offers it. Elsewhere the store says
//!   that its writes are not atomic, and replaces by moving the old file
//!   aside first: at no moment is there neither the old file nor the new.
//! * **Most failures are called "Failure".** The reason is then asked for:
//!   what is at the path, how much room there is, whether the disk can be
//!   written. What cannot be found out is said to be unknown.
//! * **Opening follows links, and waits at a pipe.** So what is there is
//!   looked at before it is opened. Between the look and the opening
//!   another program on the computer could put a link there; SFTP has no
//!   way to close that gap.

mod cause;
mod config;
mod files;
mod heard;
mod keys;
mod line;
mod mosh;
mod quote;
mod session;
mod shell;
mod terminal;
mod tmux;
mod ways;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use futures_util::StreamExt;
use russh_sftp::protocol::{FileAttributes, FileMode, StatusCode};

use self::files::{Cause, No, NotWritten};
use self::session::Sessions;
use self::ways::{Files, may_be_taken};
use crate::ability::{Abilities, Ability, NameRules};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, EntryKind, Timestamp};
use crate::error::{Error, NameViolation, Reason, Result};
use crate::own;
use crate::path::RelPath;
use crate::probe;
use crate::store::{
    ChangeCursor, ChangePage, Precondition, ProbeOutcome, ProbeReport, Store, Usage, WriteOptions,
};

pub use self::config::{DEFAULT_PORT, SshConfig, SshCredentials};
pub use self::keys::{HostKey, KeyProblem, SignInKey, make_key, read_key};
pub use self::mosh::MoshStart;
pub use self::session::{FilesWay, Output, SshSessionInfo, host_key};
pub use self::terminal::{TerminalEvent, TerminalInput, TerminalOutput};
pub use self::tmux::{
    MarkReader, Tmux, TmuxAttach, TmuxClient, TmuxFound, TmuxId, TmuxLook, TmuxMark, TmuxScroller,
    TmuxSession,
};

/// One computer. Clones share the connection.
#[derive(Clone, Debug)]
pub struct SshServer {
    sessions: Arc<Sessions>,
}

impl SshServer {
    /// A computer. Nothing is contacted yet.
    ///
    /// # Errors
    ///
    /// `Auth` when the private key or the accepted host key cannot be read.
    pub fn new(config: SshConfig) -> Result<Self> {
        Ok(Self {
            sessions: Arc::new(Sessions::new(config)?),
        })
    }

    /// The location at `root`, a path below the place where the
    /// connection's paths begin.
    #[must_use]
    pub fn store_at(&self, root: RelPath) -> SshStore {
        SshStore {
            sessions: Arc::clone(&self.sessions),
            root,
            abilities: declared(),
            making_folders: Arc::default(),
        }
    }

    /// Connects and signs in if nothing has yet: proof that the address,
    /// the computer's key and the sign-in are good.
    ///
    /// # Errors
    ///
    /// `Unreachable`, `Auth`, or `Unsupported` with
    /// [`Reason::NoCommonEncryption`].
    pub async fn sign_in(&self) -> Result<SshSessionInfo> {
        Ok(self.sessions.link().await?.info.clone())
    }

    /// Lets the computer be asked again after it refused the sign-in, which
    /// is otherwise remembered: each try counts, and servers ban whoever
    /// tries too often. For when a person asks for it.
    pub async fn ask_again(&self) {
        self.sessions.ask_again().await;
    }

    /// Whether the computer gives this account a shell.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn has_shell(&self) -> Result<bool> {
        self.sessions.has_shell().await
    }

    /// Runs `command` in `folder` and returns what it printed, in one go
    /// and without a person in between. `None` when the computer runs no
    /// commands for this account. What comes back may be a secret:
    /// mosh-server prints its key.
    ///
    /// `command` is the program's own text, never a person's: it must not
    /// contain a single quote, a backslash, a `!` or a line break.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn run_in(&self, folder: Option<&RelPath>, command: &str) -> Result<Option<Output>> {
        let folder = self.folder_for_a_shell(folder);
        self.sessions
            .run(quote::run_in(folder.as_deref(), command))
            .await
    }

    /// Opens a terminal in `folder`, a path of the connection; `None` is
    /// where paths begin.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in), and `Unsupported` with
    /// [`Reason::NoShell`] when the computer allows files only.
    pub async fn terminal(
        &self,
        folder: Option<&RelPath>,
        columns: u32,
        rows: u32,
    ) -> Result<(TerminalOutput, TerminalInput)> {
        let link = self.sessions.link().await?;
        let patience = self.sessions.config().response_timeout;
        if !self.has_shell().await? {
            if tmux::starts_by_itself(&link, patience).await? {
                return terminal::open_with(&link, None, columns, rows, patience).await;
            }
            return Err(
                Error::unsupported("the computer allows files only").with_reason(Reason::NoShell)
            );
        }
        let folder = self.folder_for_a_shell(folder);
        terminal::open(&link, folder.as_deref(), columns, rows, patience).await
    }

    /// Whether the computer has `mosh-server`.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn has_mosh(&self) -> Result<bool> {
        let output = self.sessions.run(quote::has_mosh()).await?;
        Ok(output
            .is_some_and(|output| String::from_utf8_lossy(&output.stdout).contains(quote::MOSH)))
    }

    /// Starts `mosh-server` with the account's shell in `folder`, running
    /// `first` before it, any text for `sh`. It waits a minute for its
    /// client, so nobody is to be asked anything between this and that.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in). That mosh could not be started is an
    /// answer and no error.
    pub async fn start_mosh(&self, folder: Option<&RelPath>, first: &str) -> Result<MoshStart> {
        let folder = self.folder_for_a_shell(folder);
        let command = quote::start_mosh(folder.as_deref(), first);
        let (output, link) = self.sessions.run_here(command).await?;
        Ok(output.map_or(MoshStart::Failed, |output| {
            mosh::read(&output.stdout, link.info.peer.ip())
        }))
    }

    /// Looks for `tmux`, asks for its sessions, and how `folder` is called
    /// there. What it cannot do is an answer and no error.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn tmux(&self, folder: Option<&RelPath>) -> Result<TmuxFound> {
        let folder = self.folder_for_a_shell(folder);
        let asked = self.sessions.run(tmux::survey(folder.as_deref()));
        // A tmux that hangs is a tmux that does not work. The connection is
        // not at fault, and a terminal is waited for.
        let output = match tokio::time::timeout(Self::TMUX_PATIENCE, asked).await {
            Ok(output) => output?,
            Err(_) => return Ok(TmuxFound::Failed),
        };
        Ok(output
            .and_then(|output| tmux::read(&output.stdout))
            .unwrap_or(TmuxFound::Failed))
    }

    /// How long `tmux` may take over an answer.
    const TMUX_PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

    /// Runs what `tmux.rs` wrote, and returns what was printed.
    async fn ask_tmux(&self, command: String) -> Result<Vec<u8>> {
        let asked = tokio::time::timeout(Self::TMUX_PATIENCE, self.sessions.run(command)).await;
        let output = asked.map_err(|_| Error::timeout(Self::TMUX_PATIENCE))??;
        Ok(output.map_or_else(Vec::new, |output| output.stdout.to_vec()))
    }

    /// Makes a session called `name` in `folder`, or in the home folder when
    /// that one is gone. `None` when the name is taken.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in), and `Unsupported` when tmux makes none.
    pub async fn tmux_make(
        &self,
        tmux: &Tmux,
        folder: Option<&RelPath>,
        name: &str,
        columns: u32,
        rows: u32,
    ) -> Result<Option<TmuxId>> {
        let folder = self.folder_for_a_shell(folder);
        let command = tmux::make(tmux, folder.as_deref(), name, columns, rows);
        tmux::made(&self.ask_tmux(command).await?)
    }

    /// Opens a terminal that shows a session. What it sends is to go through
    /// a [`MarkReader`].
    ///
    /// # Errors
    ///
    /// As [`terminal`](Self::terminal).
    pub async fn tmux_attach(
        &self,
        tmux: &Tmux,
        how: &TmuxAttach,
        columns: u32,
        rows: u32,
    ) -> Result<(TerminalOutput, TerminalInput)> {
        let link = self.sessions.link().await?;
        let patience = self.sessions.config().response_timeout;
        let command = Some(tmux::attach(tmux, how));
        terminal::open_with(&link, command, columns, rows, patience).await
    }

    /// Which session a terminal shows now. `None`: it shows none any more.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn tmux_where(&self, tmux: &Tmux, client: &TmuxClient) -> Result<Option<TmuxId>> {
        let output = self.ask_tmux(tmux::where_is(tmux)).await?;
        Ok(tmux::read_where(client, &output))
    }

    /// Has a terminal show another session. `false` when that one is gone.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn tmux_switch(
        &self,
        tmux: &Tmux,
        client: &TmuxClient,
        session: TmuxId,
        ignore_size: bool,
    ) -> Result<bool> {
        let command = tmux::switch(tmux, client, session, ignore_size);
        Ok(says(&self.ask_tmux(command).await?, tmux::DONE))
    }

    /// Ends a session and every program in it. `false` when it is there
    /// still; one that was gone already is gone.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn tmux_end(&self, tmux: &Tmux, session: TmuxId) -> Result<bool> {
        let output = self.ask_tmux(tmux::end(tmux, session)).await?;
        Ok(says(&output, tmux::DONE) || says(&output, tmux::GONE))
    }

    /// Opens the way to scroll in what a terminal shows.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in).
    pub async fn tmux_scroller(&self, tmux: &Tmux, client: &TmuxClient) -> Result<TmuxScroller> {
        let link = self.sessions.link().await?;
        TmuxScroller::open(&link, tmux, client, Self::TMUX_PATIENCE).await
    }

    /// How the files of this computer are reached, which is found out now if
    /// it is not known yet.
    ///
    /// # Errors
    ///
    /// As [`sign_in`](Self::sign_in), and `Unsupported` with
    /// [`Reason::NoFiles`] when there is no way.
    pub async fn files_way(&self) -> Result<FilesWay> {
        let files = self.sessions.files().await?;
        Ok(files.facts().way().unwrap_or(FilesWay::Sftp))
    }

    /// Ends the connection. The next use makes a new one.
    pub async fn close(&self) {
        self.sessions.close().await;
    }

    /// How many connections have been made. For tests and Diagnostics.
    #[must_use]
    pub fn connects(&self) -> u64 {
        self.sessions.connects()
    }

    /// A path of the connection as a shell finds it, which starts in the
    /// home folder: nothing has to be asked first, and a computer without
    /// files over SSH has a terminal all the same.
    fn folder_for_a_shell(&self, folder: Option<&RelPath>) -> Option<String> {
        let base = self.sessions.config().base();
        let below = folder.map_or("", RelPath::as_str);
        match (base.as_str(), below) {
            (".", "") => None,
            (base, "") => Some(base.to_owned()),
            (base, below) => Some(format!("{}/{below}", base.trim_end_matches('/'))),
        }
    }
}

fn says(output: &[u8], word: &str) -> bool {
    String::from_utf8_lossy(output)
        .lines()
        .any(|line| line.trim_end() == word)
}

/// What a computer running OpenSSH can do. What the server at hand lacks is
/// withdrawn as soon as it was spoken to ([`SshStore::abilities`]).
fn declared() -> Abilities {
    Abilities::none()
        .with(Ability::Write)
        .with(Ability::ModifiedTimes)
        .with(Ability::SetModified)
        .with(Ability::Rename)
        .with(Ability::AtomicRename)
        .with(Ability::Copy)
        .with(Ability::EmptyFolders)
        .with(Ability::CaseSensitive)
        .with(Ability::NormalizationSensitive)
        .with(Ability::AtomicWrites)
        .with(Ability::WriteIfAbsent)
        .with(Ability::RangeReads)
        .with(Ability::Usage)
        .with_modified_precision_ms(1_000)
        .with_names(NameRules::posix())
}

/// One location on a computer over SSH.
#[derive(Clone)]
pub struct SshStore {
    sessions: Arc<Sessions>,
    root: RelPath,
    abilities: Abilities,
    making_folders: Arc<tokio::sync::Mutex<()>>,
}

impl fmt::Debug for SshStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SshStore")
            .field("sessions", &self.sessions)
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

/// What is at a path.
enum Found {
    There(FileAttributes),
    /// Nothing, and this many of the folders above it are there.
    Missing {
        folders: usize,
    },
}

fn conflict(message: &str, reason: Reason, path: &RelPath) -> Error {
    Error::conflict(message).with_reason(reason).with_path(path)
}

fn kind_of(attrs: &FileAttributes) -> EntryKind {
    let Some(mode) = attrs.permissions else {
        // A server that sends no type. What has a size is read as a file.
        return if attrs.size.is_some() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
    };
    match mode & 0xF000 {
        kind if kind == FileMode::REG.bits() => EntryKind::File,
        kind if kind == FileMode::DIR.bits() => EntryKind::Folder,
        kind if kind == FileMode::LNK.bits() => EntryKind::Link,
        _ => EntryKind::Other,
    }
}

fn entry_of(path: RelPath, attrs: &FileAttributes) -> Entry {
    let kind = kind_of(attrs);
    let hidden = path.name().starts_with('.');
    let size = (kind == EntryKind::File).then_some(attrs.size.unwrap_or(0));
    let modified = attrs
        .mtime
        .map(|seconds| Timestamp::from_secs(i64::from(seconds)));
    let locked = kind != EntryKind::Link && attrs.permissions.is_some_and(|mode| mode & 0o222 == 0);
    Entry::new(path, kind)
        .with_size(size)
        .with_modified(modified)
        .with_hidden(hidden)
        .with_read_only(locked)
}

/// A time as SFTP version 3 holds it: whole seconds from 1970 to 2106.
fn seconds(time: Timestamp) -> u32 {
    let seconds = time.as_millis().div_euclid(1_000);
    u32::try_from(seconds.max(0)).unwrap_or(u32::MAX)
}

fn refuse_what_is_no_file(attrs: &FileAttributes, path: &RelPath) -> Result<()> {
    match kind_of(attrs) {
        EntryKind::File => Ok(()),
        EntryKind::Folder => Err(conflict(
            "a folder is there, not a file",
            Reason::IsAFolder,
            path,
        )),
        EntryKind::Link => Err(is_a_link(path)),
        EntryKind::Other => {
            Err(Error::unsupported("this is a device or a pipe, not a file").with_path(path))
        }
    }
}

fn is_a_link(path: &RelPath) -> Error {
    Error::unsupported("links are not followed")
        .with_reason(Reason::IsALink)
        .with_path(path)
}

fn exists(path: &RelPath) -> Error {
    conflict("something is already there", Reason::AlreadyExists, path)
}

/// Text that no two temporary names share.
fn unique() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut random = [0_u8; 8];
    if getrandom::fill(&mut random).is_err() {
        // Names are made with "must not exist", so a repeated one is an
        // error and not a loss.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        random = ((nanos as u64) ^ count.rotate_left(48)).to_be_bytes();
    }
    format!("{:016x}", u64::from_be_bytes(random))
}

/// A temporary file, removed unless it was moved into place.
struct Temp {
    files: Files,
    wire: Option<String>,
}

impl Temp {
    fn kept(&mut self) {
        self.wire = None;
    }

    async fn discard(&mut self) {
        if let Some(wire) = self.wire.take() {
            self.files.remove_leftover(wire).await;
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if let Some(wire) = self.wire.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let files = self.files.clone();
            runtime.spawn(async move { files.remove_leftover(wire).await });
        }
    }
}

impl SshStore {
    /// This location, declaring what a probe found (ARCHITECTURE §6.3):
    /// what it tried and found missing is withdrawn.
    #[must_use]
    pub fn with_probed(&self, report: &ProbeReport) -> Self {
        let mut store = self.clone();
        for check in &report.checks {
            if check.outcome == ProbeOutcome::Absent {
                store.abilities.set(check.ability, false);
            }
        }
        store.abilities.names = store.abilities.names.intersect(&report.abilities.names);
        store.abilities = store.abilities.coherent();
        store
    }

    /// This location, declaring at most what `abilities` has: what a probe
    /// found earlier.
    #[must_use]
    pub fn with_abilities(&self, abilities: &Abilities) -> Self {
        let mut store = self.clone();
        store.abilities = store.abilities.intersect(abilities).coherent();
        store
    }

    /// The computer this location is on.
    #[must_use]
    pub fn server(&self) -> SshServer {
        SshServer {
            sessions: Arc::clone(&self.sessions),
        }
    }

    fn wire(&self, files: &Files, path: &RelPath) -> String {
        files.wire(&self.root, path)
    }

    /// Looks at a path and at every folder above it, in one round trip, so
    /// that no link on the way is followed.
    async fn find(&self, files: &Files, path: &RelPath) -> Result<Found> {
        if path.is_root() {
            // The place itself was named by a person, who may have named a
            // link to it.
            let wire = self.wire(files, path);
            return match files.look_through(&wire).await {
                Ok(Some(attrs)) => Ok(Found::There(attrs)),
                Ok(None) => Err(Error::not_found_at(path)),
                Err(no) => Err(self.why(files, no, path, "look at the folder", 0).await),
            };
        }
        let mut above = Vec::with_capacity(path.depth());
        let mut next = Some(path.clone());
        while let Some(place) = next.filter(|place| !place.is_root()) {
            next = place.parent();
            above.push(place);
        }
        above.reverse();
        let wires: Vec<String> = above.iter().map(|place| self.wire(files, place)).collect();
        let looks = match files.look_down(&wires).await {
            Ok(looks) => looks,
            Err(no) => return Err(self.why(files, no, path, "look at this", 0).await),
        };
        let last = above.len() - 1;
        for (index, (place, look)) in above.iter().zip(looks).enumerate() {
            let attrs = match look {
                Ok(Some(attrs)) => attrs,
                Ok(None) => return Ok(Found::Missing { folders: index }),
                Err(no) => return Err(self.why(files, no, place, "look at this", 0).await),
            };
            if index == last {
                return Ok(Found::There(attrs));
            }
            match kind_of(&attrs) {
                EntryKind::Folder => {}
                EntryKind::Link => return Err(is_a_link(place)),
                _ => {
                    return Err(conflict(
                        "a file is where a folder is needed",
                        Reason::NotAFolder,
                        place,
                    ));
                }
            }
        }
        Err(Error::internal("a path without parts"))
    }

    /// [`find`](Self::find) for what is only looked at, read or removed:
    /// below a file there is nothing.
    async fn look_for(&self, files: &Files, path: &RelPath) -> Result<Found> {
        match self.find(files, path).await {
            Err(error) if error.reason() == Some(Reason::NotAFolder) => {
                Ok(Found::Missing { folders: 0 })
            }
            found => found,
        }
    }

    async fn there(&self, files: &Files, path: &RelPath) -> Result<FileAttributes> {
        match self.look_for(files, path).await? {
            Found::There(attrs) => Ok(attrs),
            Found::Missing { .. } => Err(Error::not_found_at(path)),
        }
    }

    /// Makes the folders above a path, the first `there` of which exist.
    async fn make_parents(&self, files: &Files, path: &RelPath, there: usize) -> Result<()> {
        if there + 1 >= path.depth() {
            return Ok(());
        }
        let _one_at_a_time = self.making_folders.lock().await;
        let parts: Vec<&str> = path.segments().collect();
        for depth in there + 1..parts.len() {
            let folder = RelPath::from_segments(&parts[..depth])?;
            self.make_folder(files, &folder).await?;
        }
        Ok(())
    }

    async fn make_folder(&self, files: &Files, folder: &RelPath) -> Result<()> {
        let wire = self.wire(files, folder);
        let no = match files.make_folder(&wire).await {
            Ok(()) => return Ok(()),
            Err(no) => no,
        };
        // "Failure" is also what is said when it is already there.
        if may_be_taken(&no)
            && let Ok(Some(attrs)) = files.look(&wire).await
        {
            return match kind_of(&attrs) {
                EntryKind::Folder => Ok(()),
                EntryKind::Link => Err(is_a_link(folder)),
                _ => Err(conflict(
                    "a file is there, not a folder",
                    Reason::NotAFolder,
                    folder,
                )),
            };
        }
        Err(self.why(files, no, folder, "make a folder here", 1).await)
    }

    /// Turns an answer into an error with the right kind, asking the
    /// computer where the answer does not say. `needs` is how many more
    /// bytes were to be stored; 0 for what needs no room.
    async fn why(&self, files: &Files, no: No, path: &RelPath, doing: &str, needs: u64) -> Error {
        let code = match no {
            No::Lost(error) => return error.or_path(path),
            No::Told(cause) => return cause.error(doing).with_path(path),
            No::Said(code) => code,
        };
        let error = match code {
            StatusCode::NoSuchFile => Error::not_found("no such file or folder"),
            StatusCode::PermissionDenied => {
                Error::permission(format!("the computer does not let this account {doing}"))
            }
            StatusCode::OpUnsupported => Error::missing_ability(doing),
            StatusCode::BadMessage => self.what_is_wrong_with(files, path).await,
            _ if needs > 0 => self.why_not_stored(files, path, doing, needs).await,
            _ => unexplained(doing),
        };
        error.with_path(path)
    }

    /// "Bad message" is how OpenSSH says that a name is too long or not one
    /// the disk can hold.
    async fn what_is_wrong_with(&self, files: &Files, path: &RelPath) -> Error {
        let limit = match files.room(&self.wire(files, &RelPath::root())).await {
            Ok(room) => room
                .longest_name
                .and_then(|most| usize::try_from(most).ok())
                .unwrap_or(255),
            Err(_) => 255,
        };
        if limit > 0 && path.segments().any(|name| name.len() > limit) {
            return Error::unsupported("the name is longer than the computer can hold")
                .with_reason(Reason::Name(NameViolation::NameTooLong));
        }
        if self.wire(files, path).len() >= 1_024 {
            return Error::unsupported("the path is longer than the computer can hold")
                .with_reason(Reason::Name(NameViolation::PathTooLong));
        }
        Error::unsupported("the computer cannot hold this name")
    }

    async fn why_not_stored(
        &self,
        files: &Files,
        path: &RelPath,
        doing: &str,
        needs: u64,
    ) -> Error {
        if !files.facts().usage() {
            return unexplained(doing);
        }
        // Of the folder it goes to: another disk may begin anywhere.
        let folder = path.parent().unwrap_or_else(RelPath::root);
        let room = match files.room(&self.wire(files, &folder)).await {
            Ok(room) => room,
            Err(No::Lost(error)) => return error,
            Err(No::Said(_) | No::Told(_)) => return unexplained(doing),
        };
        if room.read_only {
            return Error::permission("the computer's disk can only be read");
        }
        if room.free < needs || room.no_more_files {
            // Trying again does not make room.
            return Error::quota("the computer's disk is full").with_retryable(false);
        }
        unexplained(doing)
    }

    /// Puts a finished temporary file in its place.
    async fn put_in_place(
        &self,
        files: &Files,
        temp: &str,
        path: &RelPath,
        over: bool,
        only_if_absent: bool,
    ) -> Result<()> {
        let wire = self.wire(files, path);
        if !over {
            match files.place(temp, &wire).await {
                Ok(()) => return Ok(()),
                Err(no @ (No::Said(_) | No::Told(_))) => match files.look(&wire).await {
                    Ok(Some(_)) if only_if_absent => return Err(exists(path)),
                    // Somebody put a file there meanwhile, and replacing is
                    // what was asked for.
                    Ok(Some(attrs)) => refuse_what_is_no_file(&attrs, path)?,
                    Ok(None) => {
                        return Err(self.why(files, no, path, "write here", 1).await);
                    }
                    Err(no) => return Err(self.why(files, no, path, "write here", 1).await),
                },
                Err(no) => return Err(self.why(files, no, path, "write here", 1).await),
            }
        }
        if files.facts().replaces() {
            return match files.replace(temp, &wire).await {
                Ok(()) => Ok(()),
                Err(no) => Err(self.why(files, no, path, "replace this file", 1).await),
            };
        }
        // No step that replaces: the old file goes aside, the new one comes,
        // and only then is the old one removed. Cut off in between, the old
        // one is still there under a name that no sync carries away, and that
        // the next listing in Browse puts back (SPEC §17.5).
        let parent = path.parent().unwrap_or_else(RelPath::root);
        let aside = parent.join(format!(".{}{}{}", path.name(), own::BACKUP_INFIX, unique()))?;
        let aside = self.wire(files, &aside);
        if let Err(no) = files.rename(&wire, &aside).await {
            return Err(self.why(files, no, path, "replace this file", 1).await);
        }
        match files.rename(temp, &wire).await {
            Ok(()) => {
                files.remove_leftover(aside).await;
                Ok(())
            }
            Err(no) => {
                if !matches!(no, No::Lost(_)) {
                    // Should this fail too, the old file keeps its other
                    // name, and is put back later.
                    let _ = files.rename(&aside, &wire).await;
                }
                Err(self.why(files, no, path, "replace this file", 1).await)
            }
        }
    }

    /// Where the temporary file for `path` goes: beside it, so that moving
    /// it into place stays on one disk.
    fn temp_for(&self, files: &Files, path: &RelPath) -> Result<String> {
        let parent = path.parent().unwrap_or_else(RelPath::root);
        let mut name = format!("{}{}", own::TEMP_INFIX, unique());
        if !files.wants_plain_names() {
            name.push('-');
            name.extend(path.name().chars().take(40));
        }
        let temp = parent.join(name)?;
        Ok(self.wire(files, &temp))
    }

    fn lacks(&self, ability: Ability, what: &str, path: &RelPath) -> Result<()> {
        if self.abilities().has(ability) {
            Ok(())
        } else {
            Err(Error::missing_ability(what).with_path(path))
        }
    }
}

fn unexplained(doing: &str) -> Error {
    // Permission is the kind for "the store refused"; the message does not
    // pretend to know more.
    Error::permission(format!(
        "the computer could not {doing}, and does not say why"
    ))
}

#[async_trait]
impl Store for SshStore {
    /// What a computer running OpenSSH can do, less what a probe found
    /// missing, and less what this server turned out to lack once it was
    /// spoken to.
    fn abilities(&self) -> Abilities {
        let mut abilities = self.abilities;
        let facts = self.sessions.facts();
        if facts.known() {
            for (ability, there) in [
                (Ability::AtomicWrites, facts.replaces()),
                (Ability::Copy, facts.copies()),
                (Ability::Usage, facts.usage()),
                (Ability::ModifiedTimes, facts.times()),
                (Ability::SetModified, facts.sets_times()),
            ] {
                if !there {
                    abilities.set(ability, false);
                }
            }
        }
        abilities.coherent()
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let files = self.sessions.files().await?;
        let wire = self.wire(&files, dir);
        let (found, listing) =
            futures_util::future::join(self.look_for(&files, dir), files.read_folder(&wire)).await;
        match found? {
            Found::Missing { .. } => return Err(Error::not_found_at(dir)),
            Found::There(attrs) => match kind_of(&attrs) {
                EntryKind::Folder => {}
                EntryKind::Link => return Err(is_a_link(dir)),
                _ => {
                    return Err(conflict(
                        "a file is there, not a folder",
                        Reason::NotAFolder,
                        dir,
                    ));
                }
            },
        }
        let listing = match listing {
            Ok(listing) => listing,
            Err(no) => return Err(self.why(&files, no, dir, "list this folder", 0).await),
        };
        let batches = futures_util::stream::unfold(Some(listing), {
            let dir = dir.clone();
            move |listing| {
                let dir = dir.clone();
                async move {
                    let mut listing = listing?;
                    let batch: Vec<Result<Entry>> = match listing.next().await {
                        Ok(Some(names)) => names
                            .iter()
                            .filter_map(|(name, attrs)| {
                                // A name that is not UTF-8 has no path here
                                // and is left out (SPEC §8.12).
                                let name = std::str::from_utf8(name).ok()?;
                                if matches!(name, "." | "..") || name.contains('/') {
                                    return None;
                                }
                                Some(Ok(entry_of(dir.join(name).ok()?, attrs)))
                            })
                            .collect(),
                        Ok(None) => return None,
                        Err(No::Lost(error)) => {
                            return Some((vec![Err(error.or_path(&dir))], None));
                        }
                        Err(No::Said(StatusCode::PermissionDenied) | No::Told(Cause::Denied)) => {
                            let error = Error::permission(
                                "the computer does not let this account list this folder",
                            );
                            return Some((vec![Err(error.with_path(&dir))], None));
                        }
                        Err(No::Said(_) | No::Told(_)) => {
                            let error = unexplained("list this folder").with_path(&dir);
                            return Some((vec![Err(error)], None));
                        }
                    };
                    Some((batch, Some(listing)))
                }
            }
        });
        Ok(Box::pin(batches.flat_map(futures_util::stream::iter)))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        let files = self.sessions.files().await?;
        if !matches!(files, Files::Shell(_)) {
            return crate::walk_by_listing(Arc::new(self.clone()), dir).await;
        }
        self.walk_at_once(&files, dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let files = self.sessions.files().await?;
        let attrs = self.there(&files, path).await?;
        if path.is_root() && kind_of(&attrs) != EntryKind::Folder {
            return Err(conflict(
                "a file is there, not a folder",
                Reason::NotAFolder,
                path,
            ));
        }
        Ok(entry_of(path.clone(), &attrs))
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let files = self.sessions.files().await?;
        let attrs = self.there(&files, path).await?;
        refuse_what_is_no_file(&attrs, path)?;
        let size = attrs.size.unwrap_or(0);
        let (from, to) = range.map_or((0, size), |range| range.clamp(size));
        if from >= to && range.is_some() {
            return Ok(Box::pin(futures_util::stream::empty()));
        }
        let wire = self.wire(&files, path);
        match files.read(&wire, from, to, path.clone()).await {
            Ok(stream) => Ok(stream),
            Err(no) => Err(self.why(&files, no, path, "read this file", 0).await),
        }
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        if path.is_root() {
            return Err(conflict("the root is a folder", Reason::IsAFolder, path));
        }
        if options.modified.is_some() {
            self.lacks(Ability::SetModified, "set a modified time", path)?;
        }
        let only_if_absent = match &options.precondition {
            Precondition::None => false,
            Precondition::Absent => {
                self.lacks(
                    Ability::WriteIfAbsent,
                    "write only when nothing is there",
                    path,
                )?;
                true
            }
            Precondition::Version(_) => {
                return Err(
                    Error::missing_ability("write only over a known version").with_path(path)
                );
            }
        };
        let atomic = self.abilities().has(Ability::AtomicWrites);
        let files = self.sessions.files().await?;
        if options.modified.is_some() {
            // Asked again: only now is it certain what the computer can do.
            self.lacks(Ability::SetModified, "set a modified time", path)?;
        }
        let old = match self.find(&files, path).await? {
            Found::There(attrs) => {
                if only_if_absent {
                    return Err(match kind_of(&attrs) {
                        EntryKind::Folder => {
                            conflict("a folder is there, not a file", Reason::IsAFolder, path)
                        }
                        _ => exists(path),
                    });
                }
                refuse_what_is_no_file(&attrs, path)?;
                if atomic && !files.facts().replaces() {
                    // The caller was promised one step, by a server that
                    // has changed since. Nothing was touched; asked again,
                    // the store now says what is true.
                    return Err(
                        Error::missing_ability("replace a file in one step").with_path(path)
                    );
                }
                Some(attrs)
            }
            Found::Missing { folders } => {
                self.make_parents(&files, path, folders).await?;
                None
            }
        };
        let mode = old
            .as_ref()
            .and_then(|attrs| attrs.permissions)
            .map(|mode| mode & 0o777);
        let wire = self.temp_for(&files, path)?;
        let mut temp = Temp {
            files: files.clone(),
            wire: Some(wire.clone()),
        };
        let expected = options.expected_size;
        let size = expected.or(body.size());
        let body = counted(body.into_stream(), expected, path.clone());
        let written = files
            .write_new(
                &wire,
                Box::pin(body),
                mode,
                options.modified.map(seconds),
                size,
            )
            .await;
        let attrs = match written {
            Ok(attrs) => attrs,
            Err(why) => {
                // Asked before the temporary file goes and makes room.
                let error = match why {
                    NotWritten::Body(error) => error.or_path(path),
                    NotWritten::NotMade(no) => {
                        self.why(&files, no, path, "write here", expected.unwrap_or(1).max(1))
                            .await
                    }
                    NotWritten::Refused { no, written } => {
                        let needs = expected.unwrap_or(0).saturating_sub(written).max(1);
                        // A nearly full disk takes no whole piece.
                        let needs = needs.max(256 * 1024);
                        self.why(&files, no, path, "store the whole file", needs)
                            .await
                    }
                };
                temp.discard().await;
                return Err(error);
            }
        };
        if let Err(error) = self
            .put_in_place(&files, &wire, path, old.is_some(), only_if_absent)
            .await
        {
            temp.discard().await;
            return Err(error);
        }
        temp.kept();
        Ok(entry_of(path.clone(), &attrs))
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Ok(());
        }
        let files = self.sessions.files().await?;
        match self.find(&files, path).await? {
            Found::There(attrs) => match kind_of(&attrs) {
                EntryKind::Folder => Ok(()),
                EntryKind::Link => Err(is_a_link(path)),
                _ => Err(conflict(
                    "a file is there, not a folder",
                    Reason::NotAFolder,
                    path,
                )),
            },
            Found::Missing { folders } => {
                self.make_parents(&files, path, folders).await?;
                self.make_folder(&files, path).await
            }
        }
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Err(Error::unsupported("the root cannot be deleted").with_path(path));
        }
        let files = self.sessions.files().await?;
        let attrs = self.there(&files, path).await?;
        let wire = self.wire(&files, path);
        if kind_of(&attrs) != EntryKind::Folder {
            return match files.remove_file(&wire).await {
                Ok(()) => Ok(()),
                Err(no) => Err(self.why(&files, no, path, "delete this", 0).await),
            };
        }
        let no = match files.remove_folder(&wire).await {
            Ok(()) => return Ok(()),
            Err(no) => no,
        };
        if matches!(no, No::Said(StatusCode::Failure))
            && let Ok(mut listing) = files.read_folder(&wire).await
        {
            while let Ok(Some(names)) = listing.next().await {
                if names
                    .iter()
                    .any(|(name, _)| !matches!(name.as_slice(), b"." | b".."))
                {
                    return Err(conflict(
                        "the folder is not empty",
                        Reason::FolderNotEmpty,
                        path,
                    ));
                }
            }
        }
        Err(self.why(&files, no, path, "delete this folder", 0).await)
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if from.is_root() || to.is_root() {
            return Err(Error::unsupported("the root cannot be renamed").with_path(from));
        }
        if to != from && to.starts_with(from) {
            return Err(Error::unsupported("a folder cannot be moved into itself").with_path(to));
        }
        self.lacks(Ability::Rename, "rename", from)?;
        let files = self.sessions.files().await?;
        let (source, target) =
            futures_util::future::join(self.there(&files, from), self.find(&files, to)).await;
        let source = source?;
        if from == to {
            return Ok(entry_of(from.clone(), &source));
        }
        let (old, new) = (self.wire(&files, from), self.wire(&files, to));
        let no = match target? {
            Found::There(_) => {
                // On a disk that ignores case, a name that differs only in
                // case finds the file itself.
                if from.key(false) != to.key(false) || self.is_listed(&files, to).await? {
                    return Err(exists(to));
                }
                self.change_case(&files, &old, &new, to).await.err()
            }
            Found::Missing { folders } => {
                self.make_parents(&files, to, folders).await?;
                files.rename(&old, &new).await.err()
            }
        };
        let Some(no) = no else {
            // The rename is confirmed, so nothing that fails from here on
            // makes it a failure.
            let attrs = files.look(&new).await.ok().flatten().unwrap_or(source);
            return Ok(entry_of(to.clone(), &attrs));
        };
        if matches!(no, No::Said(StatusCode::Failure)) {
            if let Ok(Some(_)) = files.look(&new).await {
                return Err(exists(to));
            }
            let parents = (
                from.parent().unwrap_or_else(RelPath::root),
                to.parent().unwrap_or_else(RelPath::root),
            );
            let one = files.room(&self.wire(&files, &parents.0)).await;
            let other = files.room(&self.wire(&files, &parents.1)).await;
            let apart = match (one, other) {
                // Some disks have no number of their own.
                (Ok(one), Ok(other)) => one.disk != other.disk || one.disk.is_none(),
                // The computer does not tell its disks apart, and nothing
                // else is known to be in the way. A copy is the way around
                // in any case, and harmless where it fails too.
                (Err(No::Lost(error)), _) | (_, Err(No::Lost(error))) => return Err(error),
                (Err(_), _) | (_, Err(_)) => true,
            };
            if apart {
                return Err(Error::unsupported("the place is on another disk")
                    .with_reason(Reason::AnotherDisk)
                    .with_path(to));
            }
        }
        Err(self.why(&files, no, to, "move something here", 1).await)
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.lacks(Ability::Copy, "copy a file by itself", from)?;
        let files = self.sessions.files().await?;
        self.lacks(Ability::Copy, "copy a file by itself", from)?;
        let source = self.there(&files, from).await?;
        refuse_what_is_no_file(&source, from)?;
        if to.is_root() {
            return Err(exists(to));
        }
        match self.find(&files, to).await? {
            Found::There(_) => return Err(exists(to)),
            Found::Missing { folders } => self.make_parents(&files, to, folders).await?,
        }
        let wire = self.temp_for(&files, to)?;
        let mut temp = Temp {
            files: files.clone(),
            wire: Some(wire.clone()),
        };
        let needs = source.size.unwrap_or(0).max(1);
        let attrs = match files
            .copy_new(&self.wire(&files, from), &wire, &source)
            .await
        {
            Ok(attrs) => attrs,
            Err(no) => {
                let error = self.why(&files, no, to, "copy this file", needs).await;
                temp.discard().await;
                return Err(error);
            }
        };
        if let Err(error) = self.put_in_place(&files, &wire, to, false, true).await {
            temp.discard().await;
            return Err(error);
        }
        temp.kept();
        Ok(entry_of(to.clone(), &attrs))
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.lacks(Ability::SetModified, "set a modified time", path)?;
        let files = self.sessions.files().await?;
        let attrs = self.there(&files, path).await?;
        if !matches!(kind_of(&attrs), EntryKind::File | EntryKind::Folder) {
            // Setting a link's time would set that of what it points to.
            return Err(is_a_link(path));
        }
        let modified = seconds(time);
        let wire = self.wire(&files, path);
        // Both times are sent together; the other one stays as it was.
        self.lacks(Ability::SetModified, "set a modified time", path)?;
        let accessed = attrs.atime.unwrap_or(modified);
        if let Err(no) = files.set_times(&wire, accessed, modified).await {
            return Err(self.why(&files, no, path, "set the time of this", 0).await);
        }
        match files.look(&wire).await {
            Ok(Some(attrs)) => Ok(entry_of(path.clone(), &attrs)),
            Ok(None) => Err(Error::not_found_at(path)),
            Err(no) => Err(self.why(&files, no, path, "look at this", 0).await),
        }
    }

    async fn changes(&self, _cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        Err(Error::missing_ability("report changes"))
    }

    async fn usage(&self) -> Result<Usage> {
        let root = RelPath::root();
        self.lacks(Ability::Usage, "report usage", &root)?;
        let files = self.sessions.files().await?;
        self.lacks(Ability::Usage, "report usage", &root)?;
        match files.room(&self.wire(&files, &root)).await {
            Ok(room) => Ok(Usage::new(Some(room.used), Some(room.free), Some(room.all))),
            Err(no) => Err(self.why(&files, no, &root, "say how full it is", 0).await),
        }
    }

    async fn probe(&self) -> Result<ProbeReport> {
        // Spoken to first, so that what the server lacks is not tried.
        self.sessions.files().await?;
        let mut report = probe::run(self).await?;
        // The probe sees that a half-written file is hidden, which it is on
        // every server. That a replacement is one step is for the server to
        // say, and this one did not.
        if !self.abilities().has(Ability::AtomicWrites) {
            report.abilities.set(Ability::AtomicWrites, false);
            for check in &mut report.checks {
                if check.ability == Ability::AtomicWrites {
                    check.outcome = ProbeOutcome::Untested;
                    check.note = "the server cannot replace a file in one step".to_owned();
                }
            }
        }
        Ok(report)
    }
}

impl SshStore {
    /// Everything below a folder, as the computer finds it by itself.
    async fn walk_at_once(&self, files: &Files, dir: &RelPath) -> Result<EntryStream> {
        let attrs = self.there(files, dir).await?;
        match kind_of(&attrs) {
            EntryKind::Folder => {}
            EntryKind::Link => return Err(is_a_link(dir)),
            _ => {
                return Err(conflict(
                    "a file is there, not a folder",
                    Reason::NotAFolder,
                    dir,
                ));
            }
        }
        let doing = "list this folder";
        let Some(walking) = files.walk(&self.wire(files, dir)).await else {
            return crate::walk_by_listing(Arc::new(self.clone()), dir).await;
        };
        let walking = match walking {
            Ok(walking) => walking,
            Err(no) => return Err(self.why(files, no, dir, doing, 0).await),
        };
        let batches = futures_util::stream::unfold(Some(walking), {
            let dir = dir.clone();
            move |walking| {
                let dir = dir.clone();
                async move {
                    let mut walking = walking?;
                    let found = match walking.next().await {
                        Ok(Some(found)) => found,
                        Ok(None) => return None,
                        Err(no) => {
                            let error = match no {
                                No::Lost(error) => error.or_path(&dir),
                                No::Told(cause) => cause.error(doing).with_path(&dir),
                                No::Said(_) => unexplained(doing).with_path(&dir),
                            };
                            return Some((vec![Err(error)], None));
                        }
                    };
                    let batch: Vec<Result<Entry>> = found
                        .iter()
                        .filter_map(|(path, attrs)| {
                            // Below a name that is not UTF-8 nothing has a
                            // path here either.
                            let mut place = dir.clone();
                            for name in std::str::from_utf8(path).ok()?.split('/') {
                                place = place.join(name).ok()?;
                            }
                            Some(Ok(entry_of(place, attrs)))
                        })
                        .collect();
                    Some((batch, Some(walking)))
                }
            }
        });
        let mut batches = Box::pin(batches.fuse());
        // The first is waited for here, where it may take its time.
        let first = batches.next().await;
        let all = futures_util::stream::iter(first).chain(batches);
        Ok(Box::pin(all.flat_map(futures_util::stream::iter)))
    }

    /// Whether a folder lists exactly this name.
    async fn is_listed(&self, files: &Files, path: &RelPath) -> Result<bool> {
        let parent = path.parent().unwrap_or_else(RelPath::root);
        let wire = self.wire(files, &parent);
        let doing = "list this folder";
        let mut listing = match files.read_folder(&wire).await {
            Ok(listing) => listing,
            Err(no) => return Err(self.why(files, no, &parent, doing, 0).await),
        };
        loop {
            match listing.next().await {
                Ok(Some(names)) => {
                    if names.iter().any(|(name, _)| name == path.name().as_bytes()) {
                        return Ok(true);
                    }
                }
                Ok(None) => return Ok(false),
                Err(no) => return Err(self.why(files, no, &parent, doing, 0).await),
            }
        }
    }

    /// Changes only the case of a name, on a disk that ignores case: in one
    /// step where there is one, otherwise by way of another name.
    async fn change_case(
        &self,
        files: &Files,
        old: &str,
        new: &str,
        to: &RelPath,
    ) -> files::Answer<()> {
        if files.changes_case() {
            return files.replace(old, new).await;
        }
        let parent = to.parent().unwrap_or_else(RelPath::root);
        let Ok(between) = parent.join(format!(".{}{}{}", to.name(), own::BACKUP_INFIX, unique()))
        else {
            return Err(No::Said(StatusCode::BadMessage));
        };
        let between = self.wire(files, &between);
        files.rename(old, &between).await?;
        let moved = files.rename(&between, new).await;
        if matches!(moved, Err(No::Said(_) | No::Told(_))) {
            let _ = files.rename(&between, old).await;
        }
        moved
    }
}

/// Passes a body through, failing it when it is not the size promised.
fn counted(
    body: ByteStream,
    expected: Option<u64>,
    path: RelPath,
) -> impl futures_core::Stream<Item = Result<bytes::Bytes>> + Send + 'static {
    futures_util::stream::unfold(Some((body, 0_u64)), move |state| {
        let path = path.clone();
        async move {
            let (mut body, so_far) = state?;
            let wrong = |got: String| {
                Error::corrupt(format!(
                    "{} bytes were promised and {got} arrived",
                    expected.unwrap_or_default()
                ))
                .with_reason(Reason::SizeMismatch)
                .with_path(&path)
            };
            match body.next().await {
                Some(Ok(chunk)) => {
                    let so_far = so_far.saturating_add(chunk.len() as u64);
                    if expected.is_some_and(|expected| so_far > expected) {
                        Some((Err(wrong(format!("at least {so_far}"))), None))
                    } else {
                        Some((Ok(chunk), Some((body, so_far))))
                    }
                }
                Some(Err(error)) => Some((Err(error.or_path(&path)), None)),
                None if expected.is_some_and(|expected| so_far != expected) => {
                    Some((Err(wrong(so_far.to_string())), None))
                }
                None => None,
            }
        }
    })
}
