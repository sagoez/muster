use std::path::{Path, PathBuf};

use crate::coordination::{MailImageError, MessageBody};

/// Driven port: muster's own copies of the images messages carry, so a
/// recipient can look at one whatever became of the sender's file. A copy is
/// kept as long as a message is, and any agent of this user can read it.
pub trait MailImages: Send + Sync {
    /// Copies the image at `source`, and drops the copies past their
    /// retention. Returns where the copy is.
    ///
    /// # Errors
    /// Returns a [`MailImageError`] for a file that cannot be read or is no
    /// image, or a copy that cannot be written.
    fn keep(&self, source: &Path) -> Result<PathBuf, MailImageError>;

    /// `body` carrying the image at `source`: its copy is named on a line of
    /// its own at the end, which every reader of a message shows.
    ///
    /// # Errors
    /// As [`Self::keep`], and [`MailImageError::NoRoom`] when the body leaves
    /// no room for the line.
    fn attach(&self, body: &MessageBody, source: &Path) -> Result<MessageBody, MailImageError> {
        body.with_image(&self.keep(source)?)
            .map_err(MailImageError::NoRoom)
    }
}
