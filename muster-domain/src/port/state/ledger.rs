use crate::{
    config::ConfigError,
    coordination::{EntryPage, EntryPosition, LedgerEntry, LedgerQuery, NewLedgerEntry},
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
}
