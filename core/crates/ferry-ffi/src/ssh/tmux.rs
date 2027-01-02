//! A terminal carried by tmux over SSH: a session on the computer that goes
//! on without a connection, and a terminal that comes back to it
//! (SPEC §8.12).
//!
//! Three parts: which session a terminal shows ([`choose`]), carrying it
//! until something ends it ([`hold`]), and coming back after the connection
//! was lost ([`come_back`]).
//!
//! **A line that dies leaves a terminal behind.** When the device is out of
//! reach at that moment, the computer does not hear that the connection is
//! gone, and for tmux the session is still open somewhere. So Ferry notes
//! each terminal it has there by its process ([`Seats`]), and takes its own
//! dead ones away before it counts who has a session open.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ferry_store::RelPath;
use ferry_store::backend::ssh::{
    MarkReader, SshServer, TerminalEvent, TerminalInput, TerminalOutput, Tmux, TmuxAttach,
    TmuxClient, TmuxFound, TmuxId, TmuxMark, TmuxScroller,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};
use tokio::time::{sleep, timeout};

use super::TerminalSize;
use super::plain::End;
use super::terminal::{
    Line, PIECE, Sessions, Stater, TerminalStart, TerminalState, TerminalTmux, TerminalTmuxSession,
    TerminalWay,
};
use crate::convert::now_ms;
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};

/// How long Ferry waits before it tries again to reach the computer. After
/// the last it waits for a reason: another network, the app in front again,
/// or the person.
const PAUSES: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(7),
    Duration::from_secs(15),
    Duration::from_secs(30),
];

/// After typing, how long it is quiet before the computer is asked whether
/// everything arrived.
const QUIET: Duration = Duration::from_millis(700);
/// How long that answer may take before the line is held to be dead.
const ANSWER: Duration = Duration::from_secs(15);
/// The same when the app came back or the network changed: the line is
/// probably dead then, and a person waits.
const QUICK_ANSWER: Duration = Duration::from_secs(4);

/// How long a terminal may take to say that tmux is about to draw.
const GREETING: Duration = Duration::from_secs(20);
/// After this a start-up file probably asks something, so typing gets
/// through to it.
const SLOW_GREETING: Duration = Duration::from_secs(3);

/// How long a scroller is kept that nobody uses: it takes one of the few
/// channels a computer allows on a connection.
const SCROLLER_IDLE: Duration = Duration::from_secs(30);
const SCROLL_PATIENCE: Duration = Duration::from_secs(5);

/// Switches off what the last program left on: a control half sent, the
/// mouse, pasted text in brackets, its keys, its colours, its part of the
/// screen.
const CALM: &[u8] = b"\x18\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\
                      \x1b[?1l\x1b>\x1b[?7h\x1b[?25h\x1b[r\x1b[0m";
/// And goes back to the screen a shell writes on, below what is there.
const TO_SHELL: &[u8] = b"\x1b[?1049l\r\n";

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// Which session.

/// What a terminal is to show.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Choice {
    Take { id: TmuxId, open_elsewhere: bool },
    Make { name: String },
}

/// Chooses the session for a terminal.
///
/// * One it had is taken whoever has it open: the person wants that one.
/// * Open Terminal takes the session last used **that nobody has open**, be
///   it Ferry's or the person's own. "Last used" is when somebody last typed
///   in it or opened it, so a session left on another computer a minute ago
///   comes before one left here yesterday, and a program that prints all day
///   does not push to the front.
/// * Open Terminal Here takes only one that Ferry made for that folder: a
///   person's own session may be anywhere by now.
///
/// `is_open` says whether anybody but this terminal shows a session.
fn choose(
    tmux: &Tmux,
    start: &TerminalStart,
    folder: Option<&RelPath>,
    is_open: impl Fn(TmuxId) -> bool,
) -> Choice {
    let last_used = |fits: &dyn Fn(&Option<String>) -> bool| {
        tmux.sessions
            .iter()
            .filter(|session| fits(&session.folder) && !is_open(session.id))
            .max_by_key(|session| (session.used, session.id))
            .map(|session| Choice::Take {
                id: session.id,
                open_elsewhere: false,
            })
    };
    let found = match start {
        TerminalStart::New => None,
        TerminalStart::Session { key } => key
            .parse()
            .ok()
            .filter(|&id| tmux.session(id).is_some())
            .map(|id| Choice::Take {
                id,
                open_elsewhere: is_open(id),
            }),
        TerminalStart::GoOn => last_used(&|_| true),
        // A folder that is gone has no session that was made for it.
        TerminalStart::InFolder => tmux
            .folder
            .as_ref()
            .and_then(|here| last_used(&|folder| folder.as_ref() == Some(here))),
    };
    found.unwrap_or_else(|| {
        let folder = folder.filter(|_| tmux.folder.is_some());
        let names = tmux.sessions.iter().map(|session| session.name.as_str());
        Choice::Make {
            name: free_name(folder, &names.collect::<Vec<_>>()),
        }
    })
}

