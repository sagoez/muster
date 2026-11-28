use getset::{CopyGetters, Getters};
use muster_domain::coordination::{EntryPage, Message};
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::MessageEntry;

/// A page of kept messages, as `message_list` and `muster message --json`
/// show it.
#[derive(Debug, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct MessagePage {
    /// The messages on this page, oldest first.
    #[getset(get = "pub")]
    messages: Vec<MessageEntry>,
    /// Whether more messages follow.
    #[getset(get_copy = "pub")]
    more: bool,
    /// Where the next page starts, when more follow.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[getset(get = "pub")]
    cursor: Option<String>,
}

impl MessagePage {
    /// The page `page` holds, with the cursor its next page starts after.
    pub fn of(page: &EntryPage<Message>) -> Self {
        Self::builder()
            .messages(page.entries().iter().map(Into::into).collect())
            .more(page.next().is_some())
            .cursor(page.next().map(|next| next.to_string()))
            .build()
    }
}
