//! Sessions that last: what is asked of `tmux` on the computer, and what it
//! answers (SPEC §8.12).
//!
//! Everything goes through the program `tmux` itself, by its documented
//! commands. Sessions are named by the number tmux gives them and the second
//! they were made in, never by their name: a name may be anything, and a
//! number begins again when tmux does.
//!
//! **Nothing of the person's is changed:** no option of the server, none of
//! a session they made, no file. A session Ferry makes has two options of its
//! own: `@ferry_folder`, the folder it was made for, in hexadecimal, and
//! `destroy-unattached off`, without which some settings would end it with
//! the connection.

use std::fmt;
use std::time::Duration;

use bytes::Bytes;
use russh::ChannelMsg;
use russh::client::Msg;

use super::quote::Script;
use super::session::{Link, answered};
use crate::error::{Error, Result};

/// Where `tmux` is looked for after the `PATH` of a command over SSH, which
/// is shorter than a terminal's.
const PLACES: &str = "/usr/local/bin:/opt/homebrew/bin:/home/linuxbrew/.linuxbrew/bin:\
                      /opt/local/bin:/opt/bin:/usr/pkg/bin:/snap/bin:$HOME/.local/bin:$HOME/bin";

/// What the answer begins with: start-up files may print something before.
const ANSWER: &str = "ferry-tmux-answer";

/// Which session: tmux's number for it, and when it was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TmuxId {
    /// The number, which tmux writes with a `$` before it.
    pub number: u32,
    /// When it was made, in Unix seconds by the computer's clock.
    pub created: i64,
}

impl TmuxId {
    fn target(self) -> String {
        format!("${}", self.number)
    }

    fn read(number: &str, created: &str) -> Option<Self> {
        Some(Self {
            number: number.strip_prefix('$')?.parse().ok()?,
            created: created.parse().ok()?,
        })
    }
}

impl fmt::Display for TmuxId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.number, self.created)
    }
}

impl std::str::FromStr for TmuxId {
    type Err = ();

    fn from_str(text: &str) -> std::result::Result<Self, ()> {
        let (number, created) = text.split_once('.').ok_or(())?;
        Ok(Self {
            number: number.parse().map_err(|_| ())?,
            created: created.parse().map_err(|_| ())?,
        })
    }
}

/// A session on the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TmuxSession {
    /// Which one.
    pub id: TmuxId,
    /// Its name, which may hold anything but a control character.
    pub name: String,
    /// When somebody last opened it or typed in it, in Unix seconds. What
    /// its programs print does not count.
    pub used: i64,
    /// How many windows it has.
    pub windows: u32,
    /// The folder Ferry made it for, in hexadecimal. `None`: not Ferry's.
    pub folder: Option<String>,
}

/// A terminal that shows a session, on this device or any other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TmuxClient {
    /// Its process on the computer.
    pub process: u32,
    /// Its terminal there, such as `/dev/pts/3`.
    pub terminal: String,
    /// Since when, in Unix seconds by the computer's clock.
    pub since: i64,
    /// The session it shows, by tmux's number.
    pub session: u32,
}

impl TmuxClient {
    /// Whether both are the same one. tmux notes its beginning a moment
    /// after Ferry does; numbers of processes are used again, moments not.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        self.process == other.process
            && self.terminal == other.terminal
            && self.since.abs_diff(other.since) <= 15
    }
}

/// The tmux of a computer and what it has.
#[derive(Clone, Debug)]
pub struct Tmux {
    program: String,
    version: (u32, u32),
    /// The folder that was asked about, as `pwd -P` says it, in hexadecimal.
    /// `None`: it cannot be entered.
    pub folder: Option<String>,
    /// Its sessions.
    pub sessions: Vec<TmuxSession>,
    /// Who has them open.
    pub clients: Vec<TmuxClient>,
}

impl Tmux {
    /// Whether a terminal can show a session without a say in its size:
    /// tmux 3.2 and later.
    #[must_use]
    pub fn can_ignore_size(&self) -> bool {
        self.version >= (3, 2)
    }

    /// Whether it scrolls by whole pages only: before tmux 2.4.
    #[must_use]
    pub fn scrolls_by_pages(&self) -> bool {
        self.version < (2, 4)
    }

    /// The session with this number and this moment.
    #[must_use]
    pub fn session(&self, id: TmuxId) -> Option<&TmuxSession> {
        self.sessions.iter().find(|session| session.id == id)
    }
}