/// A name by which a person knows the session in `tmux ls`: `ferry`, or
/// `ferry-photos` for a folder, and `-2` when that is taken. Letters and
/// digits only: tmux gives `.`, `:` and `#` a meaning in a name.
fn free_name(folder: Option<&RelPath>, taken: &[&str]) -> String {
    let mut name = String::from("ferry");
    if let Some(folder) = folder {
        let plain: String = folder
            .name()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' })
            .take(32)
            .collect();
        let plain: Vec<&str> = plain.split('-').filter(|part| !part.is_empty()).collect();
        if !plain.is_empty() {
            name = format!("ferry-{}", plain.join("-"));
        }
    }
    if !taken.contains(&name.as_str()) {
        return name;
    }
    (2..)
        .map(|n| format!("{name}-{n}"))
        .find(|name| !taken.contains(&name.as_str()))
        .unwrap_or(name)
}

// Ferry's own terminals on the computers.

/// Where Ferry's terminals are noted, in the database's own values for this
/// device: process, terminal and time, and nothing of what is in them.
const KEY: &str = "terminal.tmux";

/// How many are noted for a connection. More are left behind only by a
/// computer whose tmux is never looked at again.
const NOTED: usize = 32;

/// One of Ferry's terminals on a computer, as it is noted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    process: u32,
    terminal: String,
    since: i64,
}

impl Note {
    fn of(client: &TmuxClient) -> Self {
        Self {
            process: client.process,
            terminal: client.terminal.clone(),
            since: client.since,
        }
    }

    fn is(&self, client: &TmuxClient) -> bool {
        client.is(&TmuxClient {
            process: self.process,
            terminal: self.terminal.clone(),
            since: self.since,
            session: client.session,
        })
    }
}

/// What the terminals of this app have on the computers.
#[derive(Debug, Default)]
pub(crate) struct Seats(Mutex<Taken>);

#[derive(Debug, Default)]
struct Taken {
    /// The terminal each of Ferry's sessions shows, also while its line is
    /// down and it is about to come back.
    shown: Vec<(u64, i64, TmuxClient)>,
    /// Chosen, and not shown yet.
    chosen: Vec<(u64, i64, TmuxId)>,
}

/// One terminal's place among the [`Seats`], given up when it is dropped.
struct Place {
    shared: Weak<Shared>,
    terminal: u64,
    connection: i64,
}

