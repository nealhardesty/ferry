//! A folder as the setup file names it (SPEC §28.4): a path of this
//! computer, or `name:path` in a connection, a vault or a named location.

use std::collections::BTreeSet;

/// This user's home folder, for `~`.
#[derive(Debug, Clone, Default)]
pub struct Home(pub(crate) Option<String>);

impl Home {
    /// The home folder at `path`. An empty or relative one is none.
    #[must_use]
    pub fn new(path: Option<&str>) -> Self {
        Self(
            path.filter(|path| path.starts_with('/'))
                .map(|path| path.trim_end_matches('/').to_owned())
                .filter(|path| !path.is_empty()),
        )
    }
}

/// A folder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// A folder of this computer, by its whole path.
    Here(String),
    /// A folder in a connection, a vault or a named location.
    In {
        /// Whose.
        name: String,
        /// Where in it. Empty: the whole of it.
        path: String,
    },
}

/// Parts joined by one slash each.
fn parts(path: &str) -> String {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    parts.join("/")
}

/// Why a name cannot be used in the setup file, if it cannot.
#[must_use]
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("a name cannot be empty")
    } else if name.trim() != name {
        Some("a name does not begin or end with a space")
    } else if name.contains(':') {
        Some("a name has no \":\" in it: that divides a name from a folder")
    } else if name.starts_with(['/', '~']) {
        Some("a name does not begin with \"/\" or \"~\": that is a folder of this computer")
    } else if name.chars().any(char::is_control) {
        Some("a name is one line of text")
    } else {
        None
    }
}

impl Place {
    /// Reads a folder. `names` are all the names there are.
    pub(crate) fn read(text: &str, home: &Home, names: &BTreeSet<String>) -> Result<Self, String> {
        if text == "~" || text.starts_with("~/") {
            let Some(home) = &home.0 else {
                return Err("there is no home folder here: write the whole path".to_owned());
            };
            let rest = parts(&text[1..]);
            return Ok(Self::Here(if rest.is_empty() {
                home.clone()
            } else {
                format!("{home}/{rest}")
            }));
        }
        if text.starts_with('/') {
            return Ok(Self::here(text));
        }
        let Some((name, path)) = text.split_once(':') else {
            return Err(if names.contains(text) {
                format!("write \"{text}:\" for all of {text}, or \"{text}:folder\"")
            } else {
                "a folder is \"~/folder\", \"/whole/path\" or \"name:folder\"".to_owned()
            });
        };
        if !names.contains(name) {
            let known = crate::read::nearest(name, names.iter().map(String::as_str));
            return Err(format!(
                "there is no connection, vault or location \"{name}\" in this file{known}"
            ));
        }
        let path = parts(path);
        if path.split('/').any(|part| part == "..") {
            return Err("a folder is written without \"..\"".to_owned());
        }
        Ok(Self::In {
            name: name.to_owned(),
            path,
        })
    }

    /// The folder of this computer with this whole path.
    #[must_use]
    pub fn here(path: &str) -> Self {
        Self::Here(format!("/{}", parts(path)))
    }

    /// As it is written in the file.
    #[must_use]
    pub fn write(&self, home: &Home) -> String {
        match self {
            Self::Here(path) => match &home.0 {
                Some(home) if path == home => "~/".to_owned(),
                Some(home) => path
                    .strip_prefix(home)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .map_or_else(|| path.clone(), |rest| format!("~/{rest}")),
                None => path.clone(),
            },
            Self::In { name, path } => format!("{name}:{path}"),
        }
    }

    /// The folder `path` in this one.
    #[must_use]
    pub(crate) fn join(&self, path: &str) -> Self {
        match self {
            Self::Here(above) => Self::here(&format!("{above}/{path}")),
            Self::In { name, path: above } => Self::In {
                name: name.clone(),
                path: parts(&format!("{above}/{path}")),
            },
        }
    }
}
