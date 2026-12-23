use crate::{
    coordination::{AgentId, AgentMarkerError, AgentProcess},
    terminal_workspace::AgentSessionId,
    value::Pid,
};

/// Driven port: which running agent each MCP server serves, and the name it
/// writes as. A hook knows the agent's session id but a server does not, so
/// the agent's hooks name the agent here and its server reads the name back.
pub trait AgentMarkers: Send + Sync {
    /// The agent `pid` runs under, marked or not: its nearest ancestor that
    /// is no shell, with its start token. A server and its agent's hooks
    /// find their agent by this one rule, so they meet in one marker.
    fn agent_of(&self, pid: Pid) -> Option<AgentProcess>;

    /// Marks `agent` as served by an MCP server, naming it `name` when the
    /// server has a name of its own and the agent none yet, and forgets the
    /// markers of agents no longer running. A marker outlives its server,
    /// lasting while the agent runs, and a name it holds is never replaced.
    ///
    /// # Errors
    /// Returns [`AgentMarkerError::Write`] when the marker cannot be written.
    fn serve(&self, agent: &AgentProcess, name: Option<&AgentId>) -> Result<(), AgentMarkerError>;

    /// The name `agent`'s marker holds, none when it has no marker or no
    /// name yet.
    fn name(&self, agent: &AgentProcess) -> Option<AgentId>;

    /// Names `agent` `name`, derived from its session, while its marker has
    /// no name yet: a name, once given, lasts as long as the agent, so what
    /// its connections hold under it never changes hands. Returns whether
    /// it wrote: never for an agent no server marked.
    ///
    /// # Errors
    /// Returns [`AgentMarkerError::Write`] when the marker cannot be written.
    fn name_session(&self, agent: &AgentProcess, name: &AgentId) -> Result<bool, AgentMarkerError>;

    /// Whether a server marked `agent`: its marker reads unnamed or as a
    /// name. One that does not read counts as none, so a hook falls back to
    /// the name its environment gives.
    fn is_served(&self, agent: &AgentProcess) -> bool;

    /// Names `agent` `name`, derived from the pane it runs in, while its
    /// marker has no name yet and no other running agent's marker holds
    /// `name`; `fallback` otherwise. The check and the write are one step
    /// under the markers lock, so two agents never both take a name.
    /// Returns whether it wrote: never for an agent no server marked or one
    /// already named.
    ///
    /// # Errors
    /// Returns [`AgentMarkerError::Write`] when the marker cannot be written.
    fn name_session_unless_held(
        &self,
        agent: &AgentProcess,
        name: &AgentId,
        fallback: &AgentId,
    ) -> Result<bool, AgentMarkerError>;

    /// Records `session` in the marker of `agent`, which says which session
    /// the agent runs now, so another agent finds out whose a session herdr
    /// names in a pane is. Returns whether it wrote: never for an agent with
    /// no name yet, or one already recording `session`.
    ///
    /// # Errors
    /// Returns [`AgentMarkerError::Write`] when the marker cannot be written.
    fn note_session(
        &self,
        agent: &AgentProcess,
        session: &AgentSessionId,
    ) -> Result<bool, AgentMarkerError>;

    /// Whether a running agent other than `agent` records `session`: the
    /// session is then a live agent's, not one an agent left behind.
    fn session_held_by_another(&self, agent: &AgentProcess, session: &AgentSessionId) -> bool;
}
