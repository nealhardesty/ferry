//! The setup file, `ferry.toml` (SPEC §28.4, ARCHITECTURE §15.4).
//!
//! The file is what the person owns; the core's database is what the engine
//! works from. This crate reads the file and says what is wrong with it,
//! makes the core have what it says, and writes into it what a command
//! changed, leaving everything else in it as it was.
//!
//! What nothing here ever does, whatever is in the file: touch a synced
//! file, or remove a connection, a vault or a sync. A file that is missing,
//! empty or wrong changes nothing, and what is no longer in a right one is
//! set aside until it is back or a command removes it.
//!
//! Two things it does let go of, and both leave every file where it is. A
//! folder that a right file no longer lists in a sync leaves that sync, and
//! what was remembered of the pair goes: listed again, it starts with a
//! first run, which deletes nothing. And a folder that was only known
//! because the file listed it is forgotten once nothing uses it.

mod carry;
mod file;
mod made;
mod place;
mod read;
mod setup;
mod typed;
mod watch;
mod write;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ferry_ffi::{Core, FerryError};
use tokio::sync::{Mutex, OwnedMutexGuard};

pub use carry::{Added, Carried, Names};
pub use made::{Did, Done, Held, Report, needs_secret};
pub use place::{Home, Place, name_problem};
pub use read::{Mistake, read};
pub use setup::{
    Connection, Kind, Repository, Setting, Setup, Sync, Value, Vault, mode_word, trigger_of,
    usual_repository_when, usual_when, words_of,
};

pub use typed::line_typed;
pub use watch::Watch;

use file::{OnDisk, State};
use made::{Made, Making};
use write::{Edit, NotWritten};

/// What the setup file is called.
pub const FILE_NAME: &str = "ferry.toml";

/// How long a file has to stay the same before it is read: an editor may
/// still be writing it.
const QUIET: Duration = Duration::from_millis(150);

/// Why the setup file is not used as it is. What was set up before goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// It was there and is gone.
    Missing,
    /// It sets nothing up any more.
    Empty,
    /// It cannot be read: why.
    Unreadable(String),
    /// It has mistakes, at least one.
    Mistakes(Vec<Mistake>),
    /// This computer has not used a setup file before.
    New,
}

impl Problem {
    /// A stable code for it.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Missing => "config.missing",
            Self::Empty => "config.empty",
            Self::Unreadable(_) => "config.unreadable",
            Self::Mistakes(_) => "config.mistake",
            Self::New => "config.new",
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str(
                "the setup file is gone. Nothing was removed: the last good setup goes on. 'ferry \
                 config restore' writes it again",
            ),
            Self::Empty => f.write_str(
                "the setup file is empty. Nothing was removed: the last good setup goes on. \
                 'ferry config restore' writes it again",
            ),
            Self::Unreadable(why) => write!(
                f,
                "the setup file is not used: {why}. The last good setup goes on"
            ),
            Self::Mistakes(mistakes) => {
                f.write_str("the setup file has a mistake and is not used. ")?;
                if let Some(first) = mistakes.first() {
                    write!(f, "{first}")?;
                }
                if mistakes.len() > 1 {
                    write!(
                        f,
                        " (and {} more: 'ferry config check')",
                        mistakes.len() - 1
                    )?;
                }
                Ok(())
            }
            Self::New => f.write_str(
                "there is a setup file that this computer has not used yet, so nothing in it \
                 runs. 'ferry config apply' shows what would start here",
            ),
        }
    }
}

/// Why something with the setup could not be done.
#[derive(Debug)]
pub enum Error {
    /// The file is not one to work with now.
    Problem(Problem),
    /// The core refused.
    Core(FerryError),
    /// The file could not be written.
    Io(std::io::Error),
    /// Something else, in words.
    Words(String),
}

