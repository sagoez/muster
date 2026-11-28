use thiserror::Error;

use super::message_body::MESSAGE_BODY_MAX_BYTES;

/// Why a message's body cannot be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MessageBodyError {
    /// The body is blank once trimmed.
    #[error("a message cannot be blank")]
    Blank,
    /// The body runs past [`MESSAGE_BODY_MAX_BYTES`].
    #[error("a message holds at most {MESSAGE_BODY_MAX_BYTES} bytes")]
    TooLong,
}
