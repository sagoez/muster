use std::io;

use tokio::{
    select,
    signal::unix::{Signal, SignalKind, signal},
};

/// The signals that end the server as its client leaving does: a kill, an
/// interrupt and a hangup. SIGKILL cannot be caught.
pub(super) struct EndingSignals {
    /// SIGTERM.
    terminate: Signal,
    /// SIGINT.
    interrupt: Signal,
    /// SIGHUP.
    hangup: Signal,
}

impl EndingSignals {
    /// Starts catching them; from here on they no longer kill the process.
    ///
    /// # Errors
    /// Returns an [`io::Error`] when a handler cannot be installed.
    pub(super) fn listen() -> io::Result<Self> {
        Ok(Self {
            terminate: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
            hangup: signal(SignalKind::hangup())?,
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
