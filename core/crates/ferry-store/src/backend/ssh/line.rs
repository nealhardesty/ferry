//! A channel on which a program of the computer runs, for what has no
//! library: what is sent to it, what it answers, and its end.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use russh::client::Msg;
use russh::{Channel, ChannelMsg, ChannelReadHalf, ChannelWriteHalf};

use super::session::Link;
pub(super) use super::session::lost;
use crate::error::{Error, Result};

/// Something a program said.
pub(super) enum Heard {
    /// What it printed.
    Data(Bytes),
    /// What it printed beside that: an error, or only a sign of life.
    Aside,
    /// What it ended with. More of what it printed may still come.
    Status(u32),
    /// The computer does not run it.
    Refused,
    /// Nothing more comes.
    End,
}

/// The channel. Letting go of it closes it.
pub(super) struct Line {
    read: ChannelReadHalf,
    write: Option<ChannelWriteHalf<Msg>>,
    patience: Duration,
    /// What it printed beside its answer, the first of it.
    aside: Vec<u8>,
    status: Option<u32>,
}

/// More than this before the first answer is no greeting.
pub(super) const MOST_CHATTER: usize = 4 * 1024 * 1024;

impl Line {
    /// Starts `command`, and does not wait for the answer.
    pub(super) async fn start(link: &Link, command: String, patience: Duration) -> Result<Self> {
        Self::on(link.channel(patience).await?, command, patience).await
    }

    /// As [`start`](Self::start), on a channel that is open.
    pub(super) async fn on(
        channel: Channel<Msg>,
        command: String,
        patience: Duration,
    ) -> Result<Self> {
        let started = channel.exec(true, command).await;
        let (read, write) = channel.split();
        let line = Self {
            read,
            write: Some(write),
            patience,
            aside: Vec::new(),
            status: None,
        };
        started.map_err(|_| lost())?;
        Ok(line)
    }

    /// Waits this long from now on.
    pub(super) fn be_patient(&mut self, patience: Duration) {
        self.patience = patience;
    }

    /// Sends, and waits while the computer takes nothing, but not for ever.
    pub(super) async fn send(&self, bytes: Bytes) -> Result<()> {
        let Some(write) = &self.write else {
            return Err(lost());
        };
        // The library waits for room before each packet. In pieces, the
        // patience is for each piece and not for the whole.
        let mut left = bytes;
        while !left.is_empty() {
            let piece = left.split_to(left.len().min(32 * 1024));
            tokio::time::timeout(self.patience, write.data_bytes(piece))
                .await
                .map_err(|_| Error::timeout(self.patience))?
                .map_err(|_| lost())?;
        }
        Ok(())
    }

    /// Says that nothing more is sent.
    pub(super) async fn finish(&self) -> Result<()> {
        match &self.write {
            Some(write) => write.eof().await.map_err(|_| lost()),
            None => Err(lost()),
        }
    }

    /// Waits for what comes next, as long as it takes.
    pub(super) async fn hear_at_all(&mut self) -> Result<Heard> {
        loop {
            return Ok(match self.read.wait().await {
                Some(ChannelMsg::Data { data }) => Heard::Data(data),
                Some(ChannelMsg::ExtendedData { data, .. }) => {
                    keep(&mut self.aside, &data);
                    Heard::Aside
                }
                Some(ChannelMsg::ExitStatus { exit_status }) => Heard::Status(exit_status),
                // Ended by a signal: 128 and more is how a shell says it.
                Some(ChannelMsg::ExitSignal { .. }) => Heard::Status(128),
                Some(ChannelMsg::Failure) => Heard::Refused,
                Some(ChannelMsg::Close) => Heard::End,
                Some(_) => continue,
                None => return Err(lost()),
            });
        }
    }

    /// Waits for what comes next, and not longer than a request may go
    /// unanswered.
    pub(super) async fn hear(&mut self) -> Result<Heard> {
        let patience = self.patience;
        tokio::time::timeout(patience, self.hear_at_all())
            .await
            .unwrap_or_else(|_| Err(Error::timeout(patience)))
    }

    /// As [`send`](Self::send), for a program that may end before it has
    /// taken everything. `true` when it has.
    pub(super) async fn send_or_end(&mut self, bytes: Bytes) -> Result<bool> {
        let patience = self.patience;
        let Some(write) = &self.write else {
            return Err(lost());
        };
        let mut left = bytes;
        while !left.is_empty() {
            let piece = left.split_to(left.len().min(32 * 1024));
            let sending = tokio::time::timeout(patience, write.data_bytes(piece));
            tokio::pin!(sending);
            loop {
                tokio::select! {
                    biased;
                    sent = &mut sending => {
                        sent.map_err(|_| Error::timeout(patience))?.map_err(|_| lost())?;
                        break;
                    }
                    message = self.read.wait() => match message {
                        Some(ChannelMsg::ExtendedData { data, .. }) => {
                            keep(&mut self.aside, &data);
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) => {
                            self.status = Some(exit_status);
                            return Ok(true);
                        }
                        Some(ChannelMsg::ExitSignal { .. } | ChannelMsg::Close) => return Ok(true),
                        Some(_) => {}
                        None => return Err(lost()),
                    },
                }
            }
        }
        Ok(false)
    }

    /// What the program ended with, and everything it had to say before.
    pub(super) async fn status(&mut self) -> Result<Option<u32>> {
        loop {
            match self.hear().await? {
                Heard::Status(status) => self.status = Some(status),
                Heard::Refused | Heard::End => return Ok(self.status),
                Heard::Data(_) | Heard::Aside => {}
            }
        }
    }

