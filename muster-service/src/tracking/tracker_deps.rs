use std::sync::Arc;

use muster_domain::port::{DeliveryQueue, IssueTracker, PauseNotice, TokenSource};
use typed_builder::TypedBuilder;

/// What the service needs to send ledgers to an issue tracker.
#[derive(TypedBuilder)]
pub struct TrackerDeps {
    /// What is still to be sent, on a database connection of its own.
    pub(super) queue: Arc<dyn DeliveryQueue>,
    /// The tracker the entries go to.
    pub(super) tracker: Arc<dyn IssueTracker>,
    /// Prints each project's token.
    pub(super) tokens: Arc<dyn TokenSource>,
    /// Tells the user a project was paused.
    pub(super) pauses: Arc<dyn PauseNotice>,
}
