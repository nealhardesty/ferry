//! From the wish for a terminal to its end: reaching the computer, and then
//! the first way that works: mosh, tmux over SSH, SSH alone.

use std::sync::Arc;

use ferry_mosh::WIDTH_PROBE;
use ferry_store::RelPath;

use super::SshTerminal;
use super::mosh::{self, NotOverMosh};
use super::plain::{self, End};
use super::terminal::{Line, TerminalStart};
use super::tmux;
use crate::core::Shared;
use crate::error::FerryError;

/// Carries a terminal from the first connection to its end.
///
/// **That a way does not work is no error.** The terminal goes on with the
/// next one, and says why once.
pub(super) async fn carry(
    shared: Arc<Shared>,
    connection: i64,
    folder: RelPath,
    start: TerminalStart,
    mut line: Line,
) {
    let ending = line.ending();
    let (status, error) = match open(shared, connection, &folder, start, &mut line).await {
        Ok(end) => end,
        Err(error) => (None, Some(error)),
    };
    ending.say(status, error);
}

async fn open(
    shared: Arc<Shared>,
    connection: i64,
    folder: &RelPath,
    start: TerminalStart,
    line: &mut Line,
) -> Result<End, FerryError> {
    let done = line.done();
    let folder = (!folder.is_root()).then_some(folder);
    let wanted = shared.ssh_settings_of(connection)?.terminal;
    let server = tokio::select! {
        biased;
        () = done.cancelled() => return Ok(End::default()),
        server = shared.ssh_server_of(connection) =>
            server.inspect_err(|error| shared.note_failure(connection, error))?,
    };

    // A terminal that had a session goes back to it. mosh would begin anew.
    let had_one = matches!(start, TerminalStart::Session { .. });
    if matches!(wanted, SshTerminal::Automatic | SshTerminal::Mosh) && !had_one {
        let failed = |error: &FerryError| shared.note_failure(connection, error);
        let computer = server.sign_in().await.map_err(FerryError::from);
        let address = computer.inspect_err(failed)?.peer.ip();
        let chosen = wanted == SshTerminal::Mosh;
        let why = if !chosen && shared.terminals.mosh_is_silent(address) {
            NotOverMosh::NoAnswer
        } else {
            let started = tokio::select! {
                biased;
                () = done.cancelled() => return Ok(End::default()),
                started = mosh::start(&server, folder, WIDTH_PROBE, line) => started.inspect_err(failed)?,
            };
            let patience = if chosen {
                mosh::PATIENCE
            } else {
                mosh::SHORT_PATIENCE
            };
            match started {
                Ok(client) => match mosh::answered(&client, line, patience).await {
                    Ok(()) => {
                        shared.terminals.mosh_answered(address, true);
                        shared.note_connection(
                            connection,
                            ferry_db::ConnectionState::Ok,
                            None,
                            false,
                        );
                        // Neither the core nor the connection over SSH is
                        // held for as long as a terminal is open.
                        drop((shared, server));
                        mosh::carry(client, line).await;
                        return Ok(End::default());
                    }
                    Err(why) => why,
                },
                Err(why) => why,
            }
        };
        match why {
            NotOverMosh::Ended => return Ok(End::default()),
            NotOverMosh::NoAnswer => shared.terminals.mosh_answered(address, false),
            _ => {}
        }
        line.not_used(why.code());
    }
    drop(server);

    let core = Arc::downgrade(&shared);
    if wanted == SshTerminal::Plain {
        drop(shared);
    } else {
        match tmux::carry(shared, connection, folder, start, line).await {
            Ok(Ok(end)) => return Ok(end),
            Ok(Err(why)) => line.not_used(why),
            Err(error) => {
                if let Some(shared) = core.upgrade() {
                    shared.note_failure(connection, &error);
                }
                return Err(error);
            }
        }
    }

    let Some(shared) = core.upgrade() else {
        return Ok(End::default());
    };
    let failed = |error: &FerryError| shared.note_failure(connection, error);
    let size = *line.size.borrow_and_update();
    let opening = async {
        let server = shared.ssh_server_of(connection).await?;
        let opened = server.terminal(folder, size.columns, size.rows).await;
        opened.map_err(FerryError::from)
    };
    let (output, input) = tokio::select! {
        biased;
        () = done.cancelled() => return Ok(End::default()),
        opened = opening => opened.inspect_err(failed)?,
    };
    shared.note_connection(connection, ferry_db::ConnectionState::Ok, None, false);
    // The core is not held for as long as a terminal is open.
    drop(shared);
    Ok(plain::carry(output, input, line).await)
}
