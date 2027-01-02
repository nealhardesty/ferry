//! Reading a listing: what `find` and its helper print, batch by batch
//! (`script::listing`).

use std::collections::HashMap;
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use russh_sftp::protocol::FileAttributes;

use super::tools::Style;
use super::{LONG, Said, Shell, Worker, ended, script};
use crate::backend::ssh::files::{Answer, Cause, No};
use crate::backend::ssh::line::find;
use crate::backend::ssh::quote::word;

type Found = (Vec<u8>, FileAttributes);

/// Collects records until the batch they belong to has answered for itself.
struct Batches {
    style: Style,
    mark: Arc<str>,
    held: BytesMut,
    begun: bool,
    /// How many bytes stand before a name: the folder and its slash.
    before: usize,
    files: Vec<Found>,
    /// The paths of the batch that is under way.
    paths: Vec<Vec<u8>>,
    /// What the program printed for all of them at once.
    lines: Option<Bytes>,
    ready: Vec<Found>,
    /// Paths whose line cannot be told from another's.
    unclear: Vec<Vec<u8>>,
    wrong: Option<Cause>,
}

impl Batches {
    fn take(&mut self, piece: &[u8]) {
        self.held.extend_from_slice(piece);
        let mark = Arc::clone(&self.mark);
        while let Some(at) = find(&self.held, mark.as_bytes()) {
            let record = self.held.split_to(at).freeze();
            let _ = self.held.split_to(mark.len());
            self.record(record);
        }
    }

    fn end(&mut self) {
        let last = self.held.split().freeze();
        self.record(last);
    }

    fn record(&mut self, record: Bytes) {
        // Before the first mark stands nothing of ours.
        if !std::mem::replace(&mut self.begun, true) {
            return;
        }
        let Some((&letter, said)) = record.split_first() else {
            self.wrong = Some(Cause::Unknown);
            return;
        };
        let line = said.strip_suffix(b"\n").unwrap_or(said);
        match letter {
            b'p' => self.paths.push(line.to_vec()),
            b'l' => self.lines = Some(record.slice(1..)),
            b'o' => match (self.paths.pop(), self.style.first(line)) {
                (Some(path), Some(attrs)) => self.files.push((path, attrs)),
                _ => self.wrong = Some(Cause::Unknown),
            },
            // The batch begins again, file by file.
            b'r' => {
                self.files.clear();
                self.paths.clear();
                self.lines = None;
            }
            b'x' => self.wrong = Some(Cause::of(&String::from_utf8_lossy(line))),
            b'b' => self.close(line),
            _ => self.wrong = Some(Cause::Unknown),
        }
    }

    /// The batch has ended and says how many files it had.
    fn close(&mut self, count: &[u8]) {
        let clear = self.match_lines();
        let have = self.files.len() + clear;
        let wanted = std::str::from_utf8(count)
            .ok()
            .and_then(|count| count.trim().parse::<usize>().ok());
        if wanted != Some(have) {
            self.wrong = Some(Cause::Unknown);
        }
        self.ready.append(&mut self.files);
    }

    /// Gives each path what was printed for it, which `stat` does in order.
    fn match_lines(&mut self) -> usize {
        if self.style.is_ls() {
            return self.match_names();
        }
        let Some(lines) = self.lines.take() else {
            return 0;
        };
        let mut all = Vec::with_capacity(self.paths.len());
        for line in lines.split(|&byte| byte == b'\n') {
            if let Some((attrs, _)) = self.style.line(line) {
                all.push(attrs);
            }
        }
        // One too few is found out by the count.
        if all.len() == self.paths.len() {
            self.files.extend(self.paths.drain(..).zip(all));
        }
        0
    }

    /// Gives each path the line `ls` printed for it. `ls` sorts, and some
    /// print a question mark for what they think cannot be shown, so only a
    /// name of plain letters is looked up among the lines. The others are
    /// asked for one by one. Returns how many were put aside.
    fn match_names(&mut self) -> usize {
        let Some(lines) = self.lines.take() else {
            return 0;
        };
        let mut by_path: HashMap<&[u8], Option<FileAttributes>> = HashMap::new();
        for line in lines.split(|&byte| byte == b'\n') {
            let Some((attrs, rest)) = self.style.line(line) else {
                continue;
            };
            let is_link = attrs.permissions.is_some_and(|mode| mode >> 12 == 0o12);
            let path = match find(rest, b" -> ") {
                Some(at) if is_link => &rest[..at],
                _ => rest,
            };
            // Seen twice, neither counts.
            by_path
                .entry(path)
                .and_modify(|seen| *seen = None)
                .or_insert(Some(attrs));
        }
        let before = self.unclear.len();
        for path in self.paths.drain(..) {
            let plain = path
                .iter()
                .all(|byte| (b' '..=b'~').contains(byte) && *byte != b'?')
                && find(&path, b" -> ").is_none();
            match by_path.get(path.as_slice()) {
                Some(Some(attrs)) if plain => self.files.push((path, attrs.clone())),
                _ => self.unclear.push(path),
            }
        }
        self.unclear.len() - before
    }

