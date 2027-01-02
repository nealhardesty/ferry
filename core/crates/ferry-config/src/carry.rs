//! What a backup takes from one computer's setup file to another's (SPEC
//! §13, SPEC §28.4).
//!
//! The backup itself has what the core has. The file says more: a sync that
//! is for other computers, one that waits for something, the computers each
//! is for, every time at which a repository syncs, and folders by `~`. This
//! brings that over, and changes no entry that is there already, except for
//! the computers of a sync that the same backup has just brought.

use std::collections::BTreeMap;
use std::path::Path;

use ferry_ffi::{Core, LocationKind, SyncTrigger};

use crate::file::State;
use crate::made::{self, Made};
use crate::place::{Home, Place};
use crate::setup::{Kind, Setup, Value};
use crate::write::Edit;
use crate::{Change, Error, Keeper, Problem, Report, read};

/// The setup file that came with a backup.
#[derive(Debug, Clone, Default)]
pub struct Carried(Setup);

/// Entries of a carried file, and what each is called here.
pub type Names = BTreeMap<(Kind, String), String>;

/// What bringing entries over came to.
#[derive(Debug, Clone, Default)]
pub struct Added {
    /// What came into the file, by the names it has there.
    pub added: Vec<(Kind, String)>,
    /// What could not, by its name in the carried file, and why.
    pub left: Vec<(Kind, String, String)>,
    /// What using the file then did, and what waits.
    pub report: Report,
}

/// The name of an entry that a folder is in.
fn root(place: &Place) -> Option<&str> {
    match place {
        Place::In { name, .. } => Some(name),
        Place::Here(_) => None,
    }
}

const PLACES: [Kind; 3] = [Kind::Connection, Kind::Location, Kind::Vault];

impl Setup {
    fn places_of(&self, kind: Kind, name: &str) -> Vec<&Place> {
        match kind {
            Kind::Connection => Vec::new(),
            Kind::Location => self.locations.get(name).into_iter().collect(),
            Kind::Vault => self
                .vaults
                .get(name)
                .map(|v| &v.within)
                .into_iter()
                .collect(),
            Kind::Sync => self
                .syncs
                .get(name)
                .iter()
                .flat_map(|s| &s.folders)
                .collect(),
            Kind::Repository => self
                .repositories
                .get(name)
                .map(|repository| &repository.folder)
                .into_iter()
                .collect(),
        }
    }

    /// Whether an entry of this kind could not have this name, because
    /// another one has it.
    fn is_taken(&self, kind: Kind, name: &str) -> bool {
        if PLACES.contains(&kind) {
            PLACES.iter().any(|kind| self.has(*kind, name))
        } else {
            self.has(kind, name)
        }
    }
}

impl Carried {
    /// Reads the text of a carried file. `~` in it is the home folder here.
    ///
    /// # Errors
    ///
    /// Says what this version of Ferry cannot read in it.
    pub fn read(text: &str, home: &Home) -> Result<Self, String> {
        match read(text, home) {
            Ok(setup) => Ok(Self(setup)),
            Err(mistakes) => Err(mistakes
                .first()
                .map(ToString::to_string)
                .unwrap_or_default()),
        }
    }

    /// Everything in it.
    #[must_use]
    pub const fn setup(&self) -> &Setup {
        &self.0
    }

    /// The entries that one is built on: its connection, its vault and
    /// named locations.
    #[must_use]
    pub fn needs(&self, kind: Kind, name: &str) -> Vec<(Kind, String)> {
        let mut needs = Vec::new();
        for root in self.0.places_of(kind, name).into_iter().filter_map(root) {
            for kind in PLACES {
                let need = (kind, root.to_owned());
                if self.0.has(kind, root) && !needs.contains(&need) {
                    needs.push(need);
                }
            }
        }
        needs
    }

    /// Whether a setup has an entry that says the same, on or off: then there
    /// is nothing to bring over.
    #[must_use]
    pub fn is_in(&self, setup: &Setup, kind: Kind, name: &str, home: &Home) -> bool {
        same(&self.0, setup, kind, name, home)
    }

    /// Where the folder of a location would be on this computer. A location
    /// without a name of its own is called by its folder.
    #[must_use]
    pub fn folder_of(&self, location: &str, home: &Home) -> Option<String> {
        let place = match self.0.locations.get(location) {
            Some(place) => place.clone(),
            None if location.starts_with(['/', '~']) => {
                Place::read(location, home, &std::collections::BTreeSet::new()).ok()?
            }
            None => return None,
        };
        match place {
            Place::Here(path) => Some(path),
            Place::In { .. } => None,
        }
    }
}

