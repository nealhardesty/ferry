//! Failure injection, latency and the operation log of the simulated store.

use std::fmt;
use std::time::Duration;

use crate::error::{Error, ErrorKind, Reason};
use crate::path::RelPath;

/// One operation of the storage interface (ARCHITECTURE §6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Op {
    /// [`Store::list`](crate::Store::list).
    List,
    /// [`Store::walk`](crate::Store::walk).
    Walk,
    /// [`Store::stat`](crate::Store::stat).
    Stat,
    /// [`Store::read`](crate::Store::read).
    Read,
    /// [`Store::write`](crate::Store::write).
    Write,
    /// [`Store::create_dir`](crate::Store::create_dir).
    CreateDir,
    /// [`Store::delete`](crate::Store::delete).
    Delete,
    /// [`Store::rename`](crate::Store::rename).
    Rename,
    /// [`Store::copy`](crate::Store::copy).
    Copy,
    /// [`Store::set_modified`](crate::Store::set_modified).
    SetModified,
    /// [`Store::changes`](crate::Store::changes).
    Changes,
    /// [`Store::usage`](crate::Store::usage).
    Usage,
    /// [`Store::probe`](crate::Store::probe).
    Probe,
}

impl Op {
    /// Every operation.
    pub const ALL: [Self; 13] = [
        Self::List,
        Self::Walk,
        Self::Stat,
        Self::Read,
        Self::Write,
        Self::CreateDir,
        Self::Delete,
        Self::Rename,
        Self::Copy,
        Self::SetModified,
        Self::Changes,
        Self::Usage,
        Self::Probe,
    ];

    /// Whether the operation changes the store.
    #[must_use]
    pub const fn is_mutating(self) -> bool {
        matches!(
            self,
            Self::Write
                | Self::CreateDir
                | Self::Delete
                | Self::Rename
                | Self::Copy
                | Self::SetModified
        )
    }

    const fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// A set of operations, for saying which calls a [`Fault`] applies to.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct OpSet(u16);

impl OpSet {
    /// Every operation.
    pub const ALL: Self = Self((1 << Op::ALL.len()) - 1);
    /// No operation.
    pub const NONE: Self = Self(0);
    /// The operations that change the store: write, create_dir, delete,
    /// rename, copy, set_modified.
    pub const MUTATING: Self = Self(
        Op::Write.bit()
            | Op::CreateDir.bit()
            | Op::Delete.bit()
            | Op::Rename.bit()
            | Op::Copy.bit()
            | Op::SetModified.bit(),
    );
    /// The operations that only look.
    pub const READING: Self = Self(Self::ALL.0 & !Self::MUTATING.0);

    /// The set holding exactly `ops`.
    #[must_use]
    pub fn of(ops: impl IntoIterator<Item = Op>) -> Self {
        Self(ops.into_iter().fold(0, |bits, op| bits | op.bit()))
    }

    /// Whether `op` is in the set.
    #[must_use]
    pub const fn contains(self, op: Op) -> bool {
        self.0 & op.bit() != 0
    }

    /// The set with `op` added.
    #[must_use]
    pub const fn with(self, op: Op) -> Self {
        Self(self.0 | op.bit())
    }
}

impl From<Op> for OpSet {
    fn from(op: Op) -> Self {
        Self(op.bit())
    }
}

impl<const N: usize> From<[Op; N]> for OpSet {
    fn from(ops: [Op; N]) -> Self {
        Self::of(ops)
    }
}

impl fmt::Debug for OpSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(Op::ALL.into_iter().filter(|op| self.contains(*op)))
            .finish()
    }
}

/// The moment inside an operation at which a [`Fault`] acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// Before anything happens. The store is unchanged.
    Before,
    /// Part-way through:
    ///
    /// * a **write** fails once this many bytes have arrived (or the body
    ///   ends first), before anything is committed. On a store without
    ///   atomic writes exactly that many bytes are left in the file;
    /// * a **read** yields this many bytes and then the error;
    /// * a **list** or **walk** yields this many entries and then the error;
    /// * a **rename** on a store without one-step rename fails after the
    ///   copy and before the delete, leaving both names;
    /// * any other operation treats it as [`When::Before`].
    Mid(u64),
    /// After the operation has taken full effect: the change is made and
    /// the caller is told it failed. This is the ambiguous failure a lost
    /// reply produces, and what makes retrying interesting.
    After,
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    Fail(Error),
    Delay(Duration),
}

/// A rule that makes the simulated store misbehave on command
/// (ARCHITECTURE §7.7).
///
/// A fault says *what* happens (an error, or a delay), to *which* calls
/// (operations, paths), *when* inside the call, after letting how many
/// matching calls through, and how many times.
///
/// ```
/// use ferry_store::backend::sim::{Fault, Op, OpSet, When};
/// use ferry_store::{Error, RelPath};
/// # fn main() -> ferry_store::Result<()> {
/// // The third write below `photos` dies after 10 bytes, once.
/// let fault = Fault::fail(Error::unreachable("connection reset"))
///     .on(Op::Write)
///     .under(&RelPath::new("photos")?)
///     .skip(2)
///     .times(1)
///     .when(When::Mid(10));
/// // Power cut: after five more changes, nothing works any more.
/// let cut = Fault::fail(Error::unreachable("gone")).on(OpSet::MUTATING).skip(5);
/// # let _ = (fault, cut); Ok(()) }
/// ```
#[derive(Clone, Debug)]
pub struct Fault {
    pub(super) ops: OpSet,
    pub(super) path: Option<(RelPath, bool)>,
    pub(super) skip: u64,
    pub(super) times: Option<u64>,
    pub(super) when: When,
    pub(super) action: Action,
}

