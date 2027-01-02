//! A terminal carried by SSH itself: a channel with the account's shell.

use std::time::Duration;

use ferry_store::backend::ssh::{TerminalEvent, TerminalInput, TerminalOutput};

use super::terminal::{Line, PIECE, TerminalState, TerminalWay};
use crate::error::FerryError;

/// How long hanging up may take before it is left to the connection.
const GOODBYE: Duration = Duration::from_secs(3);

/// How a terminal ended: the shell's status, and the error if it was one.
pub(super) type End = (Option<u32>, Option<FerryError>);

/// Carries an open terminal to its end.
pub(super) async fn carry(
    mut output: TerminalOutput,
    input: TerminalInput,
    line: &mut Line,
) -> End {
    let done = line.done();
    line.carried_by(TerminalWay::Ssh);
    line.say(TerminalState::Open);
    let (shown, typed, sizes) = (&line.output, &mut line.input, &mut line.size);
    let end = tokio::select! {
        biased;
        () = done.cancelled() => None,
        end = show(&mut output, shown) => end,
        () = tell(&input, typed, sizes) => None,
    };
    let _ = tokio::time::timeout(GOODBYE, input.hang_up()).await;
    end.unwrap_or_default()
}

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
