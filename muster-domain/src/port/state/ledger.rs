use crate::{
    config::ConfigError,
    coordination::{EntryPage, EntryPosition, LedgerEntry, LedgerQuery, NewLedgerEntry},
};

/// Driven port: what agents recorded about their work in a project, so
/// another agent takes the work up by reading it. A thread's entries are
/// kept while its todo is in progress; the rest age out.
pub trait Ledger {
    /// Stores `entry`, stamping the time, and drops what is past its
    /// retention, closed threads only. Answers its position.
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
