use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use super::guarded::lock;
use crate::{
    config::ConfigError,
    coordination::{
        AgentId, Audience, Author, Delivery, EntryPage, EntryPosition, Message, MessageKind,
        Outgoing, Reach, SeenAgent, Sent, SentMessage, WAKE_CLAIM_LIFETIME, WakeAttempt,
        WakeRecord,
    },
    port::Mailbox,
    terminal_workspace::PaneAddress,
    value::{EpochSeconds, ProjectRoot},
};

/// Why a refused call failed.
const REFUSAL: &str = "the fake mailbox refuses";

/// A mailbox in memory: messages in send order and how far each recipient
/// acknowledged, the time always the epoch.
#[derive(Debug, Default)]
pub struct FakeMailbox {
    /// Every message sent, oldest first.
    messages: Mutex<Vec<Message>>,
    /// How far each agent seen was delivered.
    delivered: Mutex<HashMap<AgentId, EntryPosition>>,
    /// Whether every call fails, as a locked database does.
    refusing: AtomicBool,
    /// The agents the next send's pruning forgets.
    forgetting: Mutex<Vec<AgentId>>,
    /// When each agent's session started, as the fake's clock reads it.
    sessions: Mutex<HashMap<AgentId, EpochSeconds>>,
    /// Where each agent's session started, for those in a pane.
    panes: Mutex<HashMap<AgentId, PaneAddress>>,
    /// The agents whose inbox is full.
    full: Mutex<Vec<AgentId>>,
    /// Whether every send fails to store.
    refusing_sends: AtomicBool,
    /// The project each agent was last seen in, for those seen in one.
    projects: Mutex<HashMap<AgentId, ProjectRoot>>,
    /// Each agent's standing wake claim: the message that took it and when.
    wake_claims: Mutex<HashMap<AgentId, (EntryPosition, EpochSeconds)>>,
    /// Every wake recorded, oldest first.
    wakes: Mutex<Vec<WakeRecord>>,
    /// The time the fake reads, the epoch until moved.
    clock: AtomicU64,
}

impl FakeMailbox {
    /// Makes the next send forget `agent`, as one unseen past the retention
    /// is pruned.
    pub fn forget_on_next_send(&self, agent: AgentId) {
        lock(&self.forgetting).push(agent);
    }

    /// Moves the fake's clock to `now`, stamping later sends and session
    /// starts with it.
    pub fn set_clock(&self, now: EpochSeconds) {
        self.clock.store(now.into_inner(), Ordering::SeqCst);
    }

    /// The time the fake's clock reads.
    fn now(&self) -> EpochSeconds {
        EpochSeconds::new(self.clock.load(Ordering::SeqCst))
    }

    /// Makes every later call fail.
    pub fn refuse(&self) {
        self.refusing.store(true, Ordering::SeqCst);
    }

    /// Makes every later send fail to store, reads still answering.
    pub fn refuse_sends(&self) {
        self.refusing_sends.store(true, Ordering::SeqCst);
    }

    /// Makes every later send to `agent` find its inbox full.
    pub fn fill(&self, agent: AgentId) {
        lock(&self.full).push(agent);
    }

    /// The failure every call meets while refusing.
    ///
    /// # Errors
    /// Returns [`ConfigError::Storage`] while the fake refuses.
    fn refusal(&self) -> Result<(), ConfigError> {
        if self.refusing.load(Ordering::SeqCst) {
            return Err(ConfigError::Storage(REFUSAL.into()));
        }
        Ok(())
    }

    /// Records `agent` as last seen in `project`; one seen in none keeps the
    /// project it was seen in before, as the store keeps it.
    fn place(&self, agent: &AgentId, project: Option<&ProjectRoot>) {
        if let Some(project) = project {
            lock(&self.projects).insert(agent.clone(), project.clone());
        }
    }

    /// The messages for `recipient` past its delivered mark, oldest first.
    fn undelivered(&self, recipient: &AgentId) -> Vec<Message> {
        let after = lock(&self.delivered).get(recipient).copied();
        lock(&self.messages)
            .iter()
            .filter(|message| message.recipient() == recipient)
            .filter(|message| after.is_none_or(|after| *message.id() > after))
            .cloned()
            .collect()
    }

