use std::io::{self, ErrorKind};

use muster_domain::{coordination::AgentId, terminal_workspace::AgentSessionId};

use crate::agents::marker_record::MarkerRecord;

/// What an agent's marker holds, as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkerState {
    /// No marker: no server has marked the agent.
    Absent,
    /// A marked agent with no name yet.
    Unnamed,
    /// The name the agent's server writes as.
    Named(MarkerRecord),
    /// A marker that holds no name, as another program may leave one: text
    /// that is no name, too long or not UTF-8.
    Garbled,
    /// A marker that does not read now, or one in a folder others may
    /// enter.
    Unreadable,
}

impl MarkerState {
    /// The state `read`, a marker's bounded read, finds.
    pub fn of(read: io::Result<String>) -> Self {
        match read {
            Err(error) if error.kind() == ErrorKind::NotFound => Self::Absent,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::FileTooLarge | ErrorKind::InvalidData
                ) =>
            {
                Self::Garbled
            },
            Err(_) => Self::Unreadable,
            Ok(text) if text.is_empty() => Self::Unnamed,
            Ok(text) => MarkerRecord::from_text(&text).map_or(Self::Garbled, Self::Named),
        }
    }

    /// The name the marker holds, none unless it is named.
    pub fn name(&self) -> Option<&AgentId> {
        match self {
            Self::Named(record) => Some(record.name()),
            Self::Absent | Self::Unnamed | Self::Garbled | Self::Unreadable => None,
        }
    }

    /// The session the marker records, none unless it is named and noted one.
    pub fn session(&self) -> Option<&AgentSessionId> {
        match self {
            Self::Named(record) => record.session().as_ref(),
            Self::Absent | Self::Unnamed | Self::Garbled | Self::Unreadable => None,
        }
    }

    /// Whether the marker reads as a server's: unnamed or a name.
    pub fn is_marked(&self) -> bool {
        matches!(self, Self::Unnamed | Self::Named(_))
    }

    /// Whether a starting server may write the marker anew: one missing,
    /// unnamed or garbled, never a name nor one a failed read hides.
    pub fn may_be_served(&self) -> bool {
        matches!(self, Self::Absent | Self::Unnamed | Self::Garbled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A missing file is absent, an empty one unnamed, a name named, other
    /// text, too much of it or bytes that are no UTF-8 garbled and a failed
    /// read unreadable; only the first three a server writes anew.
    #[test]
    fn each_read_has_its_state() {
        let absent = MarkerState::of(Err(io::Error::from(ErrorKind::NotFound)));
        let unreadable = MarkerState::of(Err(io::Error::from(ErrorKind::PermissionDenied)));
        let unnamed = MarkerState::of(Ok(String::new()));
        let named = MarkerState::of(Ok("agent-6b73f9b0d2a1\n".to_owned()));
        let garbled = MarkerState::of(Ok("not a name at all".to_owned()));

        assert_eq!(
            MarkerState::of(Err(io::Error::from(ErrorKind::FileTooLarge))),
            MarkerState::Garbled
        );
        assert_eq!(
            MarkerState::of(Err(io::Error::from(ErrorKind::InvalidData))),
            MarkerState::Garbled
        );

        assert_eq!(absent, MarkerState::Absent);
        assert_eq!(unreadable, MarkerState::Unreadable);
        assert_eq!(unnamed, MarkerState::Unnamed);
        assert_eq!(
            named.name().map(AgentId::as_ref),
            Some("agent-6b73f9b0d2a1")
        );
        assert_eq!(garbled, MarkerState::Garbled);
        assert!(absent.may_be_served() && unnamed.may_be_served() && garbled.may_be_served());
        assert!(!named.may_be_served() && !unreadable.may_be_served());
        assert!(unnamed.is_marked() && named.is_marked());
        assert!(!absent.is_marked() && !garbled.is_marked() && !unreadable.is_marked());
    }
}
