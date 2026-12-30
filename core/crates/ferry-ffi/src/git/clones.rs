//! A clone that is whole is always listed, also when Ferry is ended between
//! the moment its folder is in place and the moment it is written down
//! (SPEC §11.1).
//!
//! The clone is noted in the database before it begins. The folder carries
//! the note's name inside `.git` when it takes its place, so that only the
//! folder of that very clone is ever taken in. The next start, and the next
//! clone, finish what is noted: the folder is there, and becomes a
//! repository; or it is not, and the note goes. A token is not in the note
//! but in the secret store, as everywhere.
//!
//! The command-line tool can run twice at once on one database, so whoever
//! clones, or finishes a clone, holds a lock on a file of that clone. The
//! system lets go of it when the process ends, however it ends.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ferry_git::{Address, Lock};
use serde::{Deserialize, Serialize};

use super::run::Place;
#[cfg(test)]
use super::state::locked;
use super::types::{RepoRecord, RepoSignIn};
use crate::convert::{joined, now_ms};
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};

/// Where the notes are, in the database's own values for this device.
const KEY: &str = "git.clones";

/// How a clone signs in. A token is in the secret store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum SignIn {
    None,
    Account(i64),
    Token(String),
}

/// A clone that was begun and is not yet written down as a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    /// Also in the folder: [`ferry_git::CloneOptions::mark`].
    mark: String,
    /// The location it is in, and the path of the folder in it. `None`:
    /// Ferry's own `Repositories`, whose path may be another at the next
    /// start.
    place: Option<(i64, String)>,
    name: String,
    address: String,
    sign_in: SignIn,
    pinned_certificate: Option<String>,
}

/// A noted clone that is this process's while this exists.
#[derive(Debug)]
pub(super) struct Noted {
    note: Note,
    _held: Lock,
}

impl Noted {
    pub(super) fn mark(&self) -> &str {
        &self.note.mark
    }
}

fn secret(mark: &str) -> String {
    format!("clone.{mark}.token")
}

/// The points at which a test ends a clone.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cut {
    Noted,
    InPlace,
    Located,
    Rowed,
    Recorded,
}

impl Shared {
    /// Whether a test wants the clone ended here.
    #[cfg(test)]
    pub(super) fn cut_clone(&self, here: Cut) -> Result<(), FerryError> {
        if *locked(&self.git.cut) == Some(here) {
            return Err(FerryError::internal("test.cut", "ended here"));
        }
        Ok(())
    }

