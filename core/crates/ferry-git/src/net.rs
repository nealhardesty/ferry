//! What needs the server: clone, fetch, push.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ferry_store::backend::net::{CertFingerprint, TlsOptions};
use git2::build::{CheckoutBuilder, RepoBuilder};
use git2::{AutotagOption, Direction, FetchOptions, FetchPrune, PushOptions, RemoteCallbacks};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::address::Address;
use crate::error::{Error, Kind, Result};
use crate::repo::{Repo, ShallowMark};
use crate::setup;
use crate::transport::{Op, during};

/// What Ferry knows of the remote is kept under this name, as git does.
pub(crate) const ORIGIN: &str = "origin";

/// A user name and a token, for one server.
#[derive(Clone)]
pub struct Credentials {
    pub(crate) user: String,
    pub(crate) secret: Zeroizing<String>,
}

impl Credentials {
    /// A user name and a token or password.
    #[must_use]
    pub fn new(user: impl Into<String>, secret: impl Into<String>) -> Self {
        Self {
            user: user.into(),
            secret: Zeroizing::new(secret.into()),
        }
    }

    /// GitHub takes any token beside this name.
    #[must_use]
    pub fn github(token: impl Into<String>) -> Self {
        Self::new("x-access-token", token)
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Credentials({}, ***)", self.user)
    }
}

/// What an operation is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Talking to the server.
    Connecting,
    /// Receiving objects.
    Receiving,
    /// Putting together what was received.
    Resolving,
    /// Committing.
    Committing,
    /// Moving local commits.
    Rebasing,
    /// Writing files.
    WritingFiles,
    /// Sending objects.
    Sending,
}

/// How far an operation has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// What it is doing.
    pub phase: Phase,
    /// How much is done.
    pub done: u64,
    /// Of how much; 0 when not known.
    pub total: u64,
    /// Bytes received or sent.
    pub bytes: u64,
}

/// Told how far an operation has got, often.
pub type Watcher = Arc<dyn Fn(Progress) + Send + Sync>;

/// A remote and the means to reach it.
#[derive(Clone)]
pub struct Net {
    address: Address,
    op: Arc<Op>,
    watcher: Watcher,
}

impl fmt::Debug for Net {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Net({})", self.address.as_str())
    }
}

/// What a fetch brought.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Fetched {
    pub(crate) bytes: u64,
}

impl Net {
    /// The remote at `address`.
    ///
    /// `pinned`: the only certificate to trust, as 64 hex digits
    /// (SPEC §8.7). `handle`: the runtime the client works on; the calls
    /// that use this block one of its blocking threads.
    ///
    /// # Errors
    ///
    /// `Unsupported` for a fingerprint that is not one.
    pub fn new(
        address: Address,
        credentials: Option<Credentials>,
        pinned: Option<&str>,
        handle: tokio::runtime::Handle,
        cancel: CancellationToken,
        watcher: Watcher,
    ) -> Result<Self> {
        let mut tls = TlsOptions::new();
        if let Some(pinned) = pinned {
            tls = tls.with_pinned(CertFingerprint::from_hex(pinned)?);
        }
        let client = ferry_store::backend::net::client(&tls)?;
        Ok(Self {
            op: Arc::new(Op {
                client,
                handle,
                cancel,
                credentials,
                address: address.clone(),
                moved: Mutex::default(),
                failure: Mutex::default(),
            }),
            address,
            watcher,
        })
    }

    /// The remote's address.
    #[must_use]
    pub fn address(&self) -> &Address {
        &self.address
    }

    pub(crate) fn tell(&self, phase: Phase, done: u64, total: u64, bytes: u64) {
        (self.watcher)(Progress {
            phase,
            done,
            total,
            bytes,
        });
    }

    /// # Errors
    ///
    /// `Cancelled` once it was.
    pub(crate) fn check(&self) -> Result<()> {
        if self.op.cancel.is_cancelled() {
            Err(Error::cancelled())
        } else {
            Ok(())
        }
    }

