//! Two versions of a text file, line by line (SPEC §6.22): what the
//! Conflicts inbox shows before somebody chooses which to keep.
//!
//! The comparison is Ferry's own: the shortest edit script between the
//! two lists of lines, by the algorithm of E. W. Myers, "An O(ND)
//! Difference Algorithm and Its Variations" (1986). Both files are held
//! in memory and nothing is written anywhere, so a file inside a vault is
//! compared like any other.

use std::collections::HashMap;
use std::sync::Arc;

use ferry_db::{ConflictId, LocationId};
use serde::Serialize;

use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::runtime;

/// The most context a caller can ask for on each side of a change.
const MAX_CONTEXT: u32 = 10_000;

/// How far apart two files may be before the comparison stops looking
/// for the shortest script and reports the middle as replaced: the search
/// costs time and memory in the square of this.
const MAX_DISTANCE: usize = 1_500;

/// What a comparison found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum CompareStatus {
    /// Byte for byte the same.
    Same,
    /// Different, and the hunks say where.
    Different,
    /// One of them is more than 1 MB: not compared.
    TooLarge,
    /// One of them is not text (it is not UTF-8, or holds a zero byte):
    /// not compared.
    NotText,
}

/// What a line of a hunk is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum DiffLineKind {
    /// In both.
    Unchanged,
    /// Only in the left version.
    Removed,
    /// Only in the right version.
    Added,
}

/// One line of a hunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DiffLine {
    /// Which kind.
    pub kind: DiffLineKind,
    /// Its line number on the left, from 1. `None` for an added line.
    pub left_line: Option<u32>,
    /// Its line number on the right, from 1. `None` for a removed line.
    pub right_line: Option<u32>,
    /// The line, without its line ending.
    pub text: String,
}

/// A run of changed lines with the unchanged lines around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DiffHunk {
    /// The first left line in the hunk, from 1; 0 when it holds none.
    pub left_start: u32,
    /// How many left lines it holds.
    pub left_count: u32,
    /// The first right line in the hunk, from 1; 0 when it holds none.
    pub right_start: u32,
    /// How many right lines it holds.
    pub right_count: u32,
    /// The lines, in order.
    pub lines: Vec<DiffLine>,
}

/// Two versions compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TextComparison {
    /// What was found. The rest is empty unless this is `Different`.
    pub status: CompareStatus,
    /// Lines in the left version.
    pub left_lines: u32,
    /// Lines in the right version.
    pub right_lines: u32,
    /// Lines only in the right version.
    pub added: u32,
    /// Lines only in the left version.
    pub removed: u32,
    /// The two differ only in their line endings, or in whether the last
    /// line has one: every line reads the same.
    pub only_line_endings: bool,
    /// The two are so far apart that the changed region is given as one
    /// replacement and not as the shortest list of changes.
    pub coarse: bool,
    /// The changes, in order.
    pub hunks: Vec<DiffHunk>,
}

impl TextComparison {
    const fn of(status: CompareStatus) -> Self {
        Self {
            status,
            left_lines: 0,
            right_lines: 0,
            added: 0,
            removed: 0,
            only_line_endings: false,
            coarse: false,
            hunks: Vec::new(),
        }
    }
}

/// One step of an edit script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Keep,
    Remove,
    Add,
}

/// A file's bytes as text, or `None` when it is not text.
fn as_text(bytes: &[u8]) -> Option<&str> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

/// A line without its ending.
fn shown(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The shortest edit script from `a` to `b`, or `None` when they are
/// more than `limit` changes apart.
fn shortest(a: &[u32], b: &[u32], limit: usize) -> Option<Vec<Step>> {
    let (n, m) = (a.len(), b.len());
    let limit = limit.min(n + m);
    let off = limit + 1;
    // v[off + k] is the furthest x reached on diagonal k = x - y.
    let mut v = vec![0usize; 2 * limit + 3];
    let mut trace: Vec<Vec<usize>> = Vec::new();
    let mut found = false;
    'search: for d in 0..=limit {
        trace.push(v[off - d..=off + d].to_vec());
        let mut k = off - d;
        while k <= off + d {
            let mut x = if k == off - d || (k != off + d && v[k - 1] < v[k + 1]) {
                v[k + 1]
            } else {
                v[k - 1] + 1
            };
            // y = x - (k - off), which is never negative on a diagonal
            // the search has reached.
            let mut y = (x + off).saturating_sub(k);
            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v[k] = x;
            if x >= n && y >= m {
                found = true;
                break 'search;
            }
            k += 2;
        }
    }
    if !found {
        return None;
    }
    // Walk back from the end through the remembered states.
    let mut steps = Vec::with_capacity(n.max(m));
    let (mut x, mut y) = (n, m);
    for d in (0..trace.len()).rev() {
        if d == 0 {
            while x > 0 && y > 0 {
                steps.push(Step::Keep);
                x -= 1;
                y -= 1;
            }
            break;
        }
        let before = &trace[d];
        // The diagonal, as an index into `before`: k + d.
        let k = x + d - y;
        let down = k == 0 || (k != 2 * d && before[k - 1] < before[k + 1]);
        let prev_k = if down { k + 1 } else { k - 1 };
        let prev_x = before[prev_k];
        let prev_y = prev_x + d - prev_k;
        while x > prev_x && y > prev_y {
            steps.push(Step::Keep);
            x -= 1;
            y -= 1;
        }
        steps.push(if down { Step::Add } else { Step::Remove });
        x = prev_x;
        y = prev_y;
    }
    steps.reverse();
    Some(steps)
}

