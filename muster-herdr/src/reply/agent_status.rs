use serde::Deserialize;

/// What herdr reports the agent in a pane is doing. A pane running no agent
/// it knows reads [`AgentStatus::Unknown`], as does any status herdr adds
/// later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentStatus {
    /// Waiting at its prompt.
    Idle,
    /// Waiting at its prompt after a turn the user has not looked at yet.
    Done,
    /// Taking a turn.
    Working,
    /// Waiting on the user, such as at a permission prompt.
    Blocked,
    /// No agent herdr knows, or a status muster does not.
    #[serde(other)]
    Unknown,
}
