use std::path::{Path, PathBuf};

use crate::coordination::MailImageError;

/// Driven port: muster's own copies of the images messages carry, so a
/// recipient can look at one whatever became of the sender's file. A copy is
/// kept no longer than a message is, and only so many are kept.
pub trait MailImages: Send + Sync {
    /// Copies the image at `source`. Returns where the copy is.
    ///
    /// # Errors
    /// Returns a [`MailImageError`] for a file that cannot be read or is no
    /// image, or a copy that cannot be written.
    fn keep(&self, source: &Path) -> Result<PathBuf, MailImageError>;

    /// Drops the copy at `kept`, whose message was never stored.
    fn discard(&self, kept: &Path);

    /// Drops the copies past their retention, and the oldest past the most
    /// kept, but never `sent`, the copy a message just stored names.
    fn sweep(&self, sent: Option<&Path>);
}
