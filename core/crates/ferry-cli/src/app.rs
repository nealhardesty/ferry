//! What every command has to hand: the core, the output, and the ways to
//! name a location, a connection or a vault on a command line.

use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ferry_config::{Change, Home, Keeper, Kind, Place, Where, name_problem};
use ferry_daemon::by_itself::AT_ONCE;
use ferry_daemon::folders::Known;
use ferry_daemon::lock::{self, DataLock, Holder, Tried};
use ferry_ffi::{
    BuildInfo, ConnectionRecord, Core, CoreConfig, DeviceEnvironment, ErrorKind, Event,
    EventListener, FerryError, FileJob, FileReport, LocationKind, LocationRecord, SecretStore,
    Services, StartReport, Tuning, VaultStatus,
};

use ferry_wire::{ConnectError, Connection};
use tokio::sync::OwnedMutexGuard;
use zeroize::Zeroizing;

use crate::args::Args;
use crate::caller::Caller;
use crate::fail::Failure;
use crate::out::{self, Out};
use crate::prompt::{self, Secret, Source};
use crate::secrets::{Choice, Secrets};
use crate::through;
use crate::within::Within;

/// The environment variable that names the data directory.
pub(crate) const ENV_DATA_DIR: &str = "FERRY_DATA_DIR";
/// The environment variable that chooses the secret store.
pub(crate) const ENV_SECRETS: &str = "FERRY_SECRETS";
/// The environment variable that names the setup file.
pub(crate) const ENV_CONFIG: &str = "FERRY_CONFIG";
/// The environment variable with this computer's name, where the system's
/// own is no good: a container gets a new one each time.
pub(crate) const ENV_COMPUTER: &str = "FERRY_COMPUTER";
/// The environment variable a vault's password may be given in.
pub(crate) const ENV_VAULT_PASSWORD: &str = "FERRY_VAULT_PASSWORD";
/// The environment variable a connection's secret may be given in.
pub(crate) const ENV_CONNECTION_SECRET: &str = "FERRY_CONNECTION_SECRET";
/// The environment variable an account's token may be given in.
pub(crate) const ENV_ACCOUNT_TOKEN: &str = "FERRY_ACCOUNT_TOKEN";

/// One run of the tool.
pub(crate) struct App {
    /// Where results go.
    pub out: Out,
    /// Who gave the command: their terminal, folder and environment.
    pub caller: Arc<dyn Caller>,
    /// Where the database is, as it was given.
    pub data_dir: PathBuf,
    /// The secrets, and where they are kept.
    pub secrets: Arc<Secrets>,
    /// The setup file.
    pub setup: Arc<Keeper>,
    /// The setup file was looked at, as it is once for each command.
    looked: AtomicBool,
    /// `--password-stdin` was given.
    pub password_stdin: bool,
    /// `--skip-unreadable` was given to a command that reads
    /// ([`App::skip_unreadable`]).
    skip_unreadable: AtomicBool,
    /// What this is, for another ferry that finds the data folder open:
    /// `ferry sync run`.
    what: String,
    /// How long another ferry is waited for, and since when.
    pub wait: Duration,
    since: Instant,
    /// Held from before the core starts until after it has stopped.
    lock: Mutex<Option<DataLock>>,
    core: OnceLock<Arc<Core>>,
    /// The daemon this runs in, if it does.
    within: Option<Arc<Within>>,
    /// Standard input that was read and not yet used.
    input: Mutex<Zeroizing<Vec<u8>>>,
    /// Some of the caller's input was used up, so the command cannot be
    /// given a second time.
    touched: AtomicBool,
    /// What this command has to put back when it ends.
    left: Mutex<Left>,
    abandon: AtomicBool,
}

/// What a command in a daemon leaves behind for [`App::finish`] to put
/// right. A command alone ends its process, which does the same.
#[derive(Default)]
struct Left {
    /// Work that was told to stop and has not ended.
    endings: Vec<Pin<Box<dyn Future<Output = ()> + Send>>>,
    /// The vaults it uses.
    vaults: Vec<i64>,
    /// The device's circumstances before it stated others.
    device: Option<(DeviceEnvironment, OwnedMutexGuard<()>)>,
}

/// How long stopped work is waited for.
const PATIENCE: Duration = Duration::from_secs(30);

/// How long the core itself is waited for when work did not stop in time.
const LAST: Duration = Duration::from_secs(5);

/// How much of standard input is read at once when less would do.
const READ_AT_ONCE: usize = 256 * 1024;

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A piece of the core's work that can be stopped and waited for.
pub(crate) trait Work: Send + Sync + 'static {
    /// What it comes to.
    type Report: Send;
    /// Asks it to stop.
    fn cancel(&self);
    /// Waits for its end.
    fn report(
        self: Arc<Self>,
    ) -> Pin<Box<dyn Future<Output = Result<Self::Report, FerryError>> + Send>>;
}

/// Every kind of work has the same calls, and UniFFI has no traits.
macro_rules! work {
    ($($name:ident => $report:ident),* $(,)?) => {
        $(impl Work for ferry_ffi::$name {
            type Report = ferry_ffi::$report;
            fn cancel(&self) {
                self.cancel();
            }
            fn report(
                self: Arc<Self>,
            ) -> Pin<Box<dyn Future<Output = Result<Self::Report, FerryError>> + Send>> {
                Box::pin(async move { self.wait().await })
            }
        })*
    };
}