/// Whether both have an entry that says the same. Whether it is on, and
/// when a repository syncs, is nothing that makes it another one.
fn same(one: &Setup, other: &Setup, kind: Kind, name: &str, home: &Home) -> bool {
    let lines = |setup: &Setup| {
        let mut lines = setup.settings(kind, name, home);
        lines.retain(|line| {
            line.key != "enabled" && (kind != Kind::Repository || line.key != "when")
        });
        lines
    };
    one.has(kind, name) && other.has(kind, name) && lines(one) == lines(other)
}

/// A name that nothing in the file has yet.
fn free(setup: &Setup, kind: Kind, name: &str) -> String {
    let mut wanted = name.to_owned();
    let mut number = 2;
    while setup.is_taken(kind, &wanted) {
        wanted = format!("{name} ({number})");
        number += 1;
    }
    wanted
}

/// Puts one entry of `from` into `into` under another name, with its folders
/// where `names` says they are. A sync is off and a repository that is here
/// already syncs when somebody says so: nothing that came with a backup
/// begins by itself.
fn take(
    from: &Setup,
    into: &mut Setup,
    kind: Kind,
    name: &str,
    called: &str,
    names: &BTreeMap<String, String>,
) -> Result<(), String> {
    let moved = |place: &Place| match place {
        Place::Here(_) => Ok(place.clone()),
        Place::In { name, path } => match names.get(name) {
            Some(name) => Ok(Place::In {
                name: name.clone(),
                path: path.clone(),
            }),
            None => Err(format!(
                "it needs \"{name}\", which is not here yet, or whose folder was not picked. Import \
                 it again after that"
            )),
        },
    };
    let called = called.to_owned();
    match kind {
        Kind::Connection => {
            if let Some(connection) = from.connections.get(name) {
                into.connections.insert(called, connection.clone());
            }
        }
        Kind::Location => {
            if let Some(place) = from.locations.get(name) {
                into.locations.insert(called, moved(place)?);
            }
        }
        Kind::Vault => {
            if let Some(vault) = from.vaults.get(name) {
                let mut vault = vault.clone();
                vault.within = moved(&vault.within)?;
                into.vaults.insert(called, vault);
            }
        }
        Kind::Sync => {
            if let Some(sync) = from.syncs.get(name) {
                let mut sync = sync.clone();
                sync.folders = sync.folders.iter().map(moved).collect::<Result<_, _>>()?;
                sync.enabled = false;
                into.syncs.insert(called, sync);
            }
        }
        Kind::Repository => {
            if let Some(repository) = from.repositories.get(name) {
                let mut repository = repository.clone();
                repository.folder = moved(&repository.folder)?;
                if matches!(&repository.folder, Place::Here(path) if Path::new(path).join(".git").exists())
                {
                    repository.when = vec![SyncTrigger::Manual];
                }
                into.repositories.insert(called, repository);
            }
        }
    }
    Ok(())
}

impl Keeper {
    /// The setup that is used, as a file to take along: what
    /// [`Carried::read`] reads. The person's comments stay here, since one
    /// may say anything. Nothing when there is no setup file.
    ///
    /// # Errors
    ///
    /// When it cannot be written down, which would be a mistake of Ferry's.
    pub fn to_carry(&self) -> Result<Option<String>, Error> {
        let Some(setup) = self.used().filter(|setup| !setup.is_empty()) else {
            return Ok(None);
        };
        let home = &self.place().home;
        let edits: Vec<Edit> = Kind::ALL
            .iter()
            .flat_map(|kind| {
                setup.names(*kind).into_iter().map(|name| {
                    let lines = setup.settings(*kind, name, home);
                    Edit::Add(*kind, name.clone(), lines)
                })
            })
            .collect();
        self.changed("", &edits).map(Some)
    }

