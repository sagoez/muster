use std::{
    cell::OnceCell,
    thread,
    time::{Duration, Instant},
};

use getset::{CopyGetters, Getters};
use muster_domain::{
    coordination::{AgentId, AgentProcess},
    port::{AgentMarkers, PaneOccupant},
    terminal_workspace::{AgentSessionId, PaneAddress, PaneOccupancy},
    value::Pid,
};
use typed_builder::TypedBuilder;

/// How often a session start looks again for its agent's marker, while
/// the agent's MCP server may still be starting.
const MARKER_POLL: Duration = Duration::from_millis(50);
/// How long a session start waits for its agent's server to mark the
/// agent, as the agent starts its MCP servers beside its hooks.
pub const SESSION_MARKER_WAIT: Duration = Duration::from_secs(1);

/// Who a hook works for, and the herdr pane a wake prompts for it.
#[derive(Debug, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct HookIdentity {
    /// The name the agent writes as.
    name: AgentId,
    /// The pane the agent runs in, when it does: none for an agent only
    /// started from another agent's pane.
    pane: Option<PaneAddress>,
}

/// Who one run of an agent's hook works for. The agent is the nearest
/// ancestor of the hook that an MCP server marked; the hook names it while
/// it has no name yet, and reads back the name the server writes as. The
/// name is herdr's pane the agent runs in when herdr says the pane runs
/// this session and no other live agent holds the name, else one derived
/// from the session id the agent handed the hook, as a pane variable alone
/// only shows where the agent was started from. Without a marked agent it
/// is the name the environment gives, as the server finds it, or none.
#[derive(CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct HookAgent<'a> {
    /// Where agents are marked.
    markers: &'a dyn AgentMarkers,
    /// The hook's environment.
    env: &'a dyn Fn(&str) -> Option<String>,
    /// The session id the agent handed the hook, if any.
    session: Option<&'a str>,
    /// Which session runs in a herdr pane, to tell an agent in the pane
    /// from one that only inherited its environment.
    occupant: &'a dyn PaneOccupant,
    /// The hook's own process.
    hook: Pid,
    /// How long to wait for a marker to appear: a session start may run
    /// before the agent's server has marked it.
    wait: Duration,
    /// What herdr said of the pane, asked once per run.
    #[builder(default)]
    #[getset(skip)]
    occupancy: OnceCell<PaneOccupancy>,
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

    /// Who the hook works for with the pane its agent runs in, for the
    /// session start that records it for wakes. An agent a hook named from
    /// its session or at random was refused the pane, and one herdr names
    /// another live agent's session in is only started from its pane: both
    /// record none, so mail for them never prompts the pane's own agent. Any
    /// other keeps its pane across a `/clear`, whatever herdr still names
    /// there.
    pub fn identity(&self) -> Option<HookIdentity> {
        match self.marked() {
            Some(agent) => {
                let name = self.marked_name(&agent)?;
                let pane = self.pane_of(&agent, &name);
                Some(HookIdentity::builder().name(name).pane(pane).build())
            },
            None => {
                let name = AgentId::named(None, self.env)?;
                let pane = PaneAddress::from_env(self.env);
                Some(HookIdentity::builder().name(name).pane(pane).build())
            },
        }
    }

    /// The name of `agent`, which a server marked, giving it its first name
    /// when it has none yet, and noting the session it runs.
    fn marked_name(&self, agent: &AgentProcess) -> Option<AgentId> {
        if self.markers.name(agent).is_none() {
            self.name_first(agent);
        }
        let name = self.markers.name(agent)?;
        self.note_session(agent);
        Some(name)
    }

    /// Records the session the hook was handed in `agent`'s marker, as which
    /// session a live agent runs is what tells another agent's pane from a
    /// stale one. A marker that cannot be written stays as it is.
    fn note_session(&self, agent: &AgentProcess) {
        if let Some(session) = self.session_id() {
            let _ = self.markers.note_session(agent, &session);
        }
    }

    /// The session the hook was handed, when it is a session id.
    fn session_id(&self) -> Option<AgentSessionId> {
        self.session
            .and_then(|session| AgentSessionId::try_new(session).ok())
    }

    /// Gives `agent` its first name, from the session the hook was handed:
    /// the pane's when the pane is the agent's and no running agent holds
    /// it, else the session's own. An agent that cannot take the pane never
    /// ends up unnamed in a pane, which its server would then adopt: a
    /// session id too short to name it gets a random id. A marker that
    /// cannot be written stays unnamed, and the next hook tries again.
    fn name_first(&self, agent: &AgentProcess) {
        let Some(session) = self.session else {
            return;
        };
        let pane = AgentId::of_pane(self.env);
        let Some(fallback) =
            AgentId::of_session(session).or_else(|| pane.is_some().then(AgentId::random))
        else {
            return;
        };
        let _ = match pane.filter(|_| self.pane_is_open(agent)) {
            Some(pane) => self
                .markers
                .name_session_unless_held(agent, &pane, &fallback),
            None => self.markers.name_session(agent, &fallback),
        };
    }

    /// Whether the pane the agent was started from is its own to take: unless
    /// herdr names another session there that a live agent runs. A session
    /// herdr still names for an agent that has left, as in a pane reused
    /// before herdr heard of the new one, is stale, and the pane open. A
    /// pane herdr cannot be asked about, as one whose server socket the
    /// environment does not name, is open.
    fn pane_is_open(&self, agent: &AgentProcess) -> bool {
        let Some((session, address)) = self.session.zip(PaneAddress::from_env(self.env)) else {
            return true;
        };
        self.pane_occupancy(&address)
            .other_session(session)
            .is_none_or(|there| !self.markers.session_held_by_another(agent, there))
    }

    /// What herdr says of the pane at `address`, asked at most once per run
    /// of the hook.
    fn pane_occupancy(&self, address: &PaneAddress) -> &PaneOccupancy {
        self.occupancy
            .get_or_init(|| self.occupant.occupancy(address))
    }

    /// The pane `agent`, named `name`, runs in, none for an agent that was
    /// refused it or only started from another agent's pane.
    fn pane_of(&self, agent: &AgentProcess, name: &AgentId) -> Option<PaneAddress> {
        PaneAddress::from_env(self.env)
            .filter(|_| !name.is_inferred())
            .filter(|_| self.pane_is_open(agent))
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

    use muster_domain::{
        coordination::{
            HERDR_PANE_ENV,
            testing::{FakeAgentMarkers, FakePaneOccupant, no_env},
        },
        terminal_workspace::{AgentSessionId, HERDR_SOCKET_ENV, PaneOccupancy},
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

    /// The environment of an agent whose pane names no herdr server socket.
    fn pane_only(key: &str) -> Option<String> {
        (key == HERDR_PANE_ENV).then(|| "3".to_owned())
    }

    /// An environment naming herdr's pane 3 and its server.
    fn in_herdr(key: &str) -> Option<String> {
        match key {
            HERDR_PANE_ENV => Some("3".to_owned()),
            HERDR_SOCKET_ENV => Some("/run/herdr.sock".to_owned()),
            _ => None,
        }
    }

    /// An occupant answering that `session` runs in every pane.
    fn running(session: &str) -> FakePaneOccupant {
        FakePaneOccupant::running(PaneOccupancy::Session(
            AgentSessionId::try_new(session).unwrap(),
        ))
    }

    /// Another live agent that runs [`OTHER_SESSION`] under `name`, as the
    /// pane's own agent does for a child started from its pane.
    fn mark_pane_agent(markers: &FakeAgentMarkers, name: &str) {
        markers.mark_another_running(
            &AgentId::parse(name).unwrap(),
            &AgentSessionId::try_new(OTHER_SESSION).unwrap(),
        );
    }

    /// The agent `markers` find, as a hook handed `session` in `env` finds
    /// it, with herdr naming no session in any pane.
    fn resolved(
        markers: &FakeAgentMarkers,
        env: &dyn Fn(&str) -> Option<String>,
        session: Option<&str>,
    ) -> Option<String> {
        resolved_with(markers, &FakePaneOccupant::default(), env, session)
    }

    /// The agent `markers` find, as a hook handed `session` in `env` finds
    /// it, with `occupant` saying what runs in a pane.
    fn resolved_with(
        markers: &FakeAgentMarkers,
        occupant: &FakePaneOccupant,
        env: &dyn Fn(&str) -> Option<String>,
        session: Option<&str>,
    ) -> Option<String> {
        HookAgent::builder()
            .markers(markers)
            .env(env)
            .occupant(occupant)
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
        let occupant = FakePaneOccupant::default();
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
                .occupant(&occupant)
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
        let occupant = FakePaneOccupant::default();
        let unmarked = HookAgent::builder()
            .markers(&markers)
            .occupant(&occupant)
            .env(&in_herdr)
            .session(Some(SESSION))
            .hook(Pid::try_new(process::id()).unwrap())
            .wait(Duration::ZERO)
            .build();
        assert_eq!(unmarked.resolve_marked(), None);

        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        assert_eq!(
            unmarked.resolve_marked().map(|id| id.to_string()),
            Some("herdr-pane-3".to_owned())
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

    /// An agent herdr says runs in the pane it was started from takes the
    /// pane's name, and herdr is asked once, for the pane's own server.
    #[test]
    fn the_pane_s_own_agent_takes_the_pane_s_name() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        let occupant = running(SESSION);

        let first = resolved_with(&markers, &occupant, &in_herdr, Some(SESSION));
        let later = resolved_with(&markers, &occupant, &in_herdr, Some(SESSION));

        assert_eq!(first.as_deref(), Some("herdr-pane-3"));
        assert_eq!(later.as_deref(), Some("herdr-pane-3"));
        assert_eq!(occupant.asked().len(), 1);
    }

    /// An agent that only inherited a pane's environment, as one inside an
    /// app opened from the pane, is named from its own session, never the
    /// pane's.
    #[test]
    fn an_agent_that_only_inherited_the_pane_takes_its_session_name() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        mark_pane_agent(&markers, "designer");
        let occupant = running(OTHER_SESSION);

        let name = resolved_with(&markers, &occupant, &in_herdr, Some(SESSION));

        assert_eq!(name.as_deref(), Some(SESSION_NAME));
        assert_eq!(
            markers
                .session_of(&FakeAgentMarkers::agent())
                .map(|session| session.as_ref().to_owned()),
            Some(SESSION.to_owned())
        );
    }

    /// A session herdr names that no live agent runs is one an agent left
    /// behind, as in a pane reused before herdr heard of the new agent: the
    /// new agent takes the pane.
    #[test]
    fn a_stale_session_in_the_pane_does_not_turn_the_new_agent_away() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        let occupant = running(OTHER_SESSION);

        let name = resolved_with(&markers, &occupant, &in_herdr, Some(SESSION));
        let address = address_of(&markers, &occupant, SESSION);

        assert_eq!(name.as_deref(), Some("herdr-pane-3"));
        assert_eq!(address, Some("3".to_owned()));
    }

    /// A pane name another live agent already holds is not taken twice, so
    /// two agents never merge, whatever herdr says.
    #[test]
    fn a_pane_name_another_live_agent_holds_is_not_taken_again() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        markers.mark_another(&AgentId::parse("herdr-pane-3").unwrap());

        let name = resolved(&markers, &in_herdr, Some(SESSION));

        assert_eq!(name.as_deref(), Some(SESSION_NAME));
    }

    /// A pane herdr cannot be asked about, or whose agent reports no
    /// session, keeps its name: only another session there turns it away.
    #[test]
    fn a_pane_herdr_cannot_vouch_against_keeps_its_name() {
        for occupancy in [PaneOccupancy::Unreported, PaneOccupancy::Unreachable] {
            let markers = FakeAgentMarkers::above_agent();
            markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
            let occupant = FakePaneOccupant::running(occupancy);

            let name = resolved_with(&markers, &occupant, &in_herdr, Some(SESSION));

            assert_eq!(name.as_deref(), Some("herdr-pane-3"));
        }
    }

    /// The pane a hook handed `session` finds its agent running in, as its
    /// id, over `markers` and `occupant`.
    fn address_of(
        markers: &FakeAgentMarkers,
        occupant: &FakePaneOccupant,
        session: &str,
    ) -> Option<String> {
        let hook = HookAgent::builder()
            .markers(markers)
            .occupant(occupant)
            .env(&in_herdr)
            .session(Some(session))
            .hook(Pid::try_new(process::id()).unwrap())
            .wait(Duration::ZERO)
            .build();
        hook.identity()?
            .pane()
            .as_ref()
            .map(|address| address.pane().to_string())
    }

    /// The pane's own agent records the pane for wakes, and keeps it across
    /// a `/clear` even when herdr, not yet told of the new session, still
    /// names the old one: the address follows the name the agent took, not
    /// a second look at herdr.
    #[test]
    fn the_pane_s_own_agent_keeps_its_address_across_a_clear() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        let occupant = FakePaneOccupant::default();

        let started = address_of(&markers, &occupant, SESSION);
        occupant.run(PaneOccupancy::Session(
            AgentSessionId::try_new(SESSION).unwrap(),
        ));
        let cleared = address_of(&markers, &occupant, OTHER_SESSION);

        assert_eq!(started, Some("3".to_owned()));
        assert_eq!(cleared, Some("3".to_owned()));
        assert_eq!(occupant.asked().len(), 2);
    }

    /// An agent refused the pane records no address, whether herdr names
    /// another session there or cannot vouch and the pane's name is held:
    /// its mail never prompts the pane's own agent.
    #[test]
    fn an_agent_refused_the_pane_records_no_address() {
        let named_elsewhere = FakeAgentMarkers::above_agent();
        named_elsewhere
            .serve(&FakeAgentMarkers::agent(), None)
            .unwrap();
        mark_pane_agent(&named_elsewhere, "designer");
        let held = FakeAgentMarkers::above_agent();
        held.serve(&FakeAgentMarkers::agent(), None).unwrap();
        held.mark_another(&AgentId::parse("herdr-pane-3").unwrap());

        let elsewhere = address_of(&named_elsewhere, &running(OTHER_SESSION), SESSION);
        let unvouched = address_of(&held, &FakePaneOccupant::default(), SESSION);

        assert_eq!(elsewhere, None);
        assert_eq!(unvouched, None);
    }

    /// An agent its server named from `--as` or `MUSTER_AGENT` runs in the
    /// pane it was started from and keeps that pane's address, as before.
    #[test]
    fn a_declared_agent_keeps_its_pane_address() {
        let markers = FakeAgentMarkers::above_agent();
        let designer = AgentId::parse("designer").unwrap();
        markers
            .serve(&FakeAgentMarkers::agent(), Some(&designer))
            .unwrap();

        let address = address_of(&markers, &FakePaneOccupant::default(), SESSION);

        assert_eq!(address, Some("3".to_owned()));
    }

    /// An agent declared a name but only started from another live agent's
    /// pane records no address, so its mail never prompts that agent.
    #[test]
    fn a_declared_agent_started_from_another_agent_s_pane_records_no_address() {
        let markers = FakeAgentMarkers::above_agent();
        let helper = AgentId::parse("helper").unwrap();
        markers
            .serve(&FakeAgentMarkers::agent(), Some(&helper))
            .unwrap();
        mark_pane_agent(&markers, "designer");

        let address = address_of(&markers, &running(OTHER_SESSION), SESSION);

        assert_eq!(address, None);
    }

    /// A pane whose server socket the environment does not name cannot be
    /// asked about, so it keeps its name rather than losing it to a guess.
    #[test]
    fn a_pane_without_a_server_socket_keeps_its_name() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();

        let name = resolved(&markers, &pane_only, Some(SESSION));

        assert_eq!(name.as_deref(), Some("herdr-pane-3"));
    }

    /// An agent refused the pane whose session id is too short to name it
    /// still never stays unnamed for its server to give the pane's name.
    #[test]
    fn a_refused_agent_with_a_short_session_id_is_not_left_to_the_pane() {
        let markers = FakeAgentMarkers::above_agent();
        markers.serve(&FakeAgentMarkers::agent(), None).unwrap();
        mark_pane_agent(&markers, "designer");
        let occupant = running(OTHER_SESSION);

        let name = resolved_with(&markers, &occupant, &in_herdr, Some("default"));

        let name = name.unwrap();
        assert_ne!(name, "herdr-pane-3");
        assert!(name.starts_with("session-"), "{name}");
    }
}
