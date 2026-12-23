use thiserror::Error;

/// Why a project's worktrees could not be read.
#[derive(Debug, Error)]
pub enum WorktreeError {
    /// git could not be run, or answered with a failure.
    #[error("git failed: {0}")]
    Git(String),
}
