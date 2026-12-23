use std::io;

use muster_os::signal_hold::SignalHold;
use tokio::{
    select,
    signal::unix::{Signal, SignalKind, signal},
};

/// The signals that end the server as its client leaving does: a kill, an
/// interrupt and a hangup. SIGKILL cannot be caught. While it lives none of
/// them ends the process on its own, though a herdr call catches them too to
/// end its helpers.
pub(super) struct EndingSignals {
    /// SIGTERM.
    terminate: Signal,
    /// SIGINT.
    interrupt: Signal,
    /// SIGHUP.
    hangup: Signal,
    /// Keeps each of them from ending the process.
    _holds: [SignalHold; 3],
}

impl EndingSignals {
    /// Starts catching them; from here on they no longer kill the process.
    ///
    /// # Errors
    /// Returns an [`io::Error`] when a handler cannot be installed.
    pub(super) fn listen() -> io::Result<Self> {
        let [terminate, interrupt, hangup] = [
            SignalKind::terminate(),
            SignalKind::interrupt(),
            SignalKind::hangup(),
        ];
        // Held before tokio listens: handlers run in the order they were
        // added, so the one that would end the process reads the hold first.
        let holds = [
            SignalHold::take(terminate.as_raw_value())?,
            SignalHold::take(interrupt.as_raw_value())?,
            SignalHold::take(hangup.as_raw_value())?,
        ];
        Ok(Self {
            terminate: signal(terminate)?,
            interrupt: signal(interrupt)?,
            hangup: signal(hangup)?,
            _holds: holds,
        })
    }

    /// Waits for the first of them.
    pub(super) async fn received(&mut self) {
        select! {
            _ = self.terminate.recv() => {},
            _ = self.interrupt.recv() => {},
            _ = self.hangup.recv() => {},
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use muster_os::signal_hold::catch_ending_signals;
    use rustix::process::{Signal, getpid, kill_process};
    use tokio::{runtime::Builder, time::timeout};

    use super::*;

    /// Longest a signal sent to this process may take to be heard.
    const HEARD_WITHIN: Duration = Duration::from_secs(10);

    /// Each signal is heard instead of ending the process, also once a herdr
    /// call has caught them for its helpers.
    #[test]
    fn a_signal_is_heard_after_a_helper_call_caught_it_too() {
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut signals = EndingSignals::listen().unwrap();
            catch_ending_signals().unwrap();

            for sent in [Signal::TERM, Signal::INT, Signal::HUP] {
                kill_process(getpid(), sent).unwrap();
                timeout(HEARD_WITHIN, signals.received())
                    .await
                    .unwrap_or_else(|_| panic!("{sent:?} was not heard"));
            }
        });
    }
}
