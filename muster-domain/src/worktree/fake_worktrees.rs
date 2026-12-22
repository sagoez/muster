use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use crate::{
    port::Worktrees,
    value::ProjectRoot,
    worktree::{Worktree, WorktreeError},
};

/// A [`Worktrees`] that lists the worktrees it was given, whatever the
/// project, and remembers the removals asked of it.
#[derive(Debug, Default)]
pub struct FakeWorktrees {
    /// What every listing answers.
    worktrees: Vec<Worktree>,
    /// The paths removed, oldest first.
    removed: Mutex<Vec<PathBuf>>,
}

impl FakeWorktrees {
    /// A fake listing `worktrees`.
    pub fn listing(worktrees: Vec<Worktree>) -> Self {
        Self {
            worktrees,
            removed: Mutex::default(),
        }
    }

    /// The paths removed so far, oldest first.
    pub fn removed(&self) -> Vec<PathBuf> {
        self.removed
            .lock()
            .map(|paths| paths.clone())
            .unwrap_or_default()
    }
}

impl Worktrees for FakeWorktrees {
    fn list(&self, _root: &ProjectRoot) -> Result<Vec<Worktree>, WorktreeError> {
        Ok(self.worktrees.clone())
    }

    fn remove(&self, _root: &ProjectRoot, path: &Path) -> Result<(), WorktreeError> {
        self.removed
            .lock()
            .map_err(|error| WorktreeError::Git(error.to_string()))?
            .push(path.to_path_buf());
        Ok(())
    }
}
