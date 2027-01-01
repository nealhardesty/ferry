//! What every command has to hand: the core, the output, and the ways to
//! name a location, a connection or a vault on a command line.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ferry_daemon::lock::{self, DataLock, Holder, Tried};
use ferry_ffi::{
    BuildInfo, ConnectionRecord, Core, CoreConfig, ErrorKind, Event, EventListener, FerryError,
    FileJob, FileReport, LocationKind, LocationRecord, Services, VaultStatus,
};

use crate::args::Args;
use crate::fail::Failure;
use crate::out::{self, Out};
use crate::prompt::{self, Secret, Source};
use crate::secrets::Choice;

/// The environment variable that names the data directory.
pub(crate) const ENV_DATA_DIR: &str = "FERRY_DATA_DIR";
/// The environment variable that chooses the secret store.
pub(crate) const ENV_SECRETS: &str = "FERRY_SECRETS";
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
    /// Where the database is.
    pub data_dir: PathBuf,
    /// Which secret store was chosen.
    pub secrets: Choice,
    /// `--password-stdin` was given.
    pub password_stdin: bool,
    /// `--skip-unreadable` was given to a command that reads
    /// ([`App::skip_unreadable`]).
    skip_unreadable: std::sync::atomic::AtomicBool,
    /// What this is, for another ferry that finds the data folder open:
    /// `ferry sync run`.
    what: String,
    /// How long another ferry is waited for.
    wait: Duration,
    /// Held from before the core starts until after it has stopped.
    lock: Mutex<Option<DataLock>>,
    core: OnceLock<Arc<Core>>,
}

/// How long another ferry is waited for when nothing is said.
const WAIT: Duration = Duration::from_secs(10);

/// How often a data folder that is open elsewhere is asked for again.
const ASK_AGAIN: Duration = Duration::from_millis(25);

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
fn default_data_dir() -> Result<PathBuf, Failure> {
    let home = || {
        std::env::var_os("HOME")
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
    match std::env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty()) {
        Some(dir) => Ok(PathBuf::from(dir).join("ferry")),
        None => Ok(home()?.join(".local/share/ferry")),
    }
}

/// This machine's distance from UTC now, in minutes east, as `date`
/// says it: conflict copies and trash folders are named by local time.
fn utc_offset_minutes() -> Option<i32> {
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

impl App {
    /// Reads the global flags and the environment.
    /// `what` is the command's name.
    pub(crate) fn new(what: &str, args: &Args) -> Result<Self, Failure> {
        let data_dir = match args.value("data-dir").map(PathBuf::from).or_else(|| {
            std::env::var_os(ENV_DATA_DIR)
                .filter(|d| !d.is_empty())
                .map(PathBuf::from)
        }) {
            Some(dir) => dir,
            None => default_data_dir()?,
        };
        let env = std::env::var(ENV_SECRETS).ok();
        let secrets =
            Choice::from(args.value("secrets"), env.as_deref()).map_err(Failure::usage)?;
        Ok(Self {
            out: Out::new(args.has("json")),
            data_dir,
            secrets,
            password_stdin: args.has("password-stdin"),
            skip_unreadable: std::sync::atomic::AtomicBool::new(false),
            what: format!("ferry {what}"),
            wait: args.number("wait")?.map_or(WAIT, Duration::from_secs),
            lock: Mutex::new(None),
            core: OnceLock::new(),
        })
    }

    /// Takes the lock on the data folder, waiting for whoever has it
    /// (SPEC §28.2).
    async fn take_lock(&self, dir: &Path) -> Result<DataLock, Failure> {
        let started = Instant::now();
        let mut said = false;
        loop {
            let tried = lock::try_lock(dir, &self.what, &BuildInfo::current().summary());
            let holder = match tried {
                Ok(Tried::Ours(lock)) => return Ok(lock),
                Ok(Tried::Theirs(holder)) => holder,
                Err(error) => return Err(Failure::io("cli.lock", dir, &error)),
            };
            let name = named(holder.as_ref());
            if started.elapsed() >= self.wait {
                return Err(Failure::Busy(format!(
                    "{name} has the data folder open, and one ferry at a time can. Nothing was done"
                )));
            }
            if !said && started.elapsed() >= SAY_SO {
                said = true;
                self.out.note(&format!("waiting for {name}"));
            }
            tokio::time::sleep(ASK_AGAIN).await;
        }
    }

    /// The core, started on first use: a command that needs none (help,
    /// completions) never creates a data directory.
    pub(crate) async fn core(&self) -> Result<Arc<Core>, Failure> {
        if let Some(core) = self.core.get() {
            return Ok(Arc::clone(core));
        }
        make_private_dir(&self.data_dir)?;
        let dir = std::fs::canonicalize(&self.data_dir)
            .map_err(|error| Failure::io("cli.data-dir", &self.data_dir, &error))?;
        let lock = self.take_lock(&dir).await?;
        *self.lock.lock().unwrap_or_else(PoisonError::into_inner) = Some(lock);
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        let config = CoreConfig {
            documents_dir: text(dir.join("documents")),
            support_dir: text(dir.clone()),
            caches_dir: text(dir.join("cache")),
            temp_dir: text(dir.join("tmp")),
        };
        let services = Services {
            secrets: self.secrets.open(&dir),
            platform_stores: Vec::new(),
        };
        let core = Core::start(config, services).await?;
        if let Some(minutes) = utc_offset_minutes() {
            core.set_utc_offset_minutes(minutes);
        }
        Ok(Arc::clone(self.core.get_or_init(|| core)))
    }

    /// Stops the core, if a command started it: vaults lock, connections
    /// close, the database is closed cleanly.
    pub(crate) async fn finish(&self) {
        if let Some(core) = self.core.get() {
            core.stop().await;
        }
        // Only now may another ferry open the folder.
        self.lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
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
            self.skip_unreadable
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Unlocks a vault for this one command. A vault's keys never outlive
    /// the process (SPEC §10.5), so every command that looks inside one
    /// unlocks it: with the password ferry was asked to keep, or else
    /// with one from `--password-stdin`, `FERRY_VAULT_PASSWORD` or the
    /// terminal.
    pub(crate) async fn unlock(&self, vault_id: i64) -> Result<VaultStatus, Failure> {
        let core = self.core().await?;
        let status = core.vault(vault_id).await?;
        if status.unlocked {
            return Ok(status);
        }
        let skip = self
            .skip_unreadable
            .load(std::sync::atomic::Ordering::Relaxed);
        match core.unlock_vault(vault_id, None, skip).await {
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
        prompt::secret(Source {
            stdin: self.password_stdin,
            env: ENV_VAULT_PASSWORD,
            question: &question,
            confirm: new,
        })
    }

    /// Waits for a file job, showing how far it has got on a terminal.
    pub(crate) async fn wait(&self, job: Arc<FileJob>) -> Result<FileReport, Failure> {
        let core = self.core().await?;
        let listener = Arc::new(Progress {
            out: self.out,
            job: job.id(),
        });
        let subscription = core.subscribe(listener)?;
        let report = job.wait().await;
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
