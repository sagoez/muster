use crate::{
    config::ConfigError,
    coordination::{
        AgentId, Audience, Author, Delivery, EntryPage, EntryPosition, Message, Outgoing, Reach,
        SeenAgent, Sent, SentMessage, WakeAttempt, WakeRecord,
    },
    terminal_workspace::PaneAddress,
    value::{EpochSeconds, ProjectRoot},
};

/// Driven port: the messages agents and the human send agents, addressed
/// machine-wide by agent id, and the agents seen to address. A project
/// that is not registered is kept as none.
pub trait Mailbox {
    /// Stores `message`, stamping the time, and drops every message past
    /// its retention. In the same step it claims the wake of a seen
    /// recipient's unread mail for this message, unless a claim younger
    /// than [`WAKE_CLAIM_LIFETIME`] stands, so of sends at once only one
    /// claims and a batch of unread mail wakes its agent once.
    ///
    /// [`WAKE_CLAIM_LIFETIME`]: crate::coordination::WAKE_CLAIM_LIFETIME
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or written.
    fn send(&self, message: &Outgoing) -> Result<Sent, ConfigError>;

    /// Where `agent`'s session runs as last seen, none when it was never
    /// seen or runs outside a terminal workspace pane.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn pane_of(&self, agent: &AgentId) -> Result<Option<PaneAddress>, ConfigError>;

    /// Records that a wake of `recipient`'s mail got as far as `reach` on
    /// its `attempt`, keeping only the newest of the records.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn record_wake(
        &self,
        recipient: &AgentId,
        reach: Reach,
        attempt: WakeAttempt,
    ) -> Result<(), ConfigError>;

    /// At most `limit` of the recorded wakes, newest first.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn recent_wakes(&self, limit: usize) -> Result<Vec<WakeRecord>, ConfigError>;

    /// Gives up the wake of `recipient`'s mail that the message at `claim`
    /// took, as a wake that reached no one does, so the next send tries
    /// again; a claim taken over or ended since is left alone.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn release_wake(&self, recipient: &AgentId, claim: EntryPosition) -> Result<(), ConfigError>;

    /// Records that a new session of `agent` started now, seen in
    /// `project`, in the terminal workspace pane at `address` or outside
    /// one: a name such as a herdr pane's is reused by the next agent there,
    /// so a delivery marks the mail sent before this, and a send learns
    /// where to wake it. The pane is forgotten for any other agent, as this
    /// session now holds it.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be written.
    fn start_session(
        &self,
        agent: &AgentId,
        project: Option<&ProjectRoot>,
        address: Option<&PaneAddress>,
    ) -> Result<(), ConfigError>;

    /// At most `limit` of the messages `recipient` was not yet delivered,
    /// oldest first, left undelivered until [`Mailbox::acknowledge`] marks
    /// them, so a message a hook never got to show waits for the next one.
    /// Sees `recipient` in `project`, and carries when its session started.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or written.
    fn waiting(
        &self,
        recipient: &AgentId,
        project: Option<&ProjectRoot>,
        limit: usize,
    ) -> Result<Delivery, ConfigError>;

    /// Who the mail `recipient` was not yet delivered is for: it alone when
    /// any of it is, its whole project when all of it was broadcast, and none
    /// when nothing waits. Read without seeing the agent or writing anything.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read.
    fn unread_audience(&self, recipient: &AgentId) -> Result<Option<Audience>, ConfigError>;

    /// Marks what `recipient` was shown delivered through `through`, never
    /// moving its mark back, and ends a wake claim taken by mail through
    /// it, as mail shown did the claim's work even when more remains; says
    /// whether undelivered mail remains past it. `through` none marks and
    /// ends nothing.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or written.
    fn acknowledge(
        &self,
        recipient: &AgentId,
        through: Option<EntryPosition>,
    ) -> Result<bool, ConfigError>;

    /// At most `limit` messages still kept, for `recipient` alone or for
    /// anyone, oldest first, after the position `after`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn messages(
        &self,
        recipient: Option<&AgentId>,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<Message>, ConfigError>;

    /// At most `limit` of the messages still kept that `sender` sent, oldest
    /// first, after the position `after`, each with whether its recipient
    /// has been shown it.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn sent_by(
        &self,
        sender: &Author,
        after: Option<EntryPosition>,
        limit: usize,
    ) -> Result<EntryPage<SentMessage>, ConfigError>;

    /// The newest `limit` messages still kept, to anyone, newest first: what
    /// a view of the mail between agents shows.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn latest_messages(&self, limit: usize) -> Result<Vec<Message>, ConfigError>;

    /// At most `limit` of the agents last seen in `project`, at or after
    /// `since`, the most recently seen first.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn agents_in(
        &self,
        project: &ProjectRoot,
        since: EpochSeconds,
        limit: usize,
    ) -> Result<Vec<SeenAgent>, ConfigError>;

    /// At most `limit` of the agents seen at or after `since`, the most
    /// recently seen first.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn seen_agents(&self, since: EpochSeconds, limit: usize)
    -> Result<Vec<SeenAgent>, ConfigError>;
}