    /// `mark`: libgit2 writes `.git/shallow` once all is received, and says
    /// nothing before it does.
    fn receiving(&self, mark: Option<ShallowMark>) -> RemoteCallbacks<'static> {
        let mut callbacks = RemoteCallbacks::new();
        let net = self.clone();
        callbacks.transfer_progress(move |at| {
            if at.received_objects() >= at.total_objects()
                && let Some(mark) = &mark
            {
                mark.set();
            }
            let n = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
            let bytes = n(at.received_bytes());
            if at.received_objects() < at.total_objects() || at.total_deltas() == 0 {
                net.tell(
                    Phase::Receiving,
                    n(at.received_objects()),
                    n(at.total_objects()),
                    bytes,
                );
            } else {
                net.tell(
                    Phase::Resolving,
                    n(at.indexed_deltas()),
                    n(at.total_deltas()),
                    bytes,
                );
            }
            net.check().is_ok()
        });
        callbacks
    }

    /// Learns what the remote has: its branches, under
    /// `refs/remotes/origin`, and which is its default.
    pub(crate) fn fetch(&self, repo: &Repo, depth: Option<i32>) -> Result<Fetched> {
        self.check()?;
        repo.must_be_at(&self.address)?;
        self.tell(Phase::Connecting, 0, 0, 0);
        let ours = format!("refs/remotes/{}", repo.remote_name());
        // The one `+` in this crate: it is about what Ferry knows of the
        // remote, not about the remote or a local branch.
        let track = format!("+refs/heads/*:{ours}/*");
        let mark = repo.shallow_mark()?;
        during(&self.op, || {
            let mut remote = repo.git.remote_anonymous(self.address.as_str())?;
            let mut options = FetchOptions::new();
            options
                .remote_callbacks(self.receiving(Some(mark)))
                .prune(FetchPrune::On)
                .update_fetchhead(false)
                .download_tags(AutotagOption::Auto);
            if let Some(depth) = depth {
                options.depth(depth);
            }
            remote.fetch(&[track.as_str()], Some(&mut options), Some("ferry: fetch"))?;
            let bytes = u64::try_from(remote.stats().received_bytes()).unwrap_or(0);
            if let Ok(name) = remote.default_branch()
                && let Ok(name) = name.as_str()
                && let Some(name) = name.strip_prefix("refs/heads/")
            {
                let _ = repo.git.reference_symbolic(
                    &format!("{ours}/HEAD"),
                    &format!("{ours}/{name}"),
                    true,
                    "ferry: fetch",
                );
            }
            Ok(Fetched { bytes })
        })
    }

    /// Sends a branch to the remote's branch of the same name. **Never by force**:
    /// the remote's own check and libgit2's both refuse a push that would
    /// drop a commit the remote has.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `git.push.behind`, when the remote has commits the
    /// branch does not.
    pub(crate) fn push(&self, repo: &Repo, branch: &str) -> Result<()> {
        self.check()?;
        repo.must_be_at(&self.address)?;
        self.tell(Phase::Connecting, 0, 0, 0);
        let refused: Arc<Mutex<Option<String>>> = Arc::default();
        let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
        let pushed = during(&self.op, || {
            let mut callbacks = RemoteCallbacks::new();
            let net = self.clone();
            callbacks.push_transfer_progress(move |done, total, bytes| {
                let n = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
                net.tell(Phase::Sending, n(done), n(total), n(bytes));
            });
            let refused = Arc::clone(&refused);
            callbacks.push_update_reference(move |_, status| {
                if let Some(status) = status {
                    *refused.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(status.to_owned());
                }
                Ok(())
            });
            let mut options = PushOptions::new();
            options
                .remote_callbacks(callbacks)
                .packbuilder_parallelism(2);
            let mut remote = repo.git.remote_anonymous(self.address.as_str())?;
            match remote.push(&[refspec.as_str()], Some(&mut options)) {
                Err(error) if error.code() == git2::ErrorCode::NotFastForward => {
                    Ok(Err(Error::new(Kind::Conflict, "git.push.behind")))
                }
                other => other.map(Ok),
            }
        });
        pushed??;
        let refused = refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match refused {
            Some(why) => Err(refusal(&why)),
            None => Ok(()),
        }
    }

    /// The remote's branch heads, asked now, without receiving anything.
    pub(crate) fn heads(&self) -> Result<Vec<String>> {
        self.check()?;
        setup::ready()?;
        during(&self.op, || {
            let mut remote = git2::Remote::create_detached(self.address.as_str())?;
            let connection = remote.connect_auth(Direction::Fetch, None, None)?;
            let heads = connection
                .list()?
                .iter()
                .filter_map(|head| head.name().strip_prefix("refs/heads/"))
                .map(str::to_owned)
                .collect();
            Ok(heads)
        })
    }

    /// Checks that the remote answers and the sign-in works, and returns
    /// its branches.
    ///
    /// # Errors
    ///
    /// As every call that uses the network.
    pub fn test(&self) -> Result<Vec<String>> {
        self.heads()
    }
}

