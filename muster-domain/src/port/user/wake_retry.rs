use crate::coordination::MailArrival;

/// Driven port: asks for a wake to be tried again once an agent that was
/// mid-turn when mail arrived goes idle. Best effort and never blocking.
pub trait WakeRetry {
    /// Has `arrival` woken again when its agent idles, if mail still waits.
    fn retry_when_idle(&self, arrival: &MailArrival);
}

/// A [`WakeRetry`] that retries nothing, for a waker whose caller retries it
/// itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoWakeRetry;

impl WakeRetry for NoWakeRetry {
    fn retry_when_idle(&self, _arrival: &MailArrival) {}
}
