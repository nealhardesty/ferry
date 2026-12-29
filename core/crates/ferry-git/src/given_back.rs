//! What a person has to be told: Ferry gave a file back that another program
//! saved while a move was under way.
//!
//! The list is in `.git/ferry`, so it goes with the repository and no name
//! gets into Ferry's own data. It is written before the file goes back:
//! ending at any moment loses neither.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::repo::{Changing, Repo};

const LIST: &str = "given-back.json";
/// More than anybody reads one by one.
const MOST: usize = 1000;

/// A file another program saved while Ferry was replacing it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenBack {
    /// Its path.
    pub path: String,
    /// Where that version is now: the same path, or a name beside it because
    /// a newer file was there already.
    pub now_at: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}

impl Repo {
    fn given_back_list(&self) -> PathBuf {
        self.git.path().join("ferry").join(LIST)
    }

    /// The files that were given back and that nobody has read about yet,
    /// oldest first.
    pub fn given_back(&self) -> Vec<GivenBack> {
        fs::read(self.given_back_list())
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    /// Never fails: a file goes back even if nothing can be said about it.
    pub(crate) fn note_given_back(&self, path: &str, now_at: &str) {
        let mut all = self.given_back();
        all.retain(|one| one.now_at != now_at);
        all.push(GivenBack {
            path: path.to_owned(),
            now_at: now_at.to_owned(),
            at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|since| i64::try_from(since.as_millis()).ok())
                .unwrap_or_default(),
        });
        let extra = all.len().saturating_sub(MOST);
        all.drain(..extra);
        let _ = self.keep_given_back(&all);
    }

    /// It did not go there after all.
    pub(crate) fn unnote_given_back(&self, now_at: &str) {
        let mut all = self.given_back();
        all.retain(|one| one.now_at != now_at);
        let _ = self.keep_given_back(&all);
    }

    fn keep_given_back(&self, all: &[GivenBack]) -> std::io::Result<()> {
        let path = self.given_back_list();
        if all.is_empty() {
            return match fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let making = path.with_extension("new");
        fs::write(&making, serde_json::to_vec(all)?)?;
        fs::File::open(&making)?.sync_all()?;
        fs::rename(&making, &path)
    }
}

impl Changing {
    /// Somebody read about these, by where they are now. One that came
    /// since stays.
    ///
    /// # Errors
    ///
    /// When the list cannot be written.
    pub fn given_back_seen(&self, now_at: &[String]) -> Result<()> {
        let mut all = self.given_back();
        all.retain(|one| !now_at.contains(&one.now_at));
        self.keep_given_back(&all)
            .map_err(|error| crate::Error::io(&self.given_back_list(), &error))
    }
}
