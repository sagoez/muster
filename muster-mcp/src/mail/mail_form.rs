use muster_domain::coordination::MESSAGE_BODY_MAX_BYTES;
use strum::Display;

/// The words a refused mail argument is told in: the form it must take, and
/// what was found instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum MailForm {
    /// The form a recipient is written in.
    #[strum(serialize = "an agent's name, as message_agents lists it")]
    Agent,
    /// What a blank body is found as.
    #[strum(serialize = "a blank message")]
    Blank,
    /// The form a body is written in, before its most bytes.
    #[strum(serialize = "a non-blank message of at most")]
    Body,
    /// The form an image is named in.
    #[strum(serialize = "an absolute path")]
    AbsolutePath,
    /// The unit a body's size is counted in.
    #[strum(serialize = "bytes")]
    Bytes,
}

impl MailForm {
    /// `count` bytes, as a body's size is told.
    pub(crate) fn bytes(count: usize) -> String {
        format!("{count} {}", Self::Bytes)
    }

    /// The form a body must take, naming its most bytes.
    pub(crate) fn body_form() -> String {
        format!("{} {}", Self::Body, Self::bytes(MESSAGE_BODY_MAX_BYTES))
    }
}
