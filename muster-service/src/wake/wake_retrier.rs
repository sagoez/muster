use std::{
    thread,
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use muster_domain::{
    coordination::{MailArrival, Reach, WakeAttempt, Woken},
    port::Mailbox,
};

use crate::wake::{RetrySchedule, WakeDeps};

/// The most agents retried at once; a request past it is dropped, leaving
/// that agent's mail to its hooks.
const PENDING_MAX: usize = 64;

/// Tries a wake again for each agent that was mid-turn when its mail
/// arrived, on its own thread, until the agent is reached, has read its mail
/// or the window ends. What is pending lives in memory only, so a service
/// that exits leaves its mail to the agents' hooks. The thread ends once the
/// retrier is dropped.
pub struct WakeRetrier {
    /// Where the loop sends the arrivals to retry.
    requests: Sender<MailArrival>,
}

/// One arrival still being retried, and when its window ends.
struct Pending {
    /// What to wake.
    arrival: MailArrival,
    /// When to stop trying.
    until: Instant,
}

impl WakeRetrier {
    /// Starts retrying through `deps`, paced by `schedule`.
    pub fn spawn(deps: WakeDeps, schedule: RetrySchedule) -> Self {
        let (requests, received) = unbounded();
        thread::spawn(move || Self::serve(&deps, schedule, &received));
        Self { requests }
    }

    /// Retries `arrival` until its agent is reached; a second arrival for
    /// the same agent replaces the first.
    pub fn retry(&self, arrival: MailArrival) {
        let _ = self.requests.send(arrival);
    }

    /// Takes arrivals and tries the pending ones each interval, however
    /// often arrivals come, until the retrier that sends them is dropped.
    fn serve(deps: &WakeDeps, schedule: RetrySchedule, received: &Receiver<MailArrival>) {
        let mut pending: Vec<Pending> = Vec::new();
        let mut next_try = Instant::now();
        loop {
            let next = if pending.is_empty() {
                received.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                received.recv_deadline(next_try)
            };
            match next {
                Ok(arrival) => {
                    if pending.is_empty() {
                        next_try = Instant::now() + schedule.interval();
                    }
                    Self::take(&mut pending, arrival, schedule.window());
                },
                Err(RecvTimeoutError::Timeout) => {
                    Self::try_all(&mut pending, deps);
                    next_try = Instant::now() + schedule.interval();
                },
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Adds `arrival` to `pending`, replacing one for the same agent. An
    /// arrival that names no pane keeps the one the replaced arrival named,
    /// as a send that could not read the agent's pane says nothing against
    /// the one already known.
    fn take(pending: &mut Vec<Pending>, arrival: MailArrival, window: Duration) {
        let known = pending
            .iter()
            .find(|held| held.arrival.recipient() == arrival.recipient())
            .and_then(|held| held.arrival.address().clone());
        pending.retain(|held| held.arrival.recipient() != arrival.recipient());
        if pending.len() >= PENDING_MAX {
            return;
        }
        let arrival = match (arrival.address(), known) {
            (None, Some(address)) => MailArrival::builder()
                .recipient(arrival.recipient().clone())
                .address(Some(address))
                .build(),
            _ => arrival,
        };
        pending.push(Pending {
            arrival,
            until: Instant::now() + window,
        });
    }

    /// Tries each pending arrival once and keeps those whose agent is still
    /// mid-turn with mail waiting inside their window.
    fn try_all(pending: &mut Vec<Pending>, deps: &WakeDeps) {
        let mut kept = Vec::with_capacity(pending.len());
        for held in pending.drain(..) {
            if Self::tried_again(&held, deps) {
                kept.push(held);
            }
        }
        *pending = kept;
    }

    /// Tries `held` once; whether it is to be tried again.
    fn tried_again(held: &Pending, deps: &WakeDeps) -> bool {
        Instant::now() < held.until
            && Self::mail_waits(deps.mailbox.as_ref(), &held.arrival)
            && Self::retried(held, deps) == Woken::Busy
    }

    /// Wakes `held`'s agent again and logs how far it got unless it is still
    /// mid-turn, which the send already logged, so a long wait fills the log
    /// with nothing new; a log that cannot be written leaves the wake as it
    /// was.
    fn retried(held: &Pending, deps: &WakeDeps) -> Woken {
        let woken = deps.waker.wake(&held.arrival);
        if woken != Woken::Busy {
            let _ = deps.mailbox.record_wake(
                held.arrival.recipient(),
                Reach::of(Some(woken)),
                WakeAttempt::Retry,
            );
        }
        woken
    }

    /// Whether `arrival`'s agent still has mail it has not read. A mailbox
    /// that cannot be read counts as none, so a failing store ends the
    /// retry.
    fn mail_waits(mailbox: &dyn Mailbox, arrival: &MailArrival) -> bool {
        mailbox.has_unread(arrival.recipient()).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, thread};

    use muster_domain::{
        coordination::{
            AgentId, Author, MessageBody, Outgoing, Reach, WakeAttempt,
            testing::{FakeMailbox, RecordingWaker},
        },
        port::Mailbox,
        terminal_workspace::PaneAddress,
        value::WorkspacePaneId,
    };
    use muster_os::test_wait::wait_until;

    use super::*;

    /// The agent every test wakes.
    const AGENT: &str = "reviewer";
    /// How long between tries in a test.
    const TICK: Duration = Duration::from_millis(20);
    /// A window no test runs out of.
    const AMPLE: Duration = Duration::from_secs(30);
    /// Ticks a test lets pass to be sure nothing more happens.
    const QUIET_TICKS: u32 = 8;

    /// The arrival of mail for [`AGENT`].
    fn arrival() -> MailArrival {
        MailArrival::builder()
            .recipient(AgentId::exactly(AGENT).unwrap())
            .address(None)
            .build()
    }

    /// A mailbox holding one message for [`AGENT`] it has not read, or none.
    fn mailbox(waiting: bool) -> Arc<FakeMailbox> {
        let mailbox = Arc::new(FakeMailbox::default());
        if waiting {
            mailbox
                .send(
                    &Outgoing::builder()
                        .sender(Author::human())
                        .recipient(AgentId::exactly(AGENT).unwrap())
                        .project(None)
                        .body(MessageBody::try_new("hello").unwrap())
                        .build(),
                )
                .unwrap();
        }
        mailbox
    }

    /// A retrier over `waker` and `mailbox`, trying every [`TICK`] for
    /// `window`.
    fn retrier(
        waker: &Arc<RecordingWaker>,
        mailbox: &Arc<FakeMailbox>,
        window: Duration,
    ) -> WakeRetrier {
        WakeRetrier::spawn(
            WakeDeps::builder()
                .waker(waker.clone())
                .mailbox(mailbox.clone())
                .build(),
            RetrySchedule::builder()
                .interval(TICK)
                .window(window)
                .build(),
        )
    }

    /// Lets [`QUIET_TICKS`] pass, then says how many wakes were made.
    fn wakes_after_quiet(waker: &RecordingWaker) -> usize {
        thread::sleep(TICK * QUIET_TICKS);
        waker.woken().len()
    }

    /// An agent still mid-turn is tried every interval while mail waits,
    /// and once reached it is tried no more.
    #[test]
    fn a_busy_agent_is_tried_until_it_is_reached() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let retrier = retrier(&waker, &mailbox(true), AMPLE);

        retrier.retry(arrival());
        wait_until("three tries", || waker.woken().len() >= 3);
        waker.reach(Woken::Agent);
        thread::sleep(TICK * 2);
        let settled = wakes_after_quiet(&waker);

        assert_eq!(wakes_after_quiet(&waker), settled);
        assert!(waker.woken().iter().all(|woken| *woken == arrival()));
    }

    /// A retry that still finds the agent mid-turn logs nothing; the one that
    /// ends the wait is logged with how it ended.
    #[test]
    fn only_the_retry_that_ends_the_wait_is_logged() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let mailbox = mailbox(true);
        let retrier = retrier(&waker, &mailbox, AMPLE);

        retrier.retry(arrival());
        wait_until("two tries", || waker.woken().len() >= 2);
        waker.reach(Woken::Agent);
        wait_until("the agent reached", || {
            mailbox
                .recent_wakes(usize::MAX)
                .unwrap()
                .iter()
                .any(|wake| wake.reach() == Reach::Prompted)
        });

        let wakes = mailbox.recent_wakes(usize::MAX).unwrap();
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].attempt(), WakeAttempt::Retry);
    }

    /// A retry for an agent whose pane is known is not stripped of it by a
    /// later one that names none.
    #[test]
    fn a_later_arrival_without_a_pane_keeps_the_known_one() {
        let address = PaneAddress::builder()
            .pane(WorkspacePaneId::try_new("w3:p1").unwrap())
            .server("/run/herdr.sock".into())
            .build();
        let with_pane = MailArrival::builder()
            .recipient(AgentId::exactly(AGENT).unwrap())
            .address(Some(address.clone()))
            .build();
        let mut pending = Vec::new();

        WakeRetrier::take(&mut pending, with_pane, AMPLE);
        WakeRetrier::take(&mut pending, arrival(), AMPLE);

        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].arrival.address().as_ref(), Some(&address));
    }

    /// An agent that read its mail while busy is never woken for nothing.
    #[test]
    fn an_agent_with_no_mail_waiting_is_not_woken() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let retrier = retrier(&waker, &mailbox(false), AMPLE);

        retrier.retry(arrival());

        assert_eq!(wakes_after_quiet(&waker), 0);
    }

    /// An arrival past its window is dropped without a try, however busy
    /// the agent stays.
    #[test]
    fn an_arrival_past_its_window_is_dropped_untried() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let deps = WakeDeps::builder()
            .waker(waker.clone())
            .mailbox(mailbox(true))
            .build();
        let mut pending = vec![Pending {
            arrival: arrival(),
            until: Instant::now() - TICK,
        }];

        WakeRetrier::try_all(&mut pending, &deps);

        assert!(pending.is_empty());
        assert!(waker.woken().is_empty());
    }

    /// Asking twice for one agent keeps one try per interval, not two.
    #[test]
    fn one_agent_is_retried_once_per_interval() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let mut pending = Vec::new();

        WakeRetrier::take(&mut pending, arrival(), AMPLE);
        WakeRetrier::take(&mut pending, arrival(), AMPLE);

        assert_eq!(pending.len(), 1);
    }

    /// Past the most agents retried at once a new agent is dropped, while
    /// one already pending is still replaced.
    #[test]
    fn retries_past_the_cap_are_dropped() {
        let mut pending = Vec::new();
        for index in 0..=PENDING_MAX {
            let arrival = MailArrival::builder()
                .recipient(AgentId::exactly(&format!("agent-{index}")).unwrap())
                .address(None)
                .build();
            WakeRetrier::take(&mut pending, arrival, AMPLE);
        }
        let known = MailArrival::builder()
            .recipient(AgentId::exactly("agent-0").unwrap())
            .address(None)
            .build();
        WakeRetrier::take(&mut pending, known, AMPLE);

        assert_eq!(pending.len(), PENDING_MAX);
    }

    /// Arrivals for other agents coming faster than the interval never keep
    /// a pending agent from being tried.
    #[test]
    fn a_stream_of_arrivals_does_not_starve_a_retry() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let retrier = retrier(&waker, &mailbox(true), AMPLE);
        let other = MailArrival::builder()
            .recipient(AgentId::exactly("designer").unwrap())
            .address(None)
            .build();

        retrier.retry(arrival());
        for _ in 0..QUIET_TICKS * 4 {
            retrier.retry(other.clone());
            thread::sleep(TICK / 2);
        }

        assert!(waker.woken().contains(&arrival()));
    }
}
