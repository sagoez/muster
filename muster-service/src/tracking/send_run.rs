use std::{collections::HashMap, time::SystemTime};

use crossbeam_channel::{Receiver, RecvTimeoutError, TryRecvError};
use muster_domain::{
    config::ConfigError,
    coordination::{
        DeliveryOutcome, DueDelivery, NewComment, PauseReason, SoughtComments, TokenCommand,
        TrackerConnection, TrackerFailure, TrackerIssueId, TrackerToken,
    },
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::locked::Locked;
use muster_protocol::service::{Notice, NoticeLevel};
use typed_builder::TypedBuilder;

use super::{SendSchedule, TrackerDeps};
use crate::notice::SharedNotices;

/// Leads the notice that a project was paused, before why and what to do.
const PAUSED_NOTICE: &str = "the ledger is no longer sent to the tracker";

/// The sending thread's state: what it reached for and what it must not
/// repeat too soon.
#[derive(TypedBuilder)]
pub(super) struct SendRun {
    /// What it sends through.
    deps: TrackerDeps,
    /// Where a pause is told.
    notices: SharedNotices,
    /// How it paces itself.
    schedule: SendSchedule,
    /// Disconnects once the service ends.
    ended: Receiver<()>,
    /// The token each project's command last printed, in memory only.
    #[builder(default, setter(skip))]
    tokens: HashMap<ProjectRoot, HeldToken>,
    /// Each project left alone for now.
    #[builder(default, setter(skip))]
    holds: HashMap<ProjectRoot, Hold>,
}

/// A token, and the command that printed it.
struct HeldToken {
    /// The connection's command, so a changed one is run afresh.
    command: TokenCommand,
    /// What it printed.
    token: TrackerToken,
}

/// A project left alone, as its tracker takes no more requests or it could
/// not be paused.
struct Hold {
    /// The connection it is held under, so a changed one sends at once.
    connection: TrackerConnection,
    /// Until when.
    until: EpochSeconds,
}

/// Whether a project's next entry is to be tried in this look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// It is.
    Entry,
    /// The project is left until the queue is looked at again.
    Leave,
}

/// Why a try put no comment on the issue.
enum Unsent {
    /// The tracker did not do it.
    Failed(TrackerFailure),
    /// The todo was unlinked, or the connection changed or paused, before
    /// the comment went out.
    Unwanted,
    /// The store cannot be used.
    Store(ConfigError),
}

impl From<TrackerFailure> for Unsent {
    fn from(failure: TrackerFailure) -> Self {
        Self::Failed(failure)
    }
}

impl From<ConfigError> for Unsent {
    fn from(error: ConfigError) -> Self {
        Self::Store(error)
    }
}

impl SendRun {
    /// Sends what is due of every connected project by `clock`, one entry of
    /// each in turn so no backlog holds up another project, stopping between
    /// two entries once the service ends. A store that cannot be used leaves
    /// the rest for the next look.
    pub(super) fn send_due(&mut self, clock: fn() -> EpochSeconds) {
        let Ok(mut projects) = self.deps.queue.sending_projects() else {
            return;
        };
        self.tokens.retain(|root, _| projects.contains(root));
        self.holds
            .retain(|root, hold| projects.contains(root) && hold.until > clock());
        while !projects.is_empty() {
            projects.retain(|project| {
                !self.has_ended() && matches!(self.send_next(project, clock), Ok(Next::Entry))
            });
        }
    }

    /// Whether the service ends.
    fn has_ended(&self) -> bool {
        self.ended.try_recv() == Err(TryRecvError::Disconnected)
    }

    /// Sends the next due entry of the project at `root`, if any, under the
    /// connection it has now, and records how it went.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used.
    fn send_next(
        &mut self,
        root: &ProjectRoot,
        clock: fn() -> EpochSeconds,
    ) -> Result<Next, ConfigError> {
        let Some(delivery) = self.deps.queue.due_delivery(root, clock())? else {
            return Ok(Next::Leave);
        };
        if self
            .holds
            .get(root)
            .is_some_and(|hold| hold.connection == *delivery.connection())
        {
            return Ok(Next::Leave);
        }
        let Some(token) = self.token(&delivery) else {
            return self.pause(&delivery, PauseReason::NoToken, clock());
        };
        if !self.deps.queue.count_try(&delivery)? {
            return Ok(Next::Entry);
        }
        let tried = match self.deliver(&delivery, &token) {
            Err(Unsent::Failed(TrackerFailure::TokenRejected)) => {
                self.tokens.remove(root);
                let Some(token) = self.token(&delivery) else {
                    return self.pause(&delivery, PauseReason::NoToken, clock());
                };
                self.deliver(&delivery, &token)
            },
            tried => tried,
        };
        match tried {
            Ok(issue) => {
                let sent = DeliveryOutcome::Sent(issue);
                self.deps.queue.settle(&delivery, &sent)?;
                Ok(Next::Entry)
            },
            Err(Unsent::Failed(failure)) => self.settle_failure(&delivery, failure, clock()),
            Err(Unsent::Unwanted) => Ok(Next::Entry),
            Err(Unsent::Store(error)) => Err(error),
        }
    }

