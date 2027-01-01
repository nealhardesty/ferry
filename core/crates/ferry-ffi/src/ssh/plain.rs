//! A terminal carried by SSH itself: a channel with the account's shell.

use std::sync::Arc;
use std::time::Duration;

use ferry_store::RelPath;
use ferry_store::backend::ssh::{TerminalEvent, TerminalInput, TerminalOutput};

use super::terminal::{Ending, Line, PIECE, TerminalState};
use crate::core::Shared;
use crate::error::FerryError;

/// How long hanging up may take before it is left to the connection.
const GOODBYE: Duration = Duration::from_secs(3);

/// Carries a terminal from the first connection to its end.
pub(super) async fn carry(shared: Arc<Shared>, connection: i64, folder: RelPath, mut line: Line) {
    let ending: Ending = line.ending();
    let done = line.done();
    let size = *line.size.borrow_and_update();
    let opening = async {
        let server = shared.ssh_server_of(connection).await?;
        let folder = (!folder.is_root()).then_some(&folder);
        Ok(server.terminal(folder, size.columns, size.rows).await?)
    };
    let opened: Result<(TerminalOutput, TerminalInput), FerryError> = tokio::select! {
        biased;
        () = done.cancelled() => return,
        opened = opening => opened,
    };
    let (mut output, input) = match opened {
        Ok(open) => {
            shared.note_connection(connection, ferry_db::ConnectionState::Ok, None, false);
            open
        }
        Err(error) => {
            shared.note_failure(connection, &error);
            ending.say(None, Some(error));
            return;
        }
    };
    // The core is not held for as long as a terminal is open.
    drop(shared);
    line.carried_by_mosh(false);
    line.say(TerminalState::Open);

    let (shown, typed, sizes) = (&line.output, &mut line.input, &mut line.size);
    let end = tokio::select! {
        biased;
        () = done.cancelled() => None,
        end = show(&mut output, shown) => end,
        () = tell(&input, typed, sizes) => None,
    };
    if let Some((status, error)) = end {
        ending.say(status, error);
    }
    let _ = tokio::time::timeout(GOODBYE, input.hang_up()).await;
}

type End = (Option<u32>, Option<FerryError>);

/// Passes on what the computer sends until the end. Waits while the app has
/// not read what came before, and then the computer waits too.
async fn show(
    output: &mut TerminalOutput,
    shown: &tokio::sync::mpsc::Sender<Vec<u8>>,
) -> Option<End> {
    loop {
        match output.next().await {
            Some(TerminalEvent::Output(bytes)) => {
                for piece in bytes.chunks(PIECE) {
                    shown.send(piece.to_vec()).await.ok()?;
                }
            }
            Some(TerminalEvent::Ended(status)) => return Some((status, None)),
            None => {
                let lost =
                    ferry_store::Error::unreachable("the connection to the computer was lost");
                return Some((None, Some(lost.into())));
            }
        }
    }
}

/// Passes on what is typed and each new size. Never returns: a line that
/// takes nothing more has an end, which [`show`] learns with its reason.
async fn tell(
    input: &TerminalInput,
    typed: &mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    sizes: &mut tokio::sync::watch::Receiver<super::TerminalSize>,
) {
    loop {
        let sent = tokio::select! {
            Ok(()) = sizes.changed() => {
                let size = *sizes.borrow_and_update();
                input.resize(size.columns, size.rows).await
            }
            Some(bytes) = typed.recv() => input.send(bytes.into()).await,
            else => break,
        };
        if sent.is_err() {
            break;
        }
    }
    std::future::pending().await
}
