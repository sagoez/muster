//! Telling the service that stored state changed, or that a wake is due
//! again.

#[cfg(any(test, feature = "testing"))]
pub mod recording_notifier;
mod running_service_notifier;
mod service_wake_retry;

pub use running_service_notifier::*;
pub use service_wake_retry::*;