    /// Records that the try of `delivery` failed with `failure`, and whether
    /// the project's next entry follows.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used.
    fn settle_failure(
        &mut self,
        delivery: &DueDelivery,
        failure: TrackerFailure,
        now: EpochSeconds,
    ) -> Result<Next, ConfigError> {
        let why = failure.to_string();
        let (due, next) = match failure {
            TrackerFailure::TokenRejected => {
                self.tokens.remove(delivery.entry().project());
                return self.pause(delivery, PauseReason::TokenRejected, now);
            },
            TrackerFailure::NotAllowed(_) => {
                return self.pause_waiting(delivery, PauseReason::NotAllowed, why, now);
            },
            TrackerFailure::OddToken(_) => {
                return self.pause_waiting(delivery, PauseReason::OddToken, why, now);
            },
            TrackerFailure::OtherTeam(_) | TrackerFailure::Refused(_) => {
                // A connection that changed meanwhile may well take it.
                if self.deps.queue.is_wanted(delivery)? {
                    let refused = DeliveryOutcome::Refused(why);
                    self.deps.queue.settle(delivery, &refused)?;
                }
                return Ok(Next::Entry);
            },
            TrackerFailure::RateLimited { retry_after } => {
                let until = now.after(self.schedule.rate_limit_wait(retry_after));
                self.hold(delivery, until);
                // Past the hold when it was tried often, so other issues go first.
                let retry = now.after(self.schedule.retry_after(*delivery.tries()));
                (until.max(retry), Next::Leave)
            },
            TrackerFailure::Unanswered(_) => (
                now.after(self.schedule.retry_after(*delivery.tries())),
                Next::Leave,
            ),
        };
        let again = DeliveryOutcome::Again { due, why };
        self.deps.queue.settle(delivery, &again)?;
        Ok(next)
    }

    /// Pauses the project of `delivery` for `reason`, its entry waiting with
    /// `why` it was not sent, and forgets the token, so the command runs again
    /// once the user resumes.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used.
    fn pause_waiting(
        &mut self,
        delivery: &DueDelivery,
        reason: PauseReason,
        why: String,
        now: EpochSeconds,
    ) -> Result<Next, ConfigError> {
        self.tokens.remove(delivery.entry().project());
        let again = DeliveryOutcome::Again { due: now, why };
        self.deps.queue.settle(delivery, &again)?;
        self.pause(delivery, reason, now)
    }

    /// Adds `delivery` to its issue, once the issue is seen to still be the
    /// connected team's, and answers the tracker's id of it. One tried before
    /// is looked for first, as its answer may have been lost, and what the
    /// issue was sent under an earlier key is not sent again. Whether it is
    /// still wanted is asked last, so an entry goes out after its todo was
    /// unlinked only when its request was already on its way.
    ///
    /// # Errors
    /// Returns [`Unsent`] when no comment is known to be on the issue.
    fn deliver(
        &self,
        delivery: &DueDelivery,
        token: &TrackerToken,
    ) -> Result<TrackerIssueId, Unsent> {
        let queue = &self.deps.queue;
        let tracker = self.deps.trackers.at(delivery.connection().tracker());
        let link = delivery.link();
        let issue = tracker.issue(token, link.reference())?;
        let id = issue.found().id();
        if link.found().as_ref() != Some(issue.found()) {
            queue.keep_issue(delivery, issue.found())?;
        }
        if queue.was_sent(delivery, id)? || self.has_arrived(delivery, id, token)? {
            return Ok(id.clone());
        }
        if issue.team() != delivery.connection().team() {
            return Err(TrackerFailure::OtherTeam(issue.team().clone()).into());
        }
        if !queue.is_wanted(delivery)? {
            return Err(Unsent::Unwanted);
        }
        tracker.comment(
            token,
            &NewComment::builder()
                .id(delivery.comment().clone())
                .issue_id(id.clone())
                .entry(delivery.entry().clone())
                .build(),
        )?;
        Ok(id.clone())
    }

