use getset::{CopyGetters, Getters};
use muster_domain::coordination::{AgentId, Dispatched};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// What a send answers, as `message_send` and `muster message send --json`
/// show it: who the message went to, whether that name was ever seen, as
/// one no agent has used may be mistyped, and how far it got in reaching
/// the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct MessageSent {
    /// The agent it is for.
    #[getset(get = "pub")]
    sent_to: String,
    /// Whether an agent by that name was ever seen.
    #[getset(get_copy = "pub")]
    seen: bool,
    /// How far it got: queued, prompted, notified-user, mid-turn or
    /// unreachable.
    #[getset(get = "pub")]
    reached: String,
    /// Why the user was told instead of the agent, when `reached` is
    /// notified-user.
    #[getset(get = "pub")]
    reason: Option<String>,
}

impl MessageSent {
    /// The answer to `dispatched`, a message to `recipient`.
    pub fn of(recipient: &AgentId, dispatched: &Dispatched) -> Self {
        Self::builder()
            .sent_to(recipient.to_string())
            .seen(dispatched.sent().recipient_seen())
            .reached(dispatched.reach().to_string())
            .reason(
                dispatched
                    .reach()
                    .reason()
                    .map(|reason| reason.text().to_string()),
            )
            .build()
    }
}
