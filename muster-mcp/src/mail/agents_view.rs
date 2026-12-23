use getset::Getters;
use muster_client::AgentEntry;
use serde::Serialize;
use typed_builder::TypedBuilder;

/// What `message_agents` answers: the agents seen lately, and this one's
/// own name among them.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct AgentsView {
    /// The agents seen within the window, the most recently seen first.
    agents: Vec<AgentEntry>,
    /// The name this agent is addressed by.
    you: String,
}
