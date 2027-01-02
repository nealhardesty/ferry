//! Being told of changes in this computer's folders (SPEC §28.6,
//! ARCHITECTURE §15.5).
//!
//! A folder that can be watched is watched by the system. One that cannot
//! is looked at every few minutes, and what differs is reported the same
//! way. Everything that is told here is a hint: when in doubt it says that
//! anything may have changed, and the run compares.
//!
//! Whether a folder is still the one that is watched (a disk can be pulled
//! out, and another put in) is looked at whenever [`Folders::want`] is
//! called, which the daemon does once a minute. All of it happens on
//! threads of its own, because a disk may take its time to answer.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ferry_ffi::is_internal_path;

use crate::system::{Refused, Watching};

/// How often a folder that cannot be watched is looked at.
pub const LOOK_EVERY: Duration = Duration::from_secs(5 * 60);

/// How long what the system tells is gathered before it is passed on.
const GATHER: Duration = Duration::from_millis(200);

/// More names than this are not passed on one by one. A first run writes
/// many at once, and only by their names is it known that it was the run.
const ONE_BY_ONE: usize = 20_000;

/// A folder to be told about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    /// The location it is told under.
    pub location: i64,
    /// The folder.
    pub folder: PathBuf,
    /// The names in it are those of the location. They are not in a vault's
    /// folder of encrypted files: then only that something changed is told.
    pub by_name: bool,
    /// Changes in it matter. Otherwise only whether it is there.
    pub changes: bool,
}

/// How a folder is kept an eye on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The system says when something changes.
    Watched,
    /// It is there, and nobody asks for its changes.
    There,
    /// It is looked at now and then, and why.
    Looked(Refused, Duration),
    /// It is not there.
    Away,
}

impl How {
    /// What a person should know about it, if anything.
    #[must_use]
    pub fn words(self) -> Option<String> {
        match self {
            Self::Watched | Self::There => None,
            Self::Looked(why, every) => Some(format!(
                "Checked every {} minutes: {}.",
                every.as_secs().div_ceil(60),
                why.words()
            )),
            Self::Away => Some("The folder is not there: its disk may not be plugged in.".into()),
        }
    }
}

/// How each folder is kept an eye on, by its location. Shared with whoever
/// shows it.
pub type Known = Arc<Mutex<BTreeMap<i64, How>>>;

fn away_in(known: &BTreeMap<i64, How>) -> BTreeSet<i64> {
    known
        .iter()
        .filter(|(_, how)| **how == How::Away)
        .map(|(location, _)| *location)
        .collect()
}

/// Whom changes are told.
pub trait Tell: Send + Sync + 'static {
    /// These paths changed in a location, or with none named anything may
    /// have.
    fn changed(&self, location: i64, paths: Option<Vec<String>>);
    /// These folders are not there, and all others are. Told when it
    /// changes.
    fn away(&self, locations: BTreeSet<i64>);
    /// Another folder is in the place of one: a disk went, and the empty
    /// folder it was in is seen, or it is back.
    fn exchanged(&self, location: i64);
}

/// The folders that are kept an eye on, until this is dropped.
pub struct Folders {
    ask: Sender<Vec<Wanted>>,
    over: Arc<Gathered>,
}

/// What the system told and nobody has been told yet.
#[derive(Default)]
struct Gathered {
    inner: Mutex<Told>,
    more: Condvar,
}

#[derive(Default)]
struct Told {
    /// The watched folders, by the name the system calls them.
    folders: Vec<(i64, PathBuf, bool)>,
    changed: BTreeMap<i64, Option<BTreeSet<String>>>,
    /// Folders below which the system can watch nothing more.
    full: Vec<PathBuf>,
    over: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Something the system told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// These changed.
    Paths(Vec<PathBuf>),
    /// It lost count: anything may have changed.
    Anything,
    /// It can watch no more folders, and did not watch these.
    Full(Vec<PathBuf>),
}

/// Takes in what the system tells. Called on the system's own thread, and
/// so quick, and with a bound on what it keeps.
pub type Listener = Box<dyn Fn(News) + Send + Sync>;

