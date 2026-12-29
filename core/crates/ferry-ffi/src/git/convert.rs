//! From `ferry-git`'s types to the ones that cross the boundary.

use ferry_git as git;

use super::types::*;
use crate::compare::{CompareStatus, DiffLine, DiffLineKind};

impl From<git::ChangeKind> for RepoChangeKind {
    fn from(kind: git::ChangeKind) -> Self {
        match kind {
            git::ChangeKind::Added => Self::Added,
            git::ChangeKind::Modified => Self::Modified,
            git::ChangeKind::Deleted => Self::Deleted,
            git::ChangeKind::Renamed => Self::Renamed,
            git::ChangeKind::TypeChanged => Self::TypeChanged,
            git::ChangeKind::Conflicted => Self::Conflicted,
        }
    }
}

impl From<git::Situation> for RepoSituation {
    fn from(situation: git::Situation) -> Self {
        match situation {
            git::Situation::Normal => Self::Normal,
            git::Situation::NoCommits => Self::NoCommits,
            git::Situation::Detached => Self::Detached,
            git::Situation::Merge => Self::Merge,
            git::Situation::Rebase => Self::Rebase,
            git::Situation::Other => Self::Other,
        }
    }
}

impl From<git::Change> for RepoChange {
    fn from(change: git::Change) -> Self {
        Self {
            path: change.path,
            old_path: change.old_path,
            staged: change.staged.map(Into::into),
            unstaged: change.unstaged.map(Into::into),
            untracked: change.untracked,
        }
    }
}

impl From<git::Discarded> for RepoDiscarded {
    fn from(kept: git::Discarded) -> Self {
        Self {
            id: kept.id,
            discarded_ms: kept.at_ms,
            files: kept.files,
        }
    }
}

impl From<git::Commit> for RepoCommit {
    fn from(commit: git::Commit) -> Self {
        Self {
            id: commit.id,
            summary: commit.summary,
            body: commit.body,
            author_name: commit.author_name,
            author_email: commit.author_email,
            authored_ms: commit.authored_ms,
            committer_name: commit.committer_name,
            committed_ms: commit.committed_ms,
            parents: commit.parents,
            pushed: commit.pushed,
        }
    }
}

impl From<git::Branch> for RepoBranch {
    fn from(branch: git::Branch) -> Self {
        Self {
            name: branch.name,
            is_remote: branch.is_remote,
            is_current: branch.is_current,
            upstream: branch.upstream,
            ahead: branch.ahead,
            behind: branch.behind,
            commit: branch.commit,
            summary: branch.summary,
            committed_ms: branch.committed_ms,
        }
    }
}

impl From<RepoDiffScope> for git::Scope {
    fn from(scope: RepoDiffScope) -> Self {
        match scope {
            RepoDiffScope::WorkingCopy => Self::WorkingCopy,
            RepoDiffScope::Staged => Self::Staged,
            RepoDiffScope::Unstaged => Self::Unstaged,
            RepoDiffScope::Commit { id } => Self::Commit(id),
        }
    }
}

impl From<git::DiffFile> for RepoDiffFile {
    fn from(file: git::DiffFile) -> Self {
        Self {
            path: file.path,
            old_path: file.old_path,
            kind: file.kind.into(),
            added: file.added,
            removed: file.removed,
        }
    }
}

impl From<git::Hunk> for RepoDiffHunk {
    fn from(hunk: git::Hunk) -> Self {
        Self {
            left_start: hunk.old_start,
            left_count: hunk.old_lines,
            right_start: hunk.new_start,
            right_count: hunk.new_lines,
            heading: hunk.heading,
            lines: hunk
                .lines
                .into_iter()
                .map(|line| DiffLine {
                    kind: match line.kind {
                        git::LineKind::Same => DiffLineKind::Unchanged,
                        git::LineKind::Removed => DiffLineKind::Removed,
                        git::LineKind::Added => DiffLineKind::Added,
                    },
                    left_line: line.old,
                    right_line: line.new,
                    text: line.text,
                })
                .collect(),
        }
    }
}

impl From<git::FileDiff> for RepoFileDiff {
    fn from(diff: git::FileDiff) -> Self {
        Self {
            path: diff.path,
            status: match diff.state {
                git::FileDiffState::Same => CompareStatus::Same,
                git::FileDiffState::Different => CompareStatus::Different,
                git::FileDiffState::TooLarge => CompareStatus::TooLarge,
                git::FileDiffState::NotText => CompareStatus::NotText,
            },
            added: diff.added,
            removed: diff.removed,
            truncated: diff.truncated,
            hunks: diff.hunks.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<git::Mark> for RepoMark {
    fn from(mark: git::Mark) -> Self {
        match mark {
            git::Mark::New => Self::New,
            git::Mark::Changed => Self::Changed,
            git::Mark::Conflicted => Self::Conflicted,
        }
    }
}

impl From<ferry_git::GivenBack> for RepoGivenBack {
    fn from(file: ferry_git::GivenBack) -> Self {
        Self {
            path: file.path,
            now_at: file.now_at,
            at_ms: file.at_ms,
        }
    }
}

impl From<RepoGivenBack> for ferry_git::GivenBack {
    fn from(file: RepoGivenBack) -> Self {
        Self {
            path: file.path,
            now_at: file.now_at,
            at_ms: file.at_ms,
        }
    }
}
