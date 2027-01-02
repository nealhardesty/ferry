//! The ways to a computer's files, and taking the first that works
//! (SPEC §8.12):
//!
//! 1. the file server it offers (SFTP);
//! 2. its file server started as a program, where it is installed and not
//!    offered, or cannot be heard over what start-up files print;
//! 3. its own commands.
//!
//! [`Files`] is whichever was taken. What the store does with files is
//! written once, against this; only the single steps differ.

use std::sync::Arc;
use std::time::Duration;

use russh_sftp::protocol::{FileAttributes, StatusCode};

use super::config::SshConfig;
use super::files::{self, Answer, No, NotWritten, Offered, Sftp};
use super::session::{Facts, FilesWay, Link, Tie};
use super::shell::{Shell, Walking};
use crate::body::ByteStream;
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::layer::still_moving;
use crate::path::RelPath;

/// How long a command may take to begin. It prints something at once, so
/// silence means that the computer runs something else.
pub(super) fn to_begin(config: &SshConfig) -> Duration {
    config.response_timeout.min(Duration::from_secs(10))
}

/// The open way to the files. Clones share it.
#[derive(Clone)]
pub(super) enum Files {
    Sftp(Arc<Sftp>),
    Shell(Arc<Shell>),
}

/// What came of looking for a way.
pub(super) enum Opened {
    Files(Files),
    /// The known way is gone, and one that may show other folders works.
    AnotherWay,
    Nothing,
}

/// How full a disk is, and what else is known of it.
pub(super) struct Room {
    pub(super) all: u64,
    pub(super) used: u64,
    /// For this account.
    pub(super) free: u64,
    pub(super) longest_name: Option<u64>,
    pub(super) read_only: bool,
    pub(super) no_more_files: bool,
    /// The disk's number, when it has one.
    pub(super) disk: Option<u64>,
}

/// A folder being listed.
pub(super) enum Listing {
    Sftp(files::Listing),
    /// All of it: what a command prints is believed only when it has ended.
    Shell(Option<Vec<(Vec<u8>, FileAttributes)>>),
}

impl Listing {
    /// The next names and what they are. `None` at the end.
    pub(super) async fn next(&mut self) -> Answer<Option<Vec<(Vec<u8>, FileAttributes)>>> {
        match self {
            Self::Sftp(listing) => Ok(listing.next().await?.map(|files| {
                files
                    .into_iter()
                    .map(|file| (file.filename.as_bytes().to_vec(), file.attrs))
                    .collect()
            })),
            Self::Shell(all) => Ok(all.take()),
        }
    }
}

impl Files {
    /// Finds the way to the files. With none `known` that is the first that
    /// works. A known one is tried first, and only the two that run a command
    /// take each other's place: both are the account's own programs and see
    /// the same disk from the same folder. What the computer offers as SFTP
    /// may begin elsewhere, so between that and the other two nothing is
    /// changed in silence, whatever the reason.
    pub(super) async fn open(
        link: &Arc<Link>,
        config: &SshConfig,
        tie: &Tie,
        known: Option<FilesWay>,
    ) -> Result<Opened> {
        let ways = match known {
            None | Some(FilesWay::Sftp | FilesWay::Unknown) => {
                [FilesWay::Sftp, FilesWay::SftpProgram, FilesWay::Commands]
            }
            Some(FilesWay::SftpProgram) => {
                [FilesWay::SftpProgram, FilesWay::Commands, FilesWay::Sftp]
            }
            Some(FilesWay::Commands) => [FilesWay::Commands, FilesWay::SftpProgram, FilesWay::Sftp],
        };
        // A computer that runs something else than what it is asked, such as
        // a menu, never answers. The ways that run a command are then not
        // for it. SFTP that hangs is another thing: it may be there.
        let (mut silent, mut runs) = (None, true);
        for way in ways {
            if way != FilesWay::Sftp && !runs {
                continue;
            }
            let found = match way {
                FilesWay::Unknown => Ok(None),
                FilesWay::Sftp => match Sftp::offered(link, config, tie.clone()).await {
                    Ok(Offered::Files(files)) => Ok(Some(Self::Sftp(Arc::from(files)))),
                    Ok(Offered::Broken) if known == Some(FilesWay::Sftp) => {
                        return Err(
                            Error::unreachable("the computer's file server did not start")
                                .with_reason(Reason::FilesFailed),
                        );
                    }
                    Ok(Offered::Broken | Offered::Refused) => Ok(None),
                    Err(error) => Err(error),
                },
                FilesWay::SftpProgram => Sftp::started(link, config, tie.clone())
                    .await
                    .map(|found| found.map(|files| Self::Sftp(Arc::new(files)))),
                FilesWay::Commands => Shell::open(link, config, tie.clone())
                    .await
                    .map(|found| found.map(|shell| Self::Shell(kept(link, shell)))),
            };
            let same_place = known.is_none_or(|known| known.sees_as(way));
            match found {
                Ok(Some(files)) if same_place => return Ok(Opened::Files(files)),
                Ok(Some(_)) => return Ok(Opened::AnotherWay),
                Ok(None) => {}
                // A way that worked before and hangs now has a bad moment.
                Err(error) if known.is_some() && same_place => return Err(error),
                // One way that hangs is no reason to give up the others, as
                // long as the computer itself still answers.
                Err(error) if error.reason() == Some(Reason::Timeout) => {
                    let patience = config.response_timeout.min(Duration::from_secs(5));
                    let Ok(channel) = link.channel(patience).await else {
                        return Err(error);
                    };
                    let _ = channel.close().await;
                    if way == FilesWay::Sftp {
                        silent = Some(error);
                    } else {
                        runs = false;
                    }
                }
                // It is there, and where paths begin is not: another place.
                Err(error) if !same_place && error.kind() != ErrorKind::Unreachable => {
                    return Ok(Opened::AnotherWay);
                }
                Err(error) => return Err(error),
            }
            still_moving();
        }
        silent.map_or(Ok(Opened::Nothing), Err)
    }

