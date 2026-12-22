use getset::Getters;
use muster_domain::{coordination::AgentId, terminal_workspace::AgentSessionId};
use typed_builder::TypedBuilder;

use crate::agents::marker_text::MarkerText;

/// What an agent's marker holds: the name its server writes as, then the
/// session the agent runs once a hook noted it, each as one line. A marker
/// with no name yet is empty.
#[derive(Debug, Clone, PartialEq, Eq, Getters, TypedBuilder)]
pub struct MarkerRecord {
    /// The name the agent's server writes as.
    #[getset(get = "pub")]
    name: AgentId,
    /// The session the agent runs now, as its hooks last handed it.
    #[builder(default)]
    #[getset(get = "pub")]
    session: Option<AgentSessionId>,
}

impl MarkerRecord {
    /// The record as the marker file holds it.
    pub fn to_text(&self) -> String {
        let name = MarkerText::line(&self.name);
        self.session.as_ref().map_or_else(
            || name.clone(),
            |session| format!("{name}{}", MarkerText::line(session.as_ref())),
        )
    }

    /// The record `text` holds, none when it is empty or does not read as
    /// one id, then at most one session id, each on a line of its own.
    pub fn from_text(text: &str) -> Option<Self> {
        let body = MarkerText::line_text(text)?;
        let (name, session) = match body.split_once(MarkerText::LineEnd.as_ref()) {
            Some((name, session)) => (name, Some(AgentSessionId::try_new(session).ok()?)),
            None => (body, None),
        };
        let parsed = AgentId::exactly(name)?;
        Some(Self::builder().name(parsed).session(session).build())
    }

    /// This record noting `session` as the one the agent runs.
    #[must_use]
    pub fn with_session(self, session: AgentSessionId) -> Self {
        Self {
            session: Some(session),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record reads back as written; an empty or altered one reads as none.
    #[test]
    fn a_record_round_trips_and_nothing_else_reads() {
        let record = MarkerRecord::builder()
            .name(AgentId::parse("agent-6b73f9b0d2a1").unwrap())
            .build();

        assert_eq!(record.to_text(), "agent-6b73f9b0d2a1\n");
        assert_eq!(MarkerRecord::from_text(&record.to_text()), Some(record));
        assert_eq!(MarkerRecord::from_text(""), None);
        assert_eq!(MarkerRecord::from_text("agent-1"), None);
        assert_eq!(MarkerRecord::from_text("a b\n"), None);
    }

    /// A record with a session reads back whole; a second line that is no
    /// session id, or a third line, reads as none.
    #[test]
    fn a_record_with_a_session_round_trips() {
        let record = MarkerRecord::builder()
            .name(AgentId::parse("designer").unwrap())
            .build()
            .with_session(AgentSessionId::try_new("019a7c2e-5b1d").unwrap());

        assert_eq!(record.to_text(), "designer\n019a7c2e-5b1d\n");
        assert_eq!(MarkerRecord::from_text(&record.to_text()), Some(record));
        assert_eq!(MarkerRecord::from_text("designer\n\n"), None);
        assert_eq!(MarkerRecord::from_text("designer\none\ntwo\n"), None);
    }
}