    /// Brings entries of a carried file into this one, and uses it.
    /// `wanted` are entries of the carried file. `names` says what the
    /// connections, vaults and locations of it are called here, when they
    /// are here, and the syncs that the backup has just brought: those get
    /// the line that says which computers they are for.
    ///
    /// # Errors
    ///
    /// The [`Problem`] with the file here; and when it cannot be written.
    pub async fn bring(
        &self,
        core: &Core,
        carried: &Carried,
        wanted: &[(Kind, String)],
        names: &Names,
    ) -> Result<Added, Error> {
        let _alone = self.alone.lock().await;
        self.follow_alone(core, false, false).await?;
        let home = &self.place().home;
        let text = self.text().map_err(Error::Problem)?.unwrap_or_default();
        let mut here =
            read(&text, home).map_err(|mistakes| Error::Problem(Problem::Mistakes(mistakes)))?;
        let mut result = Added::default();
        let mut edits = Vec::new();
        let from = carried.setup();

        // One whose folder nobody has picked yet is not in the file.
        let mut roots: BTreeMap<String, String> = names
            .iter()
            .filter(|((kind, _), name)| PLACES.contains(kind) && here.is_taken(*kind, name))
            .map(|((_, old), here)| (old.clone(), here.clone()))
            .collect();
        for kind in Kind::ALL {
            for (_, name) in wanted.iter().filter(|(of, _)| *of == kind) {
                if !from.has(kind, name) {
                    continue;
                }
                let called = free(&here, kind, name);
                let mut alone = Setup::default();
                let taken = take(from, &mut alone, kind, name, name, &roots).and_then(|()| {
                    if same(&here, &alone, kind, name, home) {
                        return Ok(false);
                    }
                    take(from, &mut here, kind, name, &called, &roots).map(|()| true)
                });
                match taken {
                    Err(why) => {
                        result.left.push((kind, name.clone(), why));
                        continue;
                    }
                    Ok(false) => {
                        if PLACES.contains(&kind) {
                            roots.insert(name.clone(), name.clone());
                        }
                        continue;
                    }
                    Ok(true) => {}
                }
                if PLACES.contains(&kind) {
                    roots.insert(name.clone(), called.clone());
                }
                edits.push(Edit::Add(
                    kind,
                    called.clone(),
                    here.settings(kind, &called, home),
                ));
                result.added.push((kind, called));
            }
        }
        let mut later = BTreeMap::new();
        for ((_, old), called) in names.iter().filter(|((kind, _), _)| *kind == Kind::Sync) {
            let Some(was) = from.syncs.get(old) else {
                continue;
            };
            let Some(now) = here.syncs.get(called) else {
                // It is written down once its folders are picked.
                if was.computers.is_some() || !was.not_on.is_empty() {
                    let limits = (was.computers.clone(), was.not_on.clone());
                    later.insert(called.clone(), limits);
                }
                continue;
            };
            let mut set = |key, list: &[String]| {
                let value = Some(Value::List(list.to_vec()));
                edits.push(Edit::Set(Kind::Sync, called.clone(), key, value));
            };
            if let Some(computers) = &was.computers
                && now.computers.is_none()
            {
                set("computers", computers);
            }
            if !was.not_on.is_empty() && now.not_on.is_empty() {
                set("not_on", &was.not_on);
            }
        }
        if !later.is_empty() {
            let mut state = State::load(&self.place().data_dir);
            state.limits.extend(later);
            state.save(&self.place().data_dir)?;
        }
        if !edits.is_empty() {
            let text = self.changed(&text, &edits)?;
            self.write(&text)?;
            // Were there a file that nobody has said yes to, this would have
            // ended above: one that is new is what was just written.
            result.report = self
                .follow_alone(core, true, true)
                .await?
                .unwrap_or_default();
        }
        Ok(result)
    }
}

impl Change {
    /// Gives what a backup has brought names that a file can say, before
    /// [`Change::record`]: a folder without a name of its own is called by
    /// where it is now.
    ///
    /// # Errors
    ///
    /// When the core refuses a name.
    pub async fn name_what_came(&mut self, core: &Core) -> Result<(), Error> {
        let home = &self.keeper.place().home;
        let made = Made::look(core).await?;
        for location in &made.locations {
            if self.had.contains(&location.id) || location.hidden || location.waits_to_be_picked {
                continue;
            }
            let called = match location.kind {
                LocationKind::Device if location.name.starts_with(['/', '~']) => {
                    Place::here(&location.path).write(home)
                }
                LocationKind::Remote => {
                    let path = location.path.trim_matches('/');
                    if !location.name.ends_with(&format!(":{path}")) {
                        continue;
                    }
                    format!("{}:{path}", made.connection_name(location.connection_id))
                }
                _ => continue,
            };
            if called != location.name {
                core.rename_location(location.id, called).await?;
            }
        }
        let said = made::give_names(core).await?;
        self.notes.extend(said);
        Ok(())
    }
}