    /// Claims `recipient`'s wake for the message at `id` unless a claim
    /// younger than [`WAKE_CLAIM_LIFETIME`] stands; one stamped after now,
    /// as a clock set back leaves, counts as lapsed. Returns whether it did.
    fn claim_wake(&self, recipient: &AgentId, id: EntryPosition) -> bool {
        let now = self.now();
        let mut claims = lock(&self.wake_claims);
        let standing = claims.get(recipient).is_some_and(|(_, at)| {
            *at <= now && now.into_inner() - at.into_inner() < WAKE_CLAIM_LIFETIME.as_secs()
        });
        if !standing {
            claims.insert(recipient.clone(), (id, now));
        }
        !standing
    }

    /// The position `at`, counted from one, zero standing before every
    /// message.
    fn position(at: usize) -> EntryPosition {
        EntryPosition::try_new(i64::try_from(at).unwrap()).unwrap()
    }
}

impl Mailbox for FakeMailbox {
    fn send(&self, message: &Outgoing) -> Result<Sent, ConfigError> {
        self.refusal()?;
        if self.refusing_sends.load(Ordering::SeqCst) {
            return Err(ConfigError::Storage(REFUSAL.into()));
        }
        if lock(&self.full).contains(message.recipient()) {
            return Err(ConfigError::InboxFull {
                recipient: message.recipient().clone(),
            });
        }
        if let Some(sender) = AgentId::of(message.sender()) {
            self.place(&sender, message.project().as_ref());
        }
        let mut messages = lock(&self.messages);
        let id = Self::position(messages.len() + 1);
        messages.push(
            Message::builder()
                .id(id)
                .sender(message.sender().clone())
                .recipient(message.recipient().clone())
                .project(message.project().clone())
                .body(message.body().clone())
                .kind(MessageKind::Mail)
                .audience(*message.audience())
                .sent_at(self.now())
                .build(),
        );
        drop(messages);
        let recipient_seen = lock(&self.delivered).contains_key(message.recipient());
        Ok(Sent::builder()
            .id(id)
            .recipient_seen(recipient_seen)
            .recipient_address(lock(&self.panes).get(message.recipient()).cloned())
            .claims_wake(recipient_seen && self.claim_wake(message.recipient(), id))
            .forgotten(lock(&self.forgetting).drain(..).collect())
            .build())
    }

    fn pane_of(&self, agent: &AgentId) -> Result<Option<PaneAddress>, ConfigError> {
        self.refusal()?;
        Ok(lock(&self.panes).get(agent).cloned())
    }

    fn record_wake(
        &self,
        recipient: &AgentId,
        reach: Reach,
        attempt: WakeAttempt,
    ) -> Result<(), ConfigError> {
        self.refusal()?;
        let record = WakeRecord::builder()
            .at(self.now())
            .recipient(recipient.clone())
            .reach(reach)
            .attempt(attempt)
            .build();
        lock(&self.wakes).push(record);
        Ok(())
    }

    fn recent_wakes(&self, limit: usize) -> Result<Vec<WakeRecord>, ConfigError> {
        self.refusal()?;
        Ok(lock(&self.wakes)
            .iter()
            .rev()
            .take(limit)
            .cloned()
            .collect())
    }

    fn release_wake(&self, recipient: &AgentId, claim: EntryPosition) -> Result<(), ConfigError> {
        self.refusal()?;
        let mut claims = lock(&self.wake_claims);
        if claims.get(recipient).is_some_and(|(id, _)| *id == claim) {
            claims.remove(recipient);
        }
        Ok(())
    }

    fn start_session(
        &self,
        agent: &AgentId,
        project: Option<&ProjectRoot>,
        address: Option<&PaneAddress>,
    ) -> Result<(), ConfigError> {
        self.refusal()?;
        lock(&self.delivered)
            .entry(agent.clone())
            .or_insert_with(|| Self::position(0));
        self.place(agent, project);
        lock(&self.sessions).insert(agent.clone(), self.now());
        let mut panes = lock(&self.panes);
        panes.retain(|_, held| Some(&*held) != address);
        match address {
            Some(address) => panes.insert(agent.clone(), address.clone()),
            None => panes.remove(agent),
        };
        Ok(())
    }

