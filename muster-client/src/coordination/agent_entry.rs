use std::path::PathBuf;

use getset::Getters;
use muster_domain::{coordination::SeenAgent, value::EpochSeconds};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// One agent another can message, as `message_agents` and
/// `muster message agents --json` show it.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct AgentEntry {
    /// The name it is addressed by.
    name: String,
    /// The registered project it was last seen in.
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<PathBuf>,
    /// When it was last seen, as RFC 3339 UTC.
    #[serde(with = "muster_protocol::wire::form")]
    seen_at: EpochSeconds,
}

impl From<&SeenAgent> for AgentEntry {
    fn from(agent: &SeenAgent) -> Self {
        Self {
            name: agent.name().to_string(),
            project: agent.project().as_ref().map(|root| root.as_ref().clone()),
            seen_at: *agent.seen_at(),
        }
    }
}
