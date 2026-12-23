use std::{collections::HashMap, time::SystemTime};

use crossbeam_channel::{Receiver, TryRecvError};
use muster_domain::{
    config::ConfigError,
    coordination::{
        ConnectedProject, DeliveryOutcome, DueDelivery, NewComment, PauseReason, TrackerFailure,
        TrackerToken,
    },
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::locked::Locked;
use muster_protocol::service::{Notice, NoticeLevel};
use strum::EnumMessage;

use super::{SendSchedule, TrackerDeps};
use crate::notice::SharedNotices;

/// Leads the notice that a project was paused, before the reason.
const PAUSED_NOTICE: &str = "the ledger is no longer sent to the tracker";
/// Closes that notice.
const PAUSED_NEXT_STEP: &str = "fix it, then `muster tracker resume`";

/// The sending thread's state: what it reached for and what it must not
/// repeat too soon. A stateful controller, so it has a hand-written
/// constructor.
pub(super) struct SendRun {
    /// What it sends through.
    deps: TrackerDeps,
    /// Where a pause is told.
    notices: SharedNotices,
    /// How it paces itself.
    schedule: SendSchedule,
    /// The token each project's command last printed, in memory only.
    tokens: HashMap<ProjectRoot, HeldToken>,
    /// Until when each project whose tracker takes no more requests is left
    /// alone.
    held: HashMap<ProjectRoot, EpochSeconds>,
}

/// A token, and the command that printed it.
struct HeldToken {
    /// The connection's command, so a changed one is run afresh.
    command: String,
    /// What it printed.
    token: TrackerToken,
}

/// Whether a project's next entry is to be tried at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// It is.
    Entry,
    /// The project is left until the queue is looked at again.
    Leave,
}

impl SendRun {
    /// A run that has sent nothing yet.
    pub(super) fn new(deps: TrackerDeps, notices: SharedNotices, schedule: SendSchedule) -> Self {
        Self {
            deps,
            notices,
            schedule,
            tokens: HashMap::new(),
            held: HashMap::new(),
        }
    }

    /// Sends what is due of every connected project by `clock`, stopping
    /// between two entries once `ended` disconnects. A store that cannot be
    /// used leaves the rest for the next look.
    pub(super) fn send_due(&mut self, clock: fn() -> EpochSeconds, ended: &Receiver<()>) {
        let Ok(projects) = self.deps.queue.sending_projects() else {
            return;
        };
        self.tokens
            .retain(|root, _| projects.iter().any(|project| project.root() == root));
        self.held.retain(|_, until| *until > clock());
        for project in &projects {
            while !self.held.contains_key(project.root())
                && ended.try_recv() != Err(TryRecvError::Disconnected)
                && matches!(self.send_next(project, clock), Ok(Next::Entry))
            {}
        }
    }

    /// Sends the next due entry of `project`, if any, and records how it
    /// went.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used.
    fn send_next(
        &mut self,
        project: &ConnectedProject,
        clock: fn() -> EpochSeconds,
    ) -> Result<Next, ConfigError> {
        let Some(delivery) = self.deps.queue.due_delivery(project.root(), clock())? else {
            return Ok(Next::Leave);
        };
        let Some(token) = self.token(project) else {
            return self.pause(project, PauseReason::NoToken);
        };
        if !self.deps.queue.count_try(&delivery)? {
            return Ok(Next::Entry);
        }
        let tried = match self.deliver(project, &delivery, &token)? {
            Err(TrackerFailure::TokenRejected) => {
                self.tokens.remove(project.root());
                let Some(token) = self.token(project) else {
                    return self.pause(project, PauseReason::NoToken);
                };
                self.deliver(project, &delivery, &token)?
            },
            tried => tried,
        };
        self.settle(project, &delivery, tried, clock())
    }

    /// Records how the try of `delivery` went, and whether the project's
    /// next entry follows.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used.
    fn settle(
        &mut self,
        project: &ConnectedProject,
        delivery: &DueDelivery,
        tried: Result<(), TrackerFailure>,
        now: EpochSeconds,
    ) -> Result<Next, ConfigError> {
        let (outcome, next) = match tried {
            Ok(()) => (DeliveryOutcome::Sent, Next::Entry),
            Err(TrackerFailure::TokenRejected) => {
                self.tokens.remove(project.root());
                return self.pause(project, PauseReason::TokenRejected);
            },
            Err(TrackerFailure::RateLimited { retry_after }) => {
                let until = now.after(retry_after.unwrap_or(self.schedule.rate_limit_pause()));
                self.held.insert(project.root().clone(), until);
                (DeliveryOutcome::Again(until), Next::Leave)
            },
            Err(TrackerFailure::Unanswered(_)) => {
                let wait = self.schedule.retry_after(*delivery.tries());
                (DeliveryOutcome::Again(now.after(wait)), Next::Leave)
            },
            Err(refusal @ (TrackerFailure::OtherTeam(_) | TrackerFailure::Refused(_))) => {
                (DeliveryOutcome::Refused(refusal.to_string()), Next::Entry)
            },
        };
        self.deps.queue.settle(delivery, &outcome)?;
        Ok(next)
    }