    fn clone_notes(&self) -> Result<Vec<Note>, FerryError> {
        let text = self.db.meta(KEY)?.unwrap_or_default();
        // Of a build to come, or damaged: nothing can be made of it, and
        // the folders stay where they are.
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    fn change_clone_notes(&self, change: impl FnOnce(&mut Vec<Note>)) -> Result<(), FerryError> {
        let file = self.clone_lock("list");
        let _one = file
            .and_then(|file| Lock::wait(&file))
            .map_err(|error| waits(&error))?;
        let mut notes = self.clone_notes()?;
        change(&mut notes);
        let text = serde_json::to_string(&notes)
            .map_err(|error| FerryError::internal("git.clone.note", error.to_string()))?;
        Ok(self.db.set_meta(KEY, &text)?)
    }

    fn clone_locks(&self) -> PathBuf {
        PathBuf::from(&self.config.support_dir).join("clones")
    }

    fn clone_lock(&self, name: &str) -> std::io::Result<PathBuf> {
        let folder = self.clone_locks();
        std::fs::create_dir_all(&folder)?;
        Ok(folder.join(name))
    }

    /// `None`: another process has it.
    fn hold_clone(&self, note: Note) -> std::io::Result<Option<Noted>> {
        let held = Lock::take(&self.clone_lock(&note.mark)?)?;
        Ok(held.map(|held| Noted { note, _held: held }))
    }

    /// Notes a clone before it begins.
    pub(super) async fn note_clone(
        &self,
        place: &Place,
        name: &str,
        address: &Address,
        sign_in: &RepoSignIn,
        pinned_certificate: Option<String>,
    ) -> Result<Noted, FerryError> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let mark = format!(
            "{}-{}-{}",
            now_ms(),
            std::process::id(),
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let note = Note {
            place: match place {
                Place::In(location, path) => Some((*location, path.clone())),
                Place::Own => None,
            },
            name: name.to_owned(),
            address: address.as_str().to_owned(),
            sign_in: match sign_in {
                RepoSignIn::None => SignIn::None,
                RepoSignIn::Account { account_id } => SignIn::Account(*account_id),
                RepoSignIn::Token { user_name, .. } => SignIn::Token(user_name.clone()),
            },
            pinned_certificate,
            mark,
        };
        // Before anybody can read of it, so that no one else finishes it.
        let noted = self
            .hold_clone(note.clone())
            .map_err(|error| waits(&error))?;
        let noted =
            noted.ok_or_else(|| FerryError::internal("git.clone.note", "a mark that is in use"))?;
        // The note first: a secret nobody knows of would stay for ever.
        let written = async {
            self.change_clone_notes(|notes| notes.push(note.clone()))?;
            if let RepoSignIn::Token { token, .. } = sign_in {
                self.services
                    .secrets
                    .set(secret(&note.mark), token.trim().to_owned())
                    .await?;
            }
            Ok::<_, FerryError>(())
        };
        if let Err(error) = written.await {
            self.forget_clone(noted).await;
            return Err(error);
        }
        Ok(noted)
    }

    /// The clone is written down, or came to nothing. What cannot be
    /// removed now is removed at the next start.
    pub(super) async fn forget_clone(&self, noted: Noted) {
        let note = &noted.note;
        let clean = match note.sign_in {
            SignIn::Token(_) => {
                let secrets = &self.services.secrets;
                secrets.delete(secret(&note.mark)).await.is_ok()
            }
            SignIn::None | SignIn::Account(_) => true,
        };
        if clean
            && self
                .change_clone_notes(|notes| notes.retain(|is| is.mark != note.mark))
                .is_ok()
        {
            let _ = std::fs::remove_file(self.clone_locks().join(&note.mark));
        }
    }

    /// Finishes the clones that an earlier process noted and did not get to
    /// write down.
    pub(crate) async fn finish_clones(self: &Arc<Self>) {
        let _one = self.git.finishing.lock().await;
        for note in self.clone_notes().unwrap_or_default() {
            // One that is under way, here or in another process.
            let Ok(Some(noted)) = self.hold_clone(note) else {
                continue;
            };
            // Done by that process between the two lines above.
            if !self
                .clone_notes()
                .is_ok_and(|notes| notes.contains(&noted.note))
            {
                let _ = std::fs::remove_file(self.clone_locks().join(noted.mark()));
                continue;
            }
            match self.finish_clone(&noted.note).await {
                Ok(Some(done)) => {
                    crate::log::info(self, "git", &format!("finished clone {}", done.id));
                    self.forget_clone(noted).await;
                }
                Ok(None) => self.forget_clone(noted).await,
                // Its place or its secret cannot be reached now. Later.
                Err(error) => {
                    let code = error.detail().code;
                    crate::log::warn(self, "git", &format!("a noted clone waits: {code}"));
                }
            }
        }
    }

    /// `None`: there is nothing to finish.
    async fn finish_clone(self: &Arc<Self>, note: &Note) -> Result<Option<RepoRecord>, FerryError> {
        let (parent, place) = match &note.place {
            None => (self.own_repositories(), Place::Own),
            Some((location, path)) => {
                let above = path.rsplit_once('/').map_or("", |(above, _)| above);
                match self.device_folder(*location, above) {
                    Ok(parent) => (parent, Place::In(*location, path.clone())),
                    // The person has removed the location since.
                    Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                    Err(error) => return Err(error),
                }
            }
        };
        let folder = parent.join(&note.name);
        let (at, mark, own) = (folder.clone(), note.mark.clone(), note.place.is_none());
        let found = joined(
            tokio::task::spawn_blocking(move || {
                match std::fs::read_dir(&parent) {
                    Ok(_) => {}
                    Err(error) if own && error.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(None);
                    }
                    // A drive that is not there now is not an empty one.
                    Err(error) => return Err(waits(&error)),
                }
                ferry_git::sweep_clones(&parent);
                marked(&at, &mark)
            })
            .await,
        )?;
        let Some(branch) = found else {
            return Ok(None);
        };
        let sign_in = match &note.sign_in {
            SignIn::None => RepoSignIn::None,
            SignIn::Account(account_id) => RepoSignIn::Account {
                account_id: *account_id,
            },
            // Without the token the repository is listed all the same, and
            // asks for a sign-in when it needs one.
            SignIn::Token(user_name) => {
                self.services.secrets.get(secret(&note.mark)).await?.map_or(
                    RepoSignIn::None,
                    |token| RepoSignIn::Token {
                        user_name: user_name.clone(),
                        token,
                    },
                )
            }
        };
        let path = folder.to_string_lossy();
        let known = self
            .db
            .locations()?
            .into_iter()
            .find(|location| location.root_path == path && location.vault_id.is_none());
        let row = match known {
            Some(known) => self.db.repo_at(known.id)?,
            None => None,
        };
        let done = if let Some(row) = row {
            // Ended after the row was made: what may be missing is how it
            // signs in.
            let mut spec = row.spec.clone();
            if spec.secret_ref.is_none() && spec.account_id.is_none() {
                self.store_sign_in(row.id.0, &mut spec, &sign_in).await?;
            }
            let row = self.db.update_repo(row.id, &spec, now_ms())?;
            self.repos_changed();
            self.repo_record(&row)?
        } else {
            let address = Address::parse(&note.address)?.address;
            let pin = note.pinned_certificate.clone();
            self.record_repo(
                place,
                &folder,
                &note.name,
                Some(&address),
                &branch,
                &sign_in,
                |spec| spec.pinned_certificate = pin,
            )
            .await?
        };
        ferry_git::unmark(&folder);
        Ok(Some(done))
    }
}

fn waits(error: &std::io::Error) -> FerryError {
    FerryError::new(ErrorKind::Unreachable, "git.clone.waits").with_message(error.to_string())
}

/// The branch of the clone in `folder`, if it is the one with this mark.
fn marked(folder: &Path, mark: &str) -> Result<Option<String>, FerryError> {
    let found = ferry_git::mark_of(folder).map_err(|error| waits(&error))?;
    if found.as_deref() != Some(mark) {
        return Ok(None);
    }
    Ok(Some(ferry_git::Repo::open(folder)?.branch_or_commit()))
}
