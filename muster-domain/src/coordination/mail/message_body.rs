use nutype::nutype;

use super::message_body_error::MessageBodyError;

/// Most bytes a message's body holds, so the most messages one delivery
/// carries fit what an agent keeps of a hook's output.
pub const MESSAGE_BODY_MAX_BYTES: usize = 2_000;

/// What one agent tells another: trimmed, not blank, and at most
/// [`MESSAGE_BODY_MAX_BYTES`] long, the bound counted in bytes.
#[nutype(
    sanitize(trim),
    validate(with = fitting_body, error = MessageBodyError),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Deref, Display)
)]
pub struct MessageBody(String);

/// Whether a trimmed `body` may be sent: not blank and within
/// [`MESSAGE_BODY_MAX_BYTES`].
///
/// # Errors
/// Returns [`MessageBodyError::Blank`] for a blank body and
/// [`MessageBodyError::TooLong`] for one past the bound.
fn fitting_body(body: &str) -> Result<(), MessageBodyError> {
    if body.is_empty() {
        Err(MessageBodyError::Blank)
    } else if body.len() > MESSAGE_BODY_MAX_BYTES {
        Err(MessageBodyError::TooLong)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body up to the bound in bytes is kept, trimmed; one byte past it,
    /// or a blank one, is refused.
    #[test]
    fn a_body_is_bounded_in_bytes_and_never_blank() {
        let wide = "é".repeat(MESSAGE_BODY_MAX_BYTES / 2);
        assert_eq!(MessageBody::try_new(wide.clone()).unwrap().as_ref(), wide);
        assert_eq!(
            MessageBody::try_new(format!("{wide}x")),
            Err(MessageBodyError::TooLong)
        );
        assert_eq!(MessageBody::try_new(" \n\t"), Err(MessageBodyError::Blank));
        assert_eq!(MessageBody::try_new("  hi  ").unwrap().as_ref(), "hi");
    }
}