/// Each line as a number, the same number for the same line.
fn numbered<'a>(numbers: &mut HashMap<&'a str, u32>, lines: &[&'a str]) -> Vec<u32> {
    lines
        .iter()
        .map(|line| {
            let next = count(numbers.len());
            *numbers.entry(line).or_insert(next)
        })
        .collect()
}

/// Compares two texts line by line.
fn compare(left: &str, right: &str, context: u32) -> TextComparison {
    if left == right {
        let lines = count(left.split_inclusive('\n').count());
        return TextComparison {
            left_lines: lines,
            right_lines: lines,
            ..TextComparison::of(CompareStatus::Same)
        };
    }
    let a: Vec<&str> = left.split_inclusive('\n').collect();
    let b: Vec<&str> = right.split_inclusive('\n').collect();
    let only_line_endings =
        a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| shown(a) == shown(b));

    // What both begin and end with needs no search.
    let prefix = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (mid_a, mid_b) = (&a[prefix..a.len() - suffix], &b[prefix..b.len() - suffix]);
    let mut numbers: HashMap<&str, u32> = HashMap::new();
    let ids_a = numbered(&mut numbers, mid_a);
    let ids_b = numbered(&mut numbers, mid_b);
    let (middle, coarse) = match shortest(&ids_a, &ids_b, MAX_DISTANCE) {
        Some(steps) => (steps, false),
        None => {
            let mut steps = vec![Step::Remove; mid_a.len()];
            steps.extend(std::iter::repeat_n(Step::Add, mid_b.len()));
            (steps, true)
        }
    };
    let mut steps = vec![Step::Keep; prefix];
    steps.extend(middle);
    steps.extend(std::iter::repeat_n(Step::Keep, suffix));

    // Every step as a line with its numbers.
    let mut lines = Vec::with_capacity(steps.len());
    let (mut x, mut y) = (0usize, 0usize);
    let (mut added, mut removed) = (0u32, 0u32);
    for step in &steps {
        match step {
            Step::Keep => {
                lines.push(DiffLine {
                    kind: DiffLineKind::Unchanged,
                    left_line: Some(count(x + 1)),
                    right_line: Some(count(y + 1)),
                    text: shown(a[x]).to_owned(),
                });
                x += 1;
                y += 1;
            }
            Step::Remove => {
                lines.push(DiffLine {
                    kind: DiffLineKind::Removed,
                    left_line: Some(count(x + 1)),
                    right_line: None,
                    text: shown(a[x]).to_owned(),
                });
                removed += 1;
                x += 1;
            }
            Step::Add => {
                lines.push(DiffLine {
                    kind: DiffLineKind::Added,
                    left_line: None,
                    right_line: Some(count(y + 1)),
                    text: shown(b[y]).to_owned(),
                });
                added += 1;
                y += 1;
            }
        }
    }

    // Hunks: each change with its context, joined where contexts meet.
    let context = context.min(MAX_CONTEXT) as usize;
    let changed: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.kind != DiffLineKind::Unchanged)
        .map(|(at, _)| at)
        .collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for at in changed {
        let from = at.saturating_sub(context);
        let to = (at + context + 1).min(lines.len());
        match ranges.last_mut() {
            Some(last) if from <= last.1 => last.1 = to,
            _ => ranges.push((from, to)),
        }
    }
    let hunks = ranges
        .into_iter()
        .map(|(from, to)| {
            let lines = lines[from..to].to_vec();
            let left: Vec<u32> = lines.iter().filter_map(|line| line.left_line).collect();
            let right: Vec<u32> = lines.iter().filter_map(|line| line.right_line).collect();
            DiffHunk {
                left_start: left.first().copied().unwrap_or(0),
                left_count: count(left.len()),
                right_start: right.first().copied().unwrap_or(0),
                right_count: count(right.len()),
                lines,
            }
        })
        .collect();
    TextComparison {
        status: CompareStatus::Different,
        left_lines: count(a.len()),
        right_lines: count(b.len()),
        added,
        removed,
        only_line_endings,
        coarse,
        hunks,
    }
}

