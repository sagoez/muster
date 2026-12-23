use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{AgentId, Audience, Author, MessageBody},
    value::ProjectRoot,
};

/// A message about to be sent: who sends it to whom, from which project,
/// and what it says.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Outgoing {
    /// Who sends it: an agent, or the human through the CLI.
    sender: Author,
    /// The agent it is for.
    recipient: AgentId,
    /// The registered project it is sent from, if any.
    project: Option<ProjectRoot>,
    /// What it says.
    body: MessageBody,
    /// Whether it is for the recipient alone or a copy of a broadcast.
    audience: Audience,
}
