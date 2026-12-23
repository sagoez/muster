//! The `--cursor` a listing resumes from.

use muster_domain::coordination::EntryPosition;

use crate::cli::failure::error::CliError;

/// A cursor as given.
#[derive(Clone, Copy, Debug)]
pub(super) struct PageCursor<'a>(pub(super) &'a str);

impl PageCursor<'_> {
    /// The position the earlier page that printed it ended at.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidCursor`] for text no page printed.
    pub(super) fn position(self) -> Result<EntryPosition, CliError> {
        self.0
            .trim()
            .parse()
            .map_err(|_| CliError::InvalidCursor(self.0.to_string()))
    }
}
