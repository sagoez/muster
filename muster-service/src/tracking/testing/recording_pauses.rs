use std::sync::Mutex;

use muster_domain::{coordination::PauseReason, port::PauseNotice, value::ProjectRoot};
use muster_os::locked::Locked;

/// Records each pause instead of showing it.
#[derive(Default)]
pub(in crate::tracking) struct RecordingPauses(Mutex<Vec<PauseReason>>);

impl RecordingPauses {
    /// Every pause told so far, oldest first.
    pub(in crate::tracking) fn told(&self) -> Vec<PauseReason> {
        self.0.locked().clone()
    }
}

impl PauseNotice for RecordingPauses {
    fn paused(&self, _root: &ProjectRoot, reason: PauseReason) {
        self.0.locked().push(reason);
    }
}