impl From<FerryError> for Error {
    fn from(error: FerryError) -> Self {
        Self::Core(error)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// What the file is, compared with what this computer used last.
#[derive(Debug, Clone, PartialEq)]
pub enum Standing {
    /// There is none, and never was.
    Nothing,
    /// It is what is set up.
    Same,
    /// It is right, and not what is set up.
    Changed(Box<Setup>),
    /// It is not used.
    Wrong(Problem),
}

/// Where things are.
#[derive(Debug, Clone)]
pub struct Where {
    /// The setup file.
    pub file: PathBuf,
    /// Ferry's data folder.
    pub data_dir: PathBuf,
    /// This user's home folder.
    pub home: Home,
    /// What this computer is called.
    pub computer: String,
}

/// An entry of the setup file as lines put into it make it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// It is new.
    pub new: bool,
    /// How it stands in the file, its heading first.
    pub lines: Vec<String>,
    /// What is wrong with the file then. It is not written with a mistake.
    pub mistakes: Vec<Mistake>,
}

/// The setup file of one data folder.
#[derive(Debug)]
pub struct Keeper {
    place: Where,
    /// Held while the setup is changed, by the file or by a command.
    alone: Arc<Mutex<()>>,
}

/// A command that is changing the setup in the core, between
/// [`Keeper::begin`] and [`Change::record`].
pub struct Change {
    keeper: Arc<Keeper>,
    _alone: OwnedMutexGuard<()>,
    before: Setup,
    ids: BTreeMap<(Kind, String), i64>,
    /// The locations that were there, and led somewhere.
    had: Vec<i64>,
    /// What to say beside the command's own result.
    pub notes: Vec<String>,
}

impl Keeper {
    /// The setup file at a place.
    #[must_use]
    pub fn new(place: Where) -> Self {
        Self {
            place,
            alone: Arc::default(),
        }
    }

    /// Where things are.
    #[must_use]
    pub const fn place(&self) -> &Where {
        &self.place
    }

    /// The text of the file.
    ///
    /// # Errors
    ///
    /// The problem with it, when it cannot be read.
    pub fn text(&self) -> Result<Option<String>, Problem> {
        match file::load(&self.place.file) {
            OnDisk::Nothing => Ok(None),
            OnDisk::Text(text) => Ok(Some(text)),
            OnDisk::Unreadable(why) => Err(Problem::Unreadable(why)),
        }
    }

    /// What of the file could not be made true yet.
    #[must_use]
    pub fn held(&self) -> Vec<Held> {
        State::load(&self.place.data_dir).held
    }

    /// The setup that is used: the last one that was right.
    #[must_use]
    pub fn used(&self) -> Option<Setup> {
        read(
            &State::load(&self.place.data_dir).applied?,
            &self.place.home,
        )
        .ok()
    }

    /// Compares the file with what is set up. Nothing is changed.
    #[must_use]
    pub fn look(&self) -> Standing {
        self.compare(
            &file::load(&self.place.file),
            &State::load(&self.place.data_dir),
        )
    }

    fn compare(&self, on_disk: &OnDisk, state: &State) -> Standing {
        let text = match (on_disk, &state.applied) {
            (OnDisk::Nothing, None) => return Standing::Nothing,
            (OnDisk::Nothing, Some(before)) => {
                // A file that set nothing up is no loss.
                let was_empty = read(before, &self.place.home).is_ok_and(|setup| setup.is_empty());
                return if was_empty && !state.begun {
                    Standing::Same
                } else {
                    Standing::Wrong(Problem::Missing)
                };
            }
            (OnDisk::Unreadable(why), _) => {
                return Standing::Wrong(Problem::Unreadable(why.clone()));
            }
            (OnDisk::Text(text), Some(before)) if text == before && !state.begun => {
                return Standing::Same;
            }
            (OnDisk::Text(text), _) => text,
        };
        let setup = match read(text, &self.place.home) {
            Ok(setup) => setup,
            Err(mistakes) => return Standing::Wrong(Problem::Mistakes(mistakes)),
        };
        match &state.applied {
            None if setup.is_empty() => Standing::Nothing,
            None => Standing::Wrong(Problem::New),
            Some(before) => {
                let had = read(before, &self.place.home).is_ok_and(|setup| !setup.is_empty());
                if had && setup.is_empty() {
                    Standing::Wrong(Problem::Empty)
                } else {
                    Standing::Changed(Box::new(setup))
                }
            }
        }
    }

    /// The text of the file once it stays the same for a moment.
    async fn settled(&self) -> OnDisk {
        let mut text = file::load(&self.place.file);
        // Somebody who writes without an end is read as it is.
        for _ in 0..20 {
            tokio::time::sleep(QUIET).await;
            let again = file::load(&self.place.file);
            if again == text {
                break;
            }
            text = again;
        }
        text
    }

