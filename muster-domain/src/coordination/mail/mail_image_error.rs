use std::path::PathBuf;

use thiserror::Error;

use super::message_body_error::MessageBodyError;

/// Why a message cannot carry an image.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MailImageError {
    /// The file cannot be read, is not a regular file or is too large.
    #[error("cannot read the image {}: {why}", path.display())]
    Unreadable {
        /// The file named.
        path: PathBuf,
        /// What the read said.
        why: String,
    },
    /// The file is no image an agent can look at.
    #[error("{} is not a PNG, JPEG, GIF or WebP image", .0.display())]
    NotAnImage(PathBuf),
    /// muster's copy of it could not be written.
    #[error("cannot keep a copy of the image: {0}")]
    NotKept(String),
    /// The body leaves no room for the line naming the image.
    #[error("{0}, the line naming its image included")]
    NoRoom(MessageBodyError),
}
