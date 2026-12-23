use std::sync::Mutex;

use super::guarded::lock;
use crate::{
    coordination::{MailArrival, NoticeReason, Woken},
    port::MailNotice,
};

/// A [`MailNotice`] that records each notice instead of showing it,
/// answering that it reached the user.
#[derive(Debug, Default)]
pub struct RecordingNotice {
    /// Every arrival noticed, oldest first.
    noticed: Mutex<Vec<MailArrival>>,
    /// The reason of each notice, oldest first.
    reasons: Mutex<Vec<NoticeReason>>,
}

impl RecordingNotice {
    /// Every arrival noticed so far, oldest first.
    pub fn noticed(&self) -> Vec<MailArrival> {
        lock(&self.noticed).clone()
    }

    /// The reason of each notice so far, oldest first.
    pub fn reasons(&self) -> Vec<NoticeReason> {
        lock(&self.reasons).clone()
    }
}

impl MailNotice for RecordingNotice {
    fn notify(&self, arrival: &MailArrival, reason: NoticeReason) -> Woken {
        lock(&self.noticed).push(arrival.clone());
        lock(&self.reasons).push(reason);
        Woken::User(reason)
    }
}