impl Place {
    fn new(shared: &Arc<Shared>, connection: i64) -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        Self {
            shared: Arc::downgrade(shared),
            terminal: COUNT.fetch_add(1, Ordering::Relaxed),
            connection,
        }
    }

    /// Chooses a session and takes it in one step, so that two terminals
    /// opened at once do not choose the same.
    fn choose(
        &self,
        shared: &Shared,
        tmux: &Tmux,
        start: &TerminalStart,
        folder: Option<&RelPath>,
        dead: &[TmuxClient],
    ) -> Choice {
        let mut taken = locked(&shared.terminals.seats.0);
        taken.chosen.retain(|one| one.0 != self.terminal);
        let choice = choose(tmux, start, folder, |id| {
            let shown = |client: &&TmuxClient| {
                client.session == id.number && !dead.iter().any(|dead| dead.is(client))
            };
            tmux.clients.iter().any(|client| shown(&client))
                // One whose line is down is not in the list, and comes back.
                || taken.shown.iter().any(|one| {
                    one.0 != self.terminal
                        && one.1 == self.connection
                        && one.2.session == id.number
                })
                || taken
                    .chosen
                    .iter()
                    .any(|one| (one.1, one.2) == (self.connection, id))
        });
        if let Choice::Take { id, .. } = choice {
            taken.chosen.push((self.terminal, self.connection, id));
        }
        choice
    }

    /// Notes that this terminal shows a session as `client`.
    fn shows(&self, shared: &Shared, client: &TmuxClient) {
        {
            let mut taken = locked(&shared.terminals.seats.0);
            taken.chosen.retain(|one| one.0 != self.terminal);
            taken.shown.retain(|one| one.0 != self.terminal);
            taken
                .shown
                .push((self.terminal, self.connection, client.clone()));
        }
        self.note(shared, |notes| notes.push(Note::of(client)));
    }

    /// Ferry's terminals on this computer whose line is dead, this one's own
    /// among them. What is noted and no longer there is forgotten.
    fn dead(&self, shared: &Shared, tmux: &Tmux) -> Vec<TmuxClient> {
        let others: Vec<TmuxClient> = locked(&shared.terminals.seats.0)
            .shown
            .iter()
            .filter(|one| one.0 != self.terminal && one.1 == self.connection)
            .map(|one| one.2.clone())
            .collect();
        let mut noted = Vec::new();
        self.note(shared, |notes| {
            notes.retain(|note| tmux.clients.iter().any(|client| note.is(client)));
            noted.clone_from(notes);
        });
        tmux.clients
            .iter()
            .filter(|client| noted.iter().any(|note| note.is(client)))
            .filter(|client| !others.iter().any(|other| other.is(client)))
            .cloned()
            .collect()
    }

    /// Changes what is noted for this connection. That it cannot be written
    /// costs a session that looks open, and nothing else.
    fn note(&self, shared: &Shared, change: impl FnOnce(&mut Vec<Note>)) {
        let _one = locked(&shared.terminals.seats.0);
        let text = shared.db.meta(KEY).ok().flatten().unwrap_or_default();
        let mut all: BTreeMap<i64, Vec<Note>> = serde_json::from_str(&text).unwrap_or_default();
        let before = all.clone();
        let notes = all.entry(self.connection).or_default();
        change(notes);
        let over = notes.len().saturating_sub(NOTED);
        notes.drain(..over);
        all.retain(|&id, notes| {
            !notes.is_empty() && shared.db.connection(ferry_db::ConnectionId(id)).is_ok()
        });
        if all != before
            && let Ok(text) = serde_json::to_string(&all)
        {
            let _ = shared.db.set_meta(KEY, &text);
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(shared) = self.shared.upgrade() {
            let mut taken = locked(&shared.terminals.seats.0);
            taken.shown.retain(|one| one.0 != self.terminal);
            taken.chosen.retain(|one| one.0 != self.terminal);
        }
    }
}

// What a person does with sessions.

/// What the app's calls about sessions work on, while a terminal shows one.
struct Desk {
    shared: Weak<Shared>,
    /// Its [`Place`].
    terminal: u64,
    connection: i64,
    folder: Option<RelPath>,
    client: TmuxClient,
    /// tmux as it was last asked, and the session last seen in this terminal.
    known: Mutex<(Arc<Tmux>, TmuxId)>,
    pane: Stater,
    size: watch::Receiver<TerminalSize>,
}

/// Why tmux does not carry a terminal, as a code.
fn code_of(found: &TmuxFound) -> &'static str {
    match found {
        TmuxFound::Missing => "terminal.tmux.missing",
        TmuxFound::NoUtf8 => "terminal.tmux.no-utf8",
        TmuxFound::OtherVersion => "terminal.tmux.other-version",
        _ => "terminal.tmux.failed",
    }
}

fn gone() -> FerryError {
    FerryError::new(ErrorKind::NotFound, "terminal.tmux.gone")
        .with_retryable(false)
        .with_message("the tmux session has ended")
}

impl Desk {
    fn shown(&self) -> TmuxId {
        locked(&self.known).1
    }

    /// Notes which session this terminal shows now.
    fn shows(&self, tmux: Option<&Arc<Tmux>>, id: TmuxId) {
        {
            let mut known = locked(&self.known);
            if let Some(tmux) = tmux {
                known.0 = Arc::clone(tmux);
            }
            known.1 = id;
        }
        if let Some(shared) = self.shared.upgrade() {
            let mut taken = locked(&shared.terminals.seats.0);
            for one in &mut taken.shown {
                if one.0 == self.terminal {
                    one.2.session = id.number;
                }
            }
        }
    }

    fn tmux(&self) -> Arc<Tmux> {
        Arc::clone(&locked(&self.known).0)
    }

    async fn server(&self) -> Result<SshServer, FerryError> {
        let Some(shared) = self.shared.upgrade() else {
            return Err(FerryError::cancelled());
        };
        shared.ssh_server_of(self.connection).await
    }

