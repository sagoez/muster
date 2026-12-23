use std::path::PathBuf;

use getset::Getters;
use muster_domain::worktree::Worktree;
use serde::Serialize;
use typed_builder::TypedBuilder;

/// One worktree as `muster worktrees --json` shows it.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct WorktreeEntry {
    /// Where it is checked out.
    path: PathBuf,
    /// The branch it has checked out, none when detached.
    #[serde(skip_serializing_if = "Option::is_none")]
    branch: Option<String>,
    /// main, safe, dirty, unpushed, locked, missing or in-use.
    verdict: String,
}

/// A project's worktrees, as `muster worktrees --json` shows them.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct WorktreeList {
    /// Each worktree, the project's own checkout first.
    worktrees: Vec<WorktreeEntry>,
    /// The worktrees this run removed.
    removed: Vec<PathBuf>,
    /// The worktrees this run could not remove, with git's reason.
    failed: Vec<RemovalFailure>,
}

/// A worktree git refused to remove.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct RemovalFailure {
    /// Where it is checked out.
    path: PathBuf,
    /// What git said.
    error: String,
}

impl WorktreeList {
    /// The list `worktrees` make, after `removed` were removed and `failed`
    /// could not be.
    pub fn of(worktrees: &[Worktree], removed: Vec<PathBuf>, failed: Vec<RemovalFailure>) -> Self {
        Self::builder()
            .worktrees(
                worktrees
                    .iter()
                    .map(|worktree| {
                        WorktreeEntry::builder()
                            .path(worktree.path().clone())
                            .branch(worktree.branch().clone())
                            .verdict(worktree.verdict().to_string())
                            .build()
                    })
                    .collect(),
            )
            .removed(removed)
            .failed(failed)
            .build()
    }
}
