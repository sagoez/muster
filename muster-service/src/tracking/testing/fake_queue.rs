use std::{mem, path::PathBuf, sync::Mutex};

use muster_domain::{
    config::ConfigError,
    coordination::{
        AgentId, CommentId, ConnectedProject, DeliveryOutcome, DueDelivery, EntryPosition,
        IssueKey, IssueLink, LedgerDetail, LedgerEntry, LedgerKind, PauseReason, TeamKey, TodoId,
        TokenCommand, TrackedIssue, TrackerConnection, TrackerKind,
    },
    port::DeliveryQueue,
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::locked::Locked;

use super::TEAM;

/// One project's queue in memory.
pub(in crate::tracking) struct FakeQueue(Mutex<QueueState>);

/// What the fake queue holds.
struct QueueState {
    /// Each entry still to be sent, oldest first, and when it is due.
    waiting: Vec<(DueDelivery, EpochSeconds)>,
    /// How each settled try ended, oldest first.
    outcomes: Vec<DeliveryOutcome>,
    /// Whether the project is paused.
    paused: bool,
}

/// The fake project's folder.
fn root() -> ProjectRoot {
    ProjectRoot::try_new(PathBuf::from("/shop")).unwrap()
}

/// The entry at `position` saying `text`, to be sent to `issue`.
fn delivery(position: i64, issue: &str, text: &str) -> DueDelivery {
    DueDelivery::builder()
        .entry(
            LedgerEntry::builder()
                .position(EntryPosition::try_new(position).unwrap())
                .at(EpochSeconds::new(1))
                .agent(AgentId::parse("designer").unwrap())
                .project(root())
                .todo(None)
                .kind(LedgerKind::Decision)
                .detail(LedgerDetail::try_new(text).unwrap())
                .build(),
        )
        .comment(CommentId::generate().unwrap())
        .link(
            IssueLink::builder()
                .todo(TodoId::generate().unwrap())
                .issue(IssueKey::try_new(issue).unwrap())
                .issue_id(None)
                .url(None)
                .build(),
        )
        .tries(0)
        .build()
}

impl FakeQueue {
    /// A queue of `entries`, each an issue and what the entry says, all due.
    pub(in crate::tracking) fn holding(entries: &[(&str, &str)]) -> Self {
        let waiting = (1..)
            .zip(entries)
            .map(|(position, (issue, text))| {
                (delivery(position, issue, text), EpochSeconds::new(0))
            })
            .collect();
        Self(Mutex::new(QueueState {
            waiting,
            outcomes: Vec::new(),
            paused: false,
        }))
    }

    /// How each settled try ended, oldest first.
    pub(in crate::tracking) fn outcomes(&self) -> Vec<DeliveryOutcome> {
        self.0.locked().outcomes.clone()
    }

    /// Makes everything waiting due.
    pub(in crate::tracking) fn make_due(&self) {
        for (_, due) in &mut self.0.locked().waiting {
            *due = EpochSeconds::new(0);
        }
    }
}

impl DeliveryQueue for FakeQueue {
    fn sending_projects(&self) -> Result<Vec<ConnectedProject>, ConfigError> {
        if self.0.locked().paused {
            return Ok(Vec::new());
        }
        Ok(vec![
            ConnectedProject::builder()
                .root(root())
                .connection(
                    TrackerConnection::builder()
                        .kind(TrackerKind::Linear)
                        .team(TeamKey::try_new(TEAM).unwrap())
                        .token_command(TokenCommand::try_new("print-token").unwrap())
                        .paused(None)
                        .build(),
                )
                .build(),
        ])
    }

    fn due_delivery(
        &self,
        _root: &ProjectRoot,
        now: EpochSeconds,
    ) -> Result<Option<DueDelivery>, ConfigError> {
        let state = self.0.locked();
        Ok(state
            .waiting
            .iter()
            .enumerate()
            .find(|(place, (held, due))| {
                *due <= now
                    && !state.waiting[..*place]
                        .iter()
                        .any(|(older, _)| older.link().issue() == held.link().issue())
            })
            .map(|(_, (held, _))| held.clone()))
    }

    fn count_try(&self, delivery: &DueDelivery) -> Result<bool, ConfigError> {
        let mut state = self.0.locked();
        let Some((held, _)) = state
            .waiting
            .iter_mut()
            .find(|(held, _)| held.comment() == delivery.comment())
        else {
            return Ok(false);
        };
        *held = DueDelivery::builder()
            .entry(held.entry().clone())
            .comment(held.comment().clone())
            .link(held.link().clone())
            .tries(held.tries() + 1)
            .build();
        Ok(true)
    }

    fn settle(&self, delivery: &DueDelivery, outcome: &DeliveryOutcome) -> Result<(), ConfigError> {
        let mut state = self.0.locked();
        state.outcomes.push(outcome.clone());
        match outcome {
            DeliveryOutcome::Again(until) => {
                for (held, due) in &mut state.waiting {
                    if held.comment() == delivery.comment() {
                        *due = *until;
                    }
                }
            },
            DeliveryOutcome::Sent | DeliveryOutcome::Refused(_) => state
                .waiting
                .retain(|(held, _)| held.comment() != delivery.comment()),
        }
        Ok(())
    }

    fn keep_issue(
        &self,
        _root: &ProjectRoot,
        _link: &IssueLink,
        _issue: &TrackedIssue,
    ) -> Result<(), ConfigError> {
        Ok(())
    }

    fn pause(&self, _root: &ProjectRoot, _reason: PauseReason) -> Result<bool, ConfigError> {
        let mut state = self.0.locked();
        Ok(!mem::replace(&mut state.paused, true))
    }
}
