use std::{fmt, sync::Arc};

use getset::Getters;
use muster_domain::{
    coordination::{AgentId, AgentProcess},
    port::AgentMarkers,
};
use typed_builder::TypedBuilder;

/// The running agent this server serves, marked while the agent runs, so
/// the agent's hooks name it and the server writes as that name.
#[derive(Clone, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct ServedAgent {
    /// Where agents are marked.
    markers: Arc<dyn AgentMarkers>,
    /// The agent: the nearest ancestor of this server that is no shell.
    agent: AgentProcess,
}

impl ServedAgent {
    /// Marks the agent as served, with `name` when the server has one of
    /// its own. A marker that cannot be written leaves the server on its
    /// own name.
    pub fn serve(&self, name: Option<&AgentId>) {
        let _ = self.markers.serve(&self.agent, name);
    }

    /// The name the agent's hooks gave it, read afresh, none until one has.
    pub fn name(&self) -> Option<AgentId> {
        self.markers.name(&self.agent)
    }

    /// The agent's name, giving it `preferred` when no hook has named it,
    /// or `fallback` when another running agent already holds `preferred`,
    /// so what the server writes now stays the agent's and its hooks see
    /// the same name. The agent is marked again first, for a server whose
    /// marker could not be written at start. A hook that named it first
    /// keeps its name; none when the marker cannot be read or written.
    pub fn name_or_adopt(&self, preferred: &AgentId, fallback: &AgentId) -> Option<AgentId> {
        self.name().or_else(|| {
            self.serve(None);
            let _ = self
                .markers
                .name_session_unless_held(&self.agent, preferred, fallback);
            self.name()
        })
    }
}

impl fmt::Debug for ServedAgent {
    /// The agent alone, as the markers port has no `Debug`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServedAgent")
            .field("agent", &self.agent)
            .finish_non_exhaustive()
    }
}
