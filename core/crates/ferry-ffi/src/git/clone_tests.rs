//! A clone that is ended at every point between its note and its row, and
//! what the next start makes of it (SPEC §11.1).

use std::sync::atomic::{AtomicBool, Ordering};

use super::super::clones::Cut;
use super::super::state::locked;
use super::*;
use crate::core::Tuning;
use crate::core::testing::config;
use crate::services::{SecretStore, Services};

/// Secrets that outlive a core, and can be out of reach.
#[derive(Default)]
struct Kept {
    all: std::sync::Mutex<std::collections::BTreeMap<String, String>>,
    locked: AtomicBool,
}

impl Kept {
    fn open(&self) -> Result<(), FerryError> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(FerryError::new(ErrorKind::Locked, "app.keychain.locked"));
        }
        Ok(())
    }
    fn names(&self) -> Vec<String> {
        self.all.lock().unwrap().keys().cloned().collect()
    }
}

#[async_trait::async_trait]
impl SecretStore for Kept {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        self.open()?;
        Ok(self.all.lock().unwrap().get(&name).cloned())
    }
    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        self.open()?;
        self.all.lock().unwrap().insert(name, value);
        Ok(())
    }
    async fn delete(&self, name: String) -> Result<(), FerryError> {
        self.open()?;
        self.all.lock().unwrap().remove(&name);
        Ok(())
    }
}

fn done(work: impl Future<Output = ()>) {
    run(async {
        work.await;
        Ok(())
    })
    .unwrap();
}

/// One device, over several starts.
struct Device {
    config: crate::core::CoreConfig,
    dir: tempfile::TempDir,
    secrets: Arc<Kept>,
}

impl Device {
    fn new() -> Self {
        let (config, dir) = config();
        Self {
            config,
            dir,
            secrets: Arc::default(),
        }
    }

    /// Started, and what it does by itself about noted clones is done.
    fn start(&self) -> Arc<Core> {
        let services = Services {
            secrets: Arc::clone(&self.secrets) as Arc<dyn SecretStore>,
            platform_stores: Vec::new(),
        };
        let tuning = Tuning {
            vault_idle_check: Duration::from_millis(50),
            ..Tuning::default()
        };
        let core = run(Core::start_with(self.config.clone(), services, tuning)).unwrap();
        named(&core);
        core
    }

    /// A clone that ends at `cut`, and with it the core.
    fn cut(&self, core: Arc<Core>, request: RepoCloneRequest, cut: Cut) {
        *locked(&core.shared.git.cut) = Some(cut);
        let ended = run(async { core.clone_repo(request)?.wait().await });
        assert_eq!(code(ended), "test.cut", "{cut:?}");
        done(core.stop());
    }
}

/// How many clones are noted.
fn noted(core: &Core) -> usize {
    let text = core.database().meta("git.clones").unwrap();
    text.map_or(0, |text| {
        let notes: serde_json::Value = serde_json::from_str(&text).unwrap();
        notes.as_array().unwrap().len()
    })
}

