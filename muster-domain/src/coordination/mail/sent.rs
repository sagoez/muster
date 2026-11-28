use getset::CopyGetters;
use typed_builder::TypedBuilder;

use crate::coordination::EntryPosition;

/// What a send stored: the message's place, and whether its recipient was
/// ever seen, as a name no agent has used may be a mistyped one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct Sent {
    /// Where the message stands among every message sent.
    id: EntryPosition,
    /// Whether the mailbox has seen the recipient.
    recipient_seen: bool,
}
