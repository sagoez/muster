use std::time::{Duration, Instant};

use muster_domain::{
    coordination::{MailArrival, Woken},
    port::MailWaker,
};

/// How long a broadcast goes on waking its agents. One wake may wait out
/// several calls to a herdr that hangs, and a broadcast makes many.
pub const BROADCAST_WAKE_BUDGET: Duration = Duration::from_secs(20);

/// A [`MailWaker`] that stops trying once its time is up, so waking many
/// agents takes a bounded time. An agent past it is reached by no one: its
/// wake claim is given up, and its hooks still show the mail.
pub struct BudgetedWaker<'a> {
    /// What wakes each agent in time.
    waker: &'a dyn MailWaker,
    /// When it stops trying.
    until: Instant,
}

impl<'a> BudgetedWaker<'a> {
    /// `waker`, tried for `budget` from now.
    pub fn new(waker: &'a dyn MailWaker, budget: Duration) -> Self {
        Self {
            waker,
            until: Instant::now() + budget,
        }
    }
}

impl MailWaker for BudgetedWaker<'_> {
    fn wake(&self, arrival: &MailArrival) -> Woken {
        if Instant::now() < self.until {
            self.waker.wake(arrival)
        } else {
            Woken::Nobody
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::coordination::{AgentId, testing::RecordingWaker};

    use super::*;

    /// A wake within the budget goes through; one past it reaches nobody
    /// and never asks the waker.
    #[test]
    fn a_wake_past_the_budget_is_not_tried() {
        let waker = RecordingWaker::default();
        let arrival = MailArrival::builder()
            .recipient(AgentId::exactly("bob").unwrap())
            .address(None)
            .build();

        let spent = BudgetedWaker::new(&waker, Duration::ZERO).wake(&arrival);
        assert_eq!(spent, Woken::Nobody);
        assert!(waker.woken().is_empty());

        let in_time = BudgetedWaker::new(&waker, BROADCAST_WAKE_BUDGET).wake(&arrival);
        assert_eq!(in_time, Woken::Agent);
        assert_eq!(waker.woken(), [arrival]);
    }
}
