use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

use muster_domain::coordination::{AgentId, Author, LockHolder, SessionId};

use crate::caller::served_agent::ServedAgent;

/// Who one MCP connection writes as, whether it told the agent yet, and
/// the session its locks belong to. The id is the server's own name, from
/// `--as`, `MUSTER_AGENT` or herdr's pane; else the one the agent's hooks
/// gave its marker; else a random session id, which an unnamed marker then
/// takes. The first call fixes it for the connection, so what the
/// connection holds always stays its own. The client's name prefixes it
/// when the client named itself before that call.
#[derive(Debug)]
pub struct Identity {
    /// The server's own name, fixed at start.
    named: Option<AgentId>,
    /// The agent this server serves, whose hooks may name it.
    served: Option<ServedAgent>,
    /// The random id written under while no other is known.
    fallback: AgentId,
    /// The author the first call resolved, client name and all, which every
    /// later call keeps.
    pinned: OnceLock<Author>,
    /// The client's name, once it named itself.
    client: OnceLock<Option<String>>,
    /// Whether a result has already told the agent its label.
    introduced: AtomicBool,
    /// This connection, which owns the locks it takes.
    session: SessionId,
}

impl Identity {
    /// An identity that prefers `agent`, the `--as` name, then the one
    /// `env`, the server's environment, gives, then the name `served`'s
    /// hooks give it, in a new session.
    pub fn new(
        agent: Option<&str>,
        env: &dyn Fn(&str) -> Option<String>,
        served: Option<ServedAgent>,
    ) -> Self {
        Self {
            named: AgentId::named(agent, env),
            served,
            fallback: AgentId::random(),
            pinned: OnceLock::new(),
            client: OnceLock::new(),
            introduced: AtomicBool::new(false),
            session: SessionId::generate(),
        }
    }

    /// The server's own name, which its agent's marker takes when the agent
    /// has no name yet.
    pub fn named(&self) -> Option<&AgentId> {
        self.named.as_ref()
    }

    /// The agent this server serves.
    pub fn served(&self) -> Option<&ServedAgent> {
        self.served.as_ref()
    }

    /// This connection's session.
    pub fn session(&self) -> &SessionId {
        &self.session
    }

    /// Who takes and releases locks: the author, through this session.
    pub fn lock_holder(&self) -> LockHolder {
        LockHolder::builder()
            .author(self.author())
            .session(self.session.clone())
            .build()
    }

    /// Records `client`, the name the client gave itself; a later call
    /// changes nothing.
    pub fn settle(&self, client: Option<&str>) {
        let _ = self.client.set(client.map(str::to_owned));
    }

    /// The author coordination writes carry, fixed whole by the first call,
    /// with the client's name if it had named itself by then, so what the
    /// connection holds always stays its own. A served agent no hook has
    /// named yet takes the random id for good, so its hooks see the name
    /// its server writes as.
    pub fn author(&self) -> Author {
        self.pinned
            .get_or_init(|| {
                let client = self.client.get().cloned().flatten();
                self.first_id().with_client(client.as_deref()).author()
            })
            .clone()
    }

    /// The bare id the author writes under, without its client's name: the
    /// name other agents address this one's mail to, as its hooks name it.
    pub fn agent_id(&self) -> AgentId {
        AgentId::of(&self.author()).unwrap_or_else(|| self.fallback.clone())
    }

    /// The id the first call settles on: the server's own name, marking
    /// the agent with it again should the start have missed; else the name
    /// the agent's marker holds or takes; else the random id. Only a marker
    /// that can be neither read nor written through that call leaves the
    /// hooks a name the connection does not share, until it reconnects.
    fn first_id(&self) -> AgentId {
        match (&self.named, &self.served) {
            (Some(named), served) => {
                if let Some(served) = served.as_ref().filter(|served| served.name().is_none()) {
                    served.serve(Some(named));
                }
                named.clone()
            },
            (None, Some(served)) => served
                .name_or_adopt(&self.fallback)
                .unwrap_or_else(|| self.fallback.clone()),
            (None, None) => self.fallback.clone(),
        }
    }