work! {
    ConnectionTestRun => ConnectionReport,
    DueRun => DueReport,
    FileJob => FileReport,
    ProbeRun => ProbeSummary,
    RepoCloneRun => RepoRecord,
    RepoRun => RepoRunReport,
    SelfTestRun => SelfTestReport,
    SyncRun => RunOutcome,
}

/// Stops a piece of work if it is let go of before it has ended.
struct Stops<'a, W: Work> {
    app: &'a App,
    work: Arc<W>,
    ended: bool,
}

impl<W: Work> Drop for Stops<'_, W> {
    fn drop(&mut self) {
        if !self.ended {
            self.work.cancel();
            let ending = Arc::clone(&self.work).report();
            guard(&self.app.left).endings.push(Box::pin(async move {
                let _ = ending.await;
            }));
        }
    }
}

/// How long another ferry is waited for when nothing is said.
const WAIT: Duration = Duration::from_secs(10);

/// How often a data folder that is open elsewhere is asked for again.
const ASK_AGAIN: Duration = Duration::from_millis(25);

/// The least that is waited, whatever `--wait` says: somebody who only
/// looks at the lock holds it for a moment too.
const LEAST: Duration = Duration::from_millis(100);

/// After how long it is worth saying what is waited for.
const SAY_SO: Duration = Duration::from_secs(1);

/// The holder of the lock, in words.
pub(crate) fn named(holder: Option<&Holder>) -> String {
    holder.map_or_else(
        || "another ferry".to_owned(),
        |holder| format!("'{}' (process {})", holder.what, holder.pid),
    )
}

/// The flag of the commands that read out of a vault (`ls`, `cat`, `get`)
/// for getting at what is left of a damaged one (SPEC §10.4, §24.6).
pub(crate) const SKIP_UNREADABLE: crate::args::Flag = crate::args::Flag::switch(
    "skip-unreadable",
    "in a vault: skip damaged files instead of failing",
);

/// Where ferry keeps its data when it is not told: the platform's place
/// for an application's own files.
fn default_data_dir(caller: &dyn Caller) -> Result<PathBuf, Failure> {
    let home = || {
        caller
            .variable("HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                Failure::usage(format!(
                    "there is no home directory to keep data in: give --data-dir or {ENV_DATA_DIR}"
                ))
            })
    };
    if cfg!(target_os = "macos") {
        return Ok(home()?.join("Library/Application Support/ferry-cli"));
    }
    match caller
        .variable("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
    {
        Some(dir) => Ok(PathBuf::from(dir).join("ferry")),
        None => Ok(home()?.join(".local/share/ferry")),
    }
}

/// Where the setup file is (SPEC §28.4). A data folder of its own has a
/// setup of its own in it: two of them never share one by accident.
fn setup_file(caller: &dyn Caller, data_dir: &Path) -> PathBuf {
    let given = |name: &str| caller.variable(name).filter(|value| !value.is_empty());
    if let Some(file) = given(ENV_CONFIG) {
        return PathBuf::from(file);
    }
    let usual = default_data_dir(caller).is_ok_and(|usual| usual == data_dir);
    let folder = given("XDG_CONFIG_HOME")
        .filter(|folder| folder.starts_with('/'))
        .map(PathBuf::from)
        .or_else(|| given("HOME").map(|home| PathBuf::from(home).join(".config")));
    match folder {
        Some(folder) if usual => folder.join("ferry"),
        _ => data_dir.to_owned(),
    }
    .join(ferry_config::FILE_NAME)
}

/// What this computer is called: the first part of its name in the network.
fn computer(caller: &dyn Caller) -> String {
    caller
        .variable(ENV_COMPUTER)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| {
            let system = rustix::system::uname();
            let name = system.nodename().to_string_lossy();
            name.split('.').next().unwrap_or_default().to_owned()
        })
}

/// This machine's distance from UTC now, in minutes east, as `date`
/// says it: conflict copies and trash folders are named by local time.
pub(crate) fn utc_offset_minutes() -> Option<i32> {
    let output = std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    if digits.len() != 4 {
        return None;
    }
    let hours: i32 = digits.get(..2)?.parse().ok()?;
    let minutes: i32 = digits.get(2..)?.parse().ok()?;
    Some(sign * (hours * 60 + minutes))
}

/// A folder to look into ([`App::folder`]).
pub(crate) enum Folder {
    /// In a location.
    In(Box<Target>),
    /// In none: of the connection with this number, or of this computer.
    Outside(Option<i64>, String),
}

