//! A terminal on the computer: a channel with a pseudo-terminal and the
//! account's own shell (SPEC §8.12).
//!
//! Nothing here looks at what is typed or shown, and nothing of it is in a
//! `Debug` text or an error.
//!
//! **Whoever does not read makes the computer wait.** What has arrived and
//! was not taken counts against the channel's window; when it is used up
//! the computer stops sending, and the program there stops writing.

use std::sync::{Arc, Weak};
use std::time::Duration;

use bytes::Bytes;
use russh::client::Msg;
use russh::{ChannelMsg, ChannelReadHalf, ChannelWriteHalf};

use super::quote;
use super::session::{Link, answered};
use crate::error::{Error, Reason, Result};

/// The kind of terminal the apps draw.
const TERM: &str = "xterm-256color";

/// Something a terminal's computer said.
pub enum TerminalEvent {
    /// What to draw.
    Output(Bytes),
    /// The shell ended, with this.
    Ended(Option<u32>),
}

impl std::fmt::Debug for TerminalEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Output(bytes) => write!(f, "Output({} bytes)", bytes.len()),
            Self::Ended(status) => write!(f, "Ended({status:?})"),
        }
    }
}

/// What comes from a terminal.
pub struct TerminalOutput {
    channel: ChannelReadHalf,
    status: Option<u32>,
    ended: bool,
}

impl std::fmt::Debug for TerminalOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TerminalOutput")
    }
}

/// What goes to a terminal. Letting go of it hangs up.
pub struct TerminalInput {
    channel: Option<ChannelWriteHalf<Msg>>,
    link: Weak<Link>,
}

impl std::fmt::Debug for TerminalInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TerminalInput")
    }
}

/// Opens a terminal with the account's own shell in `folder`.
pub(super) async fn open(
    link: &Arc<Link>,
    folder: Option<&str>,
    columns: u32,
    rows: u32,
    patience: Duration,
) -> Result<(TerminalOutput, TerminalInput)> {
    let command = folder.map(|_| quote::run_in(folder, quote::LOGIN_SHELL));
    open_with(link, command, columns, rows, patience).await
}

/// Opens a terminal in which `command` runs, or the account's own shell.
pub(super) async fn open_with(
    link: &Arc<Link>,
    command: Option<String>,
    columns: u32,
    rows: u32,
    patience: Duration,
) -> Result<(TerminalOutput, TerminalInput)> {
    let lost = |_| Error::unreachable("the connection to the computer was lost");
    let no_shell =
        || Error::unsupported("the computer gives no terminal").with_reason(Reason::NoShell);
    let mut channel = link.channel(patience).await?;
    channel
        .request_pty(true, TERM, columns, rows, 0, 0, &[])
        .await
        .map_err(lost)?;
    if !answered(&mut channel, patience).await? {
        return Err(no_shell());
    }
    match command {
        None => channel.request_shell(true).await,
        Some(command) => channel.exec(true, command).await,
    }
    .map_err(lost)?;
    if !answered(&mut channel, patience).await? {
        return Err(no_shell());
    }
    let (read, write) = channel.split();
    Ok((
        TerminalOutput {
            channel: read,
            status: None,
            ended: false,
        },
        TerminalInput {
            channel: Some(write),
            link: Arc::downgrade(link),
        },
    ))
}

impl TerminalOutput {
    /// Waits for what comes next. `None` when the connection is lost: a
    /// shell that ended says so first.
    pub async fn next(&mut self) -> Option<TerminalEvent> {
        loop {
            match self.channel.wait().await {
                Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                    return Some(TerminalEvent::Output(data));
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    self.status = Some(exit_status);
                    self.ended = true;
                }
                Some(ChannelMsg::ExitSignal { .. }) => self.ended = true,
                Some(ChannelMsg::Close) => return Some(TerminalEvent::Ended(self.status)),
                Some(_) => {}
                None if self.ended => {
                    self.ended = false;
                    return Some(TerminalEvent::Ended(self.status));
                }
                None => return None,
            }
        }
    }
}

impl TerminalInput {
    /// Sends what was typed. Waits while the computer takes nothing.
    ///
    /// # Errors
    ///
    /// `Unreachable` when the terminal is no longer there.
    pub async fn send(&self, bytes: Bytes) -> Result<()> {
        let Some(channel) = &self.channel else {
            return Ok(());
        };
        channel
            .data_bytes(bytes)
            .await
            .map_err(|_| Error::unreachable("the connection to the computer was lost"))
    }

    /// Tells the computer the terminal's size.
    ///
    /// # Errors
    ///
    /// As [`send`](Self::send).
    pub async fn resize(&self, columns: u32, rows: u32) -> Result<()> {
        let Some(channel) = &self.channel else {
            return Ok(());
        };
        channel
            .window_change(columns, rows, 0, 0)
            .await
            .map_err(|_| Error::unreachable("the connection to the computer was lost"))
    }

    /// Asks the computer for a sign of life. Its answer also says that
    /// everything sent before has arrived: SSH keeps the order.
    ///
    /// # Errors
    ///
    /// `Unreachable` when there was no sign of life for `patience`. The
    /// connection is then given up, and the next use makes a new one. While
    /// much is being sent the answer comes late, and is waited for.
    pub async fn is_heard(&self, patience: Duration) -> Result<()> {
        let Some(link) = self.link.upgrade() else {
            return Ok(());
        };
        link.is_heard(patience).await
    }

    /// Hangs up, as closing a terminal window does.
    pub async fn hang_up(mut self) {
        if let Some(channel) = self.channel.take() {
            let _ = channel.close().await;
        }
    }
}

impl Drop for TerminalInput {
    fn drop(&mut self) {
        if let Some(channel) = self.channel.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = channel.close().await;
            });
        }
    }
}
