use std::{
    collections::HashMap,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use super::guarded::lock;
use crate::{
    coordination::{AgentId, AgentMarkerError, AgentProcess},
    port::AgentMarkers,
    terminal_workspace::AgentSessionId,
    value::{Pid, StartToken},
};

/// The pid of the agent a fake marks.
const AGENT_PID: u32 = 4242;
/// Its start token.
const AGENT_START: u64 = 7;
/// The pid of a second agent a fake marks.
const OTHER_AGENT_PID: u32 = 4343;
/// Why a refused write failed.
const REFUSAL: &str = "the markers lock is held";

/// Agent markers in memory, keeping the rules the files keep, with the
/// agent every hook finds above it set by the test.
#[derive(Debug, Default)]
pub struct FakeAgentMarkers {
    /// Each marked agent's name, once it has one.
    markers: Mutex<HashMap<AgentProcess, Option<AgentId>>>,
    /// The session each marked agent records.
    sessions: Mutex<HashMap<AgentProcess, AgentSessionId>>,
    /// The agent [`AgentMarkers::agent_of`] finds above every hook.
    above: Mutex<Option<AgentProcess>>,
    /// Whether every write fails, as a marker whose lock stays held does.
    refusing: AtomicBool,
    /// How many lookups of the agent above find none first, as while its
    /// ancestors do not read yet.
    hidden_for: AtomicUsize,
    /// How many times the agent above was looked up.
    lookups: AtomicUsize,
    /// How many times an agent was asked whether it is served.
    checks: AtomicUsize,
}

impl FakeAgentMarkers {
    /// The agent the fake's tests serve.
    pub fn agent() -> AgentProcess {
        AgentProcess::builder()
            .pid(Pid::try_new(AGENT_PID).unwrap())
            .start(StartToken::try_new(AGENT_START).unwrap())
            .build()
    }

    /// Markers whose hooks run under [`Self::agent`].
    pub fn above_agent() -> Self {
        let fake = Self::default();
        *lock(&fake.above) = Some(Self::agent());
        fake
    }

    /// Makes every later write fail, as a held markers lock does.
    pub fn refuse_writes(&self) {
        self.refusing.store(true, Ordering::SeqCst);
    }

    /// Lets later writes through again.
    pub fn allow_writes(&self) {
        self.refusing.store(false, Ordering::SeqCst);
    }

    /// Makes the first `lookups` of the agent above find none.
    pub fn hide_agent_for(&self, lookups: usize) {
        self.hidden_for.store(lookups, Ordering::SeqCst);
    }

    /// How many times the agent above was looked up.
    pub fn lookups(&self) -> usize {
        self.lookups.load(Ordering::SeqCst)
    }

    /// How many times an agent was asked whether it is served.
    pub fn checks(&self) -> usize {
        self.checks.load(Ordering::SeqCst)
    }

    /// Marks another agent, as a second one running beside the first,
    /// holding `name`.
    pub fn mark_another(&self, name: &AgentId) {
        self.markers()
            .insert(Self::other_agent(), Some(name.clone()));
    }

    /// Marks another agent holding `name` and running `session`.
    pub fn mark_another_running(&self, name: &AgentId, session: &AgentSessionId) {
        self.mark_another(name);
        lock(&self.sessions).insert(Self::other_agent(), session.clone());
    }

    /// The session `agent` records, none until it noted one.
    pub fn session_of(&self, agent: &AgentProcess) -> Option<AgentSessionId> {
        lock(&self.sessions).get(agent).cloned()
    }

    /// The second agent a fake marks.
    fn other_agent() -> AgentProcess {
        AgentProcess::builder()
            .pid(Pid::try_new(OTHER_AGENT_PID).unwrap())
            .start(StartToken::try_new(AGENT_START).unwrap())
            .build()
    }

    /// The markers, poison or not.
    fn markers(&self) -> MutexGuard<'_, HashMap<AgentProcess, Option<AgentId>>> {
        lock(&self.markers)
    }

    /// The failure a write of `agent`'s marker meets while refusing.
    ///
    /// # Errors
    /// Returns [`AgentMarkerError::Write`] while the fake refuses writes.
    fn refusal(&self, agent: &AgentProcess) -> Result<(), AgentMarkerError> {
        if self.refusing.load(Ordering::SeqCst) {
            return Err(AgentMarkerError::Write {
                pid: agent.pid(),
                reason: REFUSAL.to_owned(),
            });
        }
        Ok(())
    }
}

impl AgentMarkers for FakeAgentMarkers {
    fn agent_of(&self, _pid: Pid) -> Option<AgentProcess> {
        let earlier = self.lookups.fetch_add(1, Ordering::SeqCst);
        if earlier < self.hidden_for.load(Ordering::SeqCst) {
            return None;
        }
        *lock(&self.above)
    }

    fn serve(&self, agent: &AgentProcess, name: Option<&AgentId>) -> Result<(), AgentMarkerError> {
        self.refusal(agent)?;
        let mut markers = self.markers();
        if !markers.get(agent).is_some_and(Option::is_some) {
            markers.insert(*agent, name.cloned());
        }
        Ok(())
    }

    fn name(&self, agent: &AgentProcess) -> Option<AgentId> {
        self.markers().get(agent).cloned().flatten()
    }

    fn name_session(&self, agent: &AgentProcess, name: &AgentId) -> Result<bool, AgentMarkerError> {
        self.refusal(agent)?;
        let mut markers = self.markers();
        match markers.get_mut(agent) {
            Some(marker @ None) => {
                *marker = Some(name.clone());
                Ok(true)
            },
            Some(Some(_)) | None => Ok(false),
        }
    }

    fn is_served(&self, agent: &AgentProcess) -> bool {
        self.checks.fetch_add(1, Ordering::SeqCst);
        self.markers().contains_key(agent)
    }

    fn name_session_unless_held(
        &self,
        agent: &AgentProcess,
        name: &AgentId,
        fallback: &AgentId,
    ) -> Result<bool, AgentMarkerError> {
        self.refusal(agent)?;
        let mut markers = self.markers();
        let held = markers
            .iter()
            .any(|(other, held)| other != agent && held.as_ref() == Some(name));
        match markers.get_mut(agent) {
            Some(marker @ None) => {
                *marker = Some(if held { fallback } else { name }.clone());
                Ok(true)
            },
            Some(Some(_)) | None => Ok(false),
        }
    }

    fn note_session(
        &self,
        agent: &AgentProcess,
        session: &AgentSessionId,
    ) -> Result<bool, AgentMarkerError> {
        self.refusal(agent)?;
        if self.name(agent).is_none() || self.session_of(agent).as_ref() == Some(session) {
            return Ok(false);
        }
        lock(&self.sessions).insert(*agent, session.clone());
        Ok(true)
    }

    fn session_held_by_another(&self, agent: &AgentProcess, session: &AgentSessionId) -> bool {
        lock(&self.sessions)
            .iter()
            .any(|(other, held)| other != agent && held == session)
    }
}