impl App {
    /// Reads the global flags and the caller's environment. `what` is the
    /// command's name; `within` the daemon it runs in, if it does; `since`
    /// the moment it was given, from which `--wait` counts.
    pub(crate) fn new(
        what: &str,
        args: &Args,
        caller: &Arc<dyn Caller>,
        within: Option<Arc<Within>>,
        since: Instant,
    ) -> Result<Self, Failure> {
        let given = |name: &str| caller.variable(name).filter(|value| !value.is_empty());
        let data_dir = match args
            .value("data-dir")
            .map(str::to_owned)
            .or_else(|| given(ENV_DATA_DIR))
        {
            Some(dir) => PathBuf::from(dir),
            None => default_data_dir(caller.as_ref())?,
        };
        let chosen = given(ENV_SECRETS);
        let asked =
            Choice::asked(args.value("secrets"), chosen.as_deref()).map_err(Failure::usage)?;
        let secrets = match (&within, asked) {
            (Some(within), Some(asked)) if within.secrets.choice() != Some(asked) => {
                return Err(Failure::usage(format!(
                    "the daemon keeps secrets in '{}' and this command asks for '{}': leave it \
                     out, or 'ferry secrets move {}'",
                    within.secrets.name(),
                    asked.name(),
                    asked.name()
                )));
            }
            (Some(within), _) => Arc::clone(&within.secrets),
            (None, asked) => Arc::new(Secrets::new(asked)),
        };
        let setup = match &within {
            Some(within) => Arc::clone(&within.setup),
            None => {
                let whole = |path: PathBuf| match caller.folder() {
                    Some(folder) if path.is_relative() => folder.join(path),
                    _ => path,
                };
                Arc::new(Keeper::new(Where {
                    file: whole(setup_file(caller.as_ref(), &data_dir)),
                    data_dir: whole(data_dir.clone()),
                    home: Home::new(caller.variable("HOME").as_deref()),
                    computer: computer(caller.as_ref()),
                }))
            }
        };
        Ok(Self {
            out: Out::new(args.has("json"), Arc::clone(caller)),
            caller: Arc::clone(caller),
            data_dir,
            secrets,
            setup,
            looked: AtomicBool::new(false),
            password_stdin: args.has("password-stdin"),
            skip_unreadable: AtomicBool::new(false),
            what: if what == "daemon run" {
                "ferry daemon".to_owned()
            } else {
                format!("ferry {what}")
            },
            wait: match args.number("wait")? {
                Some(seconds) => Duration::from_secs(seconds),
                // Nobody waits for a shell prompt.
                None if args.has(crate::cmd::status::SHORT) => Duration::ZERO,
                None => WAIT,
            },
            since,
            lock: Mutex::new(None),
            core: OnceLock::new(),
            within,
            input: Mutex::default(),
            touched: AtomicBool::new(false),
            left: Mutex::default(),
            abandon: AtomicBool::new(false),
        })
    }

    /// A path as the caller means it: a relative one is in the folder the
    /// command was typed in, wherever this process is.
    pub(crate) fn at(&self, path: impl AsRef<Path>) -> Result<PathBuf, Failure> {
        let path = path.as_ref();
        if path.is_absolute() {
            return Ok(path.to_owned());
        }
        self.caller
            .folder()
            .map(|folder| folder.join(path))
            .ok_or_else(|| {
                Failure::new(
                    ErrorKind::NotFound,
                    "cli.folder",
                    format!(
                        "{}: the folder the command was typed in is gone, or its name is not \
                         text. Give a whole path",
                        path.display()
                    ),
                )
            })
    }

    /// The data folder as the system knows it. It must be there.
    pub(crate) fn whole_data_dir(&self) -> Result<PathBuf, Failure> {
        std::fs::canonicalize(self.at(&self.data_dir)?)
            .map_err(|error| Failure::io("cli.data-dir", &self.data_dir, &error))
    }

    /// Who the lock's file names, held or not ([`lock::last_holder`]).
    pub(crate) fn last_holder(&self) -> Option<Holder> {
        lock::last_holder(&self.at(&self.data_dir).ok()?)
    }

    /// Whether another ferry has the data folder open at this moment.
    pub(crate) fn is_locked(&self) -> bool {
        self.at(&self.data_dir).is_ok_and(|dir| lock::is_held(&dir))
    }

    /// Writes beside the lock where this daemon listens.
    pub(crate) fn say_where(&self, socket: &Path) {
        if let Some(lock) = guard(&self.lock).as_mut() {
            lock.set_socket(socket);
        }
    }

    /// The daemon that has the data folder open and can carry this command
    /// out. `None` when there is none, or none that answers yet: then the
    /// lock decides.
    pub(crate) async fn daemon(&self) -> Result<Option<Connection>, Failure> {
        let Some(socket) = self.last_holder().and_then(|holder| holder.socket) else {
            return Ok(None);
        };
        match through::connect(&socket).await {
            Ok((_, connection)) => Ok(Some(connection)),
            Err(ConnectError::OtherVersion(other)) => {
                // Let go of before the person is asked, who may take long.
                let info = other.0.clone();
                drop(other);
                crate::cmd::daemon::meet_another_version(self, &info).await?;
                match self.last_holder().and_then(|holder| holder.socket) {
                    Some(socket) => Ok(through::connect(&socket)
                        .await
                        .ok()
                        .map(|(_, connection)| connection)),
                    None => Ok(None),
                }
            }
            Err(_) => Ok(None),
        }
    }

    /// Gives a daemon that does not answer a moment, for as long as
    /// `--wait` says.
    pub(crate) async fn wait_for_daemon(&self) -> Result<(), Failure> {
        if self.since.elapsed() >= self.wait.max(LEAST) {
            return Err(self.busy(self.last_holder().as_ref()));
        }
        tokio::time::sleep(ASK_AGAIN).await;
        Ok(())
    }

    fn busy(&self, holder: Option<&Holder>) -> Failure {
        Failure::Busy(
            "cli.busy",
            format!(
                "{} has the data folder open, and one ferry at a time can. Nothing was done",
                named(holder)
            ),
        )
    }