    /// Adds `delivery` to its issue, once the issue is seen to still be the
    /// connected team's. One tried before is looked for first, as its answer
    /// may have been lost.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used; what the
    /// tracker answered is the value.
    fn deliver(
        &self,
        project: &ConnectedProject,
        delivery: &DueDelivery,
        token: &TrackerToken,
    ) -> Result<Result<(), TrackerFailure>, ConfigError> {
        let tracker = &self.deps.tracker;
        let link = delivery.link();
        let reference = link.issue_id().as_deref().unwrap_or(link.issue().as_ref());
        let issue = match tracker.issue(token, reference) {
            Ok(issue) => issue,
            Err(failure) => return Ok(Err(failure)),
        };
        if issue.team() != project.connection().team() {
            return Ok(Err(TrackerFailure::OtherTeam(issue.team().clone())));
        }
        if link.issue_id().as_ref() != Some(issue.id()) || link.url().as_ref() != Some(issue.url())
        {
            self.deps.queue.keep_issue(project.root(), link, &issue)?;
        }
        if *delivery.tries() > 0 {
            match tracker.has_comment(token, delivery.comment()) {
                Ok(true) => return Ok(Ok(())),
                Ok(false) => {},
                Err(failure) => return Ok(Err(failure)),
            }
        }
        Ok(tracker.comment(
            token,
            &NewComment::builder()
                .id(delivery.comment().clone())
                .issue_id(issue.id().clone())
                .entry(delivery.entry().clone())
                .build(),
        ))
    }

    /// The token of `project`, printed by its command unless the same
    /// command printed it before.
    fn token(&mut self, project: &ConnectedProject) -> Option<TrackerToken> {
        let command = project.connection().token_command();
        if let Some(held) = self.tokens.get(project.root())
            && held.command == command.as_ref()
        {
            return Some(held.token.clone());
        }
        let token = self.deps.tokens.token(command)?;
        self.tokens.insert(project.root().clone(), HeldToken {
            command: command.as_ref().to_string(),
            token: token.clone(),
        });
        Some(token)
    }

    /// Pauses `project` for `reason` and tells the user, once.
    ///
    /// # Errors
    /// Returns a [`ConfigError`] when the store cannot be used.
    fn pause(&self, project: &ConnectedProject, reason: PauseReason) -> Result<Next, ConfigError> {
        if self.deps.queue.pause(project.root(), reason)? {
            self.notices.locked().push(
                Notice::builder()
                    .at(SystemTime::now())
                    .project(Some(project.root().clone()))
                    .process(None)
                    .level(NoticeLevel::Error)
                    .message(format!(
                        "{PAUSED_NOTICE}: {}; {PAUSED_NEXT_STEP}",
                        reason.get_message().unwrap_or_default()
                    ))
                    .build(),
            );
            self.deps.pauses.paused(project.root(), reason);
        }
        Ok(Next::Leave)
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use crossbeam_channel::{Sender, bounded};
    use muster_domain::coordination::TeamKey;

    use super::*;
    use crate::{
        notice::Notices,
        tracking::testing::{FakeQueue, FakeTokens, FakeTracker, RecordingPauses, TEAM},
    };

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
        /// Keeps the run from seeing its end.
        _running: Sender<()>,
        /// Where the run would see its end.
        ended: Receiver<()>,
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
                .tracker(tracker.clone())
                .tokens(tokens.clone())
                .pauses(pauses.clone())
                .build();
            let (running, ended) = bounded(1);
            Self {
                queue,
                tracker,
                tokens,
                pauses,
                run: SendRun::new(deps, Notices::shared(None), SendSchedule::service()),
                _running: running,
                ended,
            }
        }

        /// Looks at the queue once.
        fn look(&mut self) {
            self.run.send_due(now, &self.ended);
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
            DeliveryOutcome::Sent,
            DeliveryOutcome::Sent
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
        assert_eq!(fixture.queue.outcomes(), [DeliveryOutcome::Again(
            now().after(wait)
        )]);

        fixture.queue.make_due();
        fixture.look();
        assert_eq!(fixture.tracker.comments(), ["one"]);
        assert_eq!(
            fixture.queue.outcomes().last(),
            Some(&DeliveryOutcome::Sent)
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
        assert_eq!(fixture.queue.outcomes(), [DeliveryOutcome::Again(
            now().after(pause)
        )]);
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
}
