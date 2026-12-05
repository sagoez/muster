use crate::coordination::{MailArrival, Woken};

/// Driven port: lets an agent know mail arrived, so one sitting idle at its
/// prompt reads it without the user typing to it first. Best effort: a wake
/// that reaches no one leaves the mail to the agent's next prompt, and a
/// wake never blocks a send for more than a few seconds.
pub trait MailWaker {
    /// Makes `arrival` known to its recipient, or to the user when the
    /// recipient cannot be prompted, and says who it reached.
    fn wake(&self, arrival: &MailArrival) -> Woken;
}