    /// Whether an earlier try of `delivery`'s entry is on `issue` though its
    /// answer was lost, be it under this comment id or that of another key.
    ///
    /// # Errors
    /// Returns [`Unsent`] when the store or the tracker cannot say.
    fn has_arrived(
        &self,
        delivery: &DueDelivery,
        issue: &TrackerIssueId,
        token: &TrackerToken,
    ) -> Result<bool, Unsent> {
        let mut tried = self.deps.queue.doubted_comments(delivery)?;
        if *delivery.tries() > 0 {
            tried.push(delivery.comment().clone());
        }
        if tried.is_empty() {
            return Ok(false);
        }
        let sought = SoughtComments::builder()
            .issue(issue.clone())
            .ids(tried)
            .since(*delivery.entry().at())
            .build();
        let tracker = self.deps.trackers.at(delivery.connection().tracker());
        Ok(tracker.has_any(token, &sought)?)
    }

    /// The token `delivery` goes out with, printed by its connection's
    /// command unless the same command printed it before.
    fn token(&mut self, delivery: &DueDelivery) -> Option<TrackerToken> {
        let root = delivery.entry().project();
        let command = delivery.connection().token_command();
        if let Some(held) = self.tokens.get(root)
            && held.command == *command
        {
            return Some(held.token.clone());
        }
        let token = self.deps.tokens.token(command)?;
        self.tokens.insert(root.clone(), HeldToken {
            command: command.clone(),
            token: token.clone(),
        });
        Some(token)
    }

    /// Leaves the project of `delivery` alone until `until`, unless it is
    /// connected afresh.
    fn hold(&mut self, delivery: &DueDelivery, until: EpochSeconds) {
        self.holds.insert(delivery.entry().project().clone(), Hold {
            connection: delivery.connection().clone(),
            until,
        });
    }

    /// Pauses the project of `delivery`, whose connection failed for
    /// `reason`, and tells the user, once. A logout ends the command and the
    /// service together, and a command cut short says nothing of the
    /// connection, so it waits a moment for the end and then pauses nothing. A
    /// pause that cannot be written holds the project instead, so its command
    /// does not run at every look.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used.
    fn pause(
        &mut self,
        delivery: &DueDelivery,
        reason: PauseReason,
        now: EpochSeconds,
    ) -> Result<Next, ConfigError> {
        let ending = self.ended.recv_timeout(self.schedule.exit_grace());
        if ending == Err(RecvTimeoutError::Disconnected) {
            return Ok(Next::Leave);
        }
        let root = delivery.entry().project();
        let paused = self
            .deps
            .queue
            .pause(root, delivery.connection(), reason)
            .inspect_err(|_| self.hold(delivery, now.after(self.schedule.max_retry())))?;
        if paused {
            self.notices.locked().push(
                Notice::builder()
                    .at(SystemTime::now())
                    .project(Some(root.clone()))
                    .process(None)
                    .level(NoticeLevel::Error)
                    .message(format!("{PAUSED_NOTICE}: {}", reason.advice()))
                    .build(),
            );
            self.deps.pauses.paused(root, reason);
        }
        Ok(Next::Leave)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{Arc, Mutex},
        thread,
        time::Duration,
    };

    use crossbeam_channel::{Sender, bounded};
    use muster_domain::coordination::{TeamKey, testing::linear_connection};

    use super::*;
    use crate::{
        notice::Notices,
        tracking::testing::{FakeQueue, FakeTokens, FakeTracker, RecordingPauses, TEAM, issue_id},
    };

    /// How long after its token command the service hears of a logout.
    const SIGNAL_LAG: Duration = Duration::from_millis(100);

    /// When every test runs.
    fn now() -> EpochSeconds {
        EpochSeconds::new(1_000)
    }

    /// A run over fakes.
    struct Fixture {
        /// The entries to send.
        queue: Arc<FakeQueue>,
        /// The tracker they go to.
        tracker: Arc<FakeTracker>,
        /// What prints the token.
        tokens: Arc<FakeTokens>,
        /// The pauses the user was told of.
        pauses: Arc<RecordingPauses>,
        /// The run.
        run: SendRun,
        /// Dropped to end the service.
        running: Arc<Mutex<Option<Sender<()>>>>,
    }

