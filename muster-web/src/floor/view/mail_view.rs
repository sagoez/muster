use getset::Getters;
use muster_domain::coordination::Message;
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::AgentMark;

/// The most messages the view shows: the newest, to anyone.
pub(crate) const VIEW_MAIL_MAX: usize = 50;

/// A message one agent sent another, as the page shows it: who sent it,
/// to whom, from which project, what it says and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub(crate) struct MailView {
    /// Its id, which the page keys it by.
    id: i64,
    /// The mark of whoever sent it.
    sender: AgentMark,
    /// The sender's own label.
    label: String,
    /// The agent it is for.
    to: String,
    /// The folder of the project it was sent from, if any.
    project: Option<String>,
    /// What it says.
    body: String,
    /// When it was sent, in seconds since the epoch.
    at: u64,
}

impl From<&Message> for MailView {
    fn from(message: &Message) -> Self {
        Self::builder()
            .id(message.id().into_inner())
            .sender(AgentMark::of(message.sender()))
            .label(message.sender().label().to_string())
            .to(message.recipient().to_string())
            .project(
                message
                    .project()
                    .as_ref()
                    .map(|root| root.as_ref().display().to_string()),
            )
            .body(message.body().to_string())
            .at(message.sent_at().into_inner())
            .build()
    }
}
