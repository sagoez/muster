use getset::Getters;
use muster_domain::coordination::AgentId;
use typed_builder::TypedBuilder;

use crate::agents::marker_text::MarkerText;

/// The name an agent's marker holds, kept as one line. A marker with no
/// name yet is empty.
#[derive(Debug, Clone, PartialEq, Eq, Getters, TypedBuilder)]
pub struct MarkerRecord {
    /// The name the agent's server writes as.
    #[getset(get = "pub")]
    name: AgentId,
}

impl MarkerRecord {
    /// The record as the marker file holds it.
    pub fn to_text(&self) -> String {
        MarkerText::line(&self.name)
    }

    /// The record `text` holds, none when it is empty or does not read as
    /// exactly one id.
    pub fn from_text(text: &str) -> Option<Self> {
        let name = MarkerText::line_text(text)?;
        let parsed = AgentId::parse(name).filter(|parsed| parsed.as_ref() == name)?;
        Some(Self::builder().name(parsed).build())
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
}
