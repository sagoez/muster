use crate::{
    config::ConfigError,
    coordination::{IssueKey, LinkedThread, TodoId, TrackerConnection},
    value::ProjectRoot,
};

/// Driven port: which tracker a project's ledger is sent to, and the issues
/// its todos are linked to.
pub trait TrackerStore {
    /// The tracker the project at `root` is connected to, if any.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be read.
    fn tracker(&self, root: &ProjectRoot) -> Result<Option<TrackerConnection>, ConfigError>;

    /// Connects the project at `root` to `connection`, in place of an
    /// earlier connection to the same team.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered, holds
    /// links into another team, or the store cannot be written.
    fn connect_tracker(
        &self,
        root: &ProjectRoot,
        connection: &TrackerConnection,
    ) -> Result<(), ConfigError>;

    /// Disconnects the project at `root`, dropping its links and what was
    /// never sent; whether it was connected.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn disconnect_tracker(&self, root: &ProjectRoot) -> Result<bool, ConfigError>;

    /// Lets a paused project send again, everything that waits at once;
    /// whether it was paused.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn resume_tracker(&self, root: &ProjectRoot) -> Result<bool, ConfigError>;

    /// Links `todo` to `issue` and has the entries its thread already holds
    /// sent there, but those that issue was sent already; one it refused
    /// before is tried again.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project or the todo is unknown, the
    /// project is not connected, the issue is not its team's, the todo is
    /// linked to another issue, or the store cannot be written.
    fn link_issue(
        &self,
        root: &ProjectRoot,
        todo: &TodoId,
        issue: &IssueKey,
    ) -> Result<(), ConfigError>;

    /// Unlinks `todo`, dropping what of its thread was never sent; whether
    /// it was linked. An entry that may have arrived keeps its comment id,
    /// so linking again never sends it twice.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn unlink_issue(&self, root: &ProjectRoot, todo: &TodoId) -> Result<bool, ConfigError>;

    /// Every linked todo of the project at `root`, and how its entries'
    /// delivery stands.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be read.
    fn linked_threads(&self, root: &ProjectRoot) -> Result<Vec<LinkedThread>, ConfigError>;
}
