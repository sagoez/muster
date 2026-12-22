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

#[cfg(test)]
mod tests {
    use muster_domain::coordination::{EntryPosition, NoticeReason, Reach, Sent};

    use super::*;

    /// The answer to a send that told the user names how far it got and why.
    #[test]
    fn a_notice_names_its_reason() {
        let sent = Sent::builder()
            .id(EntryPosition::try_new(1).unwrap())
            .recipient_seen(true)
            .recipient_address(None)
            .claims_wake(true)
            .forgotten(Vec::new())
            .build();
        let dispatched = Dispatched::builder()
            .sent(sent)
            .reach(Reach::NotifiedUser(NoticeReason::Focused))
            .build();

        let answer = MessageSent::of(&AgentId::exactly("reviewer").unwrap(), &dispatched);

        assert_eq!(answer.reached(), "notified-user");
        assert_eq!(
            answer.reason().as_deref(),
            Some(NoticeReason::Focused.text())
        );
    }
}
