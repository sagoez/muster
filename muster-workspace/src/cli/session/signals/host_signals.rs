use std::{
    ffi::c_int,
    sync::{
        Arc,
        mpsc::{SyncSender, TrySendError},
    },
    thread::JoinHandle,
};

use muster_os::signal_hold::SignalHold;
use signal_hook::{
    consts::{SIGHUP, SIGTERM, SIGWINCH},
    iterator::{Handle, Signals},
};

use crate::cli::{
    failure::error::CliError,
    session::{
        pump::{attach_event::AttachEvent, session_thread::SessionThread},
        signals::{
            ending_signal::EndingSignal, session_alarm::SessionAlarm, signal_source::SignalSource,
        },
    },
};

/// The signals that end the session rather than the process.
const SESSION_ENDING: [c_int; 2] = [SIGTERM, SIGHUP];

/// The process's own signals: `SIGWINCH` as a resize, `SIGTERM` and `SIGHUP`
/// as the session's end.
#[derive(Default)]
pub struct HostSignals {
    /// The listener and its thread, while listening.
    listening: Option<(Handle, JoinHandle<()>)>,
    /// Keeps `SIGTERM` and `SIGHUP` from ending the process while listening;
    /// once released, each takes its default effect again.
    holds: Vec<SignalHold>,
}

impl SignalSource for HostSignals {
    fn listen(
        &mut self,
        events: SyncSender<AttachEvent>,
        alarm: Arc<SessionAlarm>,
    ) -> Result<(), CliError> {
        let holds = SESSION_ENDING
            .into_iter()
            .map(SignalHold::take)
            .collect::<Result<Vec<_>, _>>()
            .map_err(CliError::Terminal)?;
        let mut signals = Signals::new([SIGWINCH, SIGTERM, SIGHUP]).map_err(CliError::Terminal)?;
        let handle = signals.handle();
        let thread = SessionThread::builder()
            .events(events)
            .alarm(Arc::clone(&alarm))
            .build()
            .spawn(move |events| {
                Self::relay(signals.forever(), events, &alarm);
            });
        self.holds = holds;
        self.listening = Some((handle, thread));
        Ok(())
    }

    fn stop(&mut self) {
        self.holds.clear();
        if let Some((handle, thread)) = self.listening.take() {
            handle.close();
            let _ = thread.join();
        }
    }
}

impl HostSignals {
    /// Passes each of `signals` to the session, never waiting on `events`, so
    /// closing the listener always ends it: a resize finding the inbox full is
    /// dropped, since resizes coalesce and the session may be ending, and an
    /// ending signal is recorded in `alarm` before it is posted, so it is never
    /// lost.
    fn relay(
        signals: impl IntoIterator<Item = c_int>,
        events: &SyncSender<AttachEvent>,
        alarm: &SessionAlarm,
    ) {
        for signal in signals {
            let event = match EndingSignal::from_number(signal) {
                Some(ending) => {
                    alarm.record_ending(ending);
                    AttachEvent::Ended(ending)
                },
                None => AttachEvent::Resized,
            };
            if let Err(TrySendError::Disconnected(_)) = events.try_send(event) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc::{channel, sync_channel},
        thread,
    };

    use muster_os::test_wait::wait_until;

    use super::*;

    /// A full inbox nothing drains neither blocks the relay nor loses the
    /// ending signal: the relay ends once its signals do, and the ending is
    /// in the alarm.
    #[test]
    fn a_full_inbox_never_blocks_the_relay() {
        let (events, _inbox) = sync_channel(1);
        events.send(AttachEvent::Resized).unwrap();
        let alarm = Arc::new(SessionAlarm::default());
        let (signal, signals) = channel();
        let relayed = Arc::clone(&alarm);
        let relaying = thread::spawn(move || HostSignals::relay(signals, &events, &relayed));

        signal.send(SIGWINCH).unwrap();
        signal.send(SIGTERM).unwrap();
        drop(signal);

        wait_until("the relay to end", || relaying.is_finished());
        relaying.join().unwrap();
        assert_eq!(alarm.ending(), Some(EndingSignal::Terminate));
    }
}
