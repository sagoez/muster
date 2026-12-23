use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    config::ConfigError,
    coordination::{AgentId, Dispatched},
};

/// One agent's copy of a broadcast and what became of it.
#[derive(Debug, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct BroadcastCopy {
    /// The agent it is for.
    recipient: AgentId,
    /// How far it got, or why it was not stored, as for a full inbox.
    outcome: Result<Dispatched, ConfigError>,
}
