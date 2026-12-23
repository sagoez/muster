use std::time::Duration;

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    coordination::{AgentId, Audience, Author, EntryPosition, MessageBody, MessageKind},
    value::{EpochSeconds, ONE_DAY, ProjectRoot},
};

/// How long a message is kept, delivered or not, and an agent not seen
/// since is remembered: a week, past any session's pause.
pub const MESSAGE_RETENTION: Duration = Duration::from_secs(7 * ONE_DAY.as_secs());
/// The most messages kept on the machine, the oldest dropped past it, so an
/// agent sending in a loop cannot grow the database the stacks live in.
pub const MESSAGES_KEPT_MAX: usize = 10_000;
/// The most undelivered messages one agent may have waiting, so one agent
/// sending in a loop cannot bury another's inbox; a send past it is refused
/// until the recipient reads some.
pub const MAIL_WAITING_MAX: usize = 200;
/// How long a send's claim on waking its recipient stands before a later
/// send may take it over: a batch of unread mail wakes its agent at most
/// this often, and a claim its sender never gave up, as one killed
/// mid-wake, silences the mail no longer.
pub const WAKE_CLAIM_LIFETIME: Duration = Duration::from_secs(60);

/// One message an agent or the human sent an agent, as kept until it ages
/// out. Its position orders every message on the machine, so a recipient's
/// delivery and a listing both resume after one.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Message {
    /// Where it stands among every message sent.
    id: EntryPosition,
    /// Who sent it: an agent by its bare id, or the human.
    sender: Author,
    /// The agent it is for.
    recipient: AgentId,
    /// The registered project it was sent from, if any.
    project: Option<ProjectRoot>,
    /// What it says.
    body: MessageBody,
    /// Whether a sender wrote it or muster did.
    kind: MessageKind,
    /// Whether it is for the recipient alone or a copy of a broadcast.
    audience: Audience,
    /// When it was sent.
    sent_at: EpochSeconds,
}