    /// Asks the computer anew, and which session this terminal shows.
    async fn ask(&self) -> Result<(SshServer, Arc<Tmux>), FerryError> {
        let server = self.server().await?;
        let tmux: Arc<Tmux> = match server.tmux(self.folder.as_ref()).await? {
            TmuxFound::Here(tmux) => Arc::from(tmux),
            other => {
                return Err(FerryError::new(ErrorKind::Unsupported, code_of(&other))
                    .with_message("tmux did not answer"));
            }
        };
        let shown = tmux
            .clients
            .iter()
            .find(|client| client.is(&self.client))
            .and_then(|client| {
                let mut all = tmux.sessions.iter();
                all.find(|session| session.id.number == client.session)
            });
        let id = shown.map_or_else(|| self.shown(), |session| session.id);
        self.shows(Some(&tmux), id);
        if let Some(session) = shown {
            let (key, name) = (id.to_string(), session.name.clone());
            self.pane.change(|details| {
                if let Some(session) = &mut details.session {
                    (session.key, session.name) = (key, name);
                }
            });
        }
        Ok((server, tmux))
    }

    fn open_elsewhere(&self, tmux: &Tmux, id: TmuxId) -> bool {
        tmux.clients
            .iter()
            .any(|client| client.session == id.number && !client.is(&self.client))
    }

    async fn show(
        &self,
        server: &SshServer,
        tmux: &Arc<Tmux>,
        (id, name): (TmuxId, String),
        fits: bool,
    ) -> Result<(), FerryError> {
        if !server.tmux_switch(tmux, &self.client, id, !fits).await? {
            return Err(gone());
        }
        self.shows(Some(tmux), id);
        let session = TerminalTmux {
            key: id.to_string(),
            name,
            open_elsewhere: self.open_elsewhere(tmux, id),
            fits,
            can_fit: tmux.can_ignore_size(),
        };
        self.pane.change(|details| details.session = Some(session));
        Ok(())
    }
}

fn id_of(key: &str) -> Result<TmuxId, FerryError> {
    key.parse().map_err(|()| gone())
}

#[async_trait::async_trait]
impl Sessions for Desk {
    async fn list(&self) -> Result<Vec<TerminalTmuxSession>, FerryError> {
        let (_, tmux) = self.ask().await?;
        let shown = self.shown();
        let mut sessions = tmux.sessions.clone();
        sessions.sort_by_key(|session| std::cmp::Reverse((session.used, session.id)));
        Ok(sessions
            .into_iter()
            .map(|session| TerminalTmuxSession {
                key: session.id.to_string(),
                windows: session.windows,
                used_ms: session.used.saturating_mul(1_000),
                made_by_ferry: session.folder.is_some(),
                open_elsewhere: self.open_elsewhere(&tmux, session.id),
                shown_here: session.id == shown,
                name: session.name,
            })
            .collect())
    }

    async fn switch_to(&self, key: &str) -> Result<(), FerryError> {
        let id = id_of(key)?;
        let (server, tmux) = self.ask().await?;
        let name = tmux.session(id).ok_or_else(gone)?.name.clone();
        let fits = !(self.open_elsewhere(&tmux, id) && tmux.can_ignore_size());
        self.show(&server, &tmux, (id, name), fits).await
    }

    async fn make(&self) -> Result<(), FerryError> {
        for _ in 0..3 {
            let (server, tmux) = self.ask().await?;
            let start = TerminalStart::New;
            let Choice::Make { name } = choose(&tmux, &start, self.folder.as_ref(), |_| true)
            else {
                break;
            };
            let size = *self.size.borrow();
            let folder = self.folder.as_ref();
            let made = server.tmux_make(&tmux, folder, &name, size.columns, size.rows);
            if let Some(id) = made.await? {
                return self.show(&server, &tmux, (id, name), true).await;
            }
        }
        Err(FerryError::new(ErrorKind::Conflict, "terminal.tmux.failed")
            .with_message("tmux made no session"))
    }

    async fn end(&self, key: &str) -> Result<(), FerryError> {
        let id = id_of(key)?;
        let server = self.server().await?;
        if server.tmux_end(&self.tmux(), id).await? {
            Ok(())
        } else {
            Err(FerryError::new(ErrorKind::Conflict, "terminal.tmux.failed")
                .with_message("tmux did not end the session"))
        }
    }

    async fn fit(&self, fit: bool) -> Result<(), FerryError> {
        let (server, tmux) = self.ask().await?;
        if !tmux.can_ignore_size() {
            return Ok(());
        }
        let id = self.shown();
        let name = tmux.session(id).ok_or_else(gone)?.name.clone();
        self.show(&server, &tmux, (id, name), fit).await
    }

    async fn look(&self) {
        let Ok(server) = self.server().await else {
            return;
        };
        if let Ok(Some(id)) = server.tmux_where(&self.tmux(), &self.client).await {
            self.shows(None, id);
        }
    }
}

// Carrying it.

/// A terminal that shows a session.
struct Seat {
    desk: Arc<Desk>,
    output: TerminalOutput,
    input: TerminalInput,
    /// What tmux drew behind the mark.
    first: Vec<u8>,
}

