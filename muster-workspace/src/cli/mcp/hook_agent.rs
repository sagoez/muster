use std::{
    thread,
    time::{Duration, Instant},
};

use getset::CopyGetters;
use muster_domain::{
    coordination::{AgentId, AgentProcess},
    port::AgentMarkers,
    value::Pid,
};
use typed_builder::TypedBuilder;

/// How often a session start looks again for its agent's marker, while
/// the agent's MCP server may still be starting.
const MARKER_POLL: Duration = Duration::from_millis(50);
/// How long a session start waits for its agent's server to mark the
/// agent, as the agent starts its MCP servers beside its hooks.
pub const SESSION_MARKER_WAIT: Duration = Duration::from_secs(1);

/// Who one run of an agent's hook works for. The agent is the nearest
/// ancestor of the hook that an MCP server marked; the hook names it from
/// the session id the agent handed it while it has no name yet, and reads
/// back the name the server writes as. Without a marked agent it is
/// the name the environment gives, as the server finds it, or none.
#[derive(CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct HookAgent<'a> {
    /// Where agents are marked.
    markers: &'a dyn AgentMarkers,
    /// The hook's environment.
    env: &'a dyn Fn(&str) -> Option<String>,
    /// The session id the agent handed the hook, if any.
    session: Option<&'a str>,
    /// The hook's own process.
    hook: Pid,
    /// How long to wait for a marker to appear: a session start may run
    /// before the agent's server has marked it.
    wait: Duration,
}