impl Gathered {
    fn take_in(&self, news: News) {
        let mut told = lock(&self.inner);
        let Told {
            folders,
            changed,
            full,
            ..
        } = &mut *told;
        let paths = match news {
            News::Paths(paths) => paths,
            News::Anything => {
                changed.extend(folders.iter().map(|(location, ..)| (*location, None)));
                drop(told);
                self.more.notify_one();
                return;
            }
            News::Full(paths) => {
                full.extend(paths.iter().cloned());
                paths
            }
        };
        for path in &paths {
            for (location, folder, by_name) in folders.iter() {
                let Ok(inside) = path.strip_prefix(folder) else {
                    continue;
                };
                let names = changed
                    .entry(*location)
                    .or_insert_with(|| Some(BTreeSet::new()));
                match inside.to_str() {
                    Some(inside) if is_internal_path(inside) => {}
                    Some(inside) if !inside.is_empty() && *by_name => {
                        if let Some(some) = names {
                            if some.len() < ONE_BY_ONE {
                                some.insert(inside.to_owned());
                            } else {
                                *names = None;
                            }
                        }
                    }
                    // The folder itself, or a name that is not text.
                    _ => *names = None,
                }
            }
        }
        changed.retain(|_, names| names.as_ref().is_none_or(|names| !names.is_empty()));
        if !changed.is_empty() {
            drop(told);
            self.more.notify_one();
        }
    }

    /// Passes on what was gathered, until it is over.
    fn pass_on(&self, tell: &dyn Tell) {
        loop {
            let mut told = lock(&self.inner);
            while told.changed.is_empty() && !told.over {
                told = self.more.wait(told).unwrap_or_else(PoisonError::into_inner);
            }
            if told.over {
                return;
            }
            drop(told);
            std::thread::sleep(GATHER);
            let changed = std::mem::take(&mut lock(&self.inner).changed);
            for (location, paths) in changed {
                tell.changed(location, paths.map(|paths| paths.into_iter().collect()));
            }
        }
    }
}

impl Folders {
    /// Begins with nothing to watch. `make` makes the system's watcher,
    /// which tells the listener it is given; `every` is how often a folder
    /// is looked at that it cannot watch.
    ///
    /// # Errors
    ///
    /// When no thread can be started.
    pub fn start(
        make: impl FnOnce(Listener) -> Box<dyn Watching> + Send + 'static,
        tell: Arc<dyn Tell>,
        known: Known,
        every: Duration,
    ) -> std::io::Result<Self> {
        let over = Arc::new(Gathered::default());
        let (ask, asks) = channel();
        std::thread::Builder::new()
            .name("folder-news".to_owned())
            .spawn({
                let (over, tell) = (Arc::clone(&over), Arc::clone(&tell));
                move || over.pass_on(tell.as_ref())
            })?;
        std::thread::Builder::new()
            .name("folders".to_owned())
            .spawn({
                let over = Arc::clone(&over);
                move || {
                    let listener = Arc::clone(&over);
                    let system = make(Box::new(move |news| listener.take_in(news)));
                    Keeping {
                        system,
                        tell,
                        known,
                        every,
                        gathered: over,
                        kept: BTreeMap::new(),
                    }
                    .keep(&asks);
                }
            })?;
        Ok(Self { ask, over })
    }

    /// The folders to keep an eye on from now on. Each is looked at again:
    /// whether it is there, and still the same.
    pub fn want(&self, wanted: Vec<Wanted>) {
        let _ = self.ask.send(wanted);
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        lock(&self.over.inner).over = true;
        self.over.more.notify_one();
    }
}

/// A folder that is kept an eye on.
struct Kept {
    wanted: Wanted,
    how: How,
    /// As the system calls it, without links.
    real: PathBuf,
    /// Which folder it is: another disk may come to the same place.
    which: (u64, u64),
    /// Ends the thread that looks at it, when dropped.
    _looking: Option<Sender<()>>,
}

struct Keeping {
    system: Box<dyn Watching>,
    tell: Arc<dyn Tell>,
    known: Known,
    every: Duration,
    gathered: Arc<Gathered>,
    kept: BTreeMap<i64, Kept>,
}

/// The folder behind a path, when it is there.
fn find(folder: &Path) -> Option<(PathBuf, (u64, u64))> {
    let real = std::fs::canonicalize(folder).ok()?;
    let found = std::fs::metadata(&real).ok()?;
    found.is_dir().then(|| (real, (found.dev(), found.ino())))
}

