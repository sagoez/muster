use std::time::{Duration, Instant};

use muster_domain::{
    coordination::{MailArrival, Woken},
    port::MailWaker,
};

/// How long a broadcast goes on waking its agents. One wake may wait out
/// several calls to a herdr that hangs, and a broadcast makes many.
pub const BROADCAST_WAKE_BUDGET: Duration = Duration::from_secs(20);

/// The [`MailWaker`] of a broadcast. It only prompts agents, and only those
/// in a terminal workspace pane, as telling the user instead would raise a
/// notice for each session of the last day, and only until its time is up.
/// The rest are left to their hooks, untried.
pub struct BroadcastWaker<'a> {
    /// What wakes each agent.
    waker: &'a dyn MailWaker,
    /// When it stops trying.
    until: Instant,
}

impl<'a> BroadcastWaker<'a> {
    /// `waker`, tried for `budget` from now.
    pub fn new(waker: &'a dyn MailWaker, budget: Duration) -> Self {
        Self {
            waker,
            until: Instant::now() + budget,
        }
    }
}

impl MailWaker for BroadcastWaker<'_> {
    fn wake(&self, arrival: &MailArrival) -> Woken {
        self.prompt(arrival)
    }

    fn prompt(&self, arrival: &MailArrival) -> Woken {
        if arrival.address().is_some() && Instant::now() < self.until {
            self.waker.prompt(arrival)
        } else {
            Woken::Untried
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        coordination::{AgentId, testing::RecordingWaker},
        terminal_workspace::PaneAddress,
        value::WorkspacePaneId,
    };

    use super::*;

    /// Mail for bob, in a pane at `address` or in none.
    fn arrival(address: Option<PaneAddress>) -> MailArrival {
        MailArrival::builder()
            .recipient(AgentId::exactly("bob").unwrap())
            .address(address)
            .build()
    }

    /// The pane bob's session started in.
    fn pane() -> PaneAddress {
        PaneAddress::builder()
            .pane(WorkspacePaneId::try_new("w1:p2").unwrap())
            .server("/run/herdr.sock".into())
            .build()
    }

    /// A wake within the budget goes through to the agent alone; one past it,
    /// or for an agent in no pane, is left untried.
    #[test]
    fn only_an_agent_in_a_pane_is_woken_and_only_in_time() {
        let waker = RecordingWaker::default();

        let spent = BroadcastWaker::new(&waker, Duration::ZERO).wake(&arrival(Some(pane())));
        assert_eq!(spent, Woken::Untried);
        let in_time = BroadcastWaker::new(&waker, BROADCAST_WAKE_BUDGET);
        assert_eq!(in_time.wake(&arrival(None)), Woken::Untried);
        assert!(waker.prompted().is_empty());

        assert_eq!(in_time.wake(&arrival(Some(pane()))), Woken::Agent);
        assert_eq!(waker.prompted(), [arrival(Some(pane()))]);
        assert!(waker.woken().is_empty());
    }
}
