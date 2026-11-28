use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{EntryPosition, Message},
    value::EpochSeconds,
};

/// The messages one hook hands its agent, not yet marked delivered, whether
/// more wait for the next hook, and when the agent's session started.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Delivery {
    /// The messages waiting, oldest first.
    messages: Vec<Message>,
    /// Whether undelivered messages remain past these.
    more: bool,
    /// When the recipient's current session started, none when no session
    /// start was recorded for it.
    session_started: Option<EpochSeconds>,
}

impl Delivery {
    /// The position of the last message it carries, which acknowledging it
    /// marks delivered through; none when it carries nothing.
    #[must_use]
    pub fn through(&self) -> Option<EntryPosition> {
        self.messages.last().map(|message| *message.id())
    }

    /// Whether `message` was sent before the recipient's session started,
    /// so it may be meant for an earlier agent under the same name.
    #[must_use]
    pub fn before_session(&self, message: &Message) -> bool {
        self.session_started
            .is_some_and(|started| *message.sent_at() < started)
    }
}