/// What came of looking for tmux.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TmuxFound {
    /// It is there and answers.
    Here(Box<Tmux>),
    /// The computer has none.
    Missing,
    /// It finds no UTF-8 locale and does not start without one.
    NoUtf8,
    /// Its server is of another version than the program, which happens when
    /// tmux is updated while sessions run.
    OtherVersion,
    /// It does not work, for another reason.
    Failed,
}

/// How a terminal is to show a session.
#[derive(Clone, Debug)]
pub struct TmuxAttach {
    /// Which session.
    pub session: TmuxId,
    /// Leaves the size of its windows to the others that have it open.
    /// Only where [`Tmux::can_ignore_size`].
    pub ignore_size: bool,
    /// Terminals to take away first: Ferry's own, of a line that is dead.
    pub instead_of: Vec<TmuxClient>,
}

/// Runs tmux, its program first and then what it is asked, and ends it after
/// three seconds: one older than the server may wait for ever. Behind what
/// it prints stands `R` and its status, 143 when it was ended: of itself it
/// says 0 then.
///
/// The reader stops at that line. A server of another version keeps the output
/// it was handed by a program it does not understand, and whoever read to
/// the end of it would wait for as long as the server runs. (No `sed` with
/// `q`: the one of busybox reads a line ahead.)
const FOR_A_WHILE: &str = "{ \"$@\" 2>&1 & p=$!; (sleep 3; echo W; kill $p) 2>/dev/null & k=$!; \
                           wait $p 2>/dev/null; r=$?; kill $k 2>/dev/null; \
                           echo; echo \"R $r\"; } | while IFS= read -r l; do \
                           printf %s \"$l\"; echo; \
                           case \"$l\" in \"R \"*) break ;; W) echo \"R 143\"; break ;; \
                           esac; done";

/// The question: the folder, every tmux there is, and what each has.
///
/// The last part is for a server that says it has no session: a program
/// older than the server may hear nothing and take that for none.
pub(super) fn survey(folder: Option<&str>) -> String {
    let script = match folder {
        Some(folder) => Script::new()
            .set("d", folder)
            .then("if cd -- \"$d\" 2>/dev/null; then f=$(pwd -P; echo x); else f=; fi; "),
        None => Script::new().then("f=$(pwd -P; echo x); "),
    };
    script
        .set("w", FOR_A_WHILE)
        .then("unset TMUX TMUX_PANE; echo; echo ")
        .then(ANSWER)
        .then(
            "; printf \"F \"; printf %s \"$f\" | od -An -v -tx1 | tr -d \"[:space:]\"; echo; \
             ps=$PATH:",
        )
        .then(PLACES)
        .then(
            "; set -f; IFS=:; for p in $ps; do t=$p/tmux; test -f \"$t\" && test -x \"$t\" || continue; \
             printf \"T %s\" \"$t\"; echo; \"$t\" -V 2>&1; \
             o=$(/bin/sh -c \"$w\" sh \"$t\" -u list-sessions -F \"S #{session_id} #{session_created} \
             #{session_activity} #{session_windows} [#{@ferry_folder}] v#{version} #{session_name}\"); \
             printf %s \"$o\"; echo; \
             case \"$o\" in *\"R 0\") ;; *) continue ;; esac; \
             case \"$o\" in \"S \"*) \"$t\" -u list-clients -F \"C #{client_pid} #{client_created} \
             #{session_id} #{client_tty}\" 2>/dev/null; break ;; esac; \
             /bin/sh -c \"$w\" sh \"$t\" -u display-message -p \"V #{version}\"; echo; done; echo E",
        )
        .command()
}

/// One `tmux` of the computer, as the answer has it.
#[derive(Default)]
struct Candidate {
    program: String,
    version: Option<(u32, u32)>,
    server_answers: bool,
    sessions: Vec<TmuxSession>,
    clients: Vec<TmuxClient>,
    asked: bool,
    worked: bool,
    waited: bool,
    text: String,
}

