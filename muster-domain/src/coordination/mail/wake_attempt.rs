use strum::{Display, EnumString};

/// Which try of a wake a record is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumString)]
#[strum(serialize_all = "kebab-case")]
pub enum WakeAttempt {
    /// The wake a send made as it stored its message.
    Send,
    /// A later try by the service for an agent that was mid-turn.
    Retry,
}