    impl Fixture {
        /// A run with `entries` waiting, one issue each when `issues` names
        /// more than one, printing `tokens` in turn.
        fn new(entries: &[(&str, &str)], tokens: &[&str]) -> Self {
            let queue = Arc::new(FakeQueue::holding(entries));
            let tracker = Arc::new(FakeTracker::default());
            let tokens = Arc::new(FakeTokens::printing(tokens));
            let pauses = Arc::new(RecordingPauses::default());
            let deps = TrackerDeps::builder()
                .queue(queue.clone())
                .trackers(tracker.clone())
                .tokens(tokens.clone())
                .pauses(pauses.clone())
                .build();
            let (running, ended) = bounded(1);
            Self {
                queue,
                tracker,
                tokens,
                pauses,
                run: SendRun::builder()
                    .deps(deps)
                    .notices(Notices::shared(None))
                    .schedule(SendSchedule::service())
                    .ended(ended)
                    .build(),
                running: Arc::new(Mutex::new(Some(running))),
            }
        }

        /// Looks at the queue once.
        fn look(&mut self) {
            self.run.send_due(now);
        }

        /// When the last settled try is to be made again.
        fn due_again(&self) -> EpochSeconds {
            match self.queue.outcomes().last() {
                Some(DeliveryOutcome::Again { due, .. }) => *due,
                other => panic!("{other:?}"),
            }
        }
    }

    /// The failure of a tracker that did not answer.
    fn unanswered() -> TrackerFailure {
        TrackerFailure::Unanswered("the connection failed".to_string())
    }