/// `3.5a`, `next-3.6`: the two numbers.
fn version(text: &str) -> Option<(u32, u32)> {
    let from = text.find(|c: char| c.is_ascii_digit())?;
    let (major, rest) = text[from..].split_once('.')?;
    let minor: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// A session, and the version of the server it is in, where that says so.
fn session_line(rest: &str) -> Option<(TmuxSession, Option<(u32, u32)>)> {
    let mut parts = rest.splitn(7, ' ');
    let id = TmuxId::read(parts.next()?, parts.next()?)?;
    let used = parts.next()?.parse().unwrap_or(id.created);
    let windows = parts.next()?.parse().unwrap_or(1);
    let folder = parts.next()?.strip_prefix('[')?.strip_suffix(']')?;
    let server = version(parts.next()?);
    let name = parts.next().unwrap_or_default();
    let session = TmuxSession {
        id,
        used,
        windows,
        folder: (!folder.is_empty()).then(|| folder.to_owned()),
        name: name.chars().filter(|c| !c.is_control()).collect(),
    };
    Some((session, server))
}

fn client_line(rest: &str) -> Option<TmuxClient> {
    let mut parts = rest.splitn(4, ' ');
    Some(TmuxClient {
        process: parts.next()?.parse().ok()?,
        since: parts.next()?.parse().ok()?,
        session: parts.next()?.strip_prefix('$')?.parse().ok()?,
        terminal: parts.next()?.to_owned(),
    })
}

impl Candidate {
    /// Running without a server is how every tmux begins.
    fn no_server_yet(&self) -> bool {
        self.text.contains("no server running")
            || (self.text.contains("error connecting")
                && (self.text.contains("No such file") || self.text.contains("Connection refused")))
    }

    fn is_good(&self) -> bool {
        if !self.sessions.is_empty() {
            return true;
        }
        // An old program gets no answer from a newer server, and no error
        // either: it looks as if there were no session.
        if self.worked {
            self.server_answers
        } else {
            self.no_server_yet()
        }
    }

    fn problem(&self) -> TmuxFound {
        if self.text.contains("UTF-8") {
            TmuxFound::NoUtf8
        } else if self.worked
            || self.waited
            || self.text.contains("too old for client")
            || self.text.contains("protocol version mismatch")
        {
            TmuxFound::OtherVersion
        } else {
            TmuxFound::Failed
        }
    }
}

/// Reads the answer to [`survey`]. `None`: there is none, so the computer
/// did not run the question.
pub(super) fn read(output: &[u8]) -> Option<TmuxFound> {
    let text = String::from_utf8_lossy(output);
    let mut lines = text.lines().skip_while(|line| line.trim_end() != ANSWER);
    lines.next()?;
    let mut folder = None;
    let mut found: Vec<Candidate> = Vec::new();
    for line in lines {
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (kind, found.last_mut()) {
            // The mark (78) and the line's end (0a) that `pwd` added.
            ("F", None) => folder = rest.strip_suffix("0a78").map(str::to_owned),
            ("T", _) => found.push(Candidate {
                program: rest.to_owned(),
                ..Candidate::default()
            }),
            (_, None) => {}
            ("tmux", Some(here)) if here.version.is_none() => here.version = version(rest),
            ("V", Some(here)) => {
                here.server_answers |= !rest.is_empty();
                here.version = version(rest).or(here.version);
            }
            ("S", Some(here)) => {
                if let Some((session, server)) = session_line(rest) {
                    here.sessions.push(session);
                    // The server's: it decides what works.
                    here.version = server.or(here.version);
                }
            }
            ("C", Some(here)) => here.clients.extend(client_line(rest)),
            ("R", Some(here)) if !here.asked => {
                here.asked = true;
                here.worked = rest == "0";
                // Ended by `kill`.
                here.waited = rest == "143";
            }
            (_, Some(here)) => {
                here.text.push_str(line);
                here.text.push('\n');
            }
        }
    }
    let Some(first) = found.first() else {
        return Some(TmuxFound::Missing);
    };
    let problem = first.problem();
    let best = found
        .iter()
        .position(|one| !one.sessions.is_empty())
        .or_else(|| found.iter().position(Candidate::is_good));
    let Some(best) = best else {
        return Some(problem);
    };
    let here = found.swap_remove(best);
    Some(TmuxFound::Here(Box::new(Tmux {
        program: here.program,
        version: here.version.unwrap_or_default(),
        folder,
        sessions: here.sessions,
        clients: here.clients,
    })))
}

/// Makes a session in `folder`, with nobody in it yet. `name` is Ferry's own
/// text. The folder is where the command runs and no argument: tmux would
/// read a `#(…)` in one as a command.
pub(super) fn make(
    tmux: &Tmux,
    folder: Option<&str>,
    name: &str,
    columns: u32,
    rows: u32,
) -> String {
    let mut script = Script::new();
    if let Some(folder) = folder {
        script = script.set("d", folder).then("cd -- \"$d\" 2>/dev/null; ");
    }
    script
        .set("t", &tmux.program)
        .set("n", name)
        .then("unset TMUX TMUX_PANE; f=$(printf %s \"$(pwd -P; echo x)\" | od -An -v -tx1 | tr -d \"[:space:]\"); f=${f%0a78}; echo; ")
        .then(&format!(
            "\"$t\" -u new-session -d -s \"$n\" -x {columns} -y {rows} \
             -P -F \"N #{{session_id}} #{{session_created}}\" \";\" \
             set-option -t \"$n\" @ferry_folder \"$f\" \";\" \
             set-option -t \"$n\" destroy-unattached off 2>&1"
        ))
        .command()
}

/// Which session was made. `Ok(None)`: the name is taken by now.
pub(super) fn made(output: &[u8]) -> Result<Option<TmuxId>> {
    let text = String::from_utf8_lossy(output);
    let id = text.lines().find_map(|line| {
        let (number, created) = line.strip_prefix("N ")?.split_once(' ')?;
        TmuxId::read(number, created.trim_end())
    });
    if id.is_some() || text.contains("duplicate session") {
        return Ok(id);
    }
    Err(Error::unsupported("tmux made no session"))
}

/// What a terminal's command says before tmux draws: a string for programs,
/// which a terminal would not show. A session that is gone is said so.
const MARK: &str = "ferry-tmux";
const MARK_BEGINS: &[u8] = b"\x1b_ferry-tmux ";
const MARK_ENDS: &[u8] = b"\x1b\\";

/// What a terminal runs to show a session.
pub(super) fn attach(tmux: &Tmux, how: &TmuxAttach) -> String {
    let mut script = Script::new()
        .set("t", &tmux.program)
        .set("s", &how.session.target())
        .then(&format!(
            "unset TMUX TMUX_PANE; \
             c=$(\"$t\" display-message -p -t \"$s\" \"#{{session_created}}\" 2>/dev/null); \
             if test \"$c\" = {}; then :; else printf %b \"\\0033_{MARK} gone\\0033\\0134\"; exit 1; fi; ",
            how.session.created
        ));
    for old in &how.instead_of {
        script = script
            .set("o", &old.terminal)
            .then("\"$t\" detach-client -t \"$o\" >/dev/null 2>&1; ");
    }
    let flags = if how.ignore_size {
        "-f ignore-size "
    } else {
        ""
    };
    script
        .then(&format!(
            "printf %b \"\\0033_{MARK} $$ $(date +%s) $(tty)\\0033\\0134\"; \
             exec \"$t\" -u attach-session {flags}-t \"$s\""
        ))
        .command()
}

/// What [`MarkReader`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TmuxMark {
    /// tmux shows the session from here on, in this terminal.
    Shown(TmuxClient),
    /// There is no such session any more, and the command has ended.
    Gone,
}