    pub(super) fn facts(&self) -> Facts {
        match self {
            Self::Sftp(files) => files.facts(),
            Self::Shell(shell) => shell.facts(),
        }
    }

    pub(super) fn is_alive(&self) -> bool {
        match self {
            Self::Sftp(files) => files.is_alive(),
            Self::Shell(shell) => shell.is_alive(),
        }
    }

    /// Whether the names of temporary files have to be plain: `scp` has one
    /// line for a name.
    pub(super) fn wants_plain_names(&self) -> bool {
        matches!(self, Self::Shell(_))
    }

    /// Whether only the case of a name can be changed in one step. `mv`
    /// takes a folder's other spelling for a folder to move it into.
    pub(super) fn changes_case(&self) -> bool {
        matches!(self, Self::Sftp(_)) && self.facts().replaces()
    }

    /// The path the computer knows a place by.
    pub(super) fn wire(&self, root: &RelPath, path: &RelPath) -> String {
        let mut wire = match self {
            Self::Sftp(files) => files.base(),
            Self::Shell(shell) => shell.base(),
        }
        .to_owned();
        for part in root.segments().chain(path.segments()) {
            wire.push('/');
            wire.push_str(part);
        }
        if wire.is_empty() {
            wire.push('/');
        }
        wire
    }

    /// What is at a path and at the folders above it, from the top, in one
    /// round trip, without following a link.
    pub(super) async fn look_down(
        &self,
        way: &[String],
    ) -> Answer<Vec<Answer<Option<FileAttributes>>>> {
        match self {
            Self::Sftp(files) => {
                let looks = way.iter().map(|wire| files.look(wire));
                Ok(futures_util::future::join_all(looks).await)
            }
            Self::Shell(shell) => shell.look_down(way).await,
        }
    }

    /// What is at a path, without following a link. `None` when nothing is.
    pub(super) async fn look(&self, wire: &str) -> Answer<Option<FileAttributes>> {
        match self {
            Self::Sftp(files) => files.look(wire).await,
            Self::Shell(shell) => shell.look(wire).await,
        }
    }

    /// What is at a path, following links: for the place where a location
    /// begins, which a person named.
    pub(super) async fn look_through(&self, wire: &str) -> Answer<Option<FileAttributes>> {
        match self {
            Self::Sftp(files) => files.look_through(wire).await,
            Self::Shell(shell) => shell.look_through(wire).await,
        }
    }

    pub(super) async fn read_folder(&self, wire: &str) -> Answer<Listing> {
        Ok(match self {
            Self::Sftp(files) => Listing::Sftp(files.read_folder(wire).await?),
            Self::Shell(shell) => Listing::Shell(Some(shell.read_folder(wire).await?)),
        })
    }

    /// Everything below a folder, where the computer can say it in one go.
    pub(super) async fn walk(&self, wire: &str) -> Option<Answer<Walking>> {
        match self {
            Self::Sftp(_) => None,
            Self::Shell(shell) => Some(shell.walk(wire).await),
        }
    }

    pub(super) async fn make_folder(&self, wire: &str) -> Answer<()> {
        match self {
            Self::Sftp(files) => files.make_folder(wire).await,
            Self::Shell(shell) => shell.make_folder(wire).await,
        }
    }