    /// Makes the core have what the file says, if the file has changed and
    /// is right. `again`: also tries what had to wait before. Returns what
    /// was done; nothing for a file that is what is set up.
    ///
    /// # Errors
    ///
    /// The [`Problem`] with the file; then nothing was changed.
    pub async fn follow(&self, core: &Core, again: bool) -> Result<Option<Report>, Error> {
        // The usual case costs two small reads and waits for nobody.
        match self.look() {
            Standing::Nothing => return Ok(None),
            Standing::Same if !again || self.held().is_empty() => return Ok(None),
            _ => {}
        }
        let _alone = self.alone.lock().await;
        self.follow_alone(core, again, false).await
    }

    /// As [`Keeper::follow`], and also uses a file that this computer has
    /// not used before. `leave_out`: syncs and repositories that are not to run here; the
    /// file says so afterwards.
    ///
    /// # Errors
    ///
    /// As [`Keeper::follow`]; and when the file cannot be written.
    pub async fn apply(&self, core: &Core, leave_out: &[String]) -> Result<Report, Error> {
        let _alone = self.alone.lock().await;
        if !leave_out.is_empty() {
            let text = self.text().map_err(Error::Problem)?.unwrap_or_default();
            let setup = read(&text, &self.place.home)
                .map_err(|mistakes| Error::Problem(Problem::Mistakes(mistakes)))?;
            let edits: Vec<Edit> = leave_out
                .iter()
                .flat_map(|name| {
                    let sync = setup.syncs.get(name).map(|sync| (Kind::Sync, &sync.not_on));
                    let repository = setup.repositories.get(name);
                    let repository = repository.map(|repo| (Kind::Repository, &repo.not_on));
                    [sync, repository]
                        .into_iter()
                        .flatten()
                        .map(|(kind, not_on)| {
                            let mut not_on = not_on.clone();
                            not_on.push(self.place.computer.clone());
                            Edit::Set(kind, name.clone(), "not_on", Some(Value::List(not_on)))
                        })
                })
                .collect();
            let text = self.changed(&text, &edits)?;
            self.write(&text)?;
        }
        Ok(self
            .follow_alone(core, true, true)
            .await?
            .unwrap_or_default())
    }

    /// What lines put into an entry would make of it ([`line_typed`]).
    /// Nothing is changed.
    ///
    /// # Errors
    ///
    /// The [`Problem`] with the file as it is.
    pub fn would_put(
        &self,
        kind: Kind,
        name: &str,
        lines: &[(String, Option<Value>)],
    ) -> Result<Entry, Error> {
        Ok(self.put_into(kind, name, lines)?.0)
    }

    fn put_into(
        &self,
        kind: Kind,
        name: &str,
        lines: &[(String, Option<Value>)],
    ) -> Result<(Entry, String), Error> {
        let text = self.text().map_err(Error::Problem)?.unwrap_or_default();
        let home = &self.place.home;
        let new = !read(&text, home).is_ok_and(|setup| setup.has(kind, name));
        let put =
            write::put(&text, kind, name, lines, home).map_err(|error| self.not_written(error))?;
        let mistakes = read(&put.text, home).err().unwrap_or_default();
        let entry = Entry {
            new,
            lines: put.lines,
            mistakes,
        };
        Ok((entry, put.text))
    }

    /// Takes an entry out of the file that was never set up in the core,
    /// because it still waits. Whether there was such a one.
    ///
    /// # Errors
    ///
    /// When another entry still uses it, or the file cannot be written.
    pub async fn take_out(&self, core: &Core, kind: Kind, name: &str) -> Result<bool, Error> {
        let waits = |held: &Held| held.kind == kind && held.name == name;
        if !self.held().iter().any(waits) {
            return Ok(false);
        }
        let _alone = self.alone.lock().await;
        // What was written there meanwhile is used first.
        self.follow_alone(core, false, false).await?;
        let text = self.text().map_err(Error::Problem)?.unwrap_or_default();
        if !read(&text, &self.place.home).is_ok_and(|setup| setup.has(kind, name)) {
            return Ok(false);
        }
        let text = self.changed(&text, &[Edit::Remove(kind, name.to_owned())])?;
        self.write(&text)?;
        // The last entry of a file may go by a command.
        let mut state = State::load(&self.place.data_dir);
        state.applied = Some(text);
        state.held.retain(|held| !waits(held));
        state.save(&self.place.data_dir)?;
        self.follow_alone(core, true, false).await?;
        Ok(true)
    }

