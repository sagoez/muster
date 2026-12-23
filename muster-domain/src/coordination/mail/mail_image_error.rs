use std::path::PathBuf;

use thiserror::Error;

use super::{image_format::ImageFormat, message_body_error::MessageBodyError};

/// Bytes in a MiB.
const MIB: u64 = 1024 * 1024;
/// The largest image a message carries, in MiB.
pub const MAIL_IMAGE_MAX_MIB: u64 = 10;
/// The largest image a message carries, in bytes.
pub const MAIL_IMAGE_MAX_BYTES: u64 = MAIL_IMAGE_MAX_MIB * MIB;

/// Why a message cannot carry an image.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MailImageError {
    /// The file cannot be read or is not a regular file.
    #[error("cannot read the image {}: {why}", path.display())]
    Unreadable {
        /// The file named.
        path: PathBuf,
        /// What the read said.
        why: String,
    },
    /// The file is past [`MAIL_IMAGE_MAX_BYTES`].
    #[error("the image {} is over {MAIL_IMAGE_MAX_MIB} MiB, the most a message carries", .0.display())]
    TooLarge(PathBuf),
    /// The file is no image an agent can look at.
    #[error("{} is not a {} image", .0.display(), ImageFormat::names())]
    NotAnImage(PathBuf),
    /// muster's copy of it could not be written.
    #[error("cannot keep a copy of the image: {0}")]
    NotKept(String),
    /// The body leaves no room for the line naming the image.
    #[error("{0}, the line naming its image included")]
    NoRoom(MessageBodyError),
}
