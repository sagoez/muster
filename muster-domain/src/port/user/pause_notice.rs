use crate::{coordination::PauseReason, value::ProjectRoot};

/// Driven port: tells the user a project's ledger is no longer sent to its
/// tracker, and why. Best effort, and never blocks for more than a few
/// seconds.
pub trait PauseNotice: Send + Sync {
    /// Tells the user the project at `root` was paused for `reason`.
    fn paused(&self, root: &ProjectRoot, reason: PauseReason);
}
