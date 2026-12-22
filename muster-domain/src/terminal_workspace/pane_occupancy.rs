use nutype::nutype;

/// The most characters of a session id muster keeps: past any an agent hands
/// its hooks, so a marker never grows on one.
const SESSION_MAX_CHARS: usize = 128;

/// The session id of an agent, as the agent hands it to its hooks and as
/// herdr reports it for the pane the agent runs in. One line of printable
/// characters.
#[nutype(
    sanitize(trim),
    validate(
        not_empty,
        len_char_max = SESSION_MAX_CHARS,
        predicate = |text| !text.chars().any(char::is_control)
    ),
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
    /// The session herdr names in the pane when it is not `session`: the
    /// agent of `session` then only inherited the pane's environment, as an
    /// app opened from the pane and the agent inside it do, unless the
    /// session herdr names is stale. None when herdr names `session`, no
    /// session, or cannot be asked.
    #[must_use]
    pub fn other_session(&self, session: &str) -> Option<&AgentSessionId> {
        match self {
            Self::Session(there) if there.as_ref() != session.trim() => Some(there),
            Self::Session(_) | Self::Unreported | Self::Unreachable => None,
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

    /// Only a session herdr names that is not the agent's own is another's.
    #[test]
    fn only_another_session_in_the_pane_is_another() {
        assert_eq!(running(SESSION).other_session(SESSION), None);
        assert_eq!(
            running(SESSION).other_session(&format!(" {SESSION}\n")),
            None
        );
        assert_eq!(
            running("019a7c2e-0000-0000-0000-000000000001")
                .other_session(SESSION)
                .map(AsRef::as_ref),
            Some("019a7c2e-0000-0000-0000-000000000001")
        );
        assert_eq!(PaneOccupancy::Unreported.other_session(SESSION), None);
        assert_eq!(PaneOccupancy::Unreachable.other_session(SESSION), None);
    }

    /// A session id is one bounded line of printable characters.
    #[test]
    fn a_session_id_is_one_bounded_printable_line() {
        assert!(AgentSessionId::try_new(SESSION).is_ok());
        assert!(AgentSessionId::try_new("two\nlines").is_err());
        assert!(AgentSessionId::try_new("a".repeat(SESSION_MAX_CHARS + 1)).is_err());
    }
}
