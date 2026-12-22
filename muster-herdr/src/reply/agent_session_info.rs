use getset::Getters;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// The session of the agent a pane runs, as `pane get` prints it:
/// `{"agent_session": {"value"}}`. Only the field muster reads.
#[derive(Debug, Deserialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct AgentSessionInfo {
    /// The session id, when herdr has one.
    value: Option<String>,
}
