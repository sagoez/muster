use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::coordination::{AgentId, EntryPosition};

/// What a send stored: the message's place, whether its recipient was ever
/// seen, as a name no agent has used may be a mistyped one, and the agents
/// the send's pruning forgot, whose flags no longer stand for anything.
#[derive(Clone, Debug, PartialEq, Eq, CopyGetters, Getters, TypedBuilder)]
pub struct Sent {
    /// Where the message stands among every message sent.
    #[getset(get_copy = "pub")]
    id: EntryPosition,
    /// Whether the mailbox has seen the recipient.
    #[getset(get_copy = "pub")]
    recipient_seen: bool,
    /// The agents unseen past the retention that this send dropped.
    #[getset(get = "pub")]
    forgotten: Vec<AgentId>,
}
