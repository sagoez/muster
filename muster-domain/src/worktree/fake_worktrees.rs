use crate::{
    port::Worktrees,
    value::ProjectRoot,
    worktree::{Worktree, WorktreeError},
};

/// A [`Worktrees`] that lists the worktrees it was given, whatever the
/// project.
#[derive(Clone, Debug, Default)]
pub struct FakeWorktrees {
    /// What every listing answers.
    worktrees: Vec<Worktree>,
}

impl FakeWorktrees {
    /// A fake listing `worktrees`.
    pub fn listing(worktrees: Vec<Worktree>) -> Self {
        Self { worktrees }
    }
}

impl Worktrees for FakeWorktrees {
    fn list(&self, _root: &ProjectRoot) -> Result<Vec<Worktree>, WorktreeError> {
        Ok(self.worktrees.clone())
    }
}