    /// Takes the lock on the data folder, waiting for whoever has it
    /// (SPEC §28.2).
    async fn take_lock(&self, dir: &Path) -> Result<DataLock, Failure> {
        let mut said = false;
        loop {
            let tried = lock::try_lock(dir, &self.what, &BuildInfo::current().summary());
            let holder = match tried {
                Ok(Tried::Ours(lock)) => return Ok(lock),
                Ok(Tried::Theirs(holder)) => holder,
                Err(error) => return Err(Failure::io("cli.lock", dir, &error)),
            };
            if holder
                .as_ref()
                .is_some_and(|holder| holder.socket.is_some())
            {
                return Err(Failure::DaemonCame);
            }
            if self.since.elapsed() >= self.wait.max(LEAST) {
                return Err(self.busy(holder.as_ref()));
            }
            if !said && self.since.elapsed() >= SAY_SO {
                said = true;
                self.out
                    .note(&format!("waiting for {}", named(holder.as_ref())));
            }
            tokio::time::sleep(ASK_AGAIN).await;
        }
    }

    /// The core, started on first use: a command that needs none (help,
    /// completions) never creates a data directory.
    pub(crate) async fn core(&self) -> Result<Arc<Core>, Failure> {
        if let Some(within) = &self.within {
            self.follow_setup(&within.core).await;
            return Ok(Arc::clone(&within.core));
        }
        if let Some(core) = self.core.get() {
            return Ok(Arc::clone(core));
        }
        make_private_dir(&self.data_dir)?;
        let dir = self.whole_data_dir()?;
        let lock = self.take_lock(&dir).await?;
        *guard(&self.lock) = Some(lock);
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        let config = CoreConfig {
            documents_dir: text(dir.join("documents")),
            support_dir: text(dir.clone()),
            caches_dir: text(dir.join("cache")),
            temp_dir: text(dir.join("tmp")),
        };
        self.settle_secrets(&dir).await?;
        let secrets: Arc<dyn SecretStore> = Arc::<Secrets>::clone(&self.secrets);
        let services = Services {
            secrets,
            platform_stores: Vec::new(),
        };
        let tuning = Tuning {
            max_runs: if self.winds_down_itself() {
                AT_ONCE
            } else {
                Tuning::default().max_runs
            },
            ..Tuning::default()
        };
        let core = Core::start_with(config, services, tuning).await?;
        if let Some(minutes) = utc_offset_minutes() {
            core.set_utc_offset_minutes(minutes);
        }
        // Idleness locks nothing here (SPEC §28.5), unless a vault has a
        // time of its own.
        const LOCK_AFTER: &str = "security.vault_lock_after_secs";
        if core.setting_int(LOCK_AFTER.to_owned()).await? != 0
            && core
                .settings()
                .await?
                .iter()
                .any(|setting| setting.key == LOCK_AFTER && !setting.changed)
        {
            core.set_setting_int(LOCK_AFTER.to_owned(), 0).await?;
        }
        core.call_this_computer(&self.setup.place().computer);
        let core = Arc::clone(self.core.get_or_init(|| core));
        self.follow_setup(&core).await;
        Ok(core)
    }

    /// Settles where secrets are kept, and says so when nobody had chosen.
    async fn settle_secrets(&self, dir: &Path) -> Result<(), Failure> {
        if let Some(chosen) = self.secrets.settle(dir).await? {
            self.out.note(&format!(
                "passwords are kept {}. 'ferry secrets move' puts them elsewhere",
                chosen.words()
            ));
        }
        Ok(())
    }

    /// The data folder, made if it is not there, with a place for secrets
    /// that the next start of Ferry finds again.
    pub(crate) async fn ready_data_dir(&self) -> Result<PathBuf, Failure> {
        make_private_dir(&self.at(&self.data_dir)?)?;
        let dir = self.whole_data_dir()?;
        self.settle_secrets(&dir).await?;
        Ok(dir)
    }

    /// Makes a setup file that changed true before the command looks at
    /// anything, and says so when the file is not used. Once for a command.
    async fn follow_setup(&self, core: &Arc<Core>) {
        // These have more to say about it themselves, and the last one never
        // waits for a server.
        let themselves = ["ferry config", "ferry daemon", "ferry status"];
        if self.looked.swap(true, Ordering::SeqCst)
            || themselves.iter().any(|name| self.what.starts_with(name))
        {
            return;
        }
        if let Err(error) = self.setup.follow(core, false).await {
            self.out.note(&Failure::from(error).plainly());
        }
    }

    /// For a command that changes the setup, before its first change: what
    /// it changes in the core is written into the setup file by
    /// [`App::record`]. Nobody else changes the setup until then.
    pub(crate) async fn changes_setup(&self) -> Result<Change, Failure> {
        let core = self.core().await?;
        // However many are in front, each of them ends: nobody is sent away.
        let mut begin = pin!(self.setup.begin(&core));
        let change = match tokio::time::timeout(3 * SAY_SO, begin.as_mut()).await {
            Ok(change) => change?,
            Err(_) => {
                self.out.note("waiting until the setup can be changed");
                begin.await?
            }
        };
        for note in &change.notes {
            self.out.note(note);
        }
        Ok(change)
    }

    /// Writes into the setup file what the command changed.
    pub(crate) async fn record(&self, change: Change) -> Result<(), Failure> {
        let core = self.core().await?;
        change.record(&core).await.map_err(|error| {
            let why = Failure::from(error).plainly();
            Failure::new(
                ErrorKind::Conflict,
                "config.not-written",
                format!("it was done, but the setup file does not say so: {why}"),
            )
        })
    }

