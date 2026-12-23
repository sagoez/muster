//! The git worktrees of a project and whether each is safe to remove.

mod entry;
#[cfg(any(test, feature = "testing"))]
mod fake_worktrees;
mod worktree_error;
mod worktree_facts;
mod worktree_verdict;

pub use entry::*;
#[cfg(any(test, feature = "testing"))]
pub use fake_worktrees::*;
pub use worktree_error::*;
pub use worktree_facts::*;
pub use worktree_verdict::*;
