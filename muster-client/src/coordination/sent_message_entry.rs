use getset::{CopyGetters, Getters};
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::MessageEntry;

/// One message an agent sent and whether its recipient was shown it, as
/// `message_sent` shows it.
#[derive(Debug, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct SentMessageEntry {
    /// The message, as `message_list` shows it.
    #[serde(flatten)]
    #[getset(get = "pub")]
    message: MessageEntry,
    /// Whether the recipient was shown it.
    #[getset(get_copy = "pub")]
    read: bool,
}
