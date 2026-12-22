//! The build's identity: what the About screen and `ferry --version` show.

use std::fmt;

/// The identity of a build.
///
/// The format is fixed by SPEC §24: version, build number in parentheses,
/// short commit, as in `0.3.0-beta.2 (412) a1b2c3d`. The apps show
/// [`BuildInfo::summary`] and never assemble the line themselves, so both
/// platforms and the command-line tool always agree.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct BuildInfo {
    /// The full semantic version, from the `VERSION` file.
    pub version: String,
    /// The build number: the count of commits on the main branch.
    /// `None` when the crate was built by bare `cargo` instead of `make`.
    pub build: Option<String>,
    /// The short commit hash. `None` when built by bare `cargo`.
    pub commit: Option<String>,
}

impl BuildInfo {
    /// The identity of the build this code was compiled into.
    ///
    /// `make` exports `FERRY_BUILD` and `FERRY_COMMIT`; a bare `cargo build`
    /// leaves them unset and the output says so instead of guessing.
    #[must_use]
    pub fn current() -> Self {
        let given =
            |value: Option<&'static str>| value.filter(|text| !text.is_empty()).map(str::to_owned);
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            build: given(option_env!("FERRY_BUILD")),
            commit: given(option_env!("FERRY_COMMIT")),
        }
    }
}

#[uniffi::export]
impl BuildInfo {
    /// Whether this is a pre-release build, such as `0.3.0-beta.2`.
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        self.version.contains('-')
    }

    /// The one line shown to people: `0.3.0-beta.2 (412) a1b2c3d`.
    #[must_use]
    pub fn summary(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for BuildInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let or = |value: &Option<String>, fallback: &'static str| {
            value
                .as_deref()
                .filter(|text| !text.is_empty())
                .unwrap_or(fallback)
                .to_owned()
        };
        write!(
            f,
            "{} ({}) {}",
            self.version,
            or(&self.build, "dev"),
            or(&self.commit, "unknown"),
        )
    }
}

/// The identity of the build the app linked. Needs no running core, so the
/// About screen can show it even when the core failed to start.
#[uniffi::export]
#[must_use]
pub fn build_info() -> BuildInfo {
    BuildInfo::current()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_in_the_about_screen_format() {
        let info = BuildInfo {
            version: "0.3.0-beta.2".to_owned(),
            build: Some("412".to_owned()),
            commit: Some("a1b2c3d".to_owned()),
        };
        assert_eq!(info.to_string(), "0.3.0-beta.2 (412) a1b2c3d");
        assert_eq!(info.summary(), info.to_string());
        assert!(info.is_prerelease());
    }

    #[test]
    fn says_so_when_built_outside_make() {
        let info = BuildInfo {
            version: "1.0.0".to_owned(),
            build: None,
            commit: Some(String::new()),
        };
        assert_eq!(info.to_string(), "1.0.0 (dev) unknown");
        assert!(!info.is_prerelease());
    }

    #[test]
    fn current_version_is_the_workspace_version() {
        assert_eq!(BuildInfo::current().version, env!("CARGO_PKG_VERSION"));
        assert_eq!(build_info(), BuildInfo::current());
    }
}