/// Why a terminal shows no session.
enum NoSeat {
    /// The person gave up, or the command ended before tmux drew.
    Over(End),
    /// tmux cannot carry it: why, as a code.
    Not(&'static str),
}

/// What is asked for.
struct Wish<'a> {
    connection: i64,
    folder: Option<&'a RelPath>,
    start: TerminalStart,
    /// The terminal this one was before its line was lost.
    before: Option<&'a TmuxClient>,
}

/// Finds or makes the session and opens a terminal that shows it.
async fn sit(
    shared: &Arc<Shared>,
    place: &Place,
    wish: &Wish<'_>,
    line: &mut Line,
) -> Result<Result<Seat, NoSeat>, FerryError> {
    // More than once only when a session ends, or a name is taken, between
    // the question and its use.
    for _ in 0..4 {
        let server = shared.ssh_server_of(wish.connection).await?;
        let tmux = match server.tmux(wish.folder).await? {
            TmuxFound::Here(tmux) => *tmux,
            other => return Ok(Err(NoSeat::Not(code_of(&other)))),
        };
        let dead = place.dead(shared, &tmux);
        // The person may have gone to another session in tmux itself: where
        // the dead terminal still stands is where they were.
        let mut start = wish.start.clone();
        if let Some(stood) = wish
            .before
            .and_then(|before| dead.iter().find(|client| client.is(before)))
            .and_then(|client| {
                let mut all = tmux.sessions.iter();
                all.find(|session| session.id.number == client.session)
            })
        {
            start = TerminalStart::Session {
                key: stood.id.to_string(),
            };
        }
        let size = *line.size.borrow_and_update();
        let (id, name, open_elsewhere, notice) =
            match place.choose(shared, &tmux, &start, wish.folder, &dead) {
                Choice::Take { id, open_elsewhere } => {
                    let name = tmux.session(id).map(|session| session.name.clone());
                    (id, name.unwrap_or_default(), open_elsewhere, None)
                }
                Choice::Make { name } => {
                    let made = server
                        .tmux_make(&tmux, wish.folder, &name, size.columns, size.rows)
                        .await;
                    let id = match made {
                        Ok(Some(id)) => id,
                        Ok(None) => continue,
                        Err(error) if error.kind() == ferry_store::ErrorKind::Unsupported => {
                            return Ok(Err(NoSeat::Not("terminal.tmux.failed")));
                        }
                        Err(error) => return Err(error.into()),
                    };
                    let notice = if matches!(start, TerminalStart::Session { .. }) {
                        Some("terminal.tmux.was-gone")
                    } else if wish.folder.is_some() && tmux.folder.is_none() {
                        Some("terminal.tmux.folder-gone")
                    } else {
                        None
                    };
                    (id, name, false, notice)
                }
            };
        let how = TmuxAttach {
            session: id,
            ignore_size: open_elsewhere && tmux.can_ignore_size(),
            instead_of: dead,
        };
        let (mut output, input) = server
            .tmux_attach(&tmux, &how, size.columns, size.rows)
            .await?;
        let (client, first) = match greeting(&mut output, &input, id, line).await {
            Greeting::Shown(client, first) => (client, first),
            Greeting::Gone => continue,
            Greeting::Over(end) => return Ok(Err(NoSeat::Over(end))),
            Greeting::Silent => return Ok(Err(NoSeat::Not("terminal.tmux.failed"))),
            Greeting::Lost => return Err(lost()),
        };
        place.shows(shared, &client);
        let session = TerminalTmux {
            key: id.to_string(),
            name,
            open_elsewhere,
            fits: !how.ignore_size,
            can_fit: tmux.can_ignore_size(),
        };
        let pane = line.stater();
        pane.change(|details| {
            details.way = Some(TerminalWay::Tmux);
            details.session = Some(session);
            if let Some(notice) = notice {
                details.notice = Some(notice.to_owned());
            }
        });
        let desk = Arc::new(Desk {
            shared: Arc::downgrade(shared),
            terminal: place.terminal,
            connection: wish.connection,
            folder: wish.folder.cloned(),
            client,
            known: Mutex::new((Arc::new(tmux), id)),
            pane,
            size: line.size.clone(),
        });
        line.with_sessions(Some(Arc::clone(&desk) as Arc<dyn Sessions>));
        return Ok(Ok(Seat {
            desk,
            output,
            input,
            first,
        }));
    }
    Ok(Err(NoSeat::Not("terminal.tmux.failed")))
}

fn lost() -> FerryError {
    ferry_store::Error::unreachable("the connection to the computer was lost").into()
}