impl Keeping {
    fn keep(mut self, asks: &Receiver<Vec<Wanted>>) {
        while let Ok(mut wanted) = asks.recv() {
            // Only the newest counts.
            while let Ok(newer) = asks.try_recv() {
                wanted = newer;
            }
            self.look(wanted);
        }
    }

    fn look(&mut self, wanted: Vec<Wanted>) {
        // Where the system had no room for what is below, all of the folder
        // is looked at instead.
        let full = std::mem::take(&mut lock(&self.gathered.inner).full);
        let wanted: BTreeMap<i64, Wanted> = wanted
            .into_iter()
            .map(|wanted| (wanted.location, wanted))
            .collect();
        let mut let_go = Vec::new();
        let (mut anew, mut exchanged) = (Vec::new(), Vec::new());
        let mut before = std::mem::take(&mut self.kept);
        for (location, wanted) in wanted {
            let was = before.remove(&location);
            let was_away = was.as_ref().is_some_and(|was| was.how == How::Away);
            let mut refused = false;
            let found = match was {
                Some(was) if was.wanted == wanted => match was.how {
                    // Its own thread looks, and a drive that hangs is not
                    // asked here.
                    How::Looked(..) => {
                        self.kept.insert(location, was);
                        continue;
                    }
                    How::Watched | How::There | How::Away => {
                        let found = find(&wanted.folder);
                        refused = full.iter().any(|path| path.starts_with(&was.real));
                        let same = match &found {
                            Some((real, which)) => {
                                !was_away && was.real == *real && was.which == *which
                            }
                            None => was_away,
                        };
                        if same && !refused {
                            self.kept.insert(location, was);
                            continue;
                        }
                        if was.how == How::Watched {
                            let_go.push(was.real);
                        }
                        if !was_away && found.as_ref().is_some_and(|found| found.1 != was.which) {
                            exchanged.push(location);
                        }
                        found
                    }
                },
                was => {
                    let_go.extend(
                        was.filter(|was| was.how == How::Watched)
                            .map(|was| was.real),
                    );
                    find(&wanted.folder)
                }
            };
            if wanted.changes {
                anew.push(location);
            }
            self.take_up(wanted, found, refused);
        }
        let_go.extend(
            before
                .into_values()
                .filter(|was| was.how == How::Watched)
                .map(|was| was.real),
        );
        self.let_go(&let_go);
        let mut told = lock(&self.gathered.inner);
        told.folders = self
            .kept
            .values()
            .filter(|kept| kept.how == How::Watched)
            .map(|kept| (kept.wanted.location, kept.real.clone(), kept.wanted.by_name))
            .collect();
        drop(told);
        let mut known = lock(&self.known);
        let before = std::mem::take(&mut *known);
        *known = self
            .kept
            .iter()
            .map(|(location, kept)| {
                // A thread of its own knows better.
                let how = match (kept.how, before.get(location)) {
                    (How::Looked(..), Some(How::Away)) if !anew.contains(location) => How::Away,
                    (how, _) => how,
                };
                (*location, how)
            })
            .collect();
        let (was, is) = (away_in(&before), away_in(&known));
        drop(known);
        // Only now, when nothing that happens from here on is missed.
        if was != is {
            self.tell.away(is);
        }
        for location in exchanged {
            self.tell.exchanged(location);
        }
        for location in anew {
            // It was not watched until now, or another one was.
            self.tell.changed(location, None);
        }
    }

    /// Stops watching folders that nobody wants any more. Whatever is still
    /// wanted there or around it is watched anew: the system lets go of all
    /// that is below a folder.
    fn let_go(&mut self, folders: &[PathBuf]) {
        let wanted = |folder: &PathBuf, kept: &BTreeMap<i64, Kept>| {
            kept.values()
                .any(|kept| kept.how == How::Watched && kept.real == *folder)
        };
        for folder in folders {
            if wanted(folder, &self.kept) {
                continue;
            }
            self.system.unwatch(folder);
            for kept in self.kept.values() {
                let near = kept.real.starts_with(folder) || folder.starts_with(&kept.real);
                if kept.how == How::Watched && near {
                    let _ = self.system.watch(&kept.real);
                }
            }
        }
    }

