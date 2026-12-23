use strum::{Display, EnumIter, EnumMessage, EnumString};

/// What the user does about any pause.
const NEXT_STEP: &str = "fix it, then run `muster tracker resume` in the project";

/// Why a project's sync is paused until the user resumes it; its message
/// says so to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, EnumIter, EnumMessage)]
#[strum(serialize_all = "kebab-case")]
pub enum PauseReason {
    /// The token command failed, ran too long or printed no token.
    #[strum(message = "the token command gave no token")]
    NoToken,
    /// The token command printed something the tracker takes for no token.
    #[strum(
        message = "the token command printed no token of the form the tracker takes, which for \
                   Jira is email:token"
    )]
    OddToken,
    /// The tracker rejected the token, a freshly printed one included.
    #[strum(message = "the tracker rejected the token")]
    TokenRejected,
    /// The tracker accepts the token but does not let it read the issues or
    /// comment on them.
    #[strum(message = "the tracker does not allow the token to comment on its issues")]
    NotAllowed,
}

impl PauseReason {
    /// Why sending stopped and what starts it again, for the user.
    pub fn advice(self) -> String {
        format!("{}; {NEXT_STEP}", self.get_message().unwrap_or_default())
    }
}