    /// Puts lines into an entry, which is made when it is not there, and
    /// writes the file if it is right then. Using it is [`Keeper::apply`].
    ///
    /// # Errors
    ///
    /// The [`Problem`] with the file as it is, one that this computer has
    /// not used yet included; and when the file cannot be written.
    pub async fn put(
        &self,
        core: &Core,
        kind: Kind,
        name: &str,
        lines: &[(String, Option<Value>)],
    ) -> Result<Entry, Error> {
        let _alone = self.alone.lock().await;
        match self.follow_alone(core, false, false).await {
            Ok(_) => {}
            Err(Error::Problem(Problem::Missing | Problem::Empty)) => self.write_last_good()?,
            Err(error) => return Err(error),
        }
        let (entry, text) = self.put_into(kind, name, lines)?;
        if entry.mistakes.is_empty() {
            self.write(&text)?;
        }
        Ok(entry)
    }

    async fn follow_alone(
        &self,
        core: &Core,
        again: bool,
        new_too: bool,
    ) -> Result<Option<Report>, Error> {
        let mut state = State::load(&self.place.data_dir);
        let mut on_disk = file::load(&self.place.file);
        if self.compare(&on_disk, &state) != Standing::Same {
            on_disk = self.settled().await;
        }
        let setup = match self.compare(&on_disk, &state) {
            Standing::Nothing => return Ok(None),
            Standing::Same if !again || state.held.is_empty() => return Ok(None),
            Standing::Wrong(Problem::New) if new_too => None,
            Standing::Wrong(problem) => return Err(Error::Problem(problem)),
            Standing::Changed(setup) => Some(*setup),
            Standing::Same => None,
        };
        let OnDisk::Text(text) = on_disk else {
            return Ok(None);
        };
        let setup = match setup {
            Some(setup) => setup,
            None => read(&text, &self.place.home)
                .map_err(|mistakes| Error::Problem(Problem::Mistakes(mistakes)))?,
        };
        made::give_names(core).await?;
        let before = state
            .applied
            .as_ref()
            .and_then(|text| read(text, &self.place.home).ok());
        state.begun = true;
        state.save(&self.place.data_dir)?;
        let mut making = Making {
            core,
            file: &setup,
            before: before.as_ref(),
            state: &mut state,
            home: &self.place.home,
            computer: &self.place.computer,
            report: Report::default(),
        };
        let result = making.all().await;
        let report = making.report;
        if let Err(error) = result {
            // What is aside is remembered; the rest is done again.
            state.save(&self.place.data_dir)?;
            return Err(error.into());
        }
        state.applied = Some(text);
        state.begun = false;
        state.held.clone_from(&report.held);
        state.save(&self.place.data_dir)?;
        Ok(Some(report))
    }

    /// Before a command changes the setup in the core: the file is made
    /// true first, so that the command works on what the person wrote.
    /// Nobody else changes the setup until the change is let go of.
    ///
    /// # Errors
    ///
    /// The [`Problem`] with a file that could not be changed after the
    /// command. One that is missing or empty is no problem: it is written
    /// again from the last good one.
    pub async fn begin(self: &Arc<Self>, core: &Core) -> Result<Change, Error> {
        let alone = Arc::clone(&self.alone).lock_owned().await;
        let mut notes = Vec::new();
        match self.follow_alone(core, false, false).await {
            Ok(_) => {}
            Err(Error::Problem(Problem::Missing | Problem::Empty)) => {
                self.write_last_good()?;
                notes.push(
                    "the setup file was gone or empty: it was written again from the last good one"
                        .to_owned(),
                );
            }
            Err(error) => return Err(error),
        }
        notes.extend(made::give_names(core).await?);
        let made = Made::look(core).await?;
        let (before, ids) = made.setup(&State::load(&self.place.data_dir));
        Ok(Change {
            keeper: Arc::clone(self),
            _alone: alone,
            had: made.had(),
            before,
            ids,
            notes,
        })
    }

    /// Writes the last good setup again. What is there is kept beside it.
    ///
    /// # Errors
    ///
    /// When there is no last good one, or the file cannot be written.
    pub async fn restore(&self) -> Result<(), Error> {
        let _alone = self.alone.lock().await;
        self.write_last_good()
    }

    fn write_last_good(&self) -> Result<(), Error> {
        let Some(text) = State::load(&self.place.data_dir).applied else {
            return Err(Error::Words(
                "no setup file has been used on this computer yet".to_owned(),
            ));
        };
        self.write(&text)
    }