enum Greeting {
    /// tmux shows the session, and this much was drawn with it.
    Shown(TmuxClient, Vec<u8>),
    Gone,
    Over(End),
    Silent,
    Lost,
}

/// Waits for the word that tmux is about to draw. What comes before it, from
/// a start-up file, is shown.
async fn greeting(
    output: &mut TerminalOutput,
    input: &TerminalInput,
    session: TmuxId,
    line: &mut Line,
) -> Greeting {
    let done = line.done();
    let mut reader = MarkReader::default();
    let slow = sleep(SLOW_GREETING);
    let over = sleep(GREETING);
    tokio::pin!(slow, over);
    let mut talks = false;
    loop {
        tokio::select! {
            biased;
            () = done.cancelled() => return Greeting::Over(End::default()),
            event = output.next() => match event {
                Some(TerminalEvent::Output(bytes)) => {
                    let (shown, mark) = reader.take(session, &bytes);
                    match mark {
                        Some(TmuxMark::Shown(client)) => return Greeting::Shown(client, shown),
                        Some(TmuxMark::Gone) => return Greeting::Gone,
                        None => if !shown.is_empty() {
                            let _ = line.output.send(shown).await;
                        }
                    }
                }
                Some(TerminalEvent::Ended(status)) => return Greeting::Over((status, None)),
                None => return Greeting::Lost,
            },
            () = &mut slow, if !talks => talks = true,
            () = &mut over => return Greeting::Silent,
            Some(bytes) = line.input.recv(), if talks => {
                let _ = input.send(bytes.into()).await;
            }
        }
    }
}

/// What came of carrying a terminal.
enum Over {
    /// The app is done with it.
    ByPerson,
    /// tmux ended it: the session has ended, or was left.
    Ended(Option<u32>),
    /// tmux gave up before it drew anything.
    NeverDrawn,
    /// The line is dead. `sure`: everything typed had arrived before.
    Lost { sure: bool },
}

/// What [`hold`]'s parts tell one another.
#[derive(Default)]
struct Typing {
    /// Counts what was sent, and what of it is known to have arrived.
    sent: AtomicU64,
    arrived: AtomicU64,
    was_sent: Notify,
    /// tmux has drawn: it reads what is typed from now on.
    drawn: AtomicBool,
    was_drawn: Notify,
}

/// Carries a terminal until something ends it. `looks_back`: Ferry scrolled,
/// so what is typed would go to tmux's copy mode and not to the program.
async fn hold(seat: &mut Seat, line: &mut Line, looks_back: &mut bool) -> Over {
    let done = line.done();
    let moved = line.moved();
    let pane = line.stater();
    line.say(TerminalState::Open);
    let typing = Typing::default();
    let first = std::mem::take(&mut seat.first);
    let (shown, typed, sizes) = (&line.output, &mut line.input, &mut line.size);
    let (input, desk) = (&seat.input, &seat.desk);
    let output = &mut seat.output;

    let show = async {
        let mut next = Some(TerminalEvent::Output(first.into()));
        loop {
            match next {
                Some(TerminalEvent::Output(bytes)) => {
                    if !typing.drawn.load(Ordering::SeqCst) && bytes.contains(&0x1b) {
                        typing.drawn.store(true, Ordering::SeqCst);
                        typing.was_drawn.notify_one();
                    }
                    for piece in bytes.chunks(PIECE) {
                        if shown.send(piece.to_vec()).await.is_err() {
                            return Over::ByPerson;
                        }
                    }
                }
                Some(TerminalEvent::Ended(status)) => return Over::Ended(status),
                None => return Over::Lost { sure: false },
            }
            next = output.next().await;
        }
    };
    let watch = async {
        loop {
            let patience = tokio::select! {
                () = moved.notified() => QUICK_ANSWER,
                () = typing.was_sent.notified() => {
                    while timeout(QUIET, typing.was_sent.notified()).await.is_ok() {}
                    ANSWER
                }
            };
            let sent = typing.sent.load(Ordering::SeqCst);
            let heard = tokio::select! {
                heard = input.is_heard(patience) => heard,
                // Back in front while it waits: not so long any more.
                () = moved.notified() => input.is_heard(QUICK_ANSWER).await,
            };
            if heard.is_err() {
                return;
            }
            typing.arrived.store(sent, Ordering::SeqCst);
        }
    };
    let tell = tell(Tell {
        input,
        typed,
        sizes,
        desk,
        pane: &pane,
        typing: &typing,
        looks_back,
    });
    let over = tokio::select! {
        biased;
        () = done.cancelled() => Over::ByPerson,
        over = show => over,
        () = watch => Over::Lost { sure: false },
        () = tell => Over::ByPerson,
    };
    match over {
        Over::Ended(Some(status)) if status != 0 && !typing.drawn.load(Ordering::SeqCst) => {
            Over::NeverDrawn
        }
        Over::Lost { .. } => Over::Lost {
            sure: typing.sent.load(Ordering::SeqCst) == typing.arrived.load(Ordering::SeqCst),
        },
        over => over,
    }
}

