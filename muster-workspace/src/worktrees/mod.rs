//! Reading a project's git worktrees through the git binary.

mod git_call;
mod git_worktrees;
mod listed_worktree;
mod process_folders;

pub use git_worktrees::*;