/// Takes the mark out of what a terminal sends. What comes before it, such
/// as the words of a start-up file, is passed on as it is.
#[derive(Debug, Default)]
pub struct MarkReader {
    held: Vec<u8>,
}

impl MarkReader {
    /// Takes the next piece. Returns what may be shown and, once, the mark,
    /// with what follows it among what may be shown.
    pub fn take(&mut self, session: TmuxId, piece: &[u8]) -> (Vec<u8>, Option<TmuxMark>) {
        self.held.extend_from_slice(piece);
        let Some(at) = find(&self.held, MARK_BEGINS) else {
            // The end may be the beginning of the mark.
            let keep = (1..MARK_BEGINS.len())
                .rev()
                .find(|&n| self.held.ends_with(&MARK_BEGINS[..n]))
                .unwrap_or(0);
            let rest = self.held.split_off(self.held.len() - keep);
            return (std::mem::replace(&mut self.held, rest), None);
        };
        let inside = at + MARK_BEGINS.len();
        let Some(length) = find(&self.held[inside..], MARK_ENDS) else {
            if self.held.len() - at > 512 {
                return (std::mem::take(&mut self.held), None);
            }
            let rest = self.held.split_off(at);
            return (std::mem::replace(&mut self.held, rest), None);
        };
        let held = std::mem::take(&mut self.held);
        let words = String::from_utf8_lossy(&held[inside..inside + length]).into_owned();
        let mut shown = held[..at].to_vec();
        shown.extend_from_slice(&held[inside + length + MARK_ENDS.len()..]);
        let mut words = words.splitn(3, ' ');
        let mark = match (words.next(), words.next(), words.next()) {
            (Some("gone"), ..) => TmuxMark::Gone,
            (process, since, terminal) => TmuxMark::Shown(TmuxClient {
                process: process.and_then(|n| n.parse().ok()).unwrap_or_default(),
                since: since.and_then(|n| n.parse().ok()).unwrap_or_default(),
                terminal: terminal.unwrap_or_default().to_owned(),
                session: session.number,
            }),
        };
        (shown, Some(mark))
    }

