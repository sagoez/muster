use crate::{
    config::ConfigError,
    coordination::{EntryPage, EntryPosition, LedgerEntry, LedgerQuery, NewLedgerEntry},
    value::ProjectRoot,
};

/// Driven port: what agents recorded about their work in a project, so
/// another agent takes the work up by reading it. A thread's entries are
/// kept past their age while its todo is in progress under a live claim,
/// and all entries are capped per project.
pub trait Ledger {
    /// Stores `entry`, stamping the time, and drops what is past its
    /// retention or the per-project cap. Answers its position.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be written.
    fn record(&self, entry: &NewLedgerEntry) -> Result<EntryPosition, ConfigError>;

    /// At most `limit` entries `query` keeps, oldest first, after the
    /// position `after`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn entries(
        &self,
        query: &LedgerQuery,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<LedgerEntry>, ConfigError>;

    /// The newest `limit` entries of `project`, newest first, for a reader
    /// that starts from now. A row that cannot be read is an error in its
    /// place.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be read.
    fn latest_entries(
        &self,
        project: &ProjectRoot,
        limit: usize,
    ) -> Result<Vec<Result<LedgerEntry, ConfigError>>, ConfigError>;

    /// The newest entry of each todo of `project` that is not done, newest
    /// first and at most `limit`: where each open piece of work stands, for
    /// an agent taking it up. A row that cannot be read is an error in its
    /// place.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the project is not registered or the
    /// store cannot be read.
    fn open_threads(
        &self,
        project: &ProjectRoot,
        limit: usize,
    ) -> Result<Vec<Result<LedgerEntry, ConfigError>>, ConfigError>;
}