    fn waiting(
        &self,
        recipient: &AgentId,
        project: Option<&ProjectRoot>,
        limit: usize,
    ) -> Result<Delivery, ConfigError> {
        self.refusal()?;
        lock(&self.delivered)
            .entry(recipient.clone())
            .or_insert_with(|| Self::position(0));
        self.place(recipient, project);
        let mut waiting = self.undelivered(recipient);
        let more = waiting.len() > limit;
        waiting.truncate(limit);
        Ok(Delivery::builder()
            .messages(waiting)
            .more(more)
            .session_started(lock(&self.sessions).get(recipient).copied())
            .build())
    }

    fn unread_audience(&self, recipient: &AgentId) -> Result<Option<Audience>, ConfigError> {
        self.refusal()?;
        Ok(self
            .undelivered(recipient)
            .iter()
            .map(|message| *message.audience())
            .min())
    }

    fn acknowledge(
        &self,
        recipient: &AgentId,
        through: Option<EntryPosition>,
    ) -> Result<bool, ConfigError> {
        self.refusal()?;
        if let Some(through) = through {
            let mut delivered = lock(&self.delivered);
            let mark = delivered
                .entry(recipient.clone())
                .or_insert_with(|| Self::position(0));
            *mark = (*mark).max(through);
            let mut claims = lock(&self.wake_claims);
            if claims
                .get(recipient)
                .is_some_and(|(claim, _)| *claim <= through)
            {
                claims.remove(recipient);
            }
        }
        Ok(!self.undelivered(recipient).is_empty())
    }

    fn messages(
        &self,
        recipient: Option<&AgentId>,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<Message>, ConfigError> {
        self.refusal()?;
        let rows = lock(&self.messages)
            .iter()
            .filter(|message| recipient.is_none_or(|recipient| message.recipient() == recipient))
            .filter(|message| after.is_none_or(|after| *message.id() > after))
            .take(limit.saturating_add(1))
            .map(|message| (*message.id(), message.clone()))
            .collect();
        Ok(EntryPage::of(rows, limit))
    }

    fn sent_by(
        &self,
        sender: &Author,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<SentMessage>, ConfigError> {
        self.refusal()?;
        let delivered = lock(&self.delivered).clone();
        let rows = lock(&self.messages)
            .iter()
            .filter(|message| message.sender() == sender && !message.kind().is_notice())
            .filter(|message| after.is_none_or(|after| *message.id() > after))
            .take(limit.saturating_add(1))
            .map(|message| {
                let read = delivered
                    .get(message.recipient())
                    .is_some_and(|mark| message.id() <= mark);
                let sent = SentMessage::builder()
                    .message(message.clone())
                    .read(read)
                    .build();
                (*message.id(), sent)
            })
            .collect();
        Ok(EntryPage::of(rows, limit))
    }

    fn latest_messages(&self, limit: usize) -> Result<Vec<Message>, ConfigError> {
        self.refusal()?;
        Ok(lock(&self.messages)
            .iter()
            .rev()
            .take(limit)
            .cloned()
            .collect())
    }

    fn agents_in(
        &self,
        project: &ProjectRoot,
        _since: EpochSeconds,
        limit: usize,
    ) -> Result<Vec<SeenAgent>, ConfigError> {
        self.refusal()?;
        let mut names: Vec<AgentId> = lock(&self.projects)
            .iter()
            .filter(|(_, seen_in)| *seen_in == project)
            .map(|(name, _)| name.clone())
            .collect();
        names.sort_by(|one, other| one.as_ref().cmp(other.as_ref()));
        Ok(names
            .into_iter()
            .take(limit)
            .map(|name| {
                SeenAgent::builder()
                    .name(name)
                    .project(Some(project.clone()))
                    .seen_at(EpochSeconds::new(0))
                    .build()
            })
            .collect())
    }

    fn seen_agents(
        &self,
        _since: EpochSeconds,
        limit: usize,
    ) -> Result<Vec<SeenAgent>, ConfigError> {
        self.refusal()?;
        Ok(lock(&self.delivered)
            .keys()
            .take(limit)
            .map(|name| {
                SeenAgent::builder()
                    .name(name.clone())
                    .project(None)
                    .seen_at(EpochSeconds::new(0))
                    .build()
            })
            .collect())
    }
}
