//! Content that goes to the computer, always to a new temporary file: in
//! the command itself when it is small, by the protocol of `scp` when it is
//! not, and through `cat` where there is no `scp` or the size is not known.
//!
//! `scp` as a receiver is the oldest way to send files over SSH, and its
//! protocol is a few lines: `T` with two times, `C` with permissions, size
//! and name, then the bytes and a zero; each is answered with a zero, or
//! with a one or two and a message. What is written here comes from public
//! descriptions of it and from watching the program.
//!
//! However it went there, the file is then put on the disk, and its size
//! and sum are compared with what was sent, before anything gives it its
//! name.

use std::sync::PoisonError;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures_util::{FutureExt as _, StreamExt as _};
use russh_sftp::protocol::FileAttributes;
use sha2::{Digest as _, Sha256};

use super::tools::Summing;
use super::{Shell, time_for};
use crate::backend::ssh::files::{Answer, Cause, No, NotWritten};
use crate::backend::ssh::line::{Heard, Line, lost};
use crate::backend::ssh::quote::{self, word};
use crate::body::ByteStream;
use crate::error::{Error, Result};

/// Up to this a file is part of its command. Some shells read their
/// commands byte by byte, which is slow beyond it.
const IN_THE_COMMAND: usize = 16 * 1024;

/// How many receivers are kept that wait for the next file of their folder.
const WAITING: usize = 2;

/// What a file adds up to, in the way the computer's program does it.
enum Sum {
    Crc { state: u32, length: u64 },
    Sha256(Box<Sha256>),
    None,
}

/// The table of the CRC that POSIX gives `cksum`.
const CRC: [u32; 256] = {
    let mut table = [0_u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut value = (index as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            value = (value << 1) ^ (if value >> 31 == 1 { 0x04C1_1DB7 } else { 0 });
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
};

fn crc(mut state: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        state = (state << 8) ^ CRC[((state >> 24) as u8 ^ byte) as usize];
    }
    state
}

impl Sum {
    fn new(summing: Option<Summing>) -> Self {
        match summing {
            Some(Summing::Cksum) => Self::Crc {
                state: 0,
                length: 0,
            },
            Some(Summing::Sha256) => Self::Sha256(Box::default()),
            None => Self::None,
        }
    }

    fn add(&mut self, bytes: &[u8]) {
        match self {
            Self::Crc { state, length } => {
                *state = crc(*state, bytes);
                *length += bytes.len() as u64;
            }
            Self::Sha256(sum) => sum.update(bytes),
            Self::None => {}
        }
    }

    /// The first words the computer's program prints for the same bytes.
    fn printed(self) -> Option<String> {
        match self {
            Self::Crc { mut state, length } => {
                // The length goes in last, its lowest byte first, without
                // the zeros at its end.
                let mut left = length;
                while left > 0 {
                    state = crc(state, &[left as u8]);
                    left >>= 8;
                }
                Some(format!("{} {length}", !state))
            }
            Self::Sha256(sum) => {
                use std::fmt::Write as _;
                Some(sum.finalize().iter().fold(String::new(), |mut text, byte| {
                    let _ = write!(text, "{byte:02x}");
                    text
                }))
            }
            Self::None => None,
        }
    }
}

/// An `scp` that receives files for one folder.
pub(super) struct Sink {
    line: Line,
    folder: String,
    held: BytesMut,
}

impl Sink {
    /// `None` when `scp` does not start.
    async fn start(shell: &Shell, folder: &str) -> Result<Option<Self>> {
        let link = shell.link.upgrade().ok_or_else(lost)?;
        let command = quote::start_scp(folder, &shell.mark);
        let mut line = Line::start(&link, command, shell.patience).await?;
        let Some(rest) = line.after_mark(&shell.mark).await? else {
            return Ok(None);
        };
        let mut sink = Self {
            line,
            folder: folder.to_owned(),
            held: BytesMut::from(&rest[..]),
        };
        // It says that it is ready.
        Ok(sink.reply().await?.is_ok().then_some(sink))
    }

    /// The next answer: nothing, or a message.
    async fn reply(&mut self) -> Result<std::result::Result<(), String>> {
        loop {
            match self.held.first() {
                Some(0) => {
                    let _ = self.held.split_to(1);
                    return Ok(Ok(()));
                }
                Some(_) => {
                    if let Some(end) = self.held.iter().position(|&byte| byte == b'\n') {
                        let said = self.held.split_to(end + 1);
                        return Ok(Err(String::from_utf8_lossy(&said[1..]).into_owned()));
                    }
                }
                None => {}
            }
            match self.line.hear().await? {
                Heard::Data(data) => self.held.extend_from_slice(&data),
                Heard::Aside | Heard::Status(_) => {}
                Heard::Refused | Heard::End => {
                    return Ok(Err(String::from_utf8_lossy(&self.held).into_owned()));
                }
            }
        }
    }

    fn is_there(&mut self) -> bool {
        self.held.is_empty() && self.line.hear_at_all().now_or_never().is_none()
    }
}

/// What a new file is to be.
pub(super) struct Wanted<'a> {
    pub(super) wire: &'a str,
    pub(super) mode: Option<u32>,
    pub(super) modified: Option<u32>,
    pub(super) size: Option<u64>,
}

