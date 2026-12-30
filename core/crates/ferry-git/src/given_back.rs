//! What a person has to be told: Ferry gave a file back that another program
//! saved while a move was under way.
//!
//! The list is in `.git/ferry`, so it goes with the repository and no name
//! gets into Ferry's own data. A file is in it before it goes back, marked as
//! going: ending at any moment loses neither, and nothing is said that is not
//! so.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::repo::{Changing, Repo};

const LIST: &str = "given-back.json";
/// More than anybody reads one by one.
const MOST: usize = 1000;
/// A larger list is not one Ferry wrote.
const LARGEST: u64 = 4 << 20;
/// The name of a file whose own was not kept.
pub(crate) const NAMELESS: &str = "File kept by Ferry";

/// A file another program saved while Ferry was replacing it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenBack {
    /// Its path. Empty: 0.8.0 or 0.8.1 left it and did not keep its name.
    pub path: String,
    /// Where that version is now: the same path, or a name beside it because
    /// a newer file was there already.
    pub now_at: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}

/// As it is in the list.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    #[serde(flatten)]
    file: GivenBack,
    /// It is about to go there, and nothing is said of it yet.
    #[serde(default)]
    going: bool,
}

/// Whether a path from the list stays in the working copy. Anybody could
/// have written the list.
fn is_inside(path: &str) -> bool {
    let mut parts = Path::new(path).components().peekable();
    let is_git = |part: &Component<'_>| part.as_os_str().eq_ignore_ascii_case(".git");
    parts.peek().is_some_and(|first| !is_git(first))
        && parts.all(|part| matches!(part, Component::Normal(_)))
}

impl Repo {
    fn given_back_list(&self) -> PathBuf {
        self.git.path().join("ferry").join(LIST)
    }

    fn entries(&self) -> Vec<Entry> {
        let path = self.given_back_list();
        if !fs::symlink_metadata(&path).is_ok_and(|found| found.is_file() && found.len() <= LARGEST)
        {
            return Vec::new();
        }
        let mut all: Vec<Entry> = fs::read(path)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        all.retain(|one| {
            is_inside(&one.file.now_at) && (one.file.path.is_empty() || is_inside(&one.file.path))
        });
        all
    }

    /// The files that were given back and that nobody has read about yet,
    /// oldest first. One that went beside another and is gone since is left
    /// out.
    pub fn given_back(&self) -> Vec<GivenBack> {
        self.entries()
            .into_iter()
            .filter(|one| !one.going)
            .map(|one| one.file)
            .filter(|file| file.now_at == file.path || self.is_there(&file.now_at))
            .collect()
    }

    fn is_there(&self, path: &str) -> bool {
        // One that cannot be looked at is still told of.
        self.stamp_at(path).map_or(true, |there| there.is_some())
    }

    /// A file is about to go back. Never fails, as the two below: it goes
    /// back even if nothing can be said about it.
    pub(crate) fn gives_back(&self, path: &str, now_at: &str) {
        let mut all = self.entries();
        all.retain(|one| !(one.going && one.file.path == path));
        let last = all.iter().map(|one| one.file.at_ms).max();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_millis()).ok())
            .unwrap_or_default();
        let file = GivenBack {
            path: path.to_owned(),
            now_at: now_at.to_owned(),
            // No two are the same: it tells one from another of the same
            // path.
            at_ms: last.map_or(now, |last| now.max(last.saturating_add(1))),
        };
        all.push(Entry { file, going: true });
        let _ = self.keep_entries(all);
    }

    /// It is there.
    pub(crate) fn gave_it_back(&self, now_at: &str) {
        let mut all = self.entries();
        // What was there before was no edit, or is where this one is now.
        all.retain(|one| one.going || one.file.now_at != now_at);
        for one in all.iter_mut().filter(|one| one.file.now_at == now_at) {
            one.going = false;
        }
        let _ = self.keep_entries(all);
    }

    /// Ferry ended while files went back. The rest has gone by now, so what
    /// is still about to go went, or does not need to.
    pub(crate) fn settle_given_back(&self) {
        let mut all = self.entries();
        if all.iter().any(|one| one.going) {
            all.retain(|one| !one.going || self.is_there(&one.file.now_at));
            for one in &mut all {
                one.going = false;
            }
            let _ = self.keep_entries(all);
        }
    }

    fn keep_entries(&self, mut all: Vec<Entry>) -> std::io::Result<()> {
        let path = self.given_back_list();
        if all.is_empty() {
            return match fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        all.drain(..all.len().saturating_sub(MOST));
        let mut text = serde_json::to_vec(&all)?;
        while text.len() as u64 > LARGEST {
            all.drain(..all.len().div_ceil(2));
            text = serde_json::to_vec(&all)?;
        }
        let making = path.with_extension("new");
        fs::write(&making, text)?;
        fs::rename(&making, &path)
    }
}

impl Changing {
    /// Somebody read about these. One that came since stays, also one of the
    /// same path.
    ///
    /// # Errors
    ///
    /// When the list cannot be written.
    pub fn given_back_seen(&self, seen: &[GivenBack]) -> Result<()> {
        let mut all = self.entries();
        all.retain(|one| !seen.contains(&one.file));
        self.keep_entries(all)
            .map_err(|error| crate::Error::io(&self.given_back_list(), &error))
    }
}