    /// What is still held back, when nobody waits for the mark any longer.
    pub fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

fn find(text: &[u8], what: &[u8]) -> Option<usize> {
    text.windows(what.len()).position(|part| part == what)
}

/// Asks which session a terminal shows now: a person can change it in tmux.
pub(super) fn where_is(tmux: &Tmux) -> String {
    Script::new()
        .set("t", &tmux.program)
        .then(
            "echo; \"$t\" -u list-clients -F \"W #{client_pid} #{session_id} #{session_created} \
             #{client_tty}\" 2>/dev/null",
        )
        .command()
}

pub(super) fn read_where(client: &TmuxClient, output: &[u8]) -> Option<TmuxId> {
    String::from_utf8_lossy(output).lines().find_map(|line| {
        let mut parts = line.strip_prefix("W ")?.splitn(4, ' ');
        let process: u32 = parts.next()?.parse().ok()?;
        let id = TmuxId::read(parts.next()?, parts.next()?)?;
        (process == client.process && parts.next()? == client.terminal).then_some(id)
    })
}

/// Has a terminal show another session, or the same one with another say in
/// its size.
pub(super) fn switch(
    tmux: &Tmux,
    client: &TmuxClient,
    session: TmuxId,
    ignore_size: bool,
) -> String {
    let mut script = with_session(tmux, session).set("o", &client.terminal);
    if tmux.can_ignore_size() {
        script = script
            .set(
                "f",
                if ignore_size {
                    "ignore-size"
                } else {
                    "!ignore-size"
                },
            )
            .then("\"$t\" refresh-client -t \"$o\" -f \"$f\" >/dev/null 2>&1; ");
    }
    script
        .then("\"$t\" switch-client -c \"$o\" -t \"$s\" >/dev/null 2>&1 && echo ")
        .then(DONE)
        .command()
}

/// Ends a session and every program in it.
pub(super) fn end(tmux: &Tmux, session: TmuxId) -> String {
    with_session(tmux, session)
        .then("\"$t\" kill-session -t \"$s\" >/dev/null 2>&1 && echo ")
        .then(DONE)
        .command()
}

/// Printed when a session is not there any more.
pub(super) const GONE: &str = "ferry-gone";
/// Printed when what was asked for is done.
pub(super) const DONE: &str = "ferry-done";

/// The beginning of a command about one session, which ends here when that
/// one is gone: another may have its number by now.
fn with_session(tmux: &Tmux, session: TmuxId) -> Script {
    Script::new()
        .set("t", &tmux.program)
        .set("s", &session.target())
        .then(&format!(
            "echo; c=$(\"$t\" display-message -p -t \"$s\" \"#{{session_created}}\" 2>/dev/null); \
             if test \"$c\" = {}; then :; else echo {GONE}; exit 0; fi; ",
            session.created
        ))
}

/// Scrolls in tmux with its own copy mode, line by line, on a channel that
/// stays open: one for each step would take two turns more on the way.
pub struct TmuxScroller {
    channel: russh::Channel<Msg>,
    waiting: Vec<u8>,
}

impl fmt::Debug for TmuxScroller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TmuxScroller")
    }
}

/// What a step found and left: whether the window was looking back before
/// it, and whether it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TmuxLook {
    /// Before the step.
    pub before: bool,
    /// After it.
    pub after: bool,
}

