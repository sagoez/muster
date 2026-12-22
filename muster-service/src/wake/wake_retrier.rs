use std::{
    thread,
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use muster_domain::{
    coordination::{MailArrival, Woken},
    port::Mailbox,
};

use crate::wake::{RetrySchedule, WakeDeps};

/// The most mail one check reads: any is enough to know some waits.
const ANY_MAIL: usize = 1;

/// Tries a wake again for each agent that was mid-turn when its mail
/// arrived, on its own thread, until the agent is reached, has read its mail
/// or the window ends. The thread ends once the retrier is dropped.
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

    /// Takes arrivals and tries them each interval, until the retrier that
    /// sends them is dropped.
    fn serve(deps: &WakeDeps, schedule: RetrySchedule, received: &Receiver<MailArrival>) {
        let mut pending: Vec<Pending> = Vec::new();
        loop {
            let next = if pending.is_empty() {
                received.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                received.recv_timeout(schedule.interval())
            };
            match next {
                Ok(arrival) => Self::take(&mut pending, arrival, schedule.window()),
                Err(RecvTimeoutError::Timeout) => Self::try_all(&mut pending, deps),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Adds `arrival` to `pending`, replacing one for the same agent.
    fn take(pending: &mut Vec<Pending>, arrival: MailArrival, window: Duration) {
        pending.retain(|held| held.arrival.recipient() != arrival.recipient());
        pending.push(Pending {
            arrival,
            until: Instant::now() + window,
        });
    }

    /// Tries each pending arrival once and keeps those whose agent is still
    /// mid-turn with mail waiting inside their window.
    fn try_all(pending: &mut Vec<Pending>, deps: &WakeDeps) {
        pending.retain(|held| {
            Instant::now() < held.until
                && Self::mail_waits(deps.mailbox.as_ref(), &held.arrival)
                && deps.waker.wake(&held.arrival) == Woken::Busy
        });
    }

    /// Whether `arrival`'s agent still has mail it has not read. A mailbox
    /// that cannot be read counts as none, so a failing store ends the
    /// retry.
    fn mail_waits(mailbox: &dyn Mailbox, arrival: &MailArrival) -> bool {
        mailbox
            .waiting(arrival.recipient(), None, ANY_MAIL)
            .is_ok_and(|delivery| delivery.through().is_some())
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, thread};

    use muster_domain::{
        coordination::{
            AgentId, Author, MessageBody, Outgoing,
            testing::{FakeMailbox, RecordingWaker},
        },
        port::Mailbox,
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

    /// An agent that read its mail while busy is never woken for nothing.
    #[test]
    fn an_agent_with_no_mail_waiting_is_not_woken() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let retrier = retrier(&waker, &mailbox(false), AMPLE);

        retrier.retry(arrival());

        assert_eq!(wakes_after_quiet(&waker), 0);
    }

    /// Tries stop once the window ends, however busy the agent stays.
    #[test]
    fn tries_stop_when_the_window_ends() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Busy);
        let retrier = retrier(&waker, &mailbox(true), TICK * 3);

        retrier.retry(arrival());
        wait_until("a try", || !waker.woken().is_empty());
        thread::sleep(TICK * 6);
        let settled = waker.woken().len();

        assert_eq!(wakes_after_quiet(&waker), settled);
    }

    /// Asking twice for one agent keeps one try per interval, not two.
    #[test]
    fn one_agent_is_retried_once_per_interval() {
        let waker = Arc::new(RecordingWaker::default());
        waker.reach(Woken::Agent);
        let retrier = retrier(&waker, &mailbox(true), AMPLE);

        retrier.retry(arrival());
        retrier.retry(arrival());
        wait_until("a try", || !waker.woken().is_empty());

        assert_eq!(wakes_after_quiet(&waker), 1);
    }
}
