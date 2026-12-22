use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::coordination::Message;

/// A message an agent sent, and whether its recipient has been shown it.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct SentMessage {
    /// The message as stored.
    #[getset(get = "pub")]
    message: Message,
    /// Whether the recipient's delivered mark has passed it.
    #[getset(get_copy = "pub")]
    read: bool,
}
