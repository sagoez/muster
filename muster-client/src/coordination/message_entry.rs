use std::path::PathBuf;

use getset::Getters;
use muster_domain::{
    coordination::{Author, Message},
    value::EpochSeconds,
};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// One kept message as `message_list` and `muster message --json`
/// show it.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct MessageEntry {
    /// Where it stands among every message sent.
    id: String,
    /// Who sent it: an agent's id to reply to, or the human.
    #[serde(with = "muster_protocol::wire::form")]
    from: Author,
    /// The agent it is for.
    to: String,
    /// The registered project it was sent from.
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<PathBuf>,
    /// What it says.
    body: String,
    /// When it was sent, as RFC 3339 UTC.
    #[serde(with = "muster_protocol::wire::form")]
    sent_at: EpochSeconds,
}

impl From<&Message> for MessageEntry {
    fn from(message: &Message) -> Self {
        Self {
            id: message.id().to_string(),
            from: message.sender().clone(),
            to: message.recipient().to_string(),
            project: message.project().as_ref().map(|root| root.as_ref().clone()),
            body: message.body().to_string(),
            sent_at: *message.sent_at(),
        }
    }
}
