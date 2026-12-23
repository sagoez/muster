use std::{
    panic::{self, AssertUnwindSafe},
    sync::{Arc, mpsc::SyncSender},
    thread::{self, JoinHandle},
};

use typed_builder::TypedBuilder;

use crate::cli::session::{pump::attach_event::AttachEvent, signals::session_alarm::SessionAlarm};

/// A helper thread of an attach session, before it starts.
#[derive(TypedBuilder)]
pub struct SessionThread {
    /// Where it posts what it hears.
    events: SyncSender<AttachEvent>,
    /// The session it belongs to.
    alarm: Arc<SessionAlarm>,
}

impl SessionThread {
    /// Runs `body` on it, posting to its events. A panic in it ends the
    /// session: it is recorded in the alarm, which the session checks however
    /// full its inbox is, and posted as [`AttachEvent::HelperFailed`] when
    /// there is room, never waiting for it.
    pub fn spawn(
        self,
        body: impl FnOnce(&SyncSender<AttachEvent>) + Send + 'static,
    ) -> JoinHandle<()> {
        let Self { events, alarm } = self;
        thread::spawn(move || {
            SessionAlarm::mark_helper(Arc::clone(&alarm));
            if panic::catch_unwind(AssertUnwindSafe(|| body(&events))).is_err() {
                alarm.record_helper_failure();
                let _ = events.try_send(AttachEvent::HelperFailed);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::sync_channel;

    use super::*;

    /// A helper that panics tells its session so, through its alarm even
    /// when the inbox is full; one that returns does not.
    #[test]
    fn a_panicking_helper_ends_its_session() {
        let (events, inbox) = sync_channel(1);
        let alarm = Arc::new(SessionAlarm::default());
        SessionThread::builder()
            .events(events)
            .alarm(Arc::clone(&alarm))
            .build()
            .spawn(|_| panic!("a bug in a reader"))
            .join()
            .unwrap();
        assert!(matches!(inbox.try_recv(), Ok(AttachEvent::HelperFailed)));
        assert!(alarm.helper_failed());

        let (events, _inbox) = sync_channel(1);
        events.send(AttachEvent::Resized).unwrap();
        let alarm = Arc::new(SessionAlarm::default());
        SessionThread::builder()
            .events(events)
            .alarm(Arc::clone(&alarm))
            .build()
            .spawn(|_| panic!("a bug in a reader"))
            .join()
            .unwrap();
        assert!(
            alarm.helper_failed(),
            "a full inbox does not lose the failure"
        );

        let (events, inbox) = sync_channel(1);
        let alarm = Arc::new(SessionAlarm::default());
        SessionThread::builder()
            .events(events)
            .alarm(Arc::clone(&alarm))
            .build()
            .spawn(|_| {})
            .join()
            .unwrap();
        assert!(inbox.try_recv().is_err());
        assert!(!alarm.helper_failed());
    }
}
