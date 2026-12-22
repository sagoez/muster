use getset::{CopyGetters, Getters};
use muster_domain::coordination::{EntryPage, SentMessage};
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

/// A page of the messages an agent sent, as `message_sent` shows it.
#[derive(Debug, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct SentMessagePage {
    /// The messages on this page, oldest first.
    #[getset(get = "pub")]
    messages: Vec<SentMessageEntry>,
    /// Whether more messages follow.
    #[getset(get_copy = "pub")]
    more: bool,
    /// Where the next page starts, when more follow.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[getset(get = "pub")]
    cursor: Option<String>,
}

impl SentMessagePage {
    /// The page `page` holds, with the cursor its next page starts after.
    pub fn of(page: &EntryPage<SentMessage>) -> Self {
        Self::builder()
            .messages(
                page.entries()
                    .iter()
                    .map(|sent| {
                        SentMessageEntry::builder()
                            .message(sent.message().into())
                            .read(sent.read())
                            .build()
                    })
                    .collect(),
            )
            .more(page.next().is_some())
            .cursor(page.next().map(|next| next.to_string()))
            .build()
    }
}