/// What [`tell`] works with.
struct Tell<'a> {
    input: &'a TerminalInput,
    typed: &'a mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    sizes: &'a mut watch::Receiver<TerminalSize>,
    desk: &'a Desk,
    pane: &'a Stater,
    typing: &'a Typing,
    looks_back: &'a mut bool,
}

/// Passes on what is typed, each new size, and scrolling. Never returns
/// while the app is there: a line that takes nothing more has an end, which
/// the other parts of [`hold`] learn.
async fn tell(tell: Tell<'_>) {
    let Tell {
        input,
        typed,
        sizes,
        desk,
        pane,
        typing,
        looks_back,
    } = tell;
    let mut scroller: Option<TmuxScroller> = None;
    // Lines that do not make a page yet, where tmux has only pages.
    let mut rest = 0;
    // What is typed before tmux reads would be thrown away by it.
    if !typing.drawn.load(Ordering::SeqCst) {
        let _ = timeout(Duration::from_secs(3), typing.was_drawn.notified()).await;
    }
    loop {
        let sent = tokio::select! {
            Ok(()) = sizes.changed() => {
                let size = *sizes.borrow_and_update();
                input.resize(size.columns, size.rows).await
            }
            bytes = typed.recv() => {
                let Some(bytes) = bytes else { return };
                rest = 0;
                if std::mem::take(looks_back) {
                    scroll(desk, &mut scroller, 0).await;
                }
                typing.sent.fetch_add(1, Ordering::SeqCst);
                let sent = input.send(bytes.into()).await;
                typing.was_sent.notify_one();
                sent
            }
            lines = pane.scroll() => {
                let steps = if desk.tmux().scrolls_by_pages() {
                    let page = i32::try_from(sizes.borrow().rows).map_or(24, |rows| rows.max(2));
                    rest += lines;
                    let pages = rest / page;
                    rest %= page;
                    vec![pages.signum(); pages.unsigned_abs() as usize]
                } else {
                    vec![lines]
                };
                for step in steps {
                    if let Some(look) = scroll(desk, &mut scroller, step).await {
                        *looks_back = look.after && (*looks_back || !look.before);
                    }
                }
                Ok(())
            }
            () = sleep(SCROLLER_IDLE), if scroller.is_some() => {
                scroller = None;
                Ok(())
            }
        };
        if sent.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Scrolls, with a scroller that is opened when there is none. One that
/// fails is let go: the next step opens another.
async fn scroll(
    desk: &Desk,
    scroller: &mut Option<TmuxScroller>,
    lines: i32,
) -> Option<ferry_store::backend::ssh::TmuxLook> {
    if scroller.is_none() {
        let server = desk.server().await.ok()?;
        *scroller = server.tmux_scroller(&desk.tmux(), &desk.client).await.ok();
    }
    let look = scroller.as_mut()?.step(lines, SCROLL_PATIENCE).await.ok();
    if look.is_none() {
        *scroller = None;
    }
    look
}

/// Carries a terminal from its first session to its end, through every loss
/// of the connection in between. `Err` is why tmux does not carry it, or no
/// longer: another way goes on then.
pub(super) async fn carry(
    shared: Arc<Shared>,
    connection: i64,
    folder: Option<&RelPath>,
    start: TerminalStart,
    line: &mut Line,
) -> Result<Result<End, &'static str>, FerryError> {
    let place = Place::new(&shared, connection);
    let done = line.done();
    let wish = Wish {
        connection,
        folder,
        start,
        before: None,
    };
    let seat = tokio::select! {
        biased;
        () = done.cancelled() => return Ok(Ok(End::default())),
        seat = sit(&shared, &place, &wish, line) => seat?,
    };
    let mut seat = match seat {
        Ok(seat) => seat,
        Err(NoSeat::Over(end)) => return Ok(Ok(end)),
        Err(NoSeat::Not(code)) => return Ok(Err(code)),
    };
    shared.note_connection(connection, ferry_db::ConnectionState::Ok, None, false);
    // The core is not held for as long as a terminal is open.
    let core = Arc::downgrade(&shared);
    drop(shared);
    let mut looks_back = false;
    loop {
        let over = hold(&mut seat, line, &mut looks_back).await;
        let Seat { desk, input, .. } = seat;
        let sure = match over {
            Over::ByPerson => {
                // The next who comes to the session finds its end, and not
                // the lines that were looked at here.
                if looks_back {
                    let mut scroller = None;
                    let end = scroll(&desk, &mut scroller, 0);
                    let _ = timeout(Duration::from_secs(1), end).await;
                }
                line.with_sessions(None);
                let _ = timeout(Duration::from_secs(3), input.hang_up()).await;
                return Ok(Ok(End::default()));
            }
            Over::NeverDrawn => {
                line.with_sessions(None);
                return Ok(Err("terminal.tmux.failed"));
            }
            Over::Ended(status) => {
                let asked = timeout(Duration::from_secs(5), desk.ask()).await;
                let left =
                    matches!(asked, Ok(Ok((_, tmux))) if tmux.session(desk.shown()).is_some());
                line.stater().change(|details| details.left_running = left);
                line.with_sessions(None);
                return Ok(Ok((status, None)));
            }
            Over::Lost { sure } => sure,
        };
        drop(input);
        let back = Back {
            core: &core,
            place: &place,
            wish: Wish {
                connection,
                folder,
                start: TerminalStart::Session {
                    key: desk.shown().to_string(),
                },
                before: Some(&desk.client),
            },
            sure,
        };
        seat = match back.come(line).await? {
            Ok(seat) => seat,
            Err(NoSeat::Over(end)) => return Ok(Ok(end)),
            Err(NoSeat::Not(code)) => {
                line.with_sessions(None);
                line.stater().change(|details| details.session = None);
                let _ = line.output.send([CALM, TO_SHELL].concat()).await;
                return Ok(Err(code));
            }
        };
    }
}

/// The way back after the line was lost.
struct Back<'a> {
    core: &'a Weak<Shared>,
    place: &'a Place,
    wish: Wish<'a>,
    /// Whether everything typed is known to have arrived.
    sure: bool,
}

