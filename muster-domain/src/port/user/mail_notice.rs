use crate::coordination::{MailArrival, NoticeReason, Woken};

/// Driven port: tells the user an agent has mail it could not be prompted
/// to read, and why. Best effort, and never blocks a send for more than a
/// few seconds.
pub trait MailNotice {
    /// Tells the user `arrival`'s recipient has mail, because of `reason`,
    /// and says whether the user was reached.
    fn notify(&self, arrival: &MailArrival, reason: NoticeReason) -> Woken;
}