    /// The author's label the first time a write result asks, so the agent
    /// learns which entries are its own; none afterwards.
    pub fn introduce(&self) -> Option<String> {
        (!self.introduced.swap(true, Ordering::Relaxed)).then(|| self.author().label().to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use muster_domain::{
        coordination::testing::{FakeAgentMarkers, no_env},
        port::AgentMarkers,
    };

    use super::*;

    /// The fake's agent served over `markers`, not marked yet, as when a
    /// server's start missed the marker.
    fn unmarked(markers: &Arc<FakeAgentMarkers>) -> ServedAgent {
        ServedAgent::builder()
            .markers(markers.clone())
            .agent(FakeAgentMarkers::agent())
            .build()
    }

    /// The fake's agent served over `markers`, marked as a starting server
    /// marks it.
    fn served(markers: &Arc<FakeAgentMarkers>, name: Option<&AgentId>) -> ServedAgent {
        let served = unmarked(markers);
        served.serve(name);
        served
    }

    /// Names the fake's agent `name` as a hook would, while it is unnamed.
    fn name_from_session(markers: &FakeAgentMarkers, name: &str) {
        markers
            .name_session(&FakeAgentMarkers::agent(), &AgentId::parse(name).unwrap())
            .unwrap();
    }

    /// The client's name joins the `--as` name, which no hook's name
    /// replaces, and the label is told once.
    #[test]
    fn the_server_s_own_name_wins_and_is_introduced_once() {
        let markers = Arc::new(FakeAgentMarkers::default());
        let own = AgentId::parse("builder");
        let identity = Identity::new(
            Some("builder"),
            &no_env,
            Some(served(&markers, own.as_ref())),
        );
        identity.settle(Some("claude-code"));
        identity.settle(Some("other"));
        name_from_session(&markers, "agent-1");

        assert_eq!(identity.author().label(), "claude-code@builder");
        assert_eq!(identity.introduce().as_deref(), Some("claude-code@builder"));
        assert_eq!(identity.introduce(), None);
    }

    /// A call made before the client named itself fixes the label without
    /// the client's name, so a lock or todo it took stays the connection's
    /// once the client names itself.
    #[test]
    fn a_label_fixed_before_the_client_named_itself_stays() {
        let markers = Arc::new(FakeAgentMarkers::default());
        let identity = Identity::new(Some("builder"), &no_env, Some(served(&markers, None)));
        let early = identity.author();

        identity.settle(Some("claude-code"));

        assert_eq!(early.label(), "builder");
        assert_eq!(identity.author(), early);
        assert_eq!(identity.lock_holder().author(), &early);
    }

    /// A server whose hooks named the agent writes under that name.
    #[test]
    fn a_server_writes_as_its_hooks_named_it() {
        let markers = Arc::new(FakeAgentMarkers::default());
        let identity = Identity::new(None, &no_env, Some(served(&markers, None)));
        name_from_session(&markers, "agent-6b73f9b0d2a1");

        assert_eq!(identity.author().label(), "agent-6b73f9b0d2a1");
        assert_eq!(identity.introduce().as_deref(), Some("agent-6b73f9b0d2a1"));
        assert_eq!(identity.introduce(), None);
    }

    /// A connection keeps the id its first call left in the marker, so it
    /// still holds and releases what it took.
    #[test]
    fn a_connection_keeps_its_first_id() {
        let markers = Arc::new(FakeAgentMarkers::default());
        let identity = Identity::new(None, &no_env, Some(served(&markers, None)));
        let first = identity.author();

        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        name_from_session(&markers, "agent-6b73f9b0d2a1");

        assert_eq!(identity.author(), first);
        assert_eq!(identity.lock_holder().author(), &first);
    }

    /// A connection whose first call could not leave its random id in the
    /// marker still keeps that id once a hook names the agent, so it can
    /// release the locks and update the todos it took under it.
    #[test]
    fn a_connection_keeps_an_id_the_marker_never_took() {
        let markers = Arc::new(FakeAgentMarkers::default());
        let identity = Identity::new(None, &no_env, Some(served(&markers, None)));
        markers.refuse_writes();
        let unsaved = identity.author();

        markers.allow_writes();
        name_from_session(&markers, "agent-6b73f9b0d2a1");

        assert_eq!(identity.author(), unsaved);
        assert_eq!(identity.lock_holder().author(), &unsaved);
    }

    /// A server with a name of its own whose start missed the marker marks
    /// its agent with that name on its first call, so the hooks share it.
    #[test]
    fn a_named_server_marks_a_missed_agent_on_its_first_call() {
        let markers = Arc::new(FakeAgentMarkers::above_agent());
        let lead = AgentId::parse("lead").unwrap();
        let identity = Identity::new(Some("lead"), &no_env, Some(unmarked(&markers)));

        assert_eq!(identity.author().label(), "lead");
        assert_eq!(markers.name(&FakeAgentMarkers::agent()), Some(lead));
    }

    /// A server whose marker could not be written at start marks its agent
    /// on a later call, so its hooks find it.
    #[test]
    fn a_marker_missed_at_start_is_written_later() {
        let markers = Arc::new(FakeAgentMarkers::above_agent());
        let identity = Identity::new(None, &no_env, Some(unmarked(&markers)));

        let author = identity.author();

        assert_eq!(
            markers
                .name(&FakeAgentMarkers::agent())
                .map(|name| name.to_string()),
            Some(author.label().to_string())
        );
    }

    /// A server its hooks have not named writes under a random id, which
    /// its marker takes for good, so a later session start keeps it and
    /// nothing written under it is orphaned.
    #[test]
    fn an_unnamed_server_s_random_id_becomes_the_agent_s() {
        let markers = Arc::new(FakeAgentMarkers::default());
        let identity = Identity::new(None, &no_env, Some(served(&markers, None)));
        let random = identity.author().label().to_string();
        assert_eq!(
            markers
                .name(&FakeAgentMarkers::agent())
                .map(|name| name.to_string()),
            Some(random.clone())
        );
        assert_eq!(identity.introduce(), Some(random.clone()));

        name_from_session(&markers, "agent-6b73f9b0d2a1");
        assert_eq!(identity.author().label(), random.as_str());
        assert_eq!(identity.introduce(), None);
    }
}
