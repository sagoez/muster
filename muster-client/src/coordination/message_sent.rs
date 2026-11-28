use getset::{CopyGetters, Getters};
use muster_domain::coordination::{AgentId, Sent};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// What a send answers, as `message_send` and `muster message send --json`
/// show it: who the message went to, and whether that name was ever seen,
/// as one no agent has used may be mistyped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct MessageSent {
    /// The agent it is for.
    #[getset(get = "pub")]
    sent_to: String,
    /// Whether an agent by that name was ever seen.
    #[getset(get_copy = "pub")]
    seen: bool,
}

impl MessageSent {
    /// The answer to `sent`, a message to `recipient`.
    pub fn of(recipient: &AgentId, sent: &Sent) -> Self {
        Self::builder()
            .sent_to(recipient.to_string())
            .seen(sent.recipient_seen())
            .build()
    }
}
