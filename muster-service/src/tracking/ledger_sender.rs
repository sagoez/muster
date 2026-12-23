use std::thread;

use crossbeam_channel::{RecvTimeoutError, Sender, bounded};
use muster_os::clock::epoch_now;

use super::{SendSchedule, TrackerDeps, send_run::SendRun};
use crate::notice::SharedNotices;

/// Sends each connected project's ledger to its tracker, on its own thread.
/// What is left to send lives in the store alone, so a service that starts
/// carries on where the last one stopped. The thread ends once the sender is
/// dropped, after the request it is in.
pub struct LedgerSender {
    /// Dropped to end the thread; nothing is ever sent on it.
    _running: Sender<()>,
}

impl LedgerSender {
    /// Starts sending through `deps`, paced by `schedule`, telling `notices`
    /// of a project that was paused.
    pub fn spawn(deps: TrackerDeps, notices: SharedNotices, schedule: SendSchedule) -> Self {
        let (running, ended) = bounded(1);
        thread::spawn(move || {
            let mut run = SendRun::builder()
                .deps(deps)
                .notices(notices)
                .schedule(schedule)
                .ended(ended.clone())
                .build();
            while ended.recv_timeout(schedule.interval()) == Err(RecvTimeoutError::Timeout) {
                run.send_due(epoch_now);
            }
        });
        Self { _running: running }
    }
}
