use getset::Getters;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// What a session value of a pane is. Only an id can be told from the
/// session an agent hands its hooks; any kind herdr adds later reads
/// [`SessionKind::Other`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionKind {
    /// The id an agent hands its hooks.
    Id,
    /// Any other kind of value.
    #[serde(other)]
    Other,
}

/// The session of the agent a pane runs, as `pane get` prints it:
/// `{"agent_session": {"kind", "value"}}`. Only the fields muster reads.
#[derive(Debug, Deserialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct AgentSessionInfo {
    /// What `value` is, when herdr says.
    kind: Option<SessionKind>,
    /// The session id, when herdr has one.
    value: Option<String>,
}

impl AgentSessionInfo {
    /// The session id, when herdr gives one and does not say it is another
    /// kind of value.
    pub fn id(&self) -> Option<&str> {
        self.kind
            .is_none_or(|kind| kind == SessionKind::Id)
            .then_some(self.value.as_deref())
            .flatten()
    }
}
