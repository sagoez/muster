use getset::Getters;
use serde::Deserialize;
use typed_builder::TypedBuilder;

/// The session of the agent a pane runs, as `pane get` prints it:
/// `{"agent_session": {"kind", "value"}}`. Only the fields muster reads.
#[derive(Debug, Deserialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct AgentSessionInfo {
    /// What `value` is, when herdr says; only an id can be told from the
    /// session an agent hands its hooks.
    kind: Option<String>,
    /// The session id, when herdr has one.
    value: Option<String>,
}

/// The kind of a session value that is the id an agent hands its hooks.
const ID_KIND: &str = "id";

impl AgentSessionInfo {
    /// The session id, when herdr gives one and says it is an id.
    pub fn id(&self) -> Option<&str> {
        self.kind
            .as_deref()
            .is_none_or(|kind| kind == ID_KIND)
            .then_some(self.value.as_deref())
            .flatten()
    }
}
