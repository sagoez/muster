use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{AgentId, Sent};

/// A notice a todo write stored for one waiting agent, which the mail room
/// then makes known to it as it does any send.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Notice {
    /// The agent waiting.
    recipient: AgentId,
    /// What storing the notice came to.
    sent: Sent,
}