    /// Writes the file, and keeps the one before beside it.
    fn write(&self, text: &str) -> Result<(), Error> {
        let path = &self.place.file;
        if let Ok(before) = std::fs::read(path)
            && before != text.as_bytes()
            && !before.is_empty()
        {
            let mut beside = path.clone().into_os_string();
            beside.push(".before");
            // Not a reason to leave the change undone. Not text, or not to
            // be read: then there is nothing to go back to.
            if let Ok(before) = String::from_utf8(before) {
                let _ = file::replace(Path::new(&beside), &before);
            }
        }
        Ok(file::replace(&file::behind_links(path), text)?)
    }

    fn changed(&self, text: &str, edits: &[Edit]) -> Result<String, Error> {
        write::change(text, edits, &self.place.home).map_err(|error| self.not_written(error))
    }

    fn not_written(&self, error: NotWritten) -> Error {
        match error {
            NotWritten::Mistakes(mistakes) => Error::Problem(Problem::Mistakes(mistakes)),
            NotWritten::Unclear => Error::Words(format!(
                "the setup file could not be changed without changing what else it says. Another \
                 entry may still use this one: look in {}",
                self.place.file.display()
            )),
        }
    }
}

impl Change {
    /// Whether the file can do without an entry: another one may still name
    /// it, one that waits or is for another computer. Asked before it is
    /// removed from the core, which itself refuses for what it has.
    ///
    /// # Errors
    ///
    /// Says what still uses it.
    pub fn may_remove(&self, kind: Kind, name: &str) -> Result<(), Error> {
        let Ok(Some(text)) = self.keeper.text() else {
            return Ok(());
        };
        let home = &self.keeper.place.home;
        let Ok(setup) = read(&text, home) else {
            return Ok(());
        };
        let names = |place: &Place| matches!(place, Place::In { name: used, .. } if used == name);
        let user = setup
            .syncs
            .iter()
            .filter(|(name, sync)| {
                let core_has = self.before.syncs.get(*name);
                !core_has.is_some_and(|sync| sync.folders.iter().any(names))
                    && sync.folders.iter().any(names)
            })
            .map(|(name, _)| (Kind::Sync, name))
            .chain(
                setup
                    .vaults
                    .iter()
                    .filter(|(name, vault)| {
                        let core_has = self.before.vaults.get(*name);
                        !core_has.is_some_and(|vault| names(&vault.within)) && names(&vault.within)
                    })
                    .map(|(name, _)| (Kind::Vault, name)),
            )
            .chain(
                setup
                    .locations
                    .iter()
                    .filter(|(name, place)| {
                        !self.before.locations.get(*name).is_some_and(names) && names(place)
                    })
                    .map(|(name, _)| (Kind::Location, name)),
            )
            .chain(
                setup
                    .repositories
                    .iter()
                    .filter(|(_, repository)| names(&repository.folder))
                    .map(|(name, _)| (Kind::Repository, name)),
            )
            .next();
        match user {
            Some((used_by, user))
                if matches!(kind, Kind::Connection | Kind::Location | Kind::Vault) =>
            {
                let line = setup.lines.get(&(used_by, user.clone())).unwrap_or(&0);
                Err(Error::Words(format!(
                    "the {} \"{user}\" in the setup file (line {line}) still uses \"{name}\"",
                    used_by.word()
                )))
            }
            _ => Ok(()),
        }
    }

    /// Whether a command may have a sync or a repository run here. The file may say that
    /// it is for other computers.
    ///
    /// # Errors
    ///
    /// Says where the file says so.
    pub fn may_enable(&self, kind: Kind, name: &str) -> Result<(), Error> {
        let place = &self.keeper.place;
        let Ok(Some(text)) = self.keeper.text() else {
            return Ok(());
        };
        let Ok(setup) = read(&text, &place.home) else {
            return Ok(());
        };
        if !setup.is_elsewhere(kind, name, &place.computer) {
            return Ok(());
        }
        let line = setup.lines.get(&(kind, name.to_owned())).unwrap_or(&0);
        Err(Error::Words(format!(
            "the setup file says that \"{name}\" (line {line}) does not run on this computer, \
             \"{}\". To run it here, change its 'computers' or 'not_on' line",
            place.computer
        )))
    }

