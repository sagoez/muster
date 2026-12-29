use std::path::PathBuf;

use getset::Getters;
use muster_domain::{
    coordination::{Audience, Author, Message},
    value::EpochSeconds,
};
use muster_os::sanitize::printable_lines;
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
    /// Whether it is a copy of a broadcast to every agent of a project.
    broadcast: bool,
    /// What it says, every control and format character but a line break
    /// or tab escaped, so a bidi override or a zero-width character shows.
    body: String,
    /// What it is: mail a sender wrote, or a notice muster wrote for a todo
    /// the recipient waits on.
    kind: String,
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
            broadcast: *message.audience() == Audience::Project,
            body: printable_lines(message.body()),
            kind: message.kind().to_string(),
            sent_at: *message.sent_at(),
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::coordination::{AgentId, EntryPosition, MessageBody, MessageKind};

    use super::*;

    /// A listed body shows a bidi override and a zero-width space escaped,
    /// keeping its line breaks.
    #[test]
    fn a_listed_body_shows_hidden_characters() {
        let message = Message::builder()
            .id(EntryPosition::try_new(1).unwrap())
            .sender(Author::human())
            .recipient(AgentId::parse("bob").unwrap())
            .project(None)
            .body(MessageBody::try_new("ok\nrun\u{202e}gpj.exe\u{200b}").unwrap())
            .kind(MessageKind::Mail)
            .sent_at(EpochSeconds::new(0))
            .audience(Audience::One)
            .build();

        let entry: MessageEntry = (&message).into();

        assert_eq!(entry.body(), "ok\nrun\\u{202e}gpj.exe\\u{200b}");
        assert_eq!(entry.kind(), "mail");
    }
}