fn locks(device: &Device) -> Vec<String> {
    let folder = PathBuf::from(&device.config.support_dir).join("clones");
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

/// The start does it by itself; nobody asks for it.
fn finished(core: &Core) {
    let until = std::time::Instant::now() + Duration::from_secs(30);
    while noted(core) > 0 {
        assert!(std::time::Instant::now() < until, "still noted");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn whole(device: &Device, core: &Core, server: &Server, what: &str) -> RepoRecord {
    let repos = run(core.repos()).unwrap();
    assert_eq!(repos.len(), 1, "{what}");
    let repo = repos.into_iter().next().unwrap();
    assert!(repo.has_token, "{what}");
    assert_eq!((repo.name.as_str(), repo.branch.as_str()), ("r", "main"));
    let folder = Path::new(&repo.path);
    assert_eq!(read(folder, "a.txt"), "one\n");
    assert_eq!(ferry_git::mark_of(folder).unwrap(), None, "{what}");
    // It signs in and sends.
    write(folder, "mine.txt", what);
    synced(core, repo.id).unwrap();
    let sent = git(&server.bare(), &["show", "main:mine.txt"]);
    assert_eq!(sent.trim(), what);
    // Nothing is left of the clone but the repository.
    assert_eq!(device.secrets.names().len(), 1, "{what}");
    assert_eq!(token_in(device.dir.path(), TOKEN), Vec::<PathBuf>::new());
    let beside = std::fs::read_dir(folder.parent().unwrap()).unwrap();
    assert_eq!(beside.count(), 1, "{what}");
    repo
}

const AFTER_THE_MOVE: [Cut; 4] = [Cut::InPlace, Cut::Located, Cut::Rowed, Cut::Recorded];

#[test]
fn a_clone_cut_off_after_its_move_is_listed_at_the_next_start() {
    for cut in AFTER_THE_MOVE {
        for in_a_location in [false, true] {
            let what = format!("{cut:?}, in a location: {in_a_location}");
            let server = Server::start(true);
            server.seed(&[("a.txt", "one\n")]);
            let device = Device::new();
            let core = device.start();
            let mut wanted = request(&server);
            wanted.name = Some("r".into());
            let mut locations = 1;
            if in_a_location {
                let root = device.dir.path().join("Work");
                let made = run(core.add_location(device_draft("Work", &root, true))).unwrap();
                std::fs::create_dir(root.join("in")).unwrap();
                wanted.location_id = Some(made.id);
                wanted.parent_path = "in".into();
                locations = 2;
            }
            device.cut(core, wanted, cut);
            let core = device.start();
            finished(&core);
            let repo = whole(&device, &core, &server, &what);
            assert_eq!(run(core.locations()).unwrap().len(), locations, "{what}");
            // Once is enough.
            done(core.stop());
            let core = device.start();
            done(core.shared.finish_clones());
            assert_eq!(run(core.repos()).unwrap()[0].id, repo.id, "{what}");
            assert_eq!(run(core.repos()).unwrap().len(), 1, "{what}");
        }
    }
}

#[test]
fn a_clone_cut_off_before_its_move_leaves_nothing_and_no_other_folder_is_taken_for_it() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let device = Device::new();
    let mut wanted = request(&server);
    wanted.name = Some("r".into());
    device.cut(device.start(), wanted.clone(), Cut::Noted);
    // Meanwhile somebody puts a repository of that name there.
    let own = PathBuf::from(&device.config.documents_dir).join("Repositories");
    std::fs::create_dir_all(&own).unwrap();
    let bare = server.bare();
    git(&own, &["clone", "-q", bare.to_str().unwrap(), "r"]);
    let core = device.start();
    finished(&core);
    assert!(run(core.repos()).unwrap().is_empty());
    assert!(device.secrets.names().is_empty());
    assert_eq!(read(&own.join("r"), "a.txt"), "one\n");
    // Without it the clone is simply made again.
    assert_eq!(locks(&device), ["list"]);
    std::fs::remove_dir_all(own.join("r")).unwrap();
    run(async { core.clone_repo(wanted)?.wait().await }).unwrap();
    assert_eq!(noted(&core), 0);
    whole(&device, &core, &server, "again");
}

#[test]
fn a_noted_clone_waits_for_its_token_and_for_its_drive() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let device = Device::new();
    let core = device.start();
    let root = device.dir.path().join("Drive");
    let made = run(core.add_location(device_draft("Drive", &root, true))).unwrap();
    let mut wanted = request(&server);
    wanted.name = Some("r".into());
    wanted.location_id = Some(made.id);
    device.cut(core, wanted.clone(), Cut::InPlace);

    // The keys cannot be read before the first unlock.
    device.secrets.locked.store(true, Ordering::SeqCst);
    let core = device.start();
    done(core.shared.finish_clones());
    assert_eq!((noted(&core), run(core.repos()).unwrap().len()), (1, 0));
    device.secrets.locked.store(false, Ordering::SeqCst);

    // The drive is not there.
    let away = device.dir.path().join("Away");
    std::fs::rename(&root, &away).unwrap();
    done(core.shared.finish_clones());
    assert_eq!((noted(&core), run(core.repos()).unwrap().len()), (1, 0));
    std::fs::rename(&away, &root).unwrap();

    // The next clone finishes it too: the same one again says that the
    // name is taken, and there it is.
    let again = run(async { core.clone_repo(wanted)?.wait().await });
    assert_eq!(code(again), "git.clone.exists");
    assert_eq!(noted(&core), 0);
    whole(&device, &core, &server, "waited");
}

/// Its location was removed since: nothing is listed, and nothing deleted.
#[test]
fn a_noted_clone_of_a_removed_location_is_forgotten() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let device = Device::new();
    let core = device.start();
    let root = device.dir.path().join("Work");
    let made = run(core.add_location(device_draft("Work", &root, true))).unwrap();
    let mut wanted = request(&server);
    wanted.name = Some("r".into());
    wanted.location_id = Some(made.id);
    *locked(&core.shared.git.cut) = Some(Cut::InPlace);
    let ended = run(async { core.clone_repo(wanted)?.wait().await });
    assert_eq!(code(ended), "test.cut");
    core.database()
        .delete_location(ferry_db::LocationId(made.id))
        .unwrap();
    done(core.stop());
    let core = device.start();
    finished(&core);
    assert!(run(core.repos()).unwrap().is_empty());
    assert!(device.secrets.names().is_empty());
    assert_eq!(read(&root.join("r"), "a.txt"), "one\n");
}