/// Reads why a server did not take a branch.
fn refusal(why: &str) -> Error {
    let lower = why.to_ascii_lowercase();
    let moved = [
        "non-fast-forward",
        "fetch first",
        "stale info",
        "failed to update ref",
        "cannot lock ref",
        "incorrect old value",
        "reference already exists",
    ]
    .iter()
    .any(|sign| lower.contains(sign));
    if moved {
        Error::new(Kind::Conflict, "git.push.behind").saying(why)
    } else if lower.contains("workflow") {
        Error::new(Kind::Permission, "git.push.workflow").saying(why)
    } else {
        Error::new(Kind::Permission, "git.push.rejected").saying(why)
    }
}

/// What to clone, and how much of it.
#[derive(Debug, Clone, Default)]
pub struct CloneOptions {
    /// The branch. `None`: the remote's default.
    pub branch: Option<String>,
    /// Only this many of the latest commits.
    pub depth: Option<u32>,
    /// Kept inside `.git` from before the folder takes its place, so that
    /// it can be told from any other folder of that name: [`mark_of`].
    pub mark: Option<String>,
}

fn mark_file(folder: &Path) -> PathBuf {
    folder.join(".git").join("ferry").join("cloned")
}

/// The mark a clone was given, if the folder has one.
///
/// # Errors
///
/// When it cannot be told.
pub fn mark_of(folder: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(mark_file(folder)) {
        Ok(mark) => Ok(Some(mark)),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Takes the mark off again. Best effort: it is in nobody's way.
pub fn unmark(folder: &Path) {
    let _ = std::fs::remove_file(mark_file(folder));
}

/// On the disk before the folder is moved: without it nobody would know the
/// folder again.
fn mark(folder: &Path, mark: &str) -> std::io::Result<()> {
    use std::io::Write;
    let at = mark_file(folder);
    if let Some(above) = at.parent() {
        std::fs::create_dir_all(above)?;
    }
    let mut file = std::fs::File::create(at)?;
    file.write_all(mark.as_bytes())?;
    file.sync_all()
}

/// A clone is made under a name of this form beside the place it is for,
/// and renamed when it is whole.
const PARTIAL: &str = ".ferry-clone-";

static CLONING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// Whether a leftover of this name was made by a process that is gone.
fn abandoned(path: &Path) -> bool {
    let active = CLONING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|active| active.contains(path));
    if active {
        return false;
    }
    let Some(pid) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(PARTIAL))
        .and_then(|rest| rest.split('-').next())
        .and_then(|pid| pid.parse::<i32>().ok())
        .and_then(rustix::process::Pid::from_raw)
    else {
        return false;
    };
    pid == rustix::process::getpid()
        || rustix::process::test_kill_process(pid) == Err(rustix::io::Errno::SRCH)
}