/// One step for each line that is read: `u 3`, `d 3`, or `c` for going back
/// to the end. In a program that fills the screen it is the arrow keys, as
/// in any terminal. `w` is whether it looks back, and whether such a program
/// runs. tmux gets no input of the loop's: it changes how that is read, and
/// the next step would not arrive.
fn scroll_script(tmux: &Tmux, client: &TmuxClient) -> String {
    let by_pages = tmux.scrolls_by_pages();
    let (up, down, arrows_up, arrows_down, begin, cancel) = if by_pages {
        (
            "send-keys -t \"$s\" PPage",
            "send-keys -t \"$s\" NPage",
            "send-keys -t \"$s\" PPage",
            "send-keys -t \"$s\" NPage",
            "copy-mode -u -t \"$s\"",
            "send-keys -t \"$s\" q",
        )
    } else {
        (
            "send-keys -t \"$s\" -X -N \"$n\" scroll-up",
            "send-keys -t \"$s\" -X -N \"$n\" scroll-down",
            "send-keys -t \"$s\" -N \"$n\" Up",
            "send-keys -t \"$s\" -N \"$n\" Down",
            "copy-mode -e -t \"$s\" \";\" send-keys -t \"$s\" -X -N \"$n\" scroll-up",
            "send-keys -t \"$s\" -X cancel",
        )
    };
    let look = "$(m display-message -p -t \"$s\" \
                \"#{pane_in_mode}#{alternate_on} #{scroll_position}\" 2>/dev/null)";
    // Before 2.4 the last page does not end the looking back by itself.
    let at_end = if by_pages {
        format!("w={look}; case \"$w\" in 1*\" 0\") m {cancel} ;; esac; ")
    } else {
        String::new()
    };
    Script::new()
        .set("t", &tmux.program)
        .set("o", &client.terminal)
        .then(&format!(
            "m() {{ \"$t\" \"$@\" </dev/null; }}; echo; echo {DONE}; while read -r a n; do \
             s=$(m list-clients -F \"#{{session_id}} #{{client_tty}}\" 2>/dev/null | \
             while read -r i y; do test \"$y\" = \"$o\" && echo \"$i\"; done); \
             w={look}; b=$w; case \"$a$w\" in \
             u1*) m {up} ;; d1*) m {down}; {at_end};; c1*) m {cancel} ;; \
             u01*) m {arrows_up} ;; d01*) m {arrows_down} ;; \
             u0*) m {begin} ;; esac >/dev/null 2>&1; \
             w={look}; echo \"L $b,$w\"; done"
        ))
        .command()
}

impl TmuxScroller {
    pub(super) async fn open(
        link: &Link,
        tmux: &Tmux,
        client: &TmuxClient,
        patience: Duration,
    ) -> Result<Self> {
        let lost = |_| Error::unreachable("the connection to the computer was lost");
        let mut channel = link.channel(patience).await?;
        channel
            .exec(true, scroll_script(tmux, client))
            .await
            .map_err(lost)?;
        if !answered(&mut channel, patience).await? {
            return Err(Error::unsupported("the computer runs no commands"));
        }
        let mut scroller = Self {
            channel,
            waiting: Vec::new(),
        };
        scroller.line(DONE, patience).await?;
        Ok(scroller)
    }

    /// Moves by `lines`: back when they are more than nothing, towards the
    /// end when less. Nothing: to the end at once. Where tmux
    /// [`scrolls_by_pages`](Tmux::scrolls_by_pages) any number is one page.
    ///
    /// # Errors
    ///
    /// `Unreachable` when the channel is gone or silent.
    pub async fn step(&mut self, lines: i32, patience: Duration) -> Result<TmuxLook> {
        let step = match lines {
            0 => "c 0\n".to_owned(),
            n if n > 0 => format!("u {n}\n"),
            n => format!("d {}\n", n.unsigned_abs()),
        };
        self.channel
            .data_bytes(Bytes::from(step))
            .await
            .map_err(|_| Error::unreachable("the connection to the computer was lost"))?;
        let line = self.line("L ", patience).await?;
        let (before, after) = line[2..].split_once(',').unwrap_or_default();
        Ok(TmuxLook {
            before: before.starts_with('1'),
            after: after.starts_with('1'),
        })
    }

