use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{EntryPosition, Message};

/// The messages one hook hands its agent, not yet marked delivered, and
/// whether more wait for the next hook.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Delivery {
    /// The messages waiting, oldest first.
    messages: Vec<Message>,
    /// Whether undelivered messages remain past these.
    more: bool,
}

impl Delivery {
    /// The position of the last message it carries, which acknowledging it
    /// marks delivered through; none when it carries nothing.
    #[must_use]
    pub fn through(&self) -> Option<EntryPosition> {
        self.messages.last().map(|message| *message.id())
    }
}