impl Shell {
    /// Writes a new file: everything in `body`, the time and the
    /// permissions, on the disk where the computer can, and looked at again.
    pub(in crate::backend::ssh) async fn write_new(
        &self,
        wire: &str,
        mut body: ByteStream,
        mode: Option<u32>,
        modified: Option<u32>,
        size: Option<u64>,
    ) -> std::result::Result<FileAttributes, NotWritten> {
        let mut head = BytesMut::new();
        let mut whole = false;
        while head.len() <= IN_THE_COMMAND {
            match body.next().await {
                Some(chunk) => head.extend_from_slice(&chunk.map_err(NotWritten::Body)?),
                None => {
                    whole = true;
                    break;
                }
            }
        }
        let wanted = Wanted {
            wire,
            mode,
            modified,
            size: size.or(whole.then_some(head.len() as u64)),
        };
        let mut sum = Sum::new(self.tools.summing);
        if whole && head.len() <= IN_THE_COMMAND {
            sum.add(&head);
            let length = head.len() as u64;
            // Until it has the permissions it is to have, nobody else reads it.
            let mask = if mode.is_some() { "umask 077; " } else { "" };
            let make = format!("({mask}set -C; printf {} >\"$t\")", quote::text(&head));
            return self.finish(&wanted, &make, true, sum, length).await;
        }
        let head = head.freeze();
        let _one_of_few = self.files.acquire().await;
        let sent = match wanted.size {
            Some(size) if self.tools.scp && self.no_scp.get().is_none() => {
                self.by_scp(&wanted, size, &head, &mut body, &mut sum)
                    .await?
            }
            _ => None,
        };
        let (sent, has_time) = match sent {
            Some(sent) => (sent, true),
            None => (
                self.by_cat(&wanted, &head, &mut body, &mut sum).await?,
                false,
            ),
        };
        self.finish(&wanted, "", !has_time, sum, sent).await
    }