impl HookAgent<'_> {
    /// The agent's name, naming it from its session first when it has none
    /// yet. A marker that cannot be written leaves the name it holds, and
    /// one still unnamed gives none: the hook's environment may differ
    /// from the server's, which settles the name on its first call.
    pub fn resolve(&self) -> Option<AgentId> {
        match self.marked() {
            Some(agent) => self.marked_name(&agent),
            None => AgentId::named(None, self.env),
        }
    }

    /// The name of the agent a server marked, as [`Self::resolve`] gives
    /// it; none without one, so the name told is always the one its server
    /// writes as.
    pub fn resolve_marked(&self) -> Option<AgentId> {
        self.marked().and_then(|agent| self.marked_name(&agent))
    }

    /// The name of `agent`, which a server marked, naming it from the
    /// session first when it has none yet.
    fn marked_name(&self, agent: &AgentProcess) -> Option<AgentId> {
        if let Some(name) = self.session.and_then(AgentId::of_session) {
            let _ = self.markers.name_session(agent, &name);
        }
        self.markers.name(agent)
    }

    /// The agent above the hook a server marked, looked for until the wait
    /// runs out when the hook was handed a session to name it from. The
    /// agent is found once, then only its marker is polled.
    fn marked(&self) -> Option<AgentProcess> {
        let deadline = Instant::now() + self.wait;
        let mut agent = None;
        loop {
            agent = agent.or_else(|| self.markers.agent_of(self.hook));
            if let Some(served) = agent.filter(|agent| self.markers.is_served(agent)) {
                return Some(served);
            }
            if self.session.is_none() || Instant::now() >= deadline {
                return None;
            }
            thread::sleep(MARKER_POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process;

    use muster_domain::coordination::{
        HERDR_PANE_ENV,
        testing::{FakeAgentMarkers, no_env},
    };

    use super::*;

    /// How long the waiting hook below waits for its server, past any
    /// loaded runner: the hook returns as soon as the agent is marked.
    const START_WAIT: Duration = Duration::from_secs(10);
    /// How often the stand-in server checks whether the hook has looked.
    const SERVER_POLL: Duration = Duration::from_millis(5);
    /// Lookups of the agent above that find none first.
    const HIDDEN_LOOKUPS: usize = 2;

    /// A session id the agent hands its hooks.
    const SESSION: &str = "019a7c2e-5b1d-7f3a-9e4c-6b73f9b0d2a1";
    /// The name it derives.
    const SESSION_NAME: &str = "agent-6b73f9b0d2a1";
    /// Another session id, as a `/clear` hands it.
    const OTHER_SESSION: &str = "019a7c2e-5b1d-7f3a-9e4c-000000000001";

    /// An environment naming herdr's pane 3.
    fn in_herdr(key: &str) -> Option<String> {
        (key == HERDR_PANE_ENV).then(|| "3".to_owned())
    }

    /// The agent `markers` find, as a hook handed `session` in `env` finds it.
    fn resolved(
        markers: &FakeAgentMarkers,
        env: &dyn Fn(&str) -> Option<String>,
        session: Option<&str>,
    ) -> Option<String> {
        HookAgent::builder()
            .markers(markers)
            .env(env)
            .session(session)
            .hook(Pid::try_new(process::id()).unwrap())
            .wait(Duration::ZERO)
            .build()
            .resolve()
            .map(|id| id.to_string())
    }

    /// A session start waits out a server that marks the agent only after
    /// the hook found it unmarked, and an agent not found at once: it looks
    /// the agent up until found, then never again, checks its marker again
    /// and names it once marked.
    #[test]
    fn a_session_start_waits_for_its_server() {
        let markers = FakeAgentMarkers::above_agent();
        markers.hide_agent_for(HIDDEN_LOOKUPS);

        let name = thread::scope(|scope| {
            scope.spawn(|| {
                while markers.checks() == 0 {
                    thread::sleep(SERVER_POLL);
                }
                markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
            });
            HookAgent::builder()
                .markers(&markers)
                .env(&no_env)
                .session(Some(SESSION))
                .hook(Pid::try_new(process::id()).unwrap())
                .wait(START_WAIT)
                .build()
                .resolve()
        });

        assert_eq!(name.map(|id| id.to_string()).as_deref(), Some(SESSION_NAME));
        assert_eq!(markers.lookups(), HIDDEN_LOOKUPS + 1);
        assert!(markers.checks() > 1, "{}", markers.checks());
    }

    /// A hook names a served agent from its session, and every later hook
    /// reads that name back, with or without a session, and with another
    /// session too, as after a `/clear`: what the agent holds under its
    /// name stays its own.
    #[test]
    fn a_hook_names_its_served_agent_from_the_session_once() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();

        let first = resolved(&markers, &no_env, Some(SESSION));
        let later = resolved(&markers, &no_env, None);
        let cleared = resolved(&markers, &no_env, Some(OTHER_SESSION));

        assert_eq!(first.as_deref(), Some(SESSION_NAME));
        assert_eq!(later.as_deref(), Some(SESSION_NAME));
        assert_eq!(cleared.as_deref(), Some(SESSION_NAME));
    }

    /// The name a server gave itself is the agent's, whatever its hooks are
    /// handed.
    #[test]
    fn the_server_s_own_name_is_the_agent_s() {
        let markers = FakeAgentMarkers::above_agent();
        let own = AgentId::parse("herdr-pane-3").unwrap();
        markers
            .serve(&FakeAgentMarkers::agent(), Some(&own))
            .unwrap();

        let name = resolved(&markers, &no_env, Some(SESSION));

        assert_eq!(name.as_deref(), Some("herdr-pane-3"));
    }

    /// With no served agent above it, a hook falls back to the name the
    /// environment gives, and to none without one.
    #[test]
    fn without_a_served_agent_the_environment_names_it() {
        let markers = FakeAgentMarkers::default();

        let herdr = resolved(&markers, &in_herdr, Some(SESSION));
        let unnamed = resolved(&markers, &no_env, Some(SESSION));

        assert_eq!(herdr.as_deref(), Some("herdr-pane-3"));
        assert_eq!(unnamed, None);
    }

    /// The name a session start tells comes only from a marked agent,
    /// never from the hook's environment.
    #[test]
    fn a_told_name_comes_only_from_a_marker() {
        let markers = FakeAgentMarkers::above_agent();
        let unmarked = HookAgent::builder()
            .markers(&markers)
            .env(&in_herdr)
            .session(Some(SESSION))
            .hook(Pid::try_new(process::id()).unwrap())
            .wait(Duration::ZERO)
            .build();
        assert_eq!(unmarked.resolve_marked(), None);

        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        assert_eq!(
            unmarked.resolve_marked().map(|id| id.to_string()),
            AgentId::of_session(SESSION).map(|id| id.to_string())
        );
    }

    /// A served agent the hook cannot name, handed no session, is named by
    /// nothing in the hook's environment, which its server may not share.
    #[test]
    fn an_unnamed_served_agent_takes_no_name_from_the_hook_s_environment() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();

        assert_eq!(resolved(&markers, &in_herdr, None), None);
    }
}