    pub(super) async fn remove_folder(&self, wire: &str) -> Answer<()> {
        match self {
            Self::Sftp(files) => files.remove_folder(wire).await,
            Self::Shell(shell) => shell.remove_folder(wire).await,
        }
    }

    pub(super) async fn remove_file(&self, wire: &str) -> Answer<()> {
        match self {
            Self::Sftp(files) => files.remove_file(wire).await,
            Self::Shell(shell) => shell.remove_file(wire).await,
        }
    }

    /// Renames, and is refused when the new name is taken.
    pub(super) async fn rename(&self, from: &str, to: &str) -> Answer<()> {
        match self {
            Self::Sftp(files) => files.rename(from, to).await,
            Self::Shell(shell) => shell.rename(from, to).await,
        }
    }

    /// Gives a finished temporary file its name, and is refused when that is
    /// taken.
    pub(super) async fn place(&self, temp: &str, to: &str) -> Answer<()> {
        match self {
            Self::Sftp(files) => files.rename(temp, to).await,
            Self::Shell(shell) => shell.place(temp, to).await,
        }
    }

    /// Renames a file in one step, over another. Only where
    /// [`Facts::replaces`].
    pub(super) async fn replace(&self, from: &str, to: &str) -> Answer<()> {
        match self {
            Self::Sftp(files) => files.replace(from, to).await,
            Self::Shell(shell) => shell.replace(from, to).await,
        }
    }

    pub(super) async fn set_times(&self, wire: &str, accessed: u32, modified: u32) -> Answer<()> {
        match self {
            Self::Sftp(files) => files.set_times(wire, accessed, modified).await,
            Self::Shell(shell) => shell.set_modified(wire, modified).await,
        }
    }

    pub(super) async fn room(&self, wire: &str) -> Answer<Room> {
        const READ_ONLY: u64 = 1;
        match self {
            Self::Sftp(files) => {
                let room = files.room(wire).await?;
                let bytes = |blocks: u64| blocks.saturating_mul(room.fragment_size);
                Ok(Room {
                    all: bytes(room.blocks),
                    used: bytes(room.blocks.saturating_sub(room.blocks_free)),
                    free: bytes(room.blocks_avail),
                    longest_name: Some(room.name_max),
                    read_only: room.flags & READ_ONLY != 0,
                    no_more_files: room.inodes > 0 && room.inodes_avail == 0,
                    disk: Some(room.fs_id).filter(|&id| id != 0),
                })
            }
            Self::Shell(shell) => {
                let (all, used, free) = shell.room(wire).await?;
                Ok(Room {
                    all,
                    used,
                    free,
                    longest_name: None,
                    read_only: false,
                    no_more_files: false,
                    disk: None,
                })
            }
        }
    }

    /// Removes a temporary file, or notes it to be removed later.
    pub(super) async fn remove_leftover(&self, wire: String) {
        match self {
            Self::Sftp(files) => files.remove_leftover(wire).await,
            Self::Shell(shell) => shell.remove_leftover(wire).await,
        }
    }

    /// Streams `from..to` of a file. An end before `to` is an error.
    pub(super) async fn read(
        &self,
        wire: &str,
        from: u64,
        to: u64,
        path: RelPath,
    ) -> Answer<ByteStream> {
        match self {
            Self::Sftp(files) => files.read(wire, from, to, path).await,
            Self::Shell(shell) => shell.read(wire, from, to, path).await,
        }
    }

    /// Writes a new file with everything in `body`, and returns what the
    /// computer then has.
    pub(super) async fn write_new(
        &self,
        wire: &str,
        body: ByteStream,
        mode: Option<u32>,
        modified: Option<u32>,
        size: Option<u64>,
    ) -> std::result::Result<FileAttributes, NotWritten> {
        match self {
            Self::Sftp(files) => files.write_new(wire, body, mode, modified).await,
            Self::Shell(shell) => shell.write_new(wire, body, mode, modified, size).await,
        }
    }

    /// Copies a file inside the computer to a new name.
    pub(super) async fn copy_new(
        &self,
        from: &str,
        to: &str,
        source: &FileAttributes,
    ) -> Answer<FileAttributes> {
        match self {
            Self::Sftp(files) => files.copy_new(from, to, source).await,
            Self::Shell(shell) => shell.copy_new(from, to, source).await,
        }
    }
}

fn kept(link: &Link, shell: Shell) -> Arc<Shell> {
    let shell = Arc::new(shell);
    link.kept_by(&shell);
    shell
}

/// Whether an answer may mean that something is there already: SFTP calls
/// that "Failure", as it does much else.
pub(super) fn may_be_taken(no: &No) -> bool {
    matches!(
        no,
        No::Said(StatusCode::Failure) | No::Told(super::files::Cause::Exists)
    )
}