/// Compares two files' bytes.
fn compare_bytes(left: &[u8], right: &[u8], context: u32) -> TextComparison {
    if left == right {
        // The same bytes are the same whatever they are.
        return match as_text(left) {
            Some(text) => compare(text, text, context),
            None => TextComparison::of(CompareStatus::Same),
        };
    }
    match (as_text(left), as_text(right)) {
        (Some(left), Some(right)) => compare(left, right, context),
        _ => TextComparison::of(CompareStatus::NotText),
    }
}

/// Compares two texts line by line, with `context_lines` unchanged lines
/// kept around each change. For text the app already holds, such as an
/// editor's buffer against the file it came from.
#[uniffi::export]
#[must_use]
pub fn compare_text(left: String, right: String, context_lines: u32) -> TextComparison {
    compare(&left, &right, context_lines)
}

impl Shared {
    /// A file's bytes, or `None` when it is more than 1 MB.
    async fn small_or_none(
        &self,
        location_id: i64,
        path: &str,
    ) -> Result<Option<Vec<u8>>, FerryError> {
        match self.ops.read_small(LocationId(location_id), path).await {
            Ok(file) => Ok(Some(file.bytes)),
            Err(error) => {
                let error = FerryError::from(error);
                if error.kind() == ErrorKind::Unsupported
                    && error.detail().code.ends_with("too_large")
                {
                    Ok(None)
                } else {
                    Err(error)
                }
            }
        }
    }

    async fn compare_places(
        &self,
        left: (i64, &str),
        right: (i64, &str),
        context: u32,
    ) -> Result<TextComparison, FerryError> {
        self.ensure_running()?;
        let Some(left) = self.small_or_none(left.0, left.1).await? else {
            return Ok(TextComparison::of(CompareStatus::TooLarge));
        };
        let Some(right) = self.small_or_none(right.0, right.1).await? else {
            return Ok(TextComparison::of(CompareStatus::TooLarge));
        };
        tokio::task::spawn_blocking(move || compare_bytes(&left, &right, context))
            .await
            .map_err(|error| {
                FerryError::new(ErrorKind::Internal, "compare.failed")
                    .with_message(error.to_string())
            })
    }
}

#[uniffi::export]
impl Core {
    /// Compares two files line by line: the left one is the "before",
    /// the right one the "after". Each may be in any location, a vault's
    /// inside included; both are read into memory and nothing is written.
    ///
    /// A file over 1 MB gives `TooLarge` and one that is not UTF-8 text
    /// gives `NotText`, with no hunks: those are answers, not errors.
    ///
    /// # Errors
    ///
    /// The store's own: `NotFound` when a file is not there, `Locked` for
    /// a locked vault.
    pub async fn compare_files(
        &self,
        left_location_id: i64,
        left_path: String,
        right_location_id: i64,
        right_path: String,
        context_lines: u32,
    ) -> Result<TextComparison, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .compare_places(
                    (left_location_id, &left_path),
                    (right_location_id, &right_path),
                    context_lines,
                )
                .await
        })
        .await
    }

    /// Compares the two versions of a conflict (SPEC §6.7): the hub's on
    /// the left and the target's on the right. When the conflict was
    /// settled by keeping both, the right side is the conflict copy.
    ///
    /// # Errors
    ///
    /// `NotFound` for an unknown conflict or when a version is no longer
    /// there (it was resolved, or deleted since); `Unsupported`, code
    /// `compare.folder`, for a conflict between folders.
    pub async fn compare_conflict(
        &self,
        conflict_id: i64,
        context_lines: u32,
    ) -> Result<TextComparison, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let conflict = shared.conflict_record(shared.db.conflict(ConflictId(conflict_id))?)?;
            if conflict.is_folder {
                return Err(FerryError::new(ErrorKind::Unsupported, "compare.folder")
                    .with_message("a conflict between folders has no lines to compare"));
            }
            let right = conflict.kept_copy.as_deref().unwrap_or(&conflict.path);
            shared
                .compare_places(
                    (conflict.hub_location_id, &conflict.path),
                    (conflict.target_location_id, right),
                    context_lines,
                )
                .await
        })
        .await
    }
}

#[cfg(test)]
mod tests;
