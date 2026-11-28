use crate::{
    config::ConfigError,
    coordination::{
        AgentId, Delivery, EntryPage, EntryPosition, Message, Outgoing, SeenAgent, Sent,
    },
    value::{EpochSeconds, ProjectRoot},
};

/// Driven port: the messages agents and the human send agents, addressed
/// machine-wide by agent id, and the agents seen to address. A project
/// that is not registered is kept as none.
pub trait Mailbox {
    /// Stores `message`, stamping the time, and drops every message past
    /// its retention.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or written.
    fn send(&self, message: &Outgoing) -> Result<Sent, ConfigError>;

    /// At most `limit` of the messages `recipient` was not yet delivered,
    /// oldest first, left undelivered until [`Mailbox::acknowledge`] marks
    /// them, so a message a hook never got to show waits for the next one.
    /// Sees `recipient` in `project`.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or written.
    fn waiting(
        &self,
        recipient: &AgentId,
        project: Option<&ProjectRoot>,
        limit: usize,
    ) -> Result<Delivery, ConfigError>;

    /// Marks what `recipient` was shown delivered through `through`, never
    /// moving its mark back, and says whether undelivered mail remains past
    /// it; `through` none marks nothing.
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

    /// The newest `limit` messages still kept, to anyone, newest first: what
    /// a view of the mail between agents shows.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn latest_messages(&self, limit: usize) -> Result<Vec<Message>, ConfigError>;

    /// At most `limit` of the agents seen at or after `since`, the most
    /// recently seen first.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] if the store cannot be read or parsed.
    fn seen_agents(&self, since: EpochSeconds, limit: usize)
    -> Result<Vec<SeenAgent>, ConfigError>;
}
