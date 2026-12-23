use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::{
    coordination::{AgentId, EntryPosition},
    terminal_workspace::PaneAddress,
};

/// What a send stored: the message's place, whether its recipient was ever
/// seen, as a name no agent has used may be a mistyped one, the pane its
/// session runs in, whether this send claimed its wake, and the agents the
/// send's pruning forgot, whose flags no longer stand for anything.
#[derive(Clone, Debug, PartialEq, Eq, CopyGetters, Getters, TypedBuilder)]
pub struct Sent {
    /// Where the message stands among every message sent, which names the
    /// wake claim it took.
    #[getset(get_copy = "pub")]
    id: EntryPosition,
    /// Whether the mailbox has seen the recipient.
    #[getset(get_copy = "pub")]
    recipient_seen: bool,
    /// The terminal workspace pane the recipient's session started in, none
    /// outside one or before any session start was recorded.
    #[getset(get = "pub")]
    recipient_address: Option<PaneAddress>,
    /// Whether this send claimed the wake of the recipient's unread mail.
    #[getset(get_copy = "pub")]
    claims_wake: bool,
    /// The agents unseen past the retention that this send dropped.
    #[getset(get = "pub")]
    forgotten: Vec<AgentId>,
}
