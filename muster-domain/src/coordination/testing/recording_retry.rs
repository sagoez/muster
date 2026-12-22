use std::sync::Mutex;

use super::guarded::lock;
use crate::{coordination::MailArrival, port::WakeRetry};

/// A [`WakeRetry`] that records each arrival it was asked to retry.
#[derive(Debug, Default)]
pub struct RecordingRetry {
    /// Every arrival asked to be retried, oldest first.
    retried: Mutex<Vec<MailArrival>>,
}

impl RecordingRetry {
    /// Every arrival so far, oldest first.
    pub fn retried(&self) -> Vec<MailArrival> {
        lock(&self.retried).clone()
    }
}

impl WakeRetry for RecordingRetry {
    fn retry_when_idle(&self, arrival: &MailArrival) {
        lock(&self.retried).push(arrival.clone());
    }
}
