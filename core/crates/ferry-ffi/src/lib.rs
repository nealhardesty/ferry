//! The boundary: the only crate the apps link.
//!
//! `ferry-ffi` owns the runtime and exposes the whole core as a few dozen
//! coarse calls ("list this folder", "plan this sync", "run this plan"),
//! with progress reported as one stream of typed events. UniFFI generates
//! its Swift and Kotlin forms; the command-line tool uses the same calls
//! directly (ARCHITECTURE §9).
//!
//! # Rules of the boundary
//!
//! * Every call is asynchronous. The interface thread is never blocked.
//! * Records are plain values. Nothing on the app side holds a pointer into
//!   core state except opaque handles.
//! * File content does not cross the boundary: the core reads and writes
//!   files by path. The exception is small reads under 1 MB, for the editor
//!   and previews.
//! * Long lists are paged. Errors arrive as one typed error.
//! * Secrets cross only at the moment of use and are never returned to the
//!   app once stored, apart from share passwords.
//! * The app and the core are always built from the same commit, so the
//!   boundary carries no version negotiation.
//!
//! The core cannot reach the Keychain, picked folders, system transfer
//! sessions or network state by itself. The app supplies each as an object
//! the core calls back into (ARCHITECTURE §9.3).
//!
//! Today this crate holds one real thing: the build's identity, which the
//! command-line tool prints and the apps will show on their About screens.

use std::fmt;

// The crates below are the core. They are named here so the dependency
// graph in ARCHITECTURE §4 is real from the first commit, before any of
// them has an API to call.
use ferry_db as _;
use ferry_engine as _;
use ferry_git as _;
use ferry_ops as _;
use ferry_serve as _;
use ferry_store as _;
use ferry_vault as _;

/// The identity of a build: what the About screen and `ferry --version` show.
///
/// The format is fixed by SPEC §24: version, build number in parentheses,
/// short commit, as in `0.3.0-beta.2 (412) a1b2c3d`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildInfo {
    /// The full semantic version, from the `VERSION` file.
    pub version: &'static str,
    /// The build number: the count of commits on the main branch.
    /// `None` when the crate was built by bare `cargo` instead of `make`.
    pub build: Option<&'static str>,
    /// The short commit hash. `None` when built by bare `cargo`.
    pub commit: Option<&'static str>,
}

impl BuildInfo {
    /// The identity of the build this code was compiled into.
    ///
    /// `make` exports `FERRY_BUILD` and `FERRY_COMMIT`; a bare `cargo build`
    /// leaves them unset and the output says so instead of guessing.
    #[must_use]
    pub const fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
            build: option_env!("FERRY_BUILD"),
            commit: option_env!("FERRY_COMMIT"),
        }
    }

    /// Whether this is a pre-release build, such as `0.3.0-beta.2`.
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        self.version.contains('-')
    }
}

impl fmt::Display for BuildInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}) {}",
            self.version,
            self.build.filter(|b| !b.is_empty()).unwrap_or("dev"),
            self.commit.filter(|c| !c.is_empty()).unwrap_or("unknown"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_in_the_about_screen_format() {
        let info = BuildInfo {
            version: "0.3.0-beta.2",
            build: Some("412"),
            commit: Some("a1b2c3d"),
        };
        assert_eq!(info.to_string(), "0.3.0-beta.2 (412) a1b2c3d");
        assert!(info.is_prerelease());
    }

    #[test]
    fn says_so_when_built_outside_make() {
        let info = BuildInfo {
            version: "1.0.0",
            build: None,
            commit: Some(""),
        };
        assert_eq!(info.to_string(), "1.0.0 (dev) unknown");
        assert!(!info.is_prerelease());
    }

    #[test]
    fn current_version_is_the_workspace_version() {
        assert_eq!(BuildInfo::current().version, env!("CARGO_PKG_VERSION"));
    }
}