    fn named(&self, files: Vec<Found>) -> Vec<Found> {
        files
            .into_iter()
            .filter_map(|(path, attrs)| Some((path.get(self.before..)?.to_vec(), attrs)))
            .filter(|(name, _)| !name.is_empty())
            .collect()
    }
}

/// Whether a message says that the folder itself, `…/.`, is gone.
fn is_the_folder(message: &str) -> bool {
    let message = message.trim_end().trim_end_matches(" (os error 2)");
    let about = message.trim_end_matches("No such file or directory");
    let about =
        about.trim_end_matches(|sign: char| !sign.is_alphanumeric() && !"./".contains(sign));
    about.is_empty() || about.ends_with("/.")
}

/// A listing that is read as it comes.
pub(in crate::backend::ssh) struct Walking {
    shell: Arc<Shell>,
    worker: Option<Worker>,
    batches: Batches,
}

impl Shell {
    pub(super) async fn start_walk(self: &Arc<Self>, wire: &str, deep: bool) -> Answer<Walking> {
        let folder = wire.trim_end_matches('/');
        let body = script::list(&self.tools, folder, deep);
        let began = async {
            let mut worker = self.worker().await?;
            worker.begin(&body, Some(LONG)).await?;
            Ok(worker)
        };
        let worker = began.await.map_err(|error| self.lost(error))?;
        Ok(Walking {
            shell: Arc::clone(self),
            worker: Some(worker),
            batches: Batches {
                style: self.tools.style,
                mark: Arc::clone(&self.mark),
                held: BytesMut::new(),
                begun: false,
                before: folder.len() + "/./".len(),
                files: Vec::new(),
                paths: Vec::new(),
                lines: None,
                ready: Vec::new(),
                unclear: Vec::new(),
                wrong: None,
            },
        })
    }

    /// Looks at paths one by one.
    async fn look_at(&self, paths: &[Vec<u8>]) -> Answer<Vec<Found>> {
        let mut all = Vec::with_capacity(paths.len());
        // A name that is not UTF-8 is left out of every listing.
        let paths: Vec<&str> = paths
            .iter()
            .filter_map(|path| std::str::from_utf8(path).ok())
            .collect();
        for some in paths.chunks(64) {
            let mut body = String::from("for f in");
            for path in some {
                body.push(' ');
                body.push_str(&word(path));
            }
            body.push_str("; do f_one \"$f\"; done");
            let out = self.ask(&body, None).await?.well()?;
            let found = self.looked(&out);
            if found.len() != some.len() {
                return Err(No::Told(Cause::Unknown));
            }
            for (path, attrs) in some.iter().zip(found) {
                if let Some(attrs) = attrs? {
                    all.push((path.as_bytes().to_vec(), attrs));
                }
            }
        }
        Ok(all)
    }
}

impl Walking {
    /// The next files, with paths from the folder. `None` at the end, which
    /// only a listing that came whole has.
    pub(in crate::backend::ssh) async fn next(&mut self) -> Answer<Option<Vec<Found>>> {
        loop {
            let Some(worker) = &mut self.worker else {
                return Ok(None);
            };
            let said = worker
                .next()
                .await
                .map_err(|error| self.shell.lost(error))?;
            let ended_well = match said {
                Said::Gone => return Err(self.shell.lost(ended())),
                Said::Piece(piece) => {
                    self.batches.take(&piece);
                    false
                }
                Said::End { status, text } => {
                    if let Some(worker) = self.worker.take() {
                        self.shell.give_back(worker);
                    }
                    self.batches.end();
                    if let Some(cause) = self.batches.wrong {
                        return Err(No::Told(cause));
                    }
                    // What was gone by the time find came to it is not there,
                    // and that is all. Unless it is the folder itself.
                    let gone_meanwhile =
                        Cause::worst(&text) == Cause::Missing && !text.lines().any(is_the_folder);
                    if status != 0 && !gone_meanwhile {
                        return Err(No::Told(Cause::worst(&text)));
                    }
                    let unfinished = &self.batches;
                    if !(unfinished.files.is_empty() && unfinished.paths.is_empty()) {
                        return Err(No::Told(Cause::Unknown));
                    }
                    true
                }
            };
            if let Some(cause) = self.batches.wrong {
                self.worker = None;
                return Err(No::Told(cause));
            }
            let mut ready = std::mem::take(&mut self.batches.ready);
            let unclear = std::mem::take(&mut self.batches.unclear);
            if !unclear.is_empty() {
                let folders_first = self.shell.look_at(&unclear).await?;
                // A folder has to stand before what is in it, and that may
                // be in this batch already.
                ready.splice(0..0, folders_first);
                ready.sort_by_key(|(path, _)| path.iter().filter(|&&b| b == b'/').count());
            }
            if !ready.is_empty() {
                return Ok(Some(self.batches.named(ready)));
            }
            if ended_well {
                return Ok(None);
            }
        }
    }
}