    /// Sets what is still to be set, puts the file on the disk, and compares
    /// what is there with what was sent.
    async fn finish(
        &self,
        wanted: &Wanted<'_>,
        make: &str,
        set: bool,
        sum: Sum,
        sent: u64,
    ) -> std::result::Result<FileAttributes, NotWritten> {
        let mut steps = Vec::new();
        if !make.is_empty() {
            steps.push(make.to_owned());
        }
        if let (true, Some(modified), Some(touch)) = (set, wanted.modified, self.tools.touch) {
            steps.push(format!("{} \"$t\"", touch.command(modified)));
        }
        if self.tools.flushes {
            steps.push("dd if=/dev/null of=\"$t\" conv=notrunc,fsync".to_owned());
        }
        if let (true, Some(mode)) = (set, wanted.mode) {
            // Last, since it may take away the right to write.
            steps.push(format!("chmod {:o} \"$t\"", mode & 0o777));
        }
        if steps.is_empty() {
            steps.push(":".to_owned());
        }
        let body = format!(
            "t={}\n\
             e=$( {{ {}; }} 2>&1 ); s=$?\n\
             if [ \"$s\" -eq 0 ]; then f_all \"$t\"; printf '%ss%s\\n' \"$M\" \"$(f_sum \"$t\")\"; fi",
            word(wanted.wire),
            steps.join(" && ")
        );
        let refused = |no| NotWritten::Refused { no, written: sent };
        let slow = (sent > IN_THE_COMMAND as u64).then(|| time_for(sent));
        let out = self
            .ask(&body, slow)
            .await
            .and_then(super::Reply::well)
            .map_err(refused)?;
        let attrs = self
            .looked(&out)
            .into_iter()
            .next()
            .unwrap_or(Ok(None))
            .map_err(refused)?
            .ok_or_else(|| refused(No::Told(Cause::Missing)))?;
        if attrs.size != Some(sent) {
            return Err(refused(No::Told(Cause::Unknown)));
        }
        if let Some(wanted) = sum.printed() {
            let text = String::from_utf8_lossy(&out);
            let found = text
                .rsplit_once(&format!("{}s", self.mark))
                .map(|(_, sum)| sum.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            if !(found == wanted || found.starts_with(&format!("{wanted} "))) {
                return Err(refused(No::Lost(Error::corrupt(
                    "what arrived on the computer is not what was sent",
                ))));
            }
        }
        Ok(attrs)
    }

    /// Sends a file to an `scp` that waits in its folder. `None` when there
    /// is none that works, and nothing was taken from `body` then.
    async fn by_scp(
        &self,
        wanted: &Wanted<'_>,
        size: u64,
        head: &Bytes,
        body: &mut ByteStream,
        sum: &mut Sum,
    ) -> std::result::Result<Option<u64>, NotWritten> {
        let not_made = |error| NotWritten::NotMade(self.lost(error));
        let (folder, name) = wanted.wire.rsplit_once('/').unwrap_or(("", wanted.wire));
        let folder = if folder.is_empty() { "/" } else { folder };
        let Some(mut sink) = self.sink(folder).await.map_err(not_made)? else {
            return Ok(None);
        };
        let mode = wanted.mode.unwrap_or(self.tools.new_mode) & 0o777;
        let mut first = String::new();
        if let Some(time) = wanted.modified {
            first = format!("T{time} 0 {time} 0\n");
        }
        let answers = 1 + usize::from(!first.is_empty());
        first.push_str(&format!("C{mode:04o} {size} {name}\n"));
        sink.line.send(Bytes::from(first)).await.map_err(not_made)?;
        for _ in 0..answers {
            if let Err(text) = sink.reply().await.map_err(not_made)? {
                return Err(NotWritten::NotMade(No::Told(Cause::of(&text))));
            }
        }
        // From here on it takes exactly `size` bytes for the file, whatever
        // they are. Not one more is sent: it would be read as a command of
        // the protocol.
        let mut sent = 0;
        let mut next = Some(Ok(head.clone()));
        while let Some(chunk) = next {
            let chunk = chunk.map_err(NotWritten::Body)?;
            sent += chunk.len() as u64;
            if sent > size {
                return Err(NotWritten::Body(Error::corrupt(
                    "more bytes came than were promised",
                )));
            }
            sum.add(&chunk);
            let refused = |error| NotWritten::Refused {
                no: self.lost(error),
                written: sent,
            };
            sink.line.send(chunk).await.map_err(refused)?;
            next = body.next().await;
        }
        if sent < size {
            return Err(NotWritten::Body(Error::corrupt(
                "fewer bytes came than were promised",
            )));
        }
        let refused = |no| NotWritten::Refused { no, written: sent };
        sink.line
            .send(Bytes::from_static(&[0]))
            .await
            .map_err(|error| refused(self.lost(error)))?;
        match sink.reply().await {
            Ok(Ok(())) => {}
            Ok(Err(text)) => return Err(refused(No::Told(Cause::of(&text)))),
            Err(error) => return Err(refused(self.lost(error))),
        }
        let mut sinks = self.sinks.lock().unwrap_or_else(PoisonError::into_inner);
        if sinks.len() >= WAITING {
            sinks.remove(0);
        }
        sinks.push(sink);
        Ok(Some(sent))
    }

    async fn sink(&self, folder: &str) -> Result<Option<Sink>> {
        loop {
            let waiting = {
                let mut sinks = self.sinks.lock().unwrap_or_else(PoisonError::into_inner);
                sinks
                    .iter()
                    .position(|sink| sink.folder == folder)
                    .map(|at| sinks.remove(at))
            };
            let Some(mut sink) = waiting else {
                break;
            };
            if sink.is_there() {
                return Ok(Some(sink));
            }
        }
        let sink = Sink::start(self, folder).await?;
        if sink.is_none() {
            let _ = self.no_scp.set(());
        }
        Ok(sink)
    }

    /// Sends a file to `cat`, which has taken the place of a shell.
    async fn by_cat(
        &self,
        wanted: &Wanted<'_>,
        head: &Bytes,
        body: &mut ByteStream,
        sum: &mut Sum,
    ) -> std::result::Result<u64, NotWritten> {
        let not_made = |error| NotWritten::NotMade(self.lost(error));
        let link = self.link.upgrade().ok_or_else(|| not_made(lost()))?;
        let command = quote::start_cat(wanted.wire, &self.mark, wanted.mode.is_some());
        let mut line = Line::start(&link, command, self.patience)
            .await
            .map_err(not_made)?;
        if line
            .after_mark(&self.mark)
            .await
            .map_err(not_made)?
            .is_none()
        {
            let text = String::from_utf8_lossy(line.aside()).into_owned();
            return Err(NotWritten::NotMade(No::Told(Cause::of(&text))));
        }
        let mut sent = 0;
        let mut next = Some(Ok(head.clone()));
        while let Some(chunk) = next {
            let chunk = chunk.map_err(NotWritten::Body)?;
            sum.add(&chunk);
            sent += chunk.len() as u64;
            // A cat that stopped, because the disk is full, says so at once.
            if line
                .send_or_end(chunk)
                .await
                .map_err(|error| NotWritten::Refused {
                    no: self.lost(error),
                    written: sent,
                })?
            {
                break;
            }
            next = body.next().await;
        }
        let refused = |no| NotWritten::Refused { no, written: sent };
        let _ = line.finish().await;
        match line.status().await {
            Ok(Some(0)) => Ok(sent),
            Ok(_) => {
                let text = String::from_utf8_lossy(line.aside()).into_owned();
                Err(refused(No::Told(Cause::of(&text))))
            }
            Err(error) => Err(refused(self.lost(error))),
        }
    }

    /// Copies a file inside the computer to a new name, with the source's
    /// time and permissions.
    pub(in crate::backend::ssh) async fn copy_new(
        &self,
        from: &str,
        to: &str,
        source: &FileAttributes,
    ) -> Answer<FileAttributes> {
        let size = source.size.unwrap_or(0);
        let limit: Duration = time_for(size);
        // Compared byte for byte where there is a program for it.
        let same = if self.tools.compares {
            "cmp \"$a\" \"$t\""
        } else {
            "[ \"$(f_sum \"$a\")\" = \"$(f_sum \"$t\")\" ]"
        };
        let flush = if self.tools.flushes {
            "dd if=/dev/null of=\"$t\" conv=notrunc,fsync && "
        } else {
            ""
        };
        let mode = source.permissions.unwrap_or(0o600) & 0o777;
        let body = format!(
            "a={}; t={}\n\
             e=$( umask 077; {{ cp -p \"$a\" \"$t\" && {same} && chmod u+w \"$t\" && {flush}chmod {mode:o} \"$t\"; }} 2>&1 ); s=$?\n\
             [ \"$s\" -ne 0 ] || f_all \"$t\"",
            word(from),
            word(to)
        );
        let out = self.ask(&body, Some(limit)).await?.well()?;
        match self.looked(&out).into_iter().next() {
            Some(Ok(Some(attrs))) if attrs.size == source.size => Ok(attrs),
            Some(Err(no)) => Err(no),
            _ => Err(No::Told(Cause::Unknown)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the programs themselves print for these bytes.
    #[test]
    fn the_sums_are_those_the_programs_print() {
        let sum = |kind, bytes: &[u8]| {
            let mut sum = Sum::new(Some(kind));
            let (one, two) = bytes.split_at(bytes.len() / 2);
            sum.add(one);
            sum.add(two);
            sum.printed()
        };
        let cksum = |bytes: &[u8]| sum(Summing::Cksum, bytes);
        assert_eq!(cksum(b"").as_deref(), Some("4294967295 0"));
        assert_eq!(cksum(b"hi\n").as_deref(), Some("1479881546 3"));
        assert_eq!(cksum(b"xA\0").as_deref(), Some("2957719404 3"));
        assert!(
            sum(Summing::Sha256, b"xA\0")
                .is_some_and(|sum| sum.starts_with("65e0fd4240b531fc26476d7e54cdc785"))
        );
        assert_eq!(Sum::new(None).printed(), None);
    }
}
