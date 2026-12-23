use std::path::Path;

use crate::{
    value::ProjectRoot,
    worktree::{Worktree, WorktreeError},
};

/// Driven port: the git worktrees of a project, each judged on whether
/// removing it would lose work.
pub trait Worktrees {
    /// Every worktree of the repository at `root`, its own checkout first.
    ///
    /// # Errors
    /// Returns a [`WorktreeError`] when git cannot list or inspect them.
    fn list(&self, root: &ProjectRoot) -> Result<Vec<Worktree>, WorktreeError>;

    /// Removes the linked worktree at `path` of the repository at `root`,
    /// refusing one with uncommitted changes.
    ///
    /// # Errors
    /// Returns a [`WorktreeError`] when git refuses or cannot run.
    fn remove(&self, root: &ProjectRoot, path: &Path) -> Result<(), WorktreeError>;
}
