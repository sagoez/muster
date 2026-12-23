use strum::{Display, EnumIter, EnumMessage, EnumString};

/// Why a project's sync is paused until the user resumes it; its message
/// says so to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, EnumIter, EnumMessage)]
#[strum(serialize_all = "kebab-case")]
pub enum PauseReason {
    /// The token command failed, ran too long or printed no token.
    #[strum(message = "the token command gave no token")]
    NoToken,
    /// The tracker rejected the token, a freshly printed one included.
    #[strum(message = "the tracker rejected the token")]
    TokenRejected,
}