/// As the command-line tool can: a second process, on the same database,
/// while the first is still cloning.
#[test]
fn a_clone_under_way_in_another_process_is_left_to_it() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let device = Device::new();
    let mut wanted = request(&server);
    wanted.name = Some("r".into());
    device.cut(device.start(), wanted, Cut::InPlace);
    let clones = PathBuf::from(&device.config.support_dir).join("clones");
    let mark = locks(&device).into_iter().find(|name| name != "list");
    // The other process still holds it.
    let held = ferry_git::Lock::take(&clones.join(mark.unwrap()));
    let held = held.unwrap().unwrap();
    let core = device.start();
    done(core.shared.finish_clones());
    assert_eq!((noted(&core), run(core.repos()).unwrap().len()), (1, 0));
    // And now it has ended.
    drop(held);
    done(core.shared.finish_clones());
    assert_eq!(noted(&core), 0);
    whole(&device, &core, &server, "left");
}

/// A repository from a backup of the configuration (SPEC §13): cloned with
/// the token that came with it, and off the list then.
#[test]
fn a_repository_from_a_backup_is_cloned_with_its_own_token() {
    let server = Server::start(true);
    server.seed(&[("a.txt", "one\n")]);
    let old = Device::new();
    let core = old.start();
    let mut wanted = request(&server);
    wanted.name = Some("r".into());
    run(async { core.clone_repo(wanted)?.wait().await }).unwrap();
    // Its branch is gone since.
    let repo = core.database().repos().unwrap().remove(0);
    let mut spec = repo.spec.clone();
    spec.branch = "gone".into();
    core.database().update_repo(repo.id, &spec, 1).unwrap();
    let path = old.dir.path().join("b.json").to_string_lossy().into_owned();
    let options = crate::backup::BackupOptions {
        include_secrets: true,
        passphrase: crate::backup::BackupPassphrase::None,
    };
    run(core.write_backup(path.clone(), options)).unwrap();

    let new = Device::new();
    let core = new.start();
    let file = run(core.open_backup(path, None)).unwrap();
    run(file.restore(vec!["repository:0".into()])).unwrap();
    let waiting = run(core.restored_repositories()).unwrap();
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].has_token);
    let id = waiting[0].id.clone();
    let clone = |id: String| {
        run(async {
            core.clone_restored_repository(id, None, String::new())?
                .wait()
                .await
        })
    };
    assert_eq!(code(clone("no such".into())), "backup.repository.unknown");
    clone(id.clone()).unwrap();
    assert!(run(core.restored_repositories()).unwrap().is_empty());
    assert_eq!(code(clone(id)), "backup.repository.unknown");
    whole(&new, &core, &server, "from a backup");
}
