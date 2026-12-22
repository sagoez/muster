use std::{
    fmt,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use getset::Getters;
use muster_domain::{
    coordination::{AgentId, AgentProcess},
    port::AgentMarkers,
};
use typed_builder::TypedBuilder;

/// How often a server looks again for the name its agent's hook gives.
const HOOK_POLL: Duration = Duration::from_millis(25);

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

    /// The agent's name, once its hooks gave it one: waited for up to
    /// `wait`, as the agent starts its hooks beside its servers, then taken
    /// as `preferred`, or `fallback` when another running agent already
    /// holds `preferred`, so what the server writes now stays the agent's
    /// and its hooks see the same name. The agent is marked again first, for
    /// a server whose marker could not be written at start. A hook that
    /// named it first keeps its name; none when the marker cannot be read
    /// or written.
    pub fn name_or_adopt(
        &self,
        preferred: &AgentId,
        fallback: &AgentId,
        wait: Duration,
    ) -> Option<AgentId> {
        self.named_within(wait).or_else(|| {
            self.serve(None);
            let _ = self
                .markers
                .name_session_unless_held(&self.agent, preferred, fallback);
            self.name()
        })
    }

    /// The name the agent's hooks gave it, looked for until `wait` runs out.
    fn named_within(&self, wait: Duration) -> Option<AgentId> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(name) = self.name() {
                return Some(name);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(HOOK_POLL);
        }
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