    /// Takes out of the setup file what is only there, because it waits for
    /// something: what there is in the core is removed by its command.
    pub(crate) async fn removes_waiting(&self, kind: Kind, name: &str) -> Result<bool, Failure> {
        let core = self.core().await?;
        let there = match kind {
            Kind::Sync => {
                let syncs = core.syncs().await?;
                syncs.iter().any(|sync| sync.sync.settings.name == name)
            }
            Kind::Connection => core.connections().await?.iter().any(|c| c.name == name),
            Kind::Vault => core.vaults().await?.iter().any(|v| v.vault.name == name),
            Kind::Repository => core.repos().await?.iter().any(|repo| repo.name == name),
            Kind::Location => true,
        };
        if there || !self.setup.take_out(&core, kind, name).await? {
            return Ok(false);
        }
        self.out.result(&serde_json::json!({ "name": name }), |_| {
            format!("took the {} \"{name}\" out of the setup file", kind.word())
        });
        Ok(true)
    }

    /// Whether something new may be called `name`: the setup file needs a
    /// name of its own for each.
    pub(crate) async fn is_free(&self, kind: Kind, name: &str) -> Result<(), Failure> {
        if let Some(problem) = name_problem(name) {
            return Err(Failure::usage(format!("\"{name}\": {problem}")));
        }
        let core = self.core().await?;
        let taken = if kind == Kind::Sync {
            let syncs = core.syncs().await?;
            let mut names = syncs.iter().map(|sync| &sync.sync.settings.name);
            names.any(|known| known == name).then_some("sync")
        } else if kind == Kind::Repository {
            let repos = core.repos().await?;
            repos
                .iter()
                .any(|repo| repo.name == name)
                .then_some("repository")
        } else if core.connections().await?.iter().any(|c| c.name == name) {
            Some("connection")
        } else if core.vaults().await?.iter().any(|v| v.vault.name == name) {
            Some("vault")
        } else {
            let locations = core.locations().await?;
            let mut named = locations.iter().filter(|location| !location.hidden);
            named
                .any(|location| location.name == name)
                .then_some("location")
        };
        match taken {
            None => Ok(()),
            Some(what) => Err(Failure::new(
                ErrorKind::Conflict,
                "cli.name.taken",
                format!("there is a {what} called \"{name}\" already: take another name"),
            )),
        }
    }

    /// A folder of this computer given by its path, as the setup file
    /// writes it. `None`: it is not a path, but may be a name.
    pub(crate) fn folder_here(&self, text: &str) -> Result<Option<Place>, Failure> {
        if let Some(rest) = text.strip_prefix("~/") {
            // A shell makes a path of it, unless it was in quotes.
            let top = Place::here(&self.caller.variable("HOME").unwrap_or_default());
            return Ok(Some(Place::here(&format!(
                "{}/{rest}",
                top.write(&Home::default())
            ))));
        }
        if !(text.starts_with('/') || text.starts_with("./") || text.starts_with("../")) {
            return Ok(None);
        }
        self.folder_path(text).map(|path| Some(Place::here(&path)))
    }

    /// The whole path of a folder of this computer to be set up, by the name
    /// that lasts: without `..`, and in the home folder as `HOME` calls it,
    /// so that the setup file can say `~/`. The folder a command is typed in
    /// is known by its real name only, and `HOME` may be a link.
    pub(crate) fn folder_path(&self, text: &str) -> Result<String, Failure> {
        let mut path = self.at(text)?;
        if path.components().any(|part| part == Component::ParentDir) {
            path = std::fs::canonicalize(&path).unwrap_or(path);
        }
        if let Some(home) = self.caller.variable("HOME").map(PathBuf::from)
            && home.is_absolute()
            && let Ok(real) = std::fs::canonicalize(&home)
            && let Ok(rest) = path.strip_prefix(&real)
        {
            path = home.join(rest);
        }
        Ok(path.to_string_lossy().into_owned())
    }

    /// Since when the daemon that carries this out runs. `None`: none does.
    pub(crate) fn daemon_since(&self) -> Option<i64> {
        self.within.as_ref().map(|within| within.started_ms)
    }

    /// How the folders of the syncs are kept an eye on. Without a daemon
    /// they are not.
    pub(crate) fn known_folders(&self) -> Known {
        self.within
            .as_ref()
            .map(|within| Arc::clone(&within.known))
            .unwrap_or_default()
    }

    /// What starting the core found. In a daemon only the first command
    /// that asks is told, as it would be alone.
    pub(crate) async fn start_report(&self) -> Result<StartReport, Failure> {
        Ok(match &self.within {
            Some(within) => within.start_report(),
            None => self.core().await?.start_report(),
        })
    }

    /// Ends the command, however it came to its end: work it stopped winds
    /// down, and the vaults it used lock. Alone, the core stops: vaults
    /// lock, connections close, the database is closed cleanly.
    pub(crate) async fn finish(&self) {
        let left = std::mem::take(&mut *guard(&self.left));
        let ending = async {
            for ending in left.endings {
                ending.await;
            }
        };
        let _ = tokio::time::timeout(PATIENCE, ending).await;
        if let Some(within) = &self.within {
            for vault in left.vaults {
                within.vaults.end(vault).await;
            }
            if let Some((before, _stated)) = left.device {
                within.core.report_environment(before);
            }
        }
        if let Some(core) = self.core.get() {
            if self.abandon.load(Ordering::SeqCst) {
                let _ = tokio::time::timeout(LAST, core.stop()).await;
            } else {
                core.stop().await;
            }
        }
        // Only now may another ferry open the folder.
        guard(&self.lock).take();
    }

