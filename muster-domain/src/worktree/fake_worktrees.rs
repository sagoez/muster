use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use crate::{
    port::Worktrees,
    value::ProjectRoot,
    worktree::{Worktree, WorktreeError},
};

/// What the fake says when it refuses a removal.
const REFUSAL: &str = "refused";

/// A [`Worktrees`] that lists the worktrees it was given, whatever the
/// project, and remembers the removals asked of it.
#[derive(Debug, Default)]
pub struct FakeWorktrees {
    /// What every listing answers.
    worktrees: Vec<Worktree>,
    /// The paths removed, oldest first.
    removed: Mutex<Vec<PathBuf>>,
    /// The paths whose removal is refused.
    refusing: Vec<PathBuf>,
}

impl FakeWorktrees {
    /// A fake listing `worktrees`.
    pub fn listing(worktrees: Vec<Worktree>) -> Self {
        Self {
            worktrees,
            removed: Mutex::default(),
            refusing: Vec::new(),
        }
    }

    /// This fake, refusing to remove `path` as git refuses a locked one.
    #[must_use]
    pub fn refusing(mut self, path: PathBuf) -> Self {
        self.refusing.push(path);
        self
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
        if self.refusing.iter().any(|refused| refused == path) {
            return Err(WorktreeError::Git(REFUSAL.to_string()));
        }
        self.removed
            .lock()
            .map_err(|error| WorktreeError::Git(error.to_string()))?
            .push(path.to_path_buf());
        Ok(())
    }
}