/// Removes what clones that were cut off left in `parent`.
pub fn sweep_clones(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let named = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(PARTIAL));
        if named && entry.path().is_dir() && abandoned(&entry.path()) {
            let _ = ferry_store::remove::remove_dir_all(&entry.path());
        }
    }
}

/// Clones into `folder`, which must not be there yet. Canceled or failed,
/// nothing is left; cut off, what is left has a name of its own and goes
/// with the next clone beside it.
///
/// # Errors
///
/// `Conflict`, code `git.clone.exists`, when something is there already;
/// `NotFound`, code `git.branch.missing`, when the remote has no such
/// branch.
pub fn clone(net: &Net, folder: &Path, options: &CloneOptions) -> Result<Repo> {
    setup::ready()?;
    net.check()?;
    let exists = || Error::new(Kind::Conflict, "git.clone.exists").at(folder.to_string_lossy());
    if std::fs::symlink_metadata(folder).is_ok() {
        return Err(exists());
    }
    let parent = folder
        .parent()
        .ok_or_else(|| Error::internal("a clone needs a folder to be in"))?;
    std::fs::create_dir_all(parent).map_err(|error| Error::io(parent, &error))?;
    sweep_clones(parent);
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let partial = parent.join(format!(
        "{PARTIAL}{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let claim = Claim::on(partial.clone());

    if let Some(branch) = &options.branch
        && !net.heads()?.contains(branch)
    {
        return Err(Error::new(Kind::NotFound, "git.branch.missing").at(branch));
    }
    net.tell(Phase::Connecting, 0, 0, 0);
    let cloned = during(&net.op, || {
        let mut fetch = FetchOptions::new();
        fetch
            .remote_callbacks(net.receiving(None))
            .update_fetchhead(false);
        if let Some(depth) = options.depth {
            fetch.depth(i32::try_from(depth.max(1)).unwrap_or(i32::MAX - 1));
        }
        let mut checkout = CheckoutBuilder::new();
        let watched = net.clone();
        checkout.safe().progress(move |_, done, total| {
            let n = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
            watched.tell(Phase::WritingFiles, n(done), n(total), 0);
        });
        // A clone that was canceled while files are written stops at the
        // next one.
        let stop = net.clone();
        checkout.notify_on(git2::CheckoutNotificationType::all());
        checkout.notify(move |_, _, _, _, _| stop.check().is_ok());
        let mut builder = RepoBuilder::new();
        builder.fetch_options(fetch).with_checkout(checkout);
        if let Some(branch) = &options.branch {
            builder.branch(branch)?;
        }
        // The first moment there is a repository, and before any file.
        builder.remote_create(|made, name, url| {
            setup::refuse_look_alikes(made)?;
            made.remote(name, url)
        });
        builder.clone(net.address.as_str(), &partial).map(drop)
    });
    cloned?;
    net.check()?;
    {
        let made = Repo::open(&partial)?;
        if options.branch.is_none()
            && made.head_id().is_none()
            && made.git.references_glob("refs/remotes/*")?.next().is_none()
        {
            // An empty repository does not say what its first branch is to
            // be, and libgit2 then says `master`. The hosts say `main`.
            made.git.set_head("refs/heads/main")?;
        }
    }
    Repo::adopt(&partial)?;
    if let Some(name) = &options.mark {
        mark(&partial, name).map_err(|error| Error::io(folder, &error))?;
    }
    // A rename onto an empty folder would succeed; onto anything else not.
    if std::fs::symlink_metadata(folder).is_ok() {
        return Err(exists());
    }
    std::fs::rename(&partial, folder).map_err(|error| Error::io(folder, &error))?;
    drop(claim);
    Repo::open(folder)
}

/// The partial folder of a clone under way; whatever is there goes when
/// this does.
struct Claim(PathBuf);

impl Claim {
    fn on(path: PathBuf) -> Self {
        CLONING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(HashSet::new)
            .insert(path.clone());
        Self(path)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let _ = ferry_store::remove::remove_dir_all(&self.0);
        if let Some(active) = CLONING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            active.remove(&self.0);
        }
    }
}
