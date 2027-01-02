//! A terminal carried by mosh: started over SSH, and then on its own over
//! UDP, through sleep and changes of network.

use std::time::{Duration, UNIX_EPOCH};

use ferry_mosh::{Client, Key, Options, Output, Predict, Size, State, SystemSockets};
use ferry_store::RelPath;
use ferry_store::backend::ssh::{MoshStart, SshServer};

use super::TerminalSize;
use super::terminal::{Line, PIECE, TerminalState, TerminalWay};
use crate::error::FerryError;

/// How long the computer may take to answer over UDP before it is held to be
/// out of reach that way, when mosh is what the person chose.
pub(super) const PATIENCE: Duration = Duration::from_secs(5);

/// The same when there is another way to go on.
pub(super) const SHORT_PATIENCE: Duration = Duration::from_secs(3);

/// How long typed text is held back at most for the probe of widths to end.
/// It reads the terminal, and would take the text for the terminal's
/// answers. It says when it is done; a computer on which it cannot say so
/// gets the text after this all the same.
const PROBING: Duration = Duration::from_secs(5);

/// How long the last words may take. The client gives up by itself after
/// four seconds.
const GOODBYE: Duration = Duration::from_secs(6);

/// Why mosh does not carry a session, or no longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NotOverMosh {
    /// The session was ended while it was waited for.
    Ended,
    Missing,
    NoUtf8,
    Failed,
    NoAnswer,
}

impl NotOverMosh {
    /// The code whose words say so (`codes.rs`).
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::Missing => "terminal.mosh.missing",
            Self::NoUtf8 => "terminal.mosh.no-utf8",
            Self::NoAnswer => "terminal.mosh.no-answer",
            Self::Failed | Self::Ended => "terminal.mosh.failed",
        }
    }
}

fn size(size: TerminalSize) -> Size {
    let side = |length: u32| u16::try_from(length).unwrap_or(u16::MAX);
    Size {
        columns: side(size.columns),
        rows: side(size.rows),
    }
}

/// Starts `mosh-server` and a client for it. Nobody is asked anything in
/// between: the server waits a minute. `first` runs before the shell.
pub(super) async fn start(
    server: &SshServer,
    folder: Option<&RelPath>,
    first: &str,
    line: &mut Line,
) -> Result<Result<Client, NotOverMosh>, FerryError> {
    let (server, key) = match server.start_mosh(folder, first).await? {
        MoshStart::Started { server, key } => (server, key),
        MoshStart::Missing => return Ok(Err(NotOverMosh::Missing)),
        MoshStart::NoUtf8 => return Ok(Err(NotOverMosh::NoUtf8)),
        _ => return Ok(Err(NotOverMosh::Failed)),
    };
    let Ok(key) = Key::parse(&key) else {
        return Ok(Err(NotOverMosh::Failed));
    };
    let options = Options {
        server,
        key,
        size: size(*line.size.borrow_and_update()),
        predict: Predict::Slow,
    };
    Ok(Client::start(options, SystemSockets).map_err(|_| NotOverMosh::Failed))
}

/// Waits for the computer's first answer over UDP. An error leaves the line
/// untouched: nothing was shown, and what was typed still waits in it.
pub(super) async fn answered(
    client: &Client,
    line: &Line,
    patience: Duration,
) -> Result<(), NotOverMosh> {
    let done = line.done();
    let mut states = client.watch();
    let answered = async {
        let answered = states.wait_for(|state| !matches!(state, State::Connecting { .. }));
        answered.await.is_ok()
    };
    tokio::select! {
        biased;
        () = done.cancelled() => {
            farewell(client).await;
            Err(NotOverMosh::Ended)
        }
        answered = tokio::time::timeout(patience, answered) => match answered {
            Ok(true) => Ok(()),
            _ => {
                client.close();
                Err(NotOverMosh::NoAnswer)
            }
        },
    }
}

/// Carries a session that [`answered`] to its end.
pub(super) async fn carry(client: Client, line: &mut Line) {
    let done = line.done();
    line.carried_by(TerminalWay::Mosh);
    line.say(TerminalState::Open);

    let moved = line.moved();
    let clipboard = line.clipboard.clone();
    let pane = line.stater();
    let show = async {
        while let Some(output) = client.next_output().await {
            match output {
                Output::Bytes(bytes) => {
                    for piece in bytes.chunks(PIECE) {
                        if line.output.send(piece.to_vec()).await.is_err() {
                            return;
                        }
                    }
                }
                // Nobody has to ask for it. What is not taken is let go.
                Output::Clipboard(text) => {
                    let _ = clipboard.try_send(text);
                }
            }
        }
    };
    let (typed, sizes) = (&mut line.input, &mut line.size);
    let tell = async {
        let mut listening = false;
        let probed = tokio::time::timeout(PROBING, client.probed());
        tokio::pin!(probed);
        loop {
            tokio::select! {
                _ = &mut probed, if !listening => listening = true,
                Ok(()) = sizes.changed() => client.resize(size(*sizes.borrow_and_update())),
                Some(bytes) = typed.recv(), if listening => {
                    // Much is waiting: the line is down, or a great deal was
                    // pasted. It is kept here, and then whoever sends waits.
                    while client.send(&bytes).is_err() {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
                else => break,
            }
        }
        std::future::pending::<()>().await;
    };
    let follow = async {
        let mut states = client.watch();
        loop {
            let state = *states.borrow_and_update();
            match state {
                State::Waiting { since } => {
                    let since_ms = since.duration_since(UNIX_EPOCH).map_or(0, |since| {
                        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
                    });
                    pane.say(TerminalState::Waiting { since_ms });
                }
                State::Open => pane.say(TerminalState::Open),
                State::Connecting { .. } | State::Ended(_) => {}
            }
            if states.changed().await.is_err() {
                break;
            }
        }
        std::future::pending::<()>().await;
    };
    let roam = async {
        loop {
            moved.notified().await;
            client.network_changed();
        }
    };
    tokio::select! {
        biased;
        () = done.cancelled() => farewell(&client).await,
        () = show => {}
        () = tell => {}
        () = follow => {}
        () = roam => {}
    }
}

/// Ends the shell on the computer and waits for its answer.
async fn farewell(client: &Client) {
    client.close();
    let over = async {
        let mut states = client.watch();
        let _ = states
            .wait_for(|state| matches!(state, State::Ended(_)))
            .await;
    };
    let _ = tokio::time::timeout(GOODBYE, over).await;
}
