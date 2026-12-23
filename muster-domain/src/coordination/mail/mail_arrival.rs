use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{coordination::AgentId, terminal_workspace::PaneAddress};

/// Mail stored for an agent seen before, which a [`MailWaker`] makes known
/// to it: who it is for and where its session runs.
///
/// [`MailWaker`]: crate::port::MailWaker
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct MailArrival {
    /// The agent the mail is for.
    recipient: AgentId,
    /// The terminal workspace pane its session started in, none outside one.
    address: Option<PaneAddress>,
}
