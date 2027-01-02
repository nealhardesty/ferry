//! From the wish for a terminal to its end: reaching the computer, mosh where
//! it is wanted and works, and SSH otherwise.

use std::sync::Arc;

use ferry_mosh::WIDTH_PROBE;
use ferry_store::RelPath;

use super::mosh::{self, NotOverMosh};
use super::plain::{self, End};
use super::terminal::Line;
use crate::core::Shared;
use crate::error::FerryError;

/// Carries a terminal from the first connection to its end.
///
/// **That mosh does not work is no error.** The same session goes on over
/// SSH, and says why once.
pub(super) async fn carry(shared: Arc<Shared>, connection: i64, folder: RelPath, mut line: Line) {
    let ending = line.ending();
    let (status, error) = match open(shared, connection, &folder, &mut line).await {
        Ok(end) => end,
        Err(error) => (None, Some(error)),
    };
    ending.say(status, error);
}

async fn open(
    shared: Arc<Shared>,
    connection: i64,
    folder: &RelPath,
    line: &mut Line,
) -> Result<End, FerryError> {
    let done = line.done();
    let folder = (!folder.is_root()).then_some(folder);
    let failed = |error: &FerryError| shared.note_failure(connection, error);

    let wanted = shared.ssh_settings_of(connection)?.mosh;
    let server = tokio::select! {
        biased;
        () = done.cancelled() => return Ok(End::default()),
        server = shared.ssh_server_of(connection) => server.inspect_err(failed)?,
    };
    if wanted {
        let started = tokio::select! {
            biased;
            () = done.cancelled() => return Ok(End::default()),
            started = mosh::start(&server, folder, WIDTH_PROBE, line) => started.inspect_err(failed)?,
        };
        let why = match started {
            Ok(client) => match mosh::answered(&client, line).await {
                Ok(()) => {
                    shared.note_connection(connection, ferry_db::ConnectionState::Ok, None, false);
                    // Neither the core nor the connection over SSH is held
                    // for as long as a terminal is open.
                    drop((shared, server));
                    mosh::carry(client, line).await;
                    return Ok(End::default());
                }
                Err(why) => why,
            },
            Err(why) => why,
        };
        if why == NotOverMosh::Ended {
            return Ok(End::default());
        }
        line.not_over_mosh(why.code());
    }

    let size = *line.size.borrow_and_update();
    let opening = server.terminal(folder, size.columns, size.rows);
    let (output, input) = tokio::select! {
        biased;
        () = done.cancelled() => return Ok(End::default()),
        opened = opening => opened.map_err(FerryError::from).inspect_err(failed)?,
    };
    shared.note_connection(connection, ferry_db::ConnectionState::Ok, None, false);
    // The core is not held for as long as a terminal is open.
    drop(shared);
    Ok(plain::carry(output, input, line).await)
}