impl Fault {
    /// A fault that fails matching calls with `error`. By default it
    /// matches every call, acts before anything happens, and never
    /// expires.
    #[must_use]
    pub fn fail(error: Error) -> Self {
        Self {
            ops: OpSet::ALL,
            path: None,
            skip: 0,
            times: None,
            when: When::Before,
            action: Action::Fail(error),
        }
    }

    /// A fault that fails with a plain transient error: `Unreachable`,
    /// retryable, marked [`Reason::Injected`].
    #[must_use]
    pub fn transient() -> Self {
        Self::fail(injected(ErrorKind::Unreachable))
    }

    /// A fault that holds matching calls up for `delay` (of Tokio time, so
    /// a paused test clock makes it free).
    #[must_use]
    pub fn delay(delay: Duration) -> Self {
        Self {
            action: Action::Delay(delay),
            ..Self::fail(Error::cancelled())
        }
    }

    /// Restricts the fault to some operations.
    #[must_use]
    pub fn on(mut self, ops: impl Into<OpSet>) -> Self {
        self.ops = ops.into();
        self
    }

    /// Restricts the fault to calls naming exactly this path (as the
    /// source or the destination).
    #[must_use]
    pub fn at(mut self, path: &RelPath) -> Self {
        self.path = Some((path.clone(), false));
        self
    }

    /// Restricts the fault to calls naming this path or anything below it.
    #[must_use]
    pub fn under(mut self, path: &RelPath) -> Self {
        self.path = Some((path.clone(), true));
        self
    }

    /// Lets the first `calls` matching calls through untouched.
    #[must_use]
    pub fn skip(mut self, calls: u64) -> Self {
        self.skip = calls;
        self
    }

    /// Acts on `calls` matching calls and then expires.
    #[must_use]
    pub fn times(mut self, calls: u64) -> Self {
        self.times = Some(calls);
        self
    }

    /// Acts once and then expires.
    #[must_use]
    pub fn once(self) -> Self {
        self.times(1)
    }

    /// Chooses the moment inside the call.
    #[must_use]
    pub fn when(mut self, when: When) -> Self {
        self.when = when;
        self
    }

    fn matches(&self, op: Op, path: &RelPath, to: Option<&RelPath>) -> bool {
        if !self.ops.contains(op) {
            return false;
        }
        let Some((wanted, subtree)) = &self.path else {
            return true;
        };
        let hit = |p: &RelPath| {
            if *subtree {
                p.starts_with(wanted)
            } else {
                p == wanted
            }
        };
        hit(path) || to.is_some_and(hit)
    }
}

/// An error of `kind` marked as raised on purpose.
#[must_use]
pub fn injected(kind: ErrorKind) -> Error {
    Error::new(kind, "injected by the simulated store").with_reason(Reason::Injected)
}

/// What the faults in force decided for one call.
#[derive(Debug, Default)]
pub(super) struct Verdict {
    pub(super) before_delay: Duration,
    pub(super) before_error: Option<Error>,
    pub(super) mid_at: Option<u64>,
    pub(super) mid_delay: Duration,
    pub(super) mid_error: Option<Error>,
    pub(super) after_delay: Duration,
    pub(super) after_error: Option<Error>,
}

/// Runs every fault against one call, consuming skips and uses.
pub(super) fn judge(
    faults: &mut Vec<Fault>,
    op: Op,
    path: &RelPath,
    to: Option<&RelPath>,
) -> Verdict {
    let mut verdict = Verdict::default();
    for fault in faults.iter_mut() {
        if fault.times == Some(0) || !fault.matches(op, path, to) {
            continue;
        }
        if fault.skip > 0 {
            fault.skip -= 1;
            continue;
        }
        if let Some(left) = fault.times.as_mut() {
            *left -= 1;
        }
        // Operations with no middle treat Mid as Before.
        let has_middle = matches!(op, Op::Write | Op::Read | Op::List | Op::Walk | Op::Rename);
        let when = match fault.when {
            When::Mid(_) if !has_middle => When::Before,
            when => when,
        };
        match (when, &fault.action) {
            (When::Before, Action::Fail(error)) => {
                verdict.before_error.get_or_insert_with(|| error.clone());
            }
            (When::Before, Action::Delay(delay)) => verdict.before_delay += *delay,
            (When::Mid(at), Action::Fail(error)) => {
                if verdict.mid_error.is_none() {
                    verdict.mid_error = Some(error.clone());
                    verdict.mid_at = Some(verdict.mid_at.map_or(at, |old| old.min(at)));
                }
            }
            (When::Mid(at), Action::Delay(delay)) => {
                verdict.mid_delay += *delay;
                verdict.mid_at = Some(verdict.mid_at.map_or(at, |old| old.min(at)));
            }
            (When::After, Action::Fail(error)) => {
                verdict.after_error.get_or_insert_with(|| error.clone());
            }
            (When::After, Action::Delay(delay)) => verdict.after_delay += *delay,
        }
    }
    faults.retain(|fault| fault.times != Some(0));
    verdict
}

