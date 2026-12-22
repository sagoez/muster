use std::sync::Arc;

use muster_domain::port::{MailWaker, Mailbox};
use typed_builder::TypedBuilder;

/// What the service needs to wake an agent again: the waker, and the
/// mailbox it asks whether mail still waits.
#[derive(TypedBuilder)]
pub struct WakeDeps {
    /// Makes mail known to an agent, as a send does.
    pub(crate) waker: Arc<dyn MailWaker + Send + Sync>,
    /// Where the mail an agent has not read is kept.
    pub(crate) mailbox: Arc<dyn Mailbox + Send + Sync>,
}