    async fn line(&mut self, begins: &str, patience: Duration) -> Result<String> {
        let reading = async {
            loop {
                while let Some(end) = self.waiting.iter().position(|&byte| byte == b'\n') {
                    let line: Vec<u8> = self.waiting.drain(..=end).collect();
                    let line = String::from_utf8_lossy(&line).trim_end().to_owned();
                    if line.starts_with(begins) {
                        return Ok(line);
                    }
                }
                match self.channel.wait().await {
                    Some(ChannelMsg::Data { data }) => self.waiting.extend_from_slice(&data),
                    Some(ChannelMsg::Close | ChannelMsg::Eof) | None => {
                        return Err(Error::unreachable("scrolling ended"));
                    }
                    Some(_) => {}
                }
            }
        };
        tokio::time::timeout(patience, reading)
            .await
            .unwrap_or_else(|_| Err(Error::timeout(patience)))
    }
}

/// Whether a start-up file of the account starts tmux in place of whatever
/// the computer is told: every command then fails for want of a terminal,
/// and with a terminal the person is in their own tmux.
pub(super) async fn starts_by_itself(link: &Link, patience: Duration) -> Result<bool> {
    let lost = |_| Error::unreachable("the connection to the computer was lost");
    let mut channel = link.channel(patience).await?;
    channel
        .exec(true, Script::new().then("echo").command())
        .await
        .map_err(lost)?;
    if !answered(&mut channel, patience).await? {
        return Ok(false);
    }
    let _ = channel.eof().await;
    let mut said = Vec::new();
    let reading = async {
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }
                    if said.len() < 4096 =>
                {
                    said.extend_from_slice(&data);
                }
                ChannelMsg::Close => break,
                _ => {}
            }
        }
    };
    let _ = tokio::time::timeout(patience, reading).await;
    let _ = channel.close().await;
    Ok(String::from_utf8_lossy(&said).contains("open terminal failed"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn here(text: &str) -> Tmux {
        match read(text.as_bytes()).unwrap() {
            TmuxFound::Here(tmux) => *tmux,
            other => panic!("{other:?}"),
        }
    }

    const ID: TmuxId = TmuxId {
        number: 1,
        created: 1_798_862_624,
    };

    #[test]
    fn the_answer_is_read() {
        let tmux = here(
            "Welcome!\n\nferry-tmux-answer\nF 2f686f6d650a78\nT /usr/bin/tmux\ntmux 3.5a\nV 3.5a\n\
             S $0 1798862624 1798862700 2 [2f61] v3.5a ferry-grüße\n\
             S $1 1798862624  1 [] v3.5a odd \"q\" $x; a_b\n\
             S $2 1798862626 1798862626 1 [] v3.5a in two\nlines\nR 0\n\
             C 31 1798862701 $1 /dev/pts/3\nE\n",
        );
        assert_eq!(tmux.folder.as_deref(), Some("2f686f6d65"));
        assert!(tmux.can_ignore_size());
        assert_eq!(tmux.sessions.len(), 3);
        assert_eq!(tmux.sessions[0].folder.as_deref(), Some("2f61"));
        assert_eq!(
            (tmux.sessions[0].used, tmux.sessions[0].windows),
            (1_798_862_700, 2)
        );
        let odd = tmux.session(ID).unwrap();
        assert_eq!(
            (odd.name.as_str(), odd.used),
            ("odd \"q\" $x; a_b", ID.created)
        );
        assert_eq!(tmux.sessions[2].name, "in two");
        assert_eq!(tmux.clients[0].session, 1);
        assert_eq!(tmux.clients[0].terminal, "/dev/pts/3");
        assert_eq!(ID.to_string().parse(), Ok(ID));
        assert_eq!("1".parse::<TmuxId>(), Err(()));
    }

    #[test]
    fn what_a_tmux_without_an_answer_means() {
        let said = |body: &str| {
            let text = format!("{ANSWER}\nF \n{body}E\n");
            format!("{:?}", read(text.as_bytes()).unwrap())
                .split(['(', ' '])
                .next()
                .unwrap()
                .to_owned()
        };
        assert_eq!(said(""), "Missing");
        let none = "tmux 2.3\nerror connecting to /tmp/tmux-1/default (No such file or directory)\n\n\
                    R 1\n";
        assert_eq!(said(&format!("T /bin/tmux\n{none}")), "Here");
        let stopped = "tmux 3.5a\nno server running on /tmp/tmux-1/default\n\nR 1\n";
        assert_eq!(said(&format!("T /bin/tmux\n{stopped}")), "Here");
        let refused =
            "tmux 3.5a\nerror connecting to /tmp/tmux-1/default (Permission denied)\nR 1\n";
        assert_eq!(said(&format!("T /bin/tmux\n{refused}")), "Failed");
        let locale = "tmux: need UTF-8 locale (LC_CTYPE) but have ANSI_X3.4-1968\n\nR 1\n";
        assert_eq!(said(&format!("T /bin/tmux\n{locale}")), "NoUtf8");
        let old_server = "tmux 3.5a\nserver version is too old for client\n\nR 1\n";
        assert_eq!(said(&format!("T /bin/tmux\n{old_server}")), "OtherVersion");
        // An old program that a newer server does not answer says nothing.
        let old_program = "tmux 2.6\n\nR 0\n";
        assert_eq!(said(&format!("T /bin/tmux\n{old_program}")), "OtherVersion");
        let waits = "tmux 2.6\n\nR 143\n";
        assert_eq!(said(&format!("T /bin/tmux\n{waits}")), "OtherVersion");
        // And the next one that is found does.
        let newer = "tmux 3.6\nS $0 5 5 1 [] v3.6 a\nR 0\n";
        let both = format!("T /bin/tmux\n{old_program}T /opt/homebrew/bin/tmux\n{newer}");
        assert_eq!(said(&both), "Here");
        // No sessions, and a server that stays all the same.
        assert_eq!(said("T /bin/tmux\ntmux 3.6\nV 3.6\n\nR 0\n"), "Here");
        assert!(read(b"This service allows sftp connections only.\n").is_none());
    }

    #[test]
    fn versions() {
        assert_eq!(version("3.5a"), Some((3, 5)));
        assert_eq!(version("next-3.7"), Some((3, 7)));
        assert_eq!(version("3.10"), Some((3, 10)));
        assert_eq!(version("master"), None);
    }

    #[test]
    fn the_mark_is_found_wherever_a_piece_ends() {
        let all = b"Hi\x1b[0m\x1b_ferry-tmux 31 1798862701 /dev/pts/3\x1b\\\x1b[?1049h".as_slice();
        for cut in 0..=all.len() {
            let mut reader = MarkReader::default();
            let (mut shown, first) = reader.take(ID, &all[..cut]);
            let (more, second) = reader.take(ID, &all[cut..]);
            shown.extend(more);
            shown.extend(reader.rest());
            assert_eq!(shown, b"Hi\x1b[0m\x1b[?1049h", "{cut}");
            let Some(TmuxMark::Shown(client)) = first.or(second) else {
                panic!("{cut}");
            };
            assert_eq!((client.process, client.session), (31, 1));
            assert_eq!(client.terminal, "/dev/pts/3");
        }
        let mut reader = MarkReader::default();
        let gone = reader.take(ID, b"\x1b_ferry-tmux gone\x1b\\");
        assert_eq!(gone, (Vec::new(), Some(TmuxMark::Gone)));
    }

    #[test]
    fn which_session_was_made() {
        assert_eq!(made(b"hello\n\nN $1 1798862624\n").unwrap(), Some(ID));
        assert_eq!(made(b"\nduplicate session: ferry\n").unwrap(), None);
        assert!(made(b"\ncreate session failed\n").is_err());
    }

    /// Each one under the rules of `quote::run_in`, which are checked as it
    /// is built, and none with a name in the clear.
    #[test]
    fn every_command_can_be_built() {
        let id = TmuxId {
            number: 3,
            created: 1_700_000_000,
        };
        let odd = "it's #(x) $(x) !! \\ \n";
        let client = TmuxClient {
            process: 7,
            terminal: odd.to_owned(),
            since: 1,
            session: 3,
        };
        for version in [(2, 3), (2, 6), (3, 6)] {
            let tmux = Tmux {
                program: odd.to_owned(),
                version,
                folder: None,
                sessions: Vec::new(),
                clients: Vec::new(),
            };
            let how = TmuxAttach {
                session: id,
                ignore_size: true,
                instead_of: vec![client.clone()],
            };
            for command in [
                survey(Some(odd)),
                survey(None),
                make(&tmux, Some(odd), "ferry", 80, 24),
                attach(&tmux, &how),
                where_is(&tmux),
                switch(&tmux, &client, id, true),
                switch(&tmux, &client, id, false),
                end(&tmux, id),
                scroll_script(&tmux, &client),
            ] {
                assert!(command.starts_with("exec /bin/sh -c '"), "{command}");
                assert!(!command.contains("#(x)"), "{command}");
            }
        }
    }
}