    /// The daemon itself: it is stopped by its own care, not by letting go
    /// of it in the middle.
    pub(crate) fn winds_down_itself(&self) -> bool {
        self.what == "ferry daemon"
    }

    /// Something was told to stop and did not: [`App::finish`] must not
    /// wait for it either.
    pub(crate) fn abandon(&self) {
        self.abandon.store(true, Ordering::SeqCst);
    }

    /// Waits for a piece of the core's work. If the command stops first,
    /// so does the work, and [`App::finish`] waits for it to wind down.
    pub(crate) async fn ended<W: Work>(&self, work: Arc<W>) -> Result<W::Report, FerryError> {
        let mut stops = Stops {
            app: self,
            work: Arc::clone(&work),
            ended: false,
        };
        let report = work.report().await;
        stops.ended = true;
        report
    }

    /// From here on the work goes on when the terminal closes (SPEC §28.2):
    /// a sync run that was started is finished.
    pub(crate) fn goes_on(&self) {
        self.caller.go_on();
    }

    /// States the device's circumstances for as long as this command runs.
    pub(crate) async fn state_device(&self, device: DeviceEnvironment) -> Result<(), Failure> {
        let core = self.core().await?;
        if let Some(within) = &self.within {
            let alone = Arc::clone(&within.device).lock_owned().await;
            guard(&self.left).device = Some((core.environment(), alone));
        }
        core.report_environment(device);
        Ok(())
    }

    /// Counts this command as one that uses a vault, before it is unlocked
    /// in whatever way: in a daemon it locks again when the last such
    /// command ends.
    pub(crate) async fn uses_vault(&self, vault_id: i64) {
        let Some(within) = &self.within else {
            return;
        };
        if guard(&self.left).vaults.contains(&vault_id) {
            return;
        }
        within
            .vaults
            .begin(vault_id, self.skip_unreadable.load(Ordering::Relaxed))
            .await;
        guard(&self.left).vaults.push(vault_id);
    }

    /// Whether the command can be given again from the start: none of the
    /// caller's input was used up.
    pub(crate) fn can_be_given_again(&self) -> bool {
        !self.touched.load(Ordering::SeqCst)
    }

    /// Reads standard input into `to`, and says how much. Nothing at its
    /// end.
    pub(crate) fn read(&self, to: &mut [u8]) -> std::io::Result<usize> {
        let mut input = guard(&self.input);
        if input.is_empty() {
            self.touched.store(true, Ordering::SeqCst);
            *input = self.caller.read(to.len().clamp(1, READ_AT_ONCE))?;
        }
        let some = input.len().min(to.len());
        to[..some].copy_from_slice(&input[..some]);
        input.drain(..some);
        Ok(some)
    }

