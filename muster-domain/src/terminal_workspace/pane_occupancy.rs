use nutype::nutype;

/// The session id of an agent, as the agent hands it to its hooks and as
/// herdr reports it for the pane the agent runs in.
#[nutype(
    sanitize(trim),
    validate(not_empty),
    derive(Debug, Clone, PartialEq, Eq, AsRef)
)]
pub struct AgentSessionId(String);

/// Which agent session herdr says runs in a pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneOccupancy {
    /// herdr names the session of the agent running in the pane.
    Session(AgentSessionId),
    /// herdr answered, naming no session: the agent there has not reported
    /// one yet, or the pane runs none.
    Unreported,
    /// herdr could not be asked.
    Unreachable,
}

impl PaneOccupancy {
    /// Whether the agent of `session` may take the pane it was started
    /// from as its own: unless herdr names another session there, in which
    /// case the agent only inherited the pane's environment, as an app
    /// opened from the pane and the agent inside it do.
    #[must_use]
    pub fn admits(&self, session: &str) -> bool {
        match self {
            Self::Session(there) => there.as_ref() == session.trim(),
            Self::Unreported | Self::Unreachable => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session id.
    const SESSION: &str = "019a7c2e-5b1d-7f3a-9e4c-6b73f9b0d2a1";

    /// The occupancy naming `session`.
    fn running(session: &str) -> PaneOccupancy {
        PaneOccupancy::Session(AgentSessionId::try_new(session).unwrap())
    }

    /// Only a session herdr names as another's turns an agent away.
    #[test]
    fn only_another_session_in_the_pane_is_refused() {
        assert!(running(SESSION).admits(SESSION));
        assert!(running(SESSION).admits(&format!(" {SESSION}\n")));
        assert!(!running("019a7c2e-0000-0000-0000-000000000001").admits(SESSION));
        assert!(PaneOccupancy::Unreported.admits(SESSION));
        assert!(PaneOccupancy::Unreachable.admits(SESSION));
    }
}