    fn take_up(&mut self, wanted: Wanted, found: Option<(PathBuf, (u64, u64))>, full: bool) {
        let location = wanted.location;
        let Some((real, which)) = found else {
            self.kept.insert(
                location,
                Kept {
                    real: wanted.folder.clone(),
                    wanted,
                    how: How::Away,
                    which: (0, 0),
                    _looking: None,
                },
            );
            return;
        };
        if !wanted.changes {
            let kept = Kept {
                wanted,
                how: How::There,
                real,
                which,
                _looking: None,
            };
            self.kept.insert(location, kept);
            return;
        }
        let refused = if full {
            Some(Refused::Full)
        } else {
            self.system
                .refuses(&real)
                .or_else(|| self.system.watch(&real).err())
        };
        let (how, looking) = match refused {
            None => (How::Watched, None),
            Some(why) => {
                // Part of it may have been watched before there was no room.
                self.system.unwatch(&real);
                let how = How::Looked(why, self.every);
                (how, self.look_now_and_then(&wanted, &real, how))
            }
        };
        self.kept.insert(
            location,
            Kept {
                wanted,
                how,
                real,
                which,
                _looking: looking,
            },
        );
    }

    /// A thread for one folder: a network drive that hangs holds up no other.
    fn look_now_and_then(&self, wanted: &Wanted, real: &Path, how: How) -> Option<Sender<()>> {
        let (stop, stopped) = channel::<()>();
        let (tell, known, every) = (Arc::clone(&self.tell), Arc::clone(&self.known), self.every);
        let (location, by_name) = (wanted.location, wanted.by_name);
        let real = real.to_owned();
        std::thread::Builder::new()
            .name("folder-look".to_owned())
            .spawn(move || {
                let which = || find(&real).map(|(_, which)| which);
                let (mut before, mut was) = (seen_in(&real), which());
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(every) {
                    let (now, is) = (seen_in(&real), which());
                    if let (Some(was), Some(is)) = (was, is)
                        && was != is
                    {
                        tell.exchanged(location);
                    }
                    let changed = match (&before, &now) {
                        (Some(before), Some(now)) => differs(before, now),
                        (None, None) => Some(Vec::new()),
                        // It came, or it went.
                        _ => None,
                    };
                    if before.is_none() != now.is_none() {
                        let how = if now.is_some() { how } else { How::Away };
                        let mut known = lock(&known);
                        known.insert(location, how);
                        let away = away_in(&known);
                        drop(known);
                        tell.away(away);
                    }
                    if changed.as_ref().is_none_or(|paths| !paths.is_empty()) {
                        tell.changed(location, changed.filter(|_| by_name));
                    }
                    (before, was) = (now, is);
                }
            })
            .ok()
            .map(|_| stop)
    }
}

/// What is in a folder: of each path its size and time, as one number, and
/// of a folder in it nothing but that it is there.
type Seen = HashMap<String, u64>;

/// `None` when the folder itself cannot be read.
fn seen_in(folder: &Path) -> Option<Seen> {
    let mut seen = Seen::new();
    let mut folders = vec![(String::new(), std::fs::read_dir(folder).ok()?)];
    while let Some((at, entries)) = folders.pop() {
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            // Of the entry itself: a link is not followed.
            let (false, Ok(found)) = (is_internal_path(&name), entry.metadata()) else {
                continue;
            };
            let path = if at.is_empty() {
                name
            } else {
                format!("{at}/{name}")
            };
            let what = if found.is_dir() {
                0
            } else {
                let mut hasher = DefaultHasher::new();
                (found.len(), found.mtime(), found.mtime_nsec()).hash(&mut hasher);
                hasher.finish()
            };
            if found.is_dir()
                && let Ok(entries) = std::fs::read_dir(entry.path())
            {
                folders.push((path.clone(), entries));
            }
            seen.insert(path, what);
        }
    }
    Some(seen)
}

/// The paths that are new, gone or changed. `None`: too many to name.
fn differs(before: &Seen, now: &Seen) -> Option<Vec<String>> {
    let new = now
        .iter()
        .filter(|(path, what)| before.get(*path) != Some(what));
    let gone = before.iter().filter(|(path, _)| !now.contains_key(*path));
    let paths: Vec<String> = new
        .chain(gone)
        .map(|(path, _)| path.clone())
        .take(ONE_BY_ONE + 1)
        .collect();
    (paths.len() <= ONE_BY_ONE).then_some(paths)
}

#[cfg(test)]
mod tests;
