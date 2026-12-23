use crate::{
    config::ConfigError,
    process::{EndedRun, UnreadyRun},
    value::{ProcessName, ProjectRoot},
};

/// Driven port: how each process's last run ended on its own, kept while it
/// does not run, so a service started later shows it crashed or exited with
/// its last exit; and which run has not passed its readiness check, so
/// a later service that takes it over does not count it as ready. Removing
/// the process removes its records.
pub trait RunHistory: Send + Sync {
    /// The recorded ends of the processes of the project at `root`; none when
    /// it is not registered.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be read.
    fn ended_runs(&self, root: &ProjectRoot) -> Result<Vec<EndedRun>, ConfigError>;

    /// Records how the run of `run`'s process of the project at `root` ended,
    /// replacing what was recorded and forgetting that it had not passed
    /// its readiness check. A process no longer stored is skipped.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be written.
    fn record_end(&self, root: &ProjectRoot, run: &EndedRun) -> Result<(), ConfigError>;

    /// Forgets how `process` of the project at `root` last ended and that its
    /// run had not passed its readiness check, once it runs again, was stopped
    /// on request or became ready.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be written.
    fn clear_end(&self, root: &ProjectRoot, process: &ProcessName) -> Result<(), ConfigError>;

    /// The recorded runs of the project at `root` that have not passed
    /// their readiness check; none when it is not registered.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be read.
    fn unready_runs(&self, root: &ProjectRoot) -> Result<Vec<UnreadyRun>, ConfigError>;

    /// Records that `run` of the project at `root` has not passed its
    /// readiness check, replacing the process's earlier one. A process no longer stored
    /// is skipped.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be written.
    fn record_unready(&self, root: &ProjectRoot, run: &UnreadyRun) -> Result<(), ConfigError>;
}
