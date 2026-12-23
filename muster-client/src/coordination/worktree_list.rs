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
    /// main, safe, dirty, unpushed or in-use.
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
}

impl WorktreeList {
    /// The list `worktrees` make, after `removed` were removed.
    pub fn of(worktrees: &[Worktree], removed: Vec<PathBuf>) -> Self {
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
            .build()
    }
}