impl Back<'_> {
    /// Connects again until it works, the computer says no, or the person
    /// gives up. A refused sign-in, another fingerprint, or anything else
    /// that trying again does not mend ends the terminal at once, with the
    /// error.
    async fn come(&self, line: &mut Line) -> Result<Result<Seat, NoSeat>, FerryError> {
        let since_ms = now_ms();
        let done = line.done();
        let moved = line.moved();
        let mut tries = 0;
        let mut dropped = false;
        loop {
            line.say(TerminalState::Reconnecting {
                since_ms,
                trying: true,
            });
            let Some(shared) = self.core.upgrade() else {
                return Ok(Err(NoSeat::Over(End::default())));
            };
            // What was typed before the loss and never confirmed may have
            // arrived in part. What is typed now could then finish half a
            // command, so it is not sent: the person sees what is there, and
            // types again.
            if !self.sure {
                while line.input.try_recv().is_ok() {
                    dropped = true;
                }
            }
            let tried = tokio::select! {
                biased;
                () = done.cancelled() => return Ok(Err(NoSeat::Over(End::default()))),
                tried = sit(&shared, self.place, &self.wish, line) => tried,
            };
            let connection = self.wish.connection;
            match tried {
                Ok(seat) => {
                    // By itself, and not with what tmux draws: that is the
                    // sign that it reads what is typed.
                    tokio::select! {
                        () = done.cancelled() => {}
                        _ = line.output.send(CALM.to_vec()) => {}
                    }
                    if !self.sure {
                        while line.input.try_recv().is_ok() {
                            dropped = true;
                        }
                    }
                    if dropped {
                        line.stater().change(|details| {
                            details.notice = Some("terminal.typed-lost".to_owned());
                        });
                    }
                    let ok = ferry_db::ConnectionState::Ok;
                    shared.note_connection(connection, ok, None, false);
                    return Ok(seat);
                }
                Err(error) => {
                    shared.note_failure(connection, &error);
                    if error.kind() != ErrorKind::Unreachable || !error.detail().retryable {
                        return Err(error);
                    }
                }
            }
            drop(shared);
            let pause = PAUSES.get(tries).copied();
            tries += 1;
            line.say(TerminalState::Reconnecting {
                since_ms,
                trying: pause.is_some(),
            });
            let pause = async {
                match pause {
                    Some(pause) => sleep(pause).await,
                    None => std::future::pending().await,
                }
            };
            tokio::pin!(pause);
            loop {
                tokio::select! {
                    biased;
                    () = done.cancelled() => return Ok(Err(NoSeat::Over(End::default()))),
                    () = moved.notified() => { tries = 0; break }
                    () = &mut pause => break,
                    Some(_) = line.input.recv(), if !self.sure => dropped = true,
                }
            }
        }
    }
}