    /// Everything due goes out in order under one token.
    #[test]
    fn what_is_due_is_sent_in_order() {
        let mut fixture = Fixture::new(&[("ENG-1", "one"), ("ENG-1", "two")], &["t"]);
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["one", "two"]);
        assert_eq!(fixture.queue.outcomes(), [
            DeliveryOutcome::Sent(issue_id()),
            DeliveryOutcome::Sent(issue_id())
        ]);
        assert_eq!(fixture.tokens.asked(), 1);
    }

    /// A comment that arrived with its answer lost is found on the next try
    /// and never posted again.
    #[test]
    fn a_lost_answer_never_posts_twice() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["t"]);
        fixture.tracker.lose_answer();
        fixture.look();
        let wait = SendSchedule::service().first_retry();
        assert_eq!(fixture.due_again(), now().after(wait));

        fixture.queue.make_due();
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["one"]);
        assert_eq!(
            fixture.queue.outcomes().last(),
            Some(&DeliveryOutcome::Sent(issue_id()))
        );
    }

    /// A refused entry is marked with the reason and the next one goes.
    #[test]
    fn a_refused_entry_never_blocks_the_next() {
        let mut fixture = Fixture::new(&[("ENG-1", "one"), ("ENG-1", "two")], &["t"]);
        fixture
            .tracker
            .fail_next(TrackerFailure::Refused("too long".to_string()));
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["two"]);
        assert!(
            matches!(&fixture.queue.outcomes()[0], DeliveryOutcome::Refused(why) if why.contains("too long"))
        );
    }

    /// An issue that moved to another team takes nothing.
    #[test]
    fn an_issue_of_another_team_is_refused() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["t"]);
        fixture.tracker.move_to(TeamKey::try_new("OPS").unwrap());
        fixture.look();
        assert!(fixture.tracker.comments().is_empty());
        assert!(matches!(
            fixture.queue.outcomes()[0],
            DeliveryOutcome::Refused(_)
        ));
        assert_ne!(TEAM, "OPS");
    }

    /// A rejected token is printed afresh once, and a good one goes on.
    #[test]
    fn an_expired_token_is_printed_again() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["old", "new"]);
        fixture.tracker.reject("old");
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["one"]);
        assert!(fixture.pauses.told().is_empty());
    }

    /// A token rejected twice pauses the project, telling the user once, and
    /// leaves the entry waiting.
    #[test]
    fn a_rejected_token_pauses_and_tells_the_user_once() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["old", "old"]);
        fixture.tracker.reject("old");
        fixture.look();
        fixture.look();
        assert_eq!(fixture.pauses.told(), [PauseReason::TokenRejected]);
        assert!(fixture.queue.outcomes().is_empty());
        assert_eq!(fixture.tokens.asked(), 2);
    }

    /// A command that prints no token pauses the project before anything is
    /// asked of the tracker.
    #[test]
    fn no_token_pauses_the_project() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &[]);
        fixture.look();
        assert_eq!(fixture.pauses.told(), [PauseReason::NoToken]);
        assert_eq!(fixture.tracker.asked(), 0);
    }

    /// A rate limit holds the whole project for as long as the tracker says.
    #[test]
    fn a_rate_limit_holds_every_issue_of_the_project() {
        let mut fixture = Fixture::new(&[("ENG-1", "one"), ("ENG-2", "two")], &["t"]);
        let pause = Duration::from_secs(90);
        fixture.tracker.fail_next(TrackerFailure::RateLimited {
            retry_after: Some(pause),
        });
        fixture.look();
        fixture.look();
        assert_eq!(fixture.queue.outcomes().len(), 1);
        assert_eq!(fixture.due_again(), now().after(pause));
        assert!(fixture.tracker.comments().is_empty());
    }

    /// An issue the tracker did not answer for leaves the others to the next
    /// look.
    #[test]
    fn an_unanswered_entry_leaves_other_issues_to_go() {
        let mut fixture = Fixture::new(&[("ENG-1", "one"), ("ENG-2", "two")], &["t"]);
        fixture.tracker.fail_next(unanswered());
        fixture.look();
        assert!(fixture.tracker.comments().is_empty());
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["two"]);
    }

    /// A connection changed while its token was printed sends under the new
    /// one alone.
    #[test]
    fn a_connection_changed_meanwhile_is_the_one_used() {
        let mut fixture = Fixture::new(&[("ENG-1", "old")], &["old", "new"]);
        fixture.tracker.reject("old");
        let queue = fixture.queue.clone();
        fixture.tokens.during_run(Box::new(move || {
            queue.reconnect(linear_connection(TEAM, "print-new"), ("ENG-2", "new"));
        }));
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["new"]);
        assert_eq!(fixture.queue.outcomes(), [
            DeliveryOutcome::Sent(issue_id())
        ]);
        assert_eq!(fixture.tokens.asked(), 2);
    }

    /// The failure of a connection changed meanwhile pauses no later one.
    #[test]
    fn a_failed_command_pauses_no_later_connection() {
        let mut fixture = Fixture::new(&[("ENG-1", "old")], &[]);
        let queue = fixture.queue.clone();
        fixture.tokens.during_run(Box::new(move || {
            queue.reconnect(linear_connection(TEAM, "print-new"), ("ENG-2", "new"));
        }));
        fixture.look();
        assert!(fixture.pauses.told().is_empty());
    }

    /// A team read before the project was connected to another refuses
    /// nothing for good.
    #[test]
    fn a_team_changed_during_the_lookup_refuses_nothing() {
        let mut fixture = Fixture::new(&[("ENG-1", "old")], &["t", "t"]);
        let queue = fixture.queue.clone();
        fixture.tracker.move_to(TeamKey::try_new("OPS").unwrap());
        fixture.tracker.during_lookup(Box::new(move || {
            queue.reconnect(linear_connection("OPS", "print-token"), ("OPS-1", "new"));
        }));
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["new"]);
        assert_eq!(fixture.queue.outcomes(), [
            DeliveryOutcome::Sent(issue_id())
        ]);
    }

    /// Nothing goes out once its todo was unlinked, be it while the issue is
    /// looked up or while a rejected token is printed again.
    #[test]
    fn nothing_goes_out_after_an_unlink() {
        let mut looked_up = Fixture::new(&[("ENG-1", "one")], &["t"]);
        let queue = looked_up.queue.clone();
        looked_up
            .tracker
            .during_lookup(Box::new(move || queue.unlink()));
        looked_up.look();
        assert!(looked_up.tracker.comments().is_empty());

        let mut printed = Fixture::new(&[("ENG-1", "one"), ("ENG-1", "two")], &["old", "new"]);
        printed.look();
        assert_eq!(printed.tracker.comments().len(), 2);
        printed.queue.add_entry("ENG-1", "three");
        printed.tracker.reject("old");
        let queue = printed.queue.clone();
        printed.tokens.during_run(Box::new(move || queue.unlink()));
        printed.look();
        assert_eq!(printed.tokens.asked(), 2);
        assert_eq!(printed.tracker.comments().len(), 2);
    }

    /// What the token may not do pauses the project and keeps every entry.
    #[test]
    fn a_token_that_may_not_comment_pauses_and_refuses_nothing() {
        let mut fixture = Fixture::new(&[("ENG-1", "one"), ("ENG-1", "two")], &["t"]);
        fixture
            .tracker
            .fail_next(TrackerFailure::NotAllowed("read only".to_string()));
        fixture.look();
        assert_eq!(fixture.pauses.told(), [PauseReason::NotAllowed]);
        assert!(matches!(fixture.queue.outcomes()[..], [
            DeliveryOutcome::Again { .. }
        ]));
    }

    /// A token out of form pauses for a reason of its own, and is printed
    /// again once the user resumes.
    #[test]
    fn a_token_out_of_form_pauses_and_is_printed_again() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["odd", "good"]);
        fixture
            .tracker
            .fail_next(TrackerFailure::OddToken("no email".to_string()));
        fixture.look();
        assert_eq!(fixture.pauses.told(), [PauseReason::OddToken]);

        fixture.queue.resume();
        fixture.look();
        assert_eq!(fixture.tokens.asked(), 2);
        assert_eq!(fixture.tracker.comments(), ["one"]);
    }

    /// An entry that keeps meeting the rate limit falls due after the hold,
    /// so the project's other issues go first.
    #[test]
    fn a_rate_limited_entry_lets_other_issues_go_first() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["t"]);
        let schedule = SendSchedule::service();
        let pause = schedule.first_retry();
        for _ in 0..2 {
            fixture.tracker.fail_next(TrackerFailure::RateLimited {
                retry_after: Some(pause),
            });
            fixture.queue.make_due();
            fixture.run.holds.clear();
            fixture.look();
        }
        assert!(fixture.due_again() > now().after(pause));
    }

    /// An entry its issue was sent under an earlier key is not sent again.
    #[test]
    fn a_renamed_issue_is_not_sent_its_thread_again() {
        let mut fixture = Fixture::new(&[("OPS-1", "one")], &["t"]);
        fixture.queue.remember_sent();
        fixture.look();
        assert!(fixture.tracker.comments().is_empty());
        assert_eq!(fixture.queue.outcomes(), [
            DeliveryOutcome::Sent(issue_id())
        ]);
    }

    /// A comment whose answer was lost is found on its issue after the todo was
    /// linked to it under another key.
    #[test]
    fn a_lost_answer_under_an_old_key_is_not_sent_again() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["t"]);
        fixture.tracker.lose_answer();
        fixture.look();
        fixture.queue.relink("OPS-7");
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["one"]);
        assert_eq!(
            fixture.queue.outcomes().last(),
            Some(&DeliveryOutcome::Sent(issue_id()))
        );
    }

    /// Projects take turns, so no backlog holds up another project.
    #[test]
    fn projects_take_turns() {
        let mut fixture = Fixture::new(&[("ENG-1", "a1"), ("ENG-1", "a2")], &["t", "t"]);
        fixture
            .queue
            .add_project("other", &[("ENG-9", "b1"), ("ENG-9", "b2")]);
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["a1", "b1", "a2", "b2"]);
    }

    /// A tracker cannot ask to be left alone for good.
    #[test]
    fn a_rate_limit_holds_no_longer_than_the_longest_retry() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &["t"]);
        fixture.tracker.fail_next(TrackerFailure::RateLimited {
            retry_after: Some(Duration::from_secs(u64::MAX)),
        });
        fixture.look();
        let longest = SendSchedule::service().max_retry();
        assert_eq!(fixture.due_again(), now().after(longest));
    }

    /// A pause that cannot be written does not run the command at each look.
    #[test]
    fn a_pause_that_fails_holds_the_project() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &[]);
        fixture.queue.fail_to_pause();
        fixture.look();
        fixture.look();
        assert_eq!(fixture.tokens.asked(), 1);
    }

    /// A command killed as the service ends pauses nothing.
    #[test]
    fn a_command_cut_short_by_the_end_pauses_nothing() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &[]);
        let running = fixture.running.clone();
        fixture.tokens.during_run(Box::new(move || {
            running.locked().take();
        }));
        fixture.look();
        assert_eq!(fixture.tokens.asked(), 1);
        assert!(fixture.pauses.told().is_empty());
    }

    /// A command that died just before the service heard its own signal pauses
    /// nothing either.
    #[test]
    fn a_command_ended_just_before_the_service_pauses_nothing() {
        let mut fixture = Fixture::new(&[("ENG-1", "one")], &[]);
        let running = fixture.running.clone();
        fixture.tokens.during_run(Box::new(move || {
            thread::spawn(move || {
                thread::sleep(SIGNAL_LAG);
                running.locked().take();
            });
        }));
        fixture.look();
        assert_eq!(fixture.tokens.asked(), 1);
        assert!(fixture.pauses.told().is_empty());
    }
}