/// One line of the simulated store's operation log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpRecord {
    /// The call's number, counting every call from 1 in the order they
    /// began.
    pub seq: u64,
    /// Which operation.
    pub op: Op,
    /// The path it named (the source, for rename and copy; the root for
    /// operations that name none).
    pub path: RelPath,
    /// The destination, for rename and copy.
    pub to: Option<RelPath>,
    /// `None` when the call succeeded; otherwise the kind of its error.
    /// For `list`, `walk` and `read` this is the outcome of opening the
    /// stream.
    pub error: Option<ErrorKind>,
    /// Bytes the call moved: taken from the body for a write (even one
    /// that failed), offered for a read.
    pub bytes: u64,
}

impl OpRecord {
    /// Whether the call succeeded.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn p(s: &str) -> RelPath {
        RelPath::new(s).unwrap()
    }

    #[test]
    fn op_sets_partition_the_interface() {
        for op in Op::ALL {
            assert!(OpSet::ALL.contains(op));
            assert!(!OpSet::NONE.contains(op));
            assert_eq!(OpSet::MUTATING.contains(op), op.is_mutating());
            assert_eq!(OpSet::READING.contains(op), !op.is_mutating());
            assert!(OpSet::from(op).contains(op));
        }
        let set = OpSet::from([Op::Read, Op::Stat]).with(Op::List);
        assert!(set.contains(Op::Read) && set.contains(Op::Stat) && set.contains(Op::List));
        assert!(!set.contains(Op::Write));
        assert_eq!(format!("{set:?}"), "{List, Stat, Read}");
    }

    #[test]
    fn skip_then_times_then_expire() {
        let mut faults = vec![Fault::transient().on(Op::Stat).skip(2).times(2)];
        let hits: Vec<bool> = (0..6)
            .map(|_| {
                judge(&mut faults, Op::Stat, &p("a"), None)
                    .before_error
                    .is_some()
            })
            .collect();
        assert_eq!(hits, [false, false, true, true, false, false]);
        assert!(faults.is_empty(), "an expired fault is dropped");
    }

    #[test]
    fn only_matching_calls_count() {
        let mut faults = vec![Fault::transient().on(Op::Write).under(&p("dir")).skip(1)];
        assert!(
            judge(&mut faults, Op::Stat, &p("dir/a"), None)
                .before_error
                .is_none()
        );
        assert!(
            judge(&mut faults, Op::Write, &p("other"), None)
                .before_error
                .is_none()
        );
        assert!(
            judge(&mut faults, Op::Write, &p("dirx"), None)
                .before_error
                .is_none()
        );
        // The first matching call is skipped, the second is hit.
        assert!(
            judge(&mut faults, Op::Write, &p("dir/a"), None)
                .before_error
                .is_none()
        );
        assert!(
            judge(&mut faults, Op::Write, &p("dir"), None)
                .before_error
                .is_some()
        );
    }

    #[test]
    fn a_destination_matches_too() {
        let mut faults = vec![Fault::transient().at(&p("b"))];
        assert!(
            judge(&mut faults, Op::Rename, &p("a"), Some(&p("b")))
                .before_error
                .is_some()
        );
        assert!(
            judge(&mut faults, Op::Rename, &p("a"), Some(&p("c")))
                .before_error
                .is_none()
        );
    }

    #[test]
    fn moments_and_delays_land_in_their_slots() {
        let mut faults = vec![
            Fault::delay(Duration::from_millis(5)),
            Fault::delay(Duration::from_millis(7)).when(When::After),
            Fault::transient().when(When::Mid(10)),
            Fault::delay(Duration::from_millis(3)).when(When::Mid(4)),
            Fault::fail(injected(ErrorKind::Quota)).when(When::After),
        ];
        let v = judge(&mut faults, Op::Write, &p("a"), None);
        assert_eq!(v.before_delay, Duration::from_millis(5));
        assert_eq!(v.after_delay, Duration::from_millis(7));
        assert_eq!(v.mid_at, Some(4));
        assert_eq!(v.mid_delay, Duration::from_millis(3));
        assert_eq!(v.mid_error.unwrap().kind(), ErrorKind::Unreachable);
        assert_eq!(v.after_error.unwrap().kind(), ErrorKind::Quota);
        assert!(v.before_error.is_none());

        // Stat has no middle: Mid acts as Before.
        let v = judge(&mut faults, Op::Stat, &p("a"), None);
        assert!(v.before_error.is_some());
        assert_eq!(v.before_delay, Duration::from_millis(8));
    }
}