    /// Reads one line of standard input, its end included.
    pub(crate) fn read_line(&self) -> std::io::Result<Zeroizing<String>> {
        let mut line = Zeroizing::new(Vec::new());
        let mut input = guard(&self.input);
        loop {
            if input.is_empty() {
                self.touched.store(true, Ordering::SeqCst);
                *input = self.caller.read(READ_AT_ONCE)?;
            }
            let end = input.iter().position(|byte| *byte == b'\n');
            let some = end.map_or(input.len(), |at| at + 1);
            line.extend_from_slice(&input[..some]);
            input.drain(..some);
            if end.is_some() || some == 0 {
                break;
            }
        }
        std::str::from_utf8(&line)
            .map(|text| Zeroizing::new(text.to_owned()))
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "it is not text"))
    }

    /// The location called `text`: its name, or its number.
    pub(crate) async fn location(&self, text: &str) -> Result<LocationRecord, Failure> {
        let all = self.core().await?.locations().await?;
        pick("location", text, all, |l| (l.id, l.name.as_str()))
    }

    /// The connection called `text`: its name, or its number.
    pub(crate) async fn connection(&self, text: &str) -> Result<ConnectionRecord, Failure> {
        let all = self.core().await?.connections().await?;
        pick("connection", text, all, |c| (c.id, c.name.as_str()))
    }

    /// The sync called `text`: its name, or its number.
    pub(crate) async fn sync(&self, text: &str) -> Result<ferry_ffi::SyncOverview, Failure> {
        let all = self.core().await?.syncs().await?;
        // One of the setup file that could not be set up yet.
        let held = self.setup.held().into_iter().find(|held| {
            held.kind == Kind::Sync
                && held.name == text
                && !all.iter().any(|sync| sync.sync.settings.name == text)
        });
        if let Some(held) = held {
            return Err(Failure::new(ErrorKind::NotFound, "cli.sync.held", held));
        }
        pick("sync", text, all, |s| {
            (s.sync.id, s.sync.settings.name.as_str())
        })
    }

    /// The vault called `text`: its name, or its number.
    pub(crate) async fn vault(&self, text: &str) -> Result<VaultStatus, Failure> {
        let all = self.core().await?.vaults().await?;
        pick("vault", text, all, |v| (v.vault.id, v.vault.name.as_str()))
    }

    /// Reads `<location>[:<path>]` without unlocking anything.
    pub(crate) async fn address(&self, text: &str) -> Result<Target, Failure> {
        let all = self.core().await?.locations().await?;
        let whole = pick("location", text, all.clone(), |l| (l.id, l.name.as_str()));
        if let Ok(location) = whole {
            return Ok(Target {
                location,
                path: String::new(),
            });
        }
        // A location's name may hold a colon: try each one as the divide.
        let mut first_failure = None;
        for (at, _) in text.match_indices(':') {
            match pick("location", &text[..at], all.clone(), |l| {
                (l.id, l.name.as_str())
            }) {
                Ok(location) => {
                    return Ok(Target {
                        location,
                        path: text[at + 1..].trim_matches('/').to_owned(),
                    });
                }
                Err(failure) => {
                    first_failure.get_or_insert(failure);
                }
            }
        }
        Err(match (first_failure, whole) {
            (Some(failure), _) | (None, Err(failure)) => failure,
            (None, Ok(_)) => Failure::usage("unreachable"),
        })
    }

    /// A folder to look into, in any of the ways the setup file writes one.
    /// What is a location already is used as one, and a vault is unlocked.
    pub(crate) async fn folder(&self, text: &str) -> Result<Folder, Failure> {
        if let Some(Place::Here(path)) = self.folder_here(text)? {
            return Ok(Folder::Outside(None, path));
        }
        if let Some((name, path)) = text.split_once(':') {
            let core = self.core().await?;
            let named = |location: &LocationRecord| !location.hidden && location.name == name;
            if !core.locations().await?.iter().any(named) {
                let connections = core.connections().await?;
                if let Some(connection) = connections.iter().find(|known| known.name == name) {
                    let path = path.trim_matches('/').to_owned();
                    return Ok(Folder::Outside(Some(connection.id), path));
                }
            }
        }
        self.target(text)
            .await
            .map(|target| Folder::In(Box::new(target)))
    }

    /// Makes a folder and its parents, wherever it is. Nothing happens when
    /// it is there, or when the whole of a place is meant.
    pub(crate) async fn make_folder(&self, text: &str) -> Result<(), Failure> {
        let core = self.core().await?;
        match self.folder(text).await? {
            Folder::In(target) if target.path.is_empty() => {}
            Folder::Outside(Some(_), path) if path.is_empty() => {}
            Folder::In(target) => {
                core.create_folder(target.location.id, target.path).await?;
            }
            Folder::Outside(connection, path) => core.create_outside(connection, path).await?,
        }
        Ok(())
    }

    /// Reads `<location>[:<path>]` and makes the location ready to use:
    /// the inside of a vault is unlocked first, asking for the password
    /// if it has to (see [`App::unlock`]).
    pub(crate) async fn target(&self, text: &str) -> Result<Target, Failure> {
        let target = self.address(text).await?;
        if target.location.kind == LocationKind::Vault
            && let Some(vault_id) = target.location.vault_id
        {
            self.unlock(vault_id).await?;
        }
        Ok(target)
    }

    /// Has every vault this command unlocks from here on leave out the
    /// entries it cannot decrypt, where it would otherwise fail the
    /// folder (SPEC §10.4): for the commands that only read, when
    /// `--skip-unreadable` was given. A vault's keys last for one command,
    /// so this is the only place the choice can have an effect.
    pub(crate) fn skip_unreadable(&self, args: &crate::args::Args) {
        if args.has(SKIP_UNREADABLE.name) {
            self.skip_unreadable.store(true, Ordering::Relaxed);
        }
    }

    /// Unlocks a vault for this one command. A vault's keys never outlive
    /// the process (SPEC §10.5), so every command that looks inside one
    /// unlocks it: with the password ferry was asked to keep, or else
    /// with one from `--password-stdin`, `FERRY_VAULT_PASSWORD` or the
    /// terminal.
    pub(crate) async fn unlock(&self, vault_id: i64) -> Result<VaultStatus, Failure> {
        let core = self.core().await?;
        self.uses_vault(vault_id).await;
        let status = core.vault(vault_id).await?;
        let skip = self.skip_unreadable.load(Ordering::Relaxed);
        // One that stays open treats its damaged files in one way.
        let held = self
            .within
            .as_ref()
            .filter(|_| status.skipping_unreadable != skip)
            .and_then(|within| within.vaults.password(vault_id));
        if status.unlocked && held.is_none() {
            return Ok(status);
        }
        match core.unlock_vault(vault_id, held, skip).await {
            Ok(status) => return Ok(status),
            Err(error) if error.detail().code == "vault.password.needed" => {}
            Err(error) => return Err(error.into()),
        }
        let password = self.vault_password(&status.vault.name, false)?;
        Ok(core
            .unlock_vault(vault_id, Some(password.as_str().to_owned()), skip)
            .await?)
    }

    /// A vault's password, from the first source that has one.
    pub(crate) fn vault_password(&self, name: &str, new: bool) -> Result<Secret, Failure> {
        let question = if new {
            format!("New password for the vault \"{name}\"")
        } else {
            format!("Password for the vault \"{name}\"")
        };
        prompt::secret(
            self,
            Source {
                env: ENV_VAULT_PASSWORD,
                question: &question,
                confirm: new,
            },
        )
    }

    /// Has a vault that this command opened stay open, when there is a
    /// daemon to hold it (SPEC §28.5). Whether there is.
    pub(crate) fn holds_vault(&self, vault_id: i64, password: &str) -> bool {
        let Some(within) = &self.within else {
            return false;
        };
        within.vaults.hold(vault_id, password);
        true
    }

    /// Waits for a file job, showing how far it has got on a terminal.
    pub(crate) async fn wait(&self, job: Arc<FileJob>) -> Result<FileReport, Failure> {
        let core = self.core().await?;
        let listener = Arc::new(Progress {
            out: self.out.clone(),
            job: job.id(),
        });
        let subscription = core.subscribe(listener)?;
        let report = self.ended(job).await;
        subscription.cancel();
        self.out.progress_done();
        Ok(report?)
    }
}

