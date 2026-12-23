use getset::Getters;
use serde::Deserialize;
use typed_builder::TypedBuilder;

use super::{agent_session_info::AgentSessionInfo, agent_status::AgentStatus};

/// The pane a [`PaneReply`](super::PaneReply) names.
#[derive(Debug, Deserialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct PaneInfo {
    /// herdr's id for it.
    pane_id: String,
    /// What the agent in it is doing, when herdr says; `pane split` does not.
    agent_status: Option<AgentStatus>,
    /// Whether the user's focus is on it, when herdr says.
    focused: Option<bool>,
    /// The session of the agent in it, when herdr says.
    agent_session: Option<AgentSessionInfo>,
}