    /// What it printed beside its answer.
    pub(super) fn aside(&self) -> &[u8] {
        &self.aside
    }

    /// Passes over what start-up files print until `mark` was printed, and
    /// returns what came right after it. `None` when the program ended
    /// without it.
    pub(super) async fn after_mark(&mut self, mark: &str) -> Result<Option<Bytes>> {
        let mut finder = Finder::new(mark);
        let mut passed = 0;
        loop {
            match self.hear().await? {
                Heard::Data(data) => {
                    passed += data.len();
                    if finder.look(&data).1 {
                        return Ok(Some(finder.rest()));
                    }
                    if passed > MOST_CHATTER {
                        return Ok(None);
                    }
                }
                Heard::Aside | Heard::Status(_) => {}
                Heard::Refused | Heard::End => return Ok(None),
            }
        }
    }
}

/// Starts a program that speaks a protocol of its own once it has printed
/// `mark`, and passes over what start-up files print before. `None` when it
/// ended without it.
pub(super) async fn after_mark(
    link: &Link,
    command: String,
    mark: &str,
    patience: Duration,
) -> Result<Option<Channel<Msg>>> {
    let mut channel = link.channel(patience).await?;
    channel.exec(true, command).await.map_err(|_| lost())?;
    if mark_comes(&mut channel, mark, patience).await? {
        return Ok(Some(channel));
    }
    // It counts as long as it is open.
    let _ = channel.close().await;
    Ok(None)
}

async fn mark_comes(channel: &mut Channel<Msg>, mark: &str, patience: Duration) -> Result<bool> {
    let mut finder = Finder::new(mark);
    let mut passed = 0;
    loop {
        let message = tokio::time::timeout(patience, channel.wait())
            .await
            .map_err(|_| Error::timeout(patience))?;
        match message {
            Some(ChannelMsg::Data { data }) => {
                passed += data.len();
                if finder.look(&data).1 {
                    // It says nothing before it is spoken to.
                    return Ok(finder.rest().is_empty());
                }
                if passed > MOST_CHATTER {
                    return Ok(false);
                }
            }
            Some(ChannelMsg::Failure | ChannelMsg::Close) => return Ok(false),
            Some(_) => {}
            None => return Err(lost()),
        }
    }
}

/// Keeps the end of what was said beside the answer, where the reason
/// stands.
fn keep(aside: &mut Vec<u8>, data: &[u8]) {
    aside.extend_from_slice(data);
    let too_much = aside.len().saturating_sub(4 * 1024);
    aside.drain(..too_much);
}

impl Drop for Line {
    fn drop(&mut self) {
        if let Some(write) = self.write.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(async move {
                let _ = write.close().await;
            });
        }
    }
}

/// Finds a text in what comes piece by piece.
pub(super) struct Finder {
    mark: Vec<u8>,
    held: BytesMut,
}

impl Finder {
    pub(super) fn new(mark: &str) -> Self {
        Self {
            mark: mark.as_bytes().to_vec(),
            held: BytesMut::new(),
        }
    }

    /// Takes the next piece. Returns what certainly stands before the mark,
    /// and whether the mark was found; what follows it is in
    /// [`rest`](Self::rest).
    pub(super) fn look(&mut self, piece: &[u8]) -> (Bytes, bool) {
        self.held.extend_from_slice(piece);
        if let Some(at) = find(&self.held, &self.mark) {
            let before = self.held.split_to(at).freeze();
            let _ = self.held.split_to(self.mark.len());
            return (before, true);
        }
        let sure = before(&self.held, &self.mark);
        (self.held.split_to(sure).freeze(), false)
    }

    /// What came after the mark so far.
    pub(super) fn rest(&mut self) -> Bytes {
        self.held.split().freeze()
    }
}

/// How much of `all`, which does not hold `mark`, certainly stands before
/// it: the mark may have begun in the last few bytes.
pub(super) fn before(all: &[u8], mark: &[u8]) -> usize {
    let begun = (1..mark.len().min(all.len() + 1))
        .rev()
        .find(|&length| all.ends_with(&mark[..length]))
        .unwrap_or(0);
    all.len() - begun
}

/// Where `wanted` begins in `all`.
pub(super) fn find(all: &[u8], wanted: &[u8]) -> Option<usize> {
    let first = *wanted.first()?;
    let mut from = 0;
    while let Some(next) = all.get(from..)?.iter().position(|&byte| byte == first) {
        let at = from + next;
        if all[at..].starts_with(wanted) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_found_however_it_is_cut_up() {
        let all = b"some\n\n~ma text \n~mark~ and the rest \n~mark~";
        for size in 1..all.len() {
            let mut finder = Finder::new("\n~mark~");
            let mut before = Vec::new();
            let mut pieces = all.chunks(size);
            loop {
                let (sure, found) = finder.look(pieces.next().unwrap());
                before.extend_from_slice(&sure);
                if found {
                    break;
                }
            }
            assert_eq!(before, b"some\n\n~ma text ", "{size}");
            let mut rest = finder.rest().to_vec();
            pieces.for_each(|piece| rest.extend_from_slice(piece));
            assert_eq!(rest, b" and the rest \n~mark~", "{size}");
        }
    }

    #[test]
    fn what_is_held_back_is_given_when_it_was_no_mark() {
        let mut finder = Finder::new("\n~mark~");
        assert_eq!(&finder.look(b"a\n~mar").0[..], b"a");
        assert_eq!(&finder.look(b"x").0[..], b"\n~marx");
        assert_eq!(find(b"", b"x"), None);
        assert_eq!(find(b"aab", b"ab"), Some(1));
    }
}
