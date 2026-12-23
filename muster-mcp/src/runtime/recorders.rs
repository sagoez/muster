//! What a test server tells of its edits and its wakes, for a test to read.

use std::sync::Arc;

use getset::Getters;
use muster_client::recording_notifier::RecordingNotifier;
use muster_domain::coordination::testing::RecordingWaker;
use typed_builder::TypedBuilder;

/// The recorders a test server writes to: its edit notifier and its mail
/// waker.
#[derive(Clone, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Recorders {
    /// What the server told about its edits.
    notifier: Arc<RecordingNotifier>,
    /// What the server's mail waker was asked to wake.
    waker: Arc<RecordingWaker>,
}