/// Shows a job's progress as one line that replaces itself.
struct Progress {
    out: Out,
    job: u64,
}

impl EventListener for Progress {
    fn on_event(&self, event: Event) {
        let Event::FileProgress { job, progress } = event else {
            return;
        };
        if job != self.job {
            return;
        }
        let amount = match progress.bytes_total {
            Some(total) if total > 0 => format!(
                "{:>3}%  {} of {}",
                progress.bytes_done.saturating_mul(100) / total,
                out::size(progress.bytes_done),
                out::size(total)
            ),
            _ => out::size(progress.bytes_done),
        };
        let files = match progress.files_total {
            Some(total) if total > 1 => format!("  {}/{total} files", progress.files_done),
            _ => String::new(),
        };
        self.out
            .progress(&format!("{amount}{files}  {}", progress.path));
    }
}

/// A place in a location, as given on a command line.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    /// The location.
    pub location: LocationRecord,
    /// The path inside it. Empty for its root.
    pub path: String,
}

impl Target {
    /// The path of `name` inside this folder.
    pub(crate) fn child(&self, name: &str) -> String {
        join(&self.path, name)
    }

    /// As it would be typed.
    pub(crate) fn shown(&self) -> String {
        format!("{}:{}", self.location.name, self.path)
    }
}

/// Joins a folder's path and a name.
pub(crate) fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The last part of a path in a location.
pub(crate) fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Finds the one of `all` that `text` names: by exact name, else by
/// number (`7` or `#7`), else by name without regard to case when only
/// one fits.
pub(crate) fn pick<T>(
    what: &str,
    text: &str,
    all: Vec<T>,
    key: impl Fn(&T) -> (i64, &str),
) -> Result<T, Failure> {
    let position = |test: &dyn Fn(i64, &str) -> bool| -> Vec<usize> {
        all.iter()
            .enumerate()
            .filter(|(_, item)| {
                let (id, name) = key(item);
                test(id, name)
            })
            .map(|(index, _)| index)
            .collect()
    };
    let number = text.strip_prefix('#').unwrap_or(text).parse::<i64>().ok();
    let exact = position(&|_, name| name == text);
    let by_number = position(&|id, _| Some(id) == number);
    let folded = position(&|_, name| name.to_lowercase() == text.to_lowercase());
    let found = [exact, by_number, folded]
        .into_iter()
        .find(|matches| !matches.is_empty())
        .unwrap_or_default();
    match found.as_slice() {
        [index] => {
            let mut all = all;
            Ok(all.swap_remove(*index))
        }
        [] => {
            let mut names: Vec<String> = all.iter().map(|item| key(item).1.to_owned()).collect();
            names.sort();
            let known = if names.is_empty() {
                format!("there are no {what}s yet")
            } else {
                format!("there are: {}", names.join(", "))
            };
            Err(Failure::Core(
                FerryError::new(ErrorKind::NotFound, &format!("cli.{what}.not-found"))
                    .with_message(format!("no {what} is called \"{text}\"; {known}")),
            ))
        }
        _ => Err(Failure::Core(
            FerryError::new(ErrorKind::Conflict, &format!("cli.{what}.ambiguous")).with_message(
                format!("more than one {what} is called \"{text}\"; use its number"),
            ),
        )),
    }
}

/// Creates a directory only its owner can enter, and its parents.
fn make_private_dir(dir: &Path) -> Result<(), Failure> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(dir)
        .map_err(|error| Failure::io("cli.data-dir", dir, &error))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<(i64, String)> {
        vec![
            (1, "Papers".into()),
            (2, "7".into()),
            (7, "NAS".into()),
            (8, "nas".into()),
        ]
    }

    fn find(text: &str) -> Result<i64, Failure> {
        pick("location", text, items(), |item| (item.0, item.1.as_str())).map(|item| item.0)
    }

    #[test]
    fn a_name_wins_over_a_number_and_case_only_matters_when_it_must() {
        assert_eq!(find("Papers").unwrap(), 1);
        assert_eq!(find("papers").unwrap(), 1);
        assert_eq!(find("7").unwrap(), 2, "the location called 7, not number 7");
        assert_eq!(find("#7").unwrap(), 7);
        assert_eq!(find("8").unwrap(), 8);
        assert_eq!(find("NAS").unwrap(), 7);
        assert_eq!(find("nas").unwrap(), 8);
        let ambiguous = find("Nas").unwrap_err();
        assert_eq!(ambiguous.exit(), 7);
        let missing = find("Photos").unwrap_err();
        assert_eq!(missing.exit(), 5);
        assert!(missing.text().contains("7, NAS, Papers, nas"));
    }

    #[test]
    fn paths_join_without_a_leading_slash() {
        assert_eq!(join("", "a"), "a");
        assert_eq!(join("a/b", "c"), "a/b/c");
        assert_eq!(base_name("a/b/c.txt"), "c.txt");
        assert_eq!(base_name("c.txt"), "c.txt");
    }
}
