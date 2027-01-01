//! The setup file and a real core, with folders of this computer
//! (ARCHITECTURE §15.7): after each change the core has what the file says,
//! and nothing in the file can make it lose anything.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod dav;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ferry_config::{Did, Error, Home, Keeper, Kind, Problem, Report, Standing, Watch, Where};
use ferry_ffi::{
    Core, CoreConfig, DueRequest, FerryError, MemorySecretStore, RunOutcome, RunResult, RunTrigger,
    Services, SyncOverview, WakeKind,
};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

struct Bench {
    dir: tempfile::TempDir,
    core: Arc<Core>,
    keeper: Arc<Keeper>,
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Runs a test on the core's own runtime.
fn on_core<F: Future<Output = ()>>(work: F) {
    ferry_ffi::runtime::block_on(async {
        work.await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

impl Bench {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        for folder in ["a", "b", "c", "d", "e", "f"] {
            std::fs::create_dir(home.join(folder)).unwrap();
            std::fs::write(home.join(folder).join("same.txt"), "the same").unwrap();
            // Only the first folder of each sync has more, so that a
            // mirror finds nothing to ask about.
            if ["a", "c", "e"].contains(&folder) {
                std::fs::write(home.join(folder).join(format!("{folder}.txt")), folder).unwrap();
            }
        }
        let data = home.join("data");
        std::fs::create_dir(&data).unwrap();
        let core = Self::start(&data).await;
        let keeper = Arc::new(Keeper::new(Where {
            file: home.join("config/ferry.toml"),
            data_dir: data,
            home: Home::new(Some(&text(&home))),
            computer: "mini".to_owned(),
        }));
        Self { dir, core, keeper }
    }

    async fn start(data: &Path) -> Arc<Core> {
        let config = CoreConfig {
            documents_dir: text(&data.join("documents")),
            support_dir: text(data),
            caches_dir: text(&data.join("cache")),
            temp_dir: text(&data.join("tmp")),
        };
        let services = Services {
            secrets: Arc::new(MemorySecretStore::default()),
            platform_stores: Vec::new(),
        };
        Core::start(config, services).await.unwrap()
    }

    fn write(&self, text: &str) {
        let file = &self.keeper.place().file;
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn file(&self) -> String {
        std::fs::read_to_string(&self.keeper.place().file).unwrap()
    }

    async fn apply(&self, text: &str) -> Report {
        self.write(text);
        self.keeper.apply(&self.core, &[]).await.unwrap()
    }

    async fn follow(&self, text: &str) -> Result<Option<Report>, Error> {
        self.write(text);
        self.keeper.follow(&self.core, false).await
    }

    async fn syncs(&self) -> BTreeMap<String, SyncOverview> {
        let syncs = self.core.syncs().await.unwrap();
        syncs
            .into_iter()
            .map(|sync| (sync.sync.settings.name.clone(), sync))
            .collect()
    }

    async fn run(&self, name: &str) {
        let outcome = self.run_approved(name).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");
    }

    async fn run_approved(&self, name: &str) -> RunOutcome {
        let id = self.syncs().await[name].sync.id;
        let run = self
            .core
            .start_sync_approved(id, RunTrigger::Manual)
            .unwrap();
        run.wait().await.unwrap()
    }

    /// Every file of the folders, with what is in it.
    fn files(&self) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        for folder in ["a", "b", "c", "d", "e", "f", "new", "dav/old", "dav/new"] {
            let Ok(entries) = std::fs::read_dir(self.dir.path().join(folder)) else {
                continue;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_file() {
                    files.insert(text(&path), std::fs::read_to_string(&path).unwrap());
                }
            }
        }
        files
    }
}

fn did(report: &Report, did: Did) -> Vec<&str> {
    let of = report.done.iter().filter(|done| done.did == did);
    of.map(|done| done.name.as_str()).collect()
}

fn problem<T: std::fmt::Debug>(result: Result<T, Error>) -> Problem {
    match result.unwrap_err() {
        Error::Problem(problem) => problem,
        other => panic!("{other:?}"),
    }
}

const TWO: &str = "\
version = 1

# Every evening.
[sync.One]
folders = [\"~/a\", \"~/b\"]
mode = \"two-way\"

[sync.Two]
folders = [\"~/c\", \"~/d\"]
mode = \"mirror\"
";

#[test]
fn a_file_is_made_true_and_followed() {
    on_core(async {
        let bench = Bench::new().await;
        assert_eq!(bench.keeper.look(), Standing::Nothing);

        // A file this computer has not seen starts nothing.
        assert_eq!(problem(bench.follow(TWO).await), Problem::New);
        assert!(bench.syncs().await.is_empty());
        let report = bench.apply(TWO).await;
        assert_eq!(did(&report, Did::Added), ["One", "Two"]);
        assert!(report.held.is_empty());
        assert_eq!(bench.keeper.look(), Standing::Same);
        assert_eq!(bench.keeper.follow(&bench.core, true).await.unwrap(), None);
        bench.run("One").await;
        bench.run("Two").await;
        let first = bench.syncs().await;
        let files = bench.files();

        // A line that changes nothing about the files asks for nothing.
        let text = TWO.replace(
            "mode = \"two-way\"",
            "mode = \"two-way\"\nwhen = [\"02:00\"]",
        );
        let report = bench.follow(&text).await.unwrap().unwrap();
        assert_eq!(did(&report, Did::Changed), ["One"]);
        assert!(!bench.syncs().await["One"].sync.needs_preview);

        // A new name keeps what the sync remembers.
        let text = text.replace("sync.One", "sync.\"One, renamed\"");
        let report = bench.follow(&text).await.unwrap().unwrap();
        assert_eq!(did(&report, Did::Renamed), ["One, renamed"]);
        let now = &bench.syncs().await["One, renamed"];
        assert_eq!(now.sync.id, first["One"].sync.id);
        assert!(!now.targets[0].first_run && !now.sync.needs_preview);

        // Another mode, or another folder, asks once.
        let text = text.replace("two-way", "add-only");
        let report = bench.follow(&text).await.unwrap().unwrap();
        assert!(report.done[0].note.contains("waits for approval"));
        assert!(bench.syncs().await["One, renamed"].sync.needs_preview);
        let text = text.replace("~/d", "~/e");
        bench.follow(&text).await.unwrap().unwrap();
        let two = &bench.syncs().await["Two"];
        assert!(two.sync.needs_preview && two.targets.len() == 1 && two.targets[0].first_run);
        assert_eq!(two.sync.id, first["Two"].sync.id);

        // The folders the other way round.
        let text = text.replace("[\"~/c\", \"~/e\"]", "[\"~/e\", \"~/c\"]");
        let report = bench.follow(&text).await.unwrap().unwrap();
        assert!(report.held.is_empty(), "{report:?}");
        assert_eq!(bench.files(), files);

        // The folder that is in no sync any more is not kept.
        let locations = bench.core.locations().await.unwrap();
        assert!(
            !locations
                .iter()
                .any(|location| location.path.ends_with("/d"))
        );
        bench.core.stop().await;
    });
}

#[test]
fn what_is_taken_out_stops_and_comes_back_as_it_was() {
    on_core(async {
        let bench = Bench::new().await;
        bench.apply(TWO).await;
        bench.run("One").await;
        let before = bench.syncs().await;
        let files = bench.files();

        let without = TWO.split("# Every").next().unwrap().to_owned()
            + "[sync.Two]"
            + TWO.split("[sync.Two]").nth(1).unwrap();
        let report = bench.follow(&without).await.unwrap().unwrap();
        assert_eq!(did(&report, Did::SetAside), ["One"]);
        let now = bench.syncs().await;
        assert!(!now["One"].sync.settings.enabled && now["Two"].sync.settings.enabled);
        assert_eq!(bench.files(), files);

        // A command that changes something else does not bring it back.
        let change = bench.keeper.begin(&bench.core).await.unwrap();
        change.record(&bench.core).await.unwrap();
        assert_eq!(bench.file(), without);

        let report = bench.follow(TWO).await.unwrap().unwrap();
        assert_eq!(did(&report, Did::BackAgain), ["One"]);
        let now = bench.syncs().await;
        assert!(now["One"].sync.settings.enabled && !now["One"].targets[0].first_run);
        assert_eq!(now["One"].sync.id, before["One"].sync.id);

        // Not for this computer is the same, and for it again too.
        let elsewhere = TWO.replace("\"two-way\"\n", "\"two-way\"\ncomputers = [\"server\"]\n");
        let report = bench.follow(&elsewhere).await.unwrap().unwrap();
        assert_eq!(did(&report, Did::SetAside), ["One"]);
        let here = elsewhere.replace("\"server\"", "\"server\", \"MINI\"");
        bench.follow(&here).await.unwrap().unwrap();
        assert!(bench.syncs().await["One"].sync.settings.enabled);
        assert_eq!(bench.files(), files);
        bench.core.stop().await;
    });
}

#[test]
fn a_missing_an_empty_and_a_wrong_file_change_nothing() {
    on_core(async {
        let bench = Bench::new().await;
        bench.apply(TWO).await;
        let records = async || {
            let syncs = bench.core.syncs().await.unwrap();
            syncs
                .into_iter()
                .map(|sync| (sync.sync, sync.targets))
                .collect::<Vec<_>>()
        };
        let before = records().await;

        std::fs::remove_file(&bench.keeper.place().file).unwrap();
        let missing = bench.keeper.follow(&bench.core, false).await;
        assert_eq!(problem(missing), Problem::Missing);
        for empty in ["", "\n", "version = 1\n", "# nothing\n[sync]\n"] {
            assert_eq!(
                problem(bench.follow(empty).await),
                Problem::Empty,
                "{empty}"
            );
        }
        // One good change beside one mistake is not made either.
        let wrong = TWO
            .replace("two-way", "add-only")
            .replace("mirror", "miror");
        let Problem::Mistakes(mistakes) = problem(bench.follow(&wrong).await) else {
            panic!();
        };
        assert_eq!((mistakes[0].line, mistakes[0].column), (10, 8));
        let half = &TWO[..TWO.len() - 12];
        assert!(matches!(
            problem(bench.follow(half).await),
            Problem::Mistakes(_)
        ));
        std::fs::write(&bench.keeper.place().file, [0xff, 0xfe, 0]).unwrap();
        let noise = bench.keeper.follow(&bench.core, false).await;
        assert!(matches!(problem(noise), Problem::Unreadable(_)));
        assert_eq!(records().await, before);

        // The last good one is there again when it is asked for.
        bench.keeper.restore().await.unwrap();
        assert_eq!(bench.file(), TWO);
        assert_eq!(bench.keeper.look(), Standing::Same);

        // And a command that changes the setup does not need to be asked.
        std::fs::write(&bench.keeper.place().file, "").unwrap();
        let change = bench.keeper.begin(&bench.core).await.unwrap();
        assert_eq!(change.notes.len(), 1);
        bench.core.remove_sync(before[0].0.id, false).await.unwrap();
        change.record(&bench.core).await.unwrap();
        assert!(!bench.file().contains("sync.One") && bench.file().contains("sync.Two"));
        assert_eq!(bench.keeper.look(), Standing::Same);
        bench.core.stop().await;
    });
}

#[test]
fn what_cannot_be_done_yet_holds_up_nothing_else() {
    on_core(async {
        let bench = Bench::new().await;
        let text = format!(
            "{TWO}\n[connection.NAS]\nkind = \"smb\"\naddress = \"127.0.0.1\"\nport = 1\n\
             [sync.Far]\nfolders = [\"~/e\", \"NAS:share/x\"]\nmode = \"mirror\"\n\
             [sync.Disk]\nfolders = [\"~/f\", \"~/not/plugged/in\"]\nmode = \"mirror\"\n"
        );
        let report = bench.apply(&text).await;
        assert_eq!(did(&report, Did::Added), ["NAS", "One", "Two"]);
        let held: Vec<&str> = report.held.iter().map(|held| held.name.as_str()).collect();
        assert_eq!(held, ["Far", "Disk"]);
        assert!(
            report.held[1]
                .why
                .contains("there is no folder ~/not/plugged/in")
        );
        let line = text.lines().position(|line| line == "[sync.Disk]").unwrap();
        assert_eq!(report.held[1].line, line + 1);

        // A command in between leaves them in the file.
        let change = bench.keeper.begin(&bench.core).await.unwrap();
        let id = bench.syncs().await["Two"].sync.id;
        bench.core.remove_sync(id, false).await.unwrap();
        change.record(&bench.core).await.unwrap();
        assert!(bench.file().contains("[sync.Disk]") && !bench.file().contains("[sync.Two]"));

        // Once it can be done, it is.
        std::fs::create_dir_all(bench.dir.path().join("not/plugged/in")).unwrap();
        let report = bench
            .keeper
            .follow(&bench.core, true)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(did(&report, Did::Added), ["Disk"]);
        bench.core.stop().await;
    });
}

#[test]
fn a_connection_keeps_its_password_through_every_change() {
    on_core(async {
        let bench = Bench::new().await;
        let text = "[connection.NAS]\nkind = \"webdav\"\naddress = \"http://127.0.0.1:1/\"\nuser = \"sam\"\n";
        bench.apply(text).await;
        let change = bench.keeper.begin(&bench.core).await.unwrap();
        let record = bench.core.connections().await.unwrap().remove(0);
        let draft = ferry_ffi::ConnectionDraft {
            name: record.name.clone(),
            settings: record.settings.clone(),
            secret: Some("hunter2".into()),
            account_id: None,
        };
        bench
            .core
            .update_connection(record.id, draft)
            .await
            .unwrap();
        change.record(&bench.core).await.unwrap();
        assert_eq!(bench.file(), text);

        for (text, name) in [
            (text.replace("sam", "kim"), "NAS"),
            (
                text.replace("sam", "kim").replace("NAS", "Cellar"),
                "Cellar",
            ),
            (format!("{TWO}# nothing else\n"), "Cellar"),
            (format!("{TWO}{}", text.replace("NAS", "Cellar")), "Cellar"),
        ] {
            bench.follow(&text).await.unwrap().unwrap();
            let now = bench.core.connections().await.unwrap();
            assert_eq!(now.len(), 1);
            assert_eq!((now[0].id, now[0].name.as_str()), (record.id, name));
            assert!(now[0].has_secret);
        }
        for entry in std::fs::read_dir(bench.keeper.place().file.parent().unwrap()).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            assert!(!text.contains("hunter2"));
        }
        bench.core.stop().await;
    });
}

#[test]
fn a_link_stays_a_link_and_the_version_before_is_kept() {
    on_core(async {
        let bench = Bench::new().await;
        let real = bench.dir.path().join("dotfiles/setup.toml");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, TWO).unwrap();
        let file = &bench.keeper.place().file;
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../dotfiles/setup.toml", file).unwrap();
        let report = bench
            .keeper
            .apply(&bench.core, &["Two".to_owned()])
            .await
            .unwrap();
        assert_eq!(did(&report, Did::Added), ["One"]);
        assert!(file.symlink_metadata().unwrap().is_symlink());
        let now = std::fs::read_to_string(&real).unwrap();
        assert_eq!(now, format!("{TWO}not_on = [\"mini\"]\n"));
        let before = file.with_file_name("ferry.toml.before");
        assert_eq!(std::fs::read_to_string(before).unwrap(), TWO);
        bench.core.stop().await;
    });
}

/// What was set up by commands before there was a file is written into the
/// first one, with names a file can hold.
#[test]
fn a_setup_from_before_is_written_down_whole() {
    on_core(async {
        let bench = Bench::new().await;
        let home = bench.dir.path().canonicalize().unwrap();
        let mut sides = Vec::new();
        for (name, folder) in [("Pictures", "a"), ("Pictures", "b"), ("odd: one", "c")] {
            let draft = ferry_ffi::LocationDraft {
                name: name.into(),
                connection_id: None,
                path: text(&home.join(folder)),
                bookmark: None,
                create_folder: false,
                probe: false,
            };
            sides.push(bench.core.add_location(draft).await.unwrap().id);
        }
        let draft = ferry_ffi::new_sync_draft(
            "S: 1".into(),
            sides[0],
            vec![sides[1], sides[2]],
            ferry_ffi::SyncMode::TwoWay,
        );
        bench.core.add_sync(draft).await.unwrap();
        let change = bench.keeper.begin(&bench.core).await.unwrap();
        assert_eq!(change.notes.len(), 3, "{:?}", change.notes);
        change.record(&bench.core).await.unwrap();
        let text = bench.file();
        assert!(
            text.contains("[location.\"Pictures 2\"]\nfolder = \"~/b\""),
            "{text}"
        );
        assert!(
            text.contains("folders = [\"Pictures:\", \"Pictures 2:\", \"odd- one:\"]"),
            "{text}"
        );
        assert_eq!(bench.keeper.look(), Standing::Same);
        bench.core.stop().await;
    });
}

/// SPEC §28.4: whatever happens to the file, no sync is removed, no synced
/// file is touched, and the good file brings everything back.
#[test]
fn no_damage_to_the_file_loses_anything() {
    on_core(async {
        let bench = Bench::new().await;
        let text = format!(
            "{TWO}\n[location.Named]\nfolder = \"~/f\"\n\n[sync.Three]\n\
             folders = [\"~/e\", \"Named:\"]\nmode = \"add-only\"\nskip = [\"*.tmp\"]\n"
        );
        bench.apply(&text).await;
        for name in ["One", "Two", "Three"] {
            bench.run(name).await;
        }
        let ids = |syncs: &BTreeMap<String, SyncOverview>| -> Vec<i64> {
            let mut ids: Vec<i64> = syncs.values().map(|sync| sync.sync.id).collect();
            ids.sort_unstable();
            ids
        };
        let good = bench.syncs().await;
        let files = bench.files();
        let damage = (
            any::<prop::sample::Index>(),
            any::<prop::sample::Index>(),
            prop_oneof![Just(0_u8), Just(1), Just(2), Just(3), Just(4)],
            any::<u8>(),
        );
        let mut runner = TestRunner::new(Config {
            failure_persistence: None,
            ..Config::default()
        });
        for _ in 0..60 {
            use proptest::strategy::ValueTree;
            let (from, to, how, byte) = damage.new_tree(&mut runner).unwrap().current();
            let mut bytes = text.clone().into_bytes();
            let (from, to) = (from.index(bytes.len()), to.index(bytes.len()));
            let (from, to) = (from.min(to), from.max(to));
            match how {
                // Cut off, a piece missing, a piece twice, one wrong byte,
                // or the zeros that a power cut leaves.
                0 => bytes.truncate(from),
                1 => drop(bytes.drain(from..to)),
                2 => bytes
                    .splice(to..to, text.as_bytes()[from..to].to_vec())
                    .for_each(drop),
                3 => bytes[from] = byte,
                _ => bytes[from..].fill(0),
            }
            std::fs::write(&bench.keeper.place().file, &bytes).unwrap();
            let _ = bench.keeper.follow(&bench.core, false).await;
            let now = bench.syncs().await;
            let shown = String::from_utf8_lossy(&bytes);
            // More there may be: a sync whose name was damaged beside the
            // one that was set aside. Fewer never.
            assert!(
                ids(&good).iter().all(|id| ids(&now).contains(id)),
                "{shown}"
            );
            assert_eq!(bench.files(), files, "{shown}");

            bench.write(&text);
            bench.keeper.follow(&bench.core, false).await.unwrap();
            let now = bench.syncs().await;
            for (name, sync) in &good {
                let mut settings = now[name].sync.settings.clone();
                settings.hub_location_id = sync.sync.settings.hub_location_id;
                settings
                    .target_location_ids
                    .clone_from(&sync.sync.settings.target_location_ids);
                assert_eq!(now[name].sync.id, sync.sync.id, "{shown}");
                assert_eq!(settings, sync.sync.settings, "{shown}");
            }
            assert_eq!(bench.keeper.look(), Standing::Same);
            assert_eq!(bench.keeper.used().unwrap().names(Kind::Sync).len(), 3);
        }
        bench.core.stop().await;
    });
}

/// A change is told at once. Looking at the file is no change, or a daemon
/// would look for ever; nor is what happens to the files beside it.
#[test]
fn a_change_is_told_and_a_look_is_not() {
    on_core(async {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles/mine.toml");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::create_dir_all(dir.path().join("ferry")).unwrap();
        std::fs::write(&real, "version = 1\n").unwrap();
        let file = dir.path().join("ferry/ferry.toml");
        std::os::unix::fs::symlink(&real, &file).unwrap();
        let mut watch = Watch::new(&file);
        let second = Duration::from_secs(1);
        let told = async |watch: &mut Watch, most: u32| {
            tokio::time::timeout(second * most, watch.changed())
                .await
                .is_ok()
        };
        // What beginning to watch tells, and what was there just before.
        for _ in 0..30 {
            if !told(&mut watch, 1).await {
                break;
            }
        }
        for beside in ["ferry/ferry.db", "dotfiles/other"] {
            std::fs::write(dir.path().join(beside), "x").unwrap();
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "version = 1\n");
        assert!(!told(&mut watch, 2).await, "told of a look");
        std::fs::write(&real, "version = 1 # written over\n").unwrap();
        assert!(told(&mut watch, 30).await, "written over");
        while told(&mut watch, 1).await {}
        let new = dir.path().join("ferry/new");
        std::fs::write(&new, "version = 1 # moved into place\n").unwrap();
        std::fs::rename(&new, &file).unwrap();
        assert!(told(&mut watch, 30).await, "moved into place");
    });
}

/// Every way in which a run starts with nobody there to approve it, more
/// than once.
async fn runs_by_themselves(core: &Arc<Core>, id: i64) {
    for _ in 0..3 {
        for trigger in [
            RunTrigger::Manual,
            RunTrigger::OnChange,
            RunTrigger::Scheduled,
        ] {
            let run = core.start_sync(id, trigger).unwrap();
            let _ = run.wait().await;
        }
        for sync_id in [None, Some(id)] {
            let wake = core
                .run_due_until(DueRequest {
                    wake: WakeKind::Timer,
                    deadline_ms: None,
                    sync_id,
                    in_background: false,
                })
                .unwrap();
            wake.wait().await.unwrap();
        }
    }
}

/// What a sync remembers belongs to the folders it was learned from. One of
/// them changed in the file, for a folder that is empty or has an older copy:
/// what is missing there was never deleted (SPEC §6.18, §7 P1 and P8).
#[test]
fn another_folder_is_never_taken_for_deletions() {
    on_core(async {
        for mode in ["two-way", "mirror", "add-only"] {
            for (which, folders) in [
                ("the first", "[\"~/new\", \"~/b\"]"),
                ("the second", "[\"~/a\", \"~/new\"]"),
                ("the other way round", "[\"~/b\", \"~/a\"]"),
                ("through its name, the first", "[\"First:\", \"~/b\"]"),
                ("through its name, the second", "[\"~/a\", \"Second:\"]"),
            ] {
                for older in [false, true] {
                    let what = format!("{mode}, {which}, older: {older}");
                    let bench = Bench::new().await;
                    let home = bench.dir.path();
                    for index in 0..40 {
                        let name = format!("a/{index}.txt");
                        std::fs::write(home.join(name), index.to_string()).unwrap();
                    }
                    let named = which.contains("name");
                    let named = |first: &str, second: &str| {
                        if named {
                            format!(
                                "[location.First]\nfolder = \"~/{first}\"\n[location.Second]\n\
                                 folder = \"~/{second}\"\n"
                            )
                        } else {
                            String::new()
                        }
                    };
                    let begin = if which.contains("name") {
                        folders.replace("~/b", "Second:").replace("~/a", "First:")
                    } else {
                        "[\"~/a\", \"~/b\"]".to_owned()
                    };
                    let sync = |folders: &str| {
                        format!("[sync.S]\nfolders = {folders}\nmode = \"{mode}\"\n")
                    };
                    bench.apply(&(named("a", "b") + &sync(&begin))).await;
                    bench.run("S").await;
                    bench.run("S").await;
                    std::fs::create_dir(home.join("new")).unwrap();
                    if older {
                        // Nearly the same: under every limit on deletions.
                        for index in 0..38 {
                            let name = format!("new/{index}.txt");
                            std::fs::write(home.join(name), index.to_string()).unwrap();
                        }
                    }
                    let before = bench.files();
                    assert!(before.len() > 80, "{what}");

                    let after = match which {
                        "through its name, the first" => named("new", "b") + &sync(&begin),
                        "through its name, the second" => named("a", "new") + &sync(&begin),
                        _ => sync(folders),
                    };
                    let report = bench.follow(&after).await.unwrap().unwrap();
                    assert!(report.held.is_empty(), "{what}: {report:?}");
                    let id = bench.syncs().await["S"].sync.id;
                    runs_by_themselves(&bench.core, id).await;
                    assert_eq!(bench.files(), before, "{what}");
                    // Nor does a yes delete anything: it is a first run.
                    bench.run_approved("S").await;
                    let now = bench.files();
                    for (file, text) in &before {
                        assert_eq!(now.get(file), Some(text), "{what}: {file}");
                    }
                    bench.core.stop().await;
                }
            }
        }
    });
}

/// The same when the folder stays and the connection leads elsewhere. A
/// WebDAV server gives a folder no ID by which the change would be noticed.
#[test]
fn a_connection_that_leads_elsewhere_is_never_taken_for_deletions() {
    on_core(async {
        for mode in ["two-way", "mirror", "add-only"] {
            for server_is_first in [false, true] {
                let what = format!("{mode}, the server is the first: {server_is_first}");
                let bench = Bench::new().await;
                let home = bench.dir.path();
                std::fs::create_dir_all(home.join("dav/old")).unwrap();
                std::fs::create_dir_all(home.join("dav/new")).unwrap();
                let first = if server_is_first { "dav/old" } else { "a" };
                for index in 0..40 {
                    let name = format!("{first}/{index}.txt");
                    std::fs::write(home.join(name), index.to_string()).unwrap();
                }
                let server = dav::Dav::new(&home.join("dav"));
                let text = |folder: &str| {
                    let folders = if server_is_first {
                        "[\"Dav:\", \"~/a\"]"
                    } else {
                        "[\"~/a\", \"Dav:\"]"
                    };
                    format!(
                        "[connection.Dav]\nkind = \"webdav\"\naddress = \"{}\"\n\
                         [sync.S]\nfolders = {folders}\nmode = \"{mode}\"\n",
                        server.url(folder)
                    )
                };
                let report = bench.apply(&text("old")).await;
                assert!(report.held.is_empty(), "{report:?}");
                bench.run_approved("S").await;
                bench.run_approved("S").await;
                // An older copy that kept its times, as a server moved with
                // rsync has: 38 of 42 files are just the same.
                for index in 0..38 {
                    let (old, new) = (
                        home.join(format!("dav/old/{index}.txt")),
                        home.join(format!("dav/new/{index}.txt")),
                    );
                    let time = std::fs::metadata(&old).unwrap().modified().unwrap();
                    std::fs::copy(&old, &new).unwrap();
                    let new = std::fs::File::options().write(true).open(new).unwrap();
                    new.set_modified(time).unwrap();
                }
                let before = bench.files();
                assert!(before.len() > 110, "{what}: {}", before.len());
                let report = bench.follow(&text("new")).await.unwrap().unwrap();
                assert!(report.held.is_empty(), "{report:?}");
                let id = bench.syncs().await["S"].sync.id;
                runs_by_themselves(&bench.core, id).await;
                assert_eq!(bench.files(), before, "{what}");
                bench.run_approved("S").await;
                let now = bench.files();
                for file in before.keys() {
                    assert!(now.contains_key(file), "{what}: {file}");
                }
                bench.core.stop().await;
            }
        }
    });
}
