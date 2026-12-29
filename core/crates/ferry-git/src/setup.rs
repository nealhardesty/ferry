//! libgit2, prepared once for the whole process.

use std::sync::OnceLock;

use git2::transport::Transport;
use git2::{ConfigLevel, Repository, opts};

use crate::error::{Error, Result};
use crate::transport::Http;

static READY: OnceLock<std::result::Result<(), String>> = OnceLock::new();

/// Prepares libgit2. Every way into this crate that touches a repository
/// calls it first.
pub(crate) fn ready() -> Result<()> {
    READY
        .get_or_init(|| prepare().map_err(|error| error.message().to_owned()))
        .clone()
        .map_err(Error::internal)
}

/// The one place in this crate with unsafe code (ARCHITECTURE §4.1).
///
/// * Ferry's own transport answers for `https` and `http`.
/// * No configuration outside the repository is read. A phone has none; on
///   a computer, what the command-line tool does must not hang on, or be
///   redirected by, the settings of the git that is installed there.
/// * A repository may belong to another user of the system: files on
///   Android's shared storage always do. The check exists to keep git from
///   running commands a stranger's repository names, and libgit2 runs none:
///   no hooks, no filters, no pagers.
/// * What is written into `.git` is on the disk before it is relied on: a
///   phone's battery ends without notice (SPEC §11.2).
#[allow(unsafe_code)]
fn prepare() -> std::result::Result<(), git2::Error> {
    // SAFETY: these functions change state of the whole process and must
    // not run at the same time as another use of libgit2. `READY` runs
    // this once, and everything in this crate that uses a repository or a
    // remote waits for it first.
    unsafe {
        for scheme in ["https", "http"] {
            git2::transport::register(scheme, |remote| {
                Transport::smart(remote, true, Http::new())
            })?;
        }
        for level in [ConfigLevel::System, ConfigLevel::Global, ConfigLevel::XDG] {
            opts::set_search_path(level, "")?;
        }
        opts::set_verify_owner_validation(false)?;
        let on: std::ffi::c_int = 1;
        let set = libgit2_sys::git_libgit2_opts(
            libgit2_sys::GIT_OPT_ENABLE_FSYNC_GITDIR as std::ffi::c_int,
            on,
        );
        if set < 0 {
            return Err(git2::Error::from_str(
                "the option to sync files is not known",
            ));
        }
    }
    Ok(())
}

/// Refuses, on every system, the names an Apple disk takes for `.git`
/// (`.g\u{200c}it`). libgit2 does so by itself only on Apple's: elsewhere
/// such a folder is an ordinary one until a sync carries it to a Mac.
pub(crate) fn refuse_look_alikes(repo: &Repository) -> std::result::Result<(), git2::Error> {
    const KEY: &str = "core.protectHFS";
    if cfg!(target_vendor = "apple") {
        return Ok(());
    }
    let mut config = repo.config()?;
    if config.get_bool(KEY).unwrap_or(false) {
        return Ok(());
    }
    config.set_bool(KEY, true)
}
