use muster_domain::coordination::{AgentId, OWNER_ME};
use strum::Display;

/// The fragments of the line telling an agent the name muster knows it by,
/// written by muster itself, so it sits outside the fenced block of what
/// others wrote. The name goes after [`Self::Lead`] and the owner meaning
/// the agent itself after [`Self::Body`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub enum AgentLine {
    /// Opens the line, before the quoted name.
    #[strum(serialize = "muster knows you as")]
    Lead,
    /// Between the name and the quoted owner word.
    #[strum(
        serialize = "the notes, todos and locks you write through muster carry that name \
                         after your client's, for as long as this agent runs; owner"
    )]
    Body,
    /// Closes the line.
    #[strum(serialize = "lists your own.")]
    Tail,
}

impl AgentLine {
    /// The line naming `id` to the agent.
    pub fn naming(id: &AgentId) -> String {
        format!(
            "{} \"{id}\": {} \"{OWNER_ME}\" {}",
            Self::Lead,
            Self::Body,
            Self::Tail
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line names the agent once, quoted, and says how it lists its own.
    #[test]
    fn the_line_names_the_agent() {
        let line = AgentLine::naming(&AgentId::parse("agent-6b73f9b0d2a1").unwrap());

        assert!(
            line.starts_with("muster knows you as \"agent-6b73f9b0d2a1\":"),
            "{line}"
        );
        assert!(
            line.ends_with(&format!("owner \"{OWNER_ME}\" lists your own.")),
            "{line}"
        );
    }
}
