use std::path::{Path, PathBuf};

use muster_client::RemovalFailure;
use muster_domain::{
    port::Worktrees,
    value::ProjectRoot,
    worktree::{Worktree, WorktreeVerdict},
};

/// What removing the safe worktrees did: each one removed, and each one git
/// refused, so one refusal never hides the rest.
pub(super) struct Removals {
    /// The folders removed, in listing order.
    pub(super) removed: Vec<PathBuf>,
    /// The folders git refused to remove, with its reason.
    pub(super) failed: Vec<RemovalFailure>,
}

impl Removals {
    /// Nothing removed.
    pub(super) fn none() -> Self {
        Self {
            removed: Vec::new(),
            failed: Vec::new(),
        }
    }

    /// Whether `path` was removed or refused, so its listing row gives way to
    /// the row saying which.
    pub(super) fn has_handled(&self, path: &Path) -> bool {
        self.removed.iter().any(|removed| removed == path)
            || self.failed.iter().any(|failure| failure.path() == path)
    }

    /// Removes each safe worktree of `listed` through `worktrees`, going on
    /// past one git refuses.
    pub(super) fn of_safe(
        worktrees: &dyn Worktrees,
        project: &ProjectRoot,
        listed: &[Worktree],
    ) -> Self {
        let mut done = Self::none();
        for worktree in listed
            .iter()
            .filter(|worktree| worktree.verdict() == WorktreeVerdict::Safe)
        {
            match worktrees.remove(project, worktree.path()) {
                Ok(()) => done.removed.push(worktree.path().clone()),
                Err(error) => done.failed.push(
                    RemovalFailure::builder()
                        .path(worktree.path().clone())
                        .error(error.to_string())
                        .build(),
                ),
            }
        }
        done
    }
}