    /// Writes into the file what the command changed in the core, and
    /// nothing else.
    ///
    /// # Errors
    ///
    /// When the file cannot be written. The command's change stays.
    pub async fn record(self, core: &Core) -> Result<(), Error> {
        let keeper = &self.keeper;
        let home = &keeper.place.home;
        let data_dir = &keeper.place.data_dir;
        let mut state = State::load(data_dir);
        let made = Made::look(core).await?;
        let there: Vec<(Kind, i64)> = made
            .all()
            .iter()
            .map(|(kind, id, _)| (*kind, *id))
            .collect();
        state.aside.retain(|aside| there.contains(aside));
        // Switched on by the command: it is meant again, with what it uses.
        made.take_back(&mut state);
        let (mut after, ids) = made.setup(&state);
        // What a backup said of a sync that had to wait for its folders.
        state.limits.retain(|name, (computers, not_on)| {
            let Some(sync) = after.syncs.get_mut(name) else {
                // Unless somebody has removed it.
                return made
                    .all()
                    .iter()
                    .any(|(kind, _, has)| *kind == Kind::Sync && *has == name.as_str());
            };
            if !self.before.syncs.contains_key(name) {
                sync.computers.clone_from(computers);
                sync.not_on.clone_from(not_on);
            }
            false
        });
        let renamed: BTreeMap<(Kind, String), String> = ids
            .iter()
            .filter_map(|((kind, name), id)| {
                let (_, old) = self
                    .ids
                    .iter()
                    .find(|((of, _), old)| of == kind && *old == id)
                    .map(|((of, old), _)| (of, old))?;
                (old != name).then(|| ((*kind, name.clone()), old.clone()))
            })
            .collect();
        let edits = write::difference(&self.before, &after, &renamed, home);

        // Somebody may write the file at this moment too: then the change
        // is made to what they wrote.
        for _ in 0..5 {
            let text = keeper.text().map_err(Error::Problem)?.unwrap_or_default();
            let in_file = read(&text, home)
                .map_err(|mistakes| Error::Problem(Problem::Mistakes(mistakes)))?;
            let edits = fitting(&edits, &in_file, &after, home);
            if edits.is_empty() {
                break;
            }
            let new = keeper.changed(&text, &edits)?;
            if keeper.text().map_err(Error::Problem)?.unwrap_or_default() != text {
                continue;
            }
            keeper.write(&new)?;
            // What somebody wrote meanwhile is not made true by this.
            if state
                .applied
                .as_ref()
                .is_none_or(|applied| *applied == text)
            {
                state.applied = Some(new);
            }
            break;
        }
        // What the command has put in place waits no longer.
        state
            .held
            .retain(|held| !after.has(held.kind, &held.name) || held.kind == Kind::Vault);
        state.save(data_dir)?;
        Ok(())
    }
}

/// The edits as they fit the file that is there: an entry it has is changed
/// and not added, one it lacks is added whole. Entries of the core that the
/// file never had are added too.
fn fitting(edits: &[Edit], in_file: &Setup, after: &Setup, home: &Home) -> Vec<Edit> {
    let mut fit = Vec::new();
    let mut there: Vec<(Kind, String)> = Kind::ALL
        .iter()
        .flat_map(|kind| {
            in_file
                .names(*kind)
                .into_iter()
                .map(|name| (*kind, name.clone()))
        })
        .collect();
    let mut new = Vec::new();
    for edit in edits {
        match edit {
            Edit::Add(kind, name, lines) if in_file.has(*kind, name) => {
                let old = in_file.settings(*kind, name, home);
                for line in lines {
                    let was = old.iter().find(|was| was.key == line.key);
                    if was.and_then(Setting::written) != line.written() {
                        let value = line.written().cloned();
                        fit.push(Edit::Set(*kind, name.clone(), line.key, value));
                    }
                }
            }
            Edit::Add(kind, name, _) => new.push((*kind, name.clone())),
            Edit::Remove(kind, name) => {
                if in_file.has(*kind, name) {
                    fit.push(edit.clone());
                    there.retain(|(of, has)| of != kind || has != name);
                }
            }
            Edit::Rename(kind, old, name) => {
                if in_file.has(*kind, old) {
                    fit.push(edit.clone());
                    there.push((*kind, name.clone()));
                }
            }
            Edit::Set(kind, name, ..) => {
                if there.contains(&(*kind, name.clone())) {
                    fit.push(edit.clone());
                }
            }
        }
    }
    for kind in Kind::ALL {
        for name in after.names(kind) {
            if !there.contains(&(kind, name.clone())) && !new.contains(&(kind, name.clone())) {
                new.push((kind, name.clone()));
            }
        }
    }
    // What others are built on comes first.
    new.sort_by_key(|(kind, _)| *kind);
    fit.extend(new.into_iter().map(|(kind, name)| {
        let lines = after.settings(kind, &name, home);
        Edit::Add(kind, name, lines)
    }));
    fit
}
