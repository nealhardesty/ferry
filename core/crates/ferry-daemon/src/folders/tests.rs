use std::time::Instant;

use super::*;
use crate::system::TheSystem;

const PATIENCE: Duration = Duration::from_secs(20);

/// What was told, for a test to wait for.
#[derive(Default)]
struct Heard {
    all: Mutex<Vec<(i64, Option<Vec<String>>)>>,
    away: Mutex<Vec<Vec<i64>>>,
    exchanged: Mutex<Vec<i64>>,
}

impl Tell for Heard {
    fn changed(&self, location: i64, paths: Option<Vec<String>>) {
        lock(&self.all).push((location, paths));
    }
    fn away(&self, locations: BTreeSet<i64>) {
        lock(&self.away).push(locations.into_iter().collect());
    }
    fn exchanged(&self, location: i64) {
        lock(&self.exchanged).push(location);
    }
}

impl Heard {
    fn until(&self, what: &str, done: impl Fn(&[(i64, Option<Vec<String>>)]) -> bool) {
        let since = Instant::now();
        while !done(&lock(&self.all)) {
            assert!(
                since.elapsed() < PATIENCE,
                "{what}: never, only {:?}",
                lock(&self.all)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn until_anything(&self, location: i64) {
        self.until("anything", |all| all.contains(&(location, None)));
        lock(&self.all).clear();
    }

    fn until_path(&self, location: i64, path: &str) {
        self.until(path, |all| {
            all.iter().any(|(at, paths)| {
                let paths = paths.as_deref().unwrap_or_default();
                *at == location && paths.iter().any(|has| has == path)
            })
        });
    }
}

/// A system that does what a test says.
#[derive(Default)]
struct Pretended {
    listener: Mutex<Option<Listener>>,
    watched: Mutex<Vec<PathBuf>>,
    refuses: Mutex<Option<Refused>>,
}

struct Hand(Arc<Pretended>);

impl Watching for Hand {
    fn refuses(&self, _folder: &Path) -> Option<Refused> {
        *lock(&self.0.refuses)
    }
    fn watch(&mut self, folder: &Path) -> Result<(), Refused> {
        lock(&self.0.watched).push(folder.to_owned());
        Ok(())
    }
    fn unwatch(&mut self, folder: &Path) {
        lock(&self.0.watched).retain(|watched| watched != folder);
    }
}

impl Pretended {
    fn tells(&self, news: News) {
        lock(&self.listener).as_ref().unwrap()(news);
    }
}

struct Bench {
    dir: tempfile::TempDir,
    system: Arc<Pretended>,
    heard: Arc<Heard>,
    known: Known,
    folders: Folders,
}

fn bench() -> Bench {
    let (system, heard) = (Arc::new(Pretended::default()), Arc::new(Heard::default()));
    let (known, hand) = (Known::default(), Arc::clone(&system));
    let make = move |listener| {
        *lock(&hand.listener) = Some(listener);
        Box::new(Hand(hand)) as Box<dyn Watching>
    };
    let tell: Arc<dyn Tell> = Arc::clone(&heard) as _;
    let every = Duration::from_millis(50);
    Bench {
        dir: tempfile::tempdir().unwrap(),
        system,
        heard,
        known: Arc::clone(&known),
        folders: Folders::start(make, tell, known, every).unwrap(),
    }
}

impl Bench {
    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.dir.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::canonicalize(folder).unwrap()
    }

    fn how(&self, location: i64) -> How {
        lock(&self.known)[&location]
    }
}

fn wanted(location: i64, folder: &Path) -> Wanted {
    Wanted {
        location,
        folder: folder.to_owned(),
        by_name: true,
        changes: true,
    }
}

#[test]
fn a_change_is_told_by_name_under_every_location_that_has_it() {
    let bench = bench();
    let (outer, inner) = (bench.folder("outer"), bench.folder("outer/inner"));
    let mut vault = wanted(3, &bench.folder("vault"));
    vault.by_name = false;
    bench
        .folders
        .want(vec![wanted(1, &outer), wanted(2, &inner), vault.clone()]);
    bench.heard.until_anything(3);

    bench.system.tells(News::Paths(vec![
        inner.join("one.txt"),
        outer.join(".DS_Store.x"),
        vault.folder.join("d/AB/file.c9r"),
        bench.dir.path().join("elsewhere"),
    ]));
    bench.heard.until_path(1, "inner/one.txt");
    bench.heard.until_path(2, "one.txt");
    // Its names mean nothing to anybody.
    bench.heard.until_anything(3);

    // Events were lost: everything is looked at.
    bench.system.tells(News::Anything);
    bench.heard.until("all of them", |all| {
        (1..=3).all(|location| all.contains(&(location, None)))
    });
    lock(&bench.heard.all).clear();

    // Very much at once is not named.
    let many = (0..ONE_BY_ONE + 1).map(|number| outer.join(format!("{number}")));
    bench.system.tells(News::Paths(many.collect()));
    bench.heard.until_anything(1);

    // What is no longer wanted is let go of, and what is in it stays.
    bench.folders.want(vec![wanted(2, &inner)]);
    let since = Instant::now();
    while *lock(&bench.system.watched) != [inner.clone()] {
        let mut watched = lock(&bench.system.watched);
        watched.dedup();
        drop(watched);
        assert!(since.elapsed() < PATIENCE);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_disk_that_goes_away_and_comes_back_is_noticed() {
    let bench = bench();
    let disk = bench.folder("disk");
    bench.folders.want(vec![wanted(1, &disk)]);
    bench.heard.until_anything(1);
    assert_eq!(bench.how(1), How::Watched);

    let aside = bench.dir.path().join("aside");
    std::fs::rename(&disk, &aside).unwrap();
    bench.folders.want(vec![wanted(1, &disk)]);
    bench.heard.until_anything(1);
    assert_eq!(bench.how(1), How::Away);
    assert!(lock(&bench.system.watched).is_empty());
    // Still away is no news.
    bench.folders.want(vec![wanted(1, &disk)]);
    std::thread::sleep(Duration::from_millis(100));
    assert!(lock(&bench.heard.all).is_empty());

    std::fs::rename(&aside, &disk).unwrap();
    bench.folders.want(vec![wanted(1, &disk)]);
    bench.heard.until_anything(1);
    assert_eq!(*lock(&bench.heard.away), [vec![1], vec![]]);
    assert_eq!(
        lock(&bench.system.watched).as_slice(),
        std::slice::from_ref(&disk)
    );

    // Another disk in its place: a watch on the first one tells nothing.
    std::fs::rename(&disk, &aside).unwrap();
    std::fs::create_dir(&disk).unwrap();
    assert!(lock(&bench.heard.exchanged).is_empty());
    bench.folders.want(vec![wanted(1, &disk)]);
    bench.heard.until_anything(1);
    assert_eq!(*lock(&bench.heard.exchanged), [1]);
    assert_eq!(bench.how(1), How::Watched);
}

#[test]
fn a_folder_whose_changes_nobody_asks_for_is_only_there_or_not() {
    let bench = bench();
    let folder = bench.folder("nightly");
    let mut nightly = wanted(1, &folder);
    nightly.changes = false;
    let until = |how: How| {
        let since = Instant::now();
        while lock(&bench.known).get(&1) != Some(&how) {
            assert!(since.elapsed() < PATIENCE, "{how:?}: never");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    bench.folders.want(vec![nightly.clone()]);
    until(How::There);
    std::fs::remove_dir(&folder).unwrap();
    bench.folders.want(vec![nightly.clone()]);
    until(How::Away);
    std::fs::create_dir(&folder).unwrap();
    bench.folders.want(vec![nightly]);
    until(How::There);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(*lock(&bench.heard.away), [vec![1], vec![]]);
    assert!(lock(&bench.heard.all).is_empty());
    assert!(lock(&bench.system.watched).is_empty());
}

#[test]
fn a_folder_that_cannot_be_watched_is_looked_at_and_says_so() {
    let bench = bench();
    let folder = bench.folder("windows");
    std::fs::write(folder.join("same"), "same").unwrap();
    *lock(&bench.system.refuses) = Some(Refused::Windows);
    bench.folders.want(vec![wanted(1, &folder)]);
    bench.heard.until_anything(1);
    assert_eq!(
        How::Looked(Refused::Windows, LOOK_EVERY).words().unwrap(),
        "Checked every 5 minutes: Windows folders cannot be watched from here."
    );
    assert!(matches!(bench.how(1), How::Looked(Refused::Windows, _)));

    std::fs::create_dir(folder.join("sub")).unwrap();
    std::fs::write(folder.join("sub/new"), "new").unwrap();
    bench.heard.until_path(1, "sub/new");
    std::fs::remove_file(folder.join("sub/new")).unwrap();
    lock(&bench.heard.all).clear();
    bench.heard.until_path(1, "sub/new");
    std::thread::sleep(Duration::from_millis(100));
    lock(&bench.heard.all).clear();
    std::thread::sleep(Duration::from_millis(200));
    assert!(lock(&bench.heard.all).is_empty(), "nothing changed");

    // It goes and comes back by itself.
    let aside = bench.dir.path().join("aside");
    std::fs::rename(&folder, &aside).unwrap();
    bench.heard.until_anything(1);
    assert_eq!(bench.how(1), How::Away);
    std::fs::rename(&aside, &folder).unwrap();
    bench.heard.until_anything(1);
    assert_eq!(*lock(&bench.heard.away), [vec![1], vec![]]);
}

#[test]
fn a_folder_with_more_in_it_than_can_be_watched_is_looked_at_instead() {
    let bench = bench();
    let (large, small) = (bench.folder("large"), bench.folder("small"));
    let both = || vec![wanted(1, &large), wanted(2, &small)];
    bench.folders.want(both());
    bench.heard.until_anything(2);
    // The system found out while a new folder in it was to be watched.
    bench
        .system
        .tells(News::Full(vec![large.join("new folder")]));
    bench.heard.until_path(1, "new folder");
    lock(&bench.heard.all).clear();
    bench.folders.want(both());
    bench.heard.until_anything(1);
    assert!(matches!(bench.how(1), How::Looked(Refused::Full, _)));
    assert!(bench.how(1).words().unwrap().contains("max_user_watches"));
    assert_eq!(bench.how(2), How::Watched);
    std::fs::write(large.join("found"), "1").unwrap();
    bench.heard.until_path(1, "found");
}

#[test]
fn the_system_itself_tells_of_changes_and_of_no_reading() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
    std::fs::write(dir.path().join("a/b/old"), "old").unwrap();
    let heard = Arc::new(Heard::default());
    let folders = Folders::start(
        |listener| Box::new(TheSystem::new(listener)),
        Arc::clone(&heard) as _,
        Known::default(),
        LOOK_EVERY,
    )
    .unwrap();
    folders.want(vec![wanted(1, dir.path())]);
    heard.until_anything(1);
    // A Mac tells also of what was done just before.
    std::thread::sleep(Duration::from_secs(1));
    lock(&heard.all).clear();

    for _ in 0..50 {
        std::fs::read_dir(dir.path().join("a/b")).unwrap().count();
        std::fs::read(dir.path().join("a/b/old")).unwrap();
    }
    std::thread::sleep(Duration::from_secs(1));
    assert!(lock(&heard.all).is_empty(), "{:?}", lock(&heard.all));

    std::fs::write(dir.path().join("a/b/new"), "new").unwrap();
    heard.until_path(1, "a/b/new");
    // Also in a folder that is new itself.
    std::fs::create_dir(dir.path().join("c")).unwrap();
    heard.until_path(1, "c");
    std::thread::sleep(Duration::from_millis(300));
    std::fs::write(dir.path().join("c/deep"), "deep").unwrap();
    heard.until_path(1, "c/deep");
    std::fs::remove_file(dir.path().join("a/b/old")).unwrap();
    heard.until_path(1, "a/b/old");
}
