use std::{path::PathBuf, sync::Mutex};

use muster_domain::{
    config::ConfigError,
    coordination::{
        CommentId, DeliveryOutcome, DueDelivery, FoundIssue, IssueKey, IssueLink, PauseReason,
        TodoId, TrackerConnection, TrackerIssueId,
        testing::{decision, linear_connection},
    },
    port::DeliveryQueue,
    value::{EpochSeconds, ProjectRoot},
};
use muster_os::locked::Locked;

use super::TEAM;

/// Projects' queues in memory.
pub(in crate::tracking) struct FakeQueue(Mutex<Vec<FakeProject>>);

/// One project's queue.
struct FakeProject {
    /// Its folder.
    root: ProjectRoot,
    /// The connection it has now.
    connection: TrackerConnection,
    /// Each entry still to be sent, oldest first, and when it is due.
    waiting: Vec<(DueDelivery, EpochSeconds)>,
    /// How each settled try ended, oldest first.
    outcomes: Vec<DeliveryOutcome>,
    /// Whether it is paused.
    paused: bool,
    /// Whether a pause cannot be written.
    fails_to_pause: bool,
    /// Whether every entry was sent under an earlier key of its issue.
    was_sent: bool,
    /// The comments every entry may have arrived as under another key.
    doubted: Vec<CommentId>,
}

impl FakeProject {
    /// The project in the folder `name` with `entries`, each an issue and
    /// what the entry says, all due.
    fn holding(name: &str, entries: &[(&str, &str)]) -> Self {
        let mut project = Self {
            root: ProjectRoot::try_new(PathBuf::from("/").join(name)).unwrap(),
            waiting: Vec::new(),
            connection: linear_connection(TEAM, "print-token"),
            outcomes: Vec::new(),
            paused: false,
            fails_to_pause: false,
            was_sent: false,
            doubted: Vec::new(),
        };
        for (issue, text) in entries {
            project.queue(issue, text);
        }
        project
    }

    /// Has an entry saying `text` wait for `issue`, due now.
    fn queue(&mut self, issue: &str, text: &str) {
        let delivery = DueDelivery::builder()
            .entry(decision(&self.root, text))
            .comment(CommentId::generate().unwrap())
            .link(
                IssueLink::builder()
                    .todo(TodoId::generate().unwrap())
                    .issue(IssueKey::try_new(issue).unwrap())
                    .found(None)
                    .build(),
            )
            .connection(self.connection.clone())
            .tries(0)
            .build();
        self.waiting.push((delivery, EpochSeconds::new(0)));
    }

    /// What `held` is once read again: under the connection now, tried
    /// `tries` times.
    fn read(&self, held: &DueDelivery, tries: u32) -> DueDelivery {
        DueDelivery::builder()
            .entry(held.entry().clone())
            .comment(held.comment().clone())
            .link(held.link().clone())
            .connection(self.connection.clone())
            .tries(tries)
            .build()
    }

    /// Where `delivery` waits, if it still does under its connection.
    fn place(&self, delivery: &DueDelivery) -> Option<usize> {
        if self.paused || self.connection != *delivery.connection() {
            return None;
        }
        self.waiting
            .iter()
            .position(|(held, _)| held.comment() == delivery.comment())
    }
}

impl FakeQueue {
    /// The queue of one project with `entries`, each an issue and what the
    /// entry says, all due.
    pub(in crate::tracking) fn holding(entries: &[(&str, &str)]) -> Self {
        Self(Mutex::new(vec![FakeProject::holding("shop", entries)]))
    }

    /// Adds the project `name` with `entries`.
    pub(in crate::tracking) fn add_project(&self, name: &str, entries: &[(&str, &str)]) {
        self.0.locked().push(FakeProject::holding(name, entries));
    }

    /// How each settled try of the first project ended, oldest first.
    pub(in crate::tracking) fn outcomes(&self) -> Vec<DeliveryOutcome> {
        self.0.locked()[0].outcomes.clone()
    }

    /// Makes everything waiting due.
    pub(in crate::tracking) fn make_due(&self) {
        for project in self.0.locked().iter_mut() {
            for (_, due) in &mut project.waiting {
                *due = EpochSeconds::new(0);
            }
        }
    }

    /// Gives the first project `connection`, with `entry`, an issue and
    /// what it says, waiting in place of the rest.
    pub(in crate::tracking) fn reconnect(
        &self,
        connection: TrackerConnection,
        entry: (&str, &str),
    ) {
        let project = &mut self.0.locked()[0];
        project.connection = connection;
        project.waiting.clear();
        project.queue(entry.0, entry.1);
    }

    /// Has the first project hold one more entry, for `issue`, saying `text`.
    pub(in crate::tracking) fn add_entry(&self, issue: &str, text: &str) {
        self.0.locked()[0].queue(issue, text);
    }

    /// Lets the first project send again after a pause.
    pub(in crate::tracking) fn resume(&self) {
        self.0.locked()[0].paused = false;
    }

    /// Unlinks every todo of the first project.
    pub(in crate::tracking) fn unlink(&self) {
        self.0.locked()[0].waiting.clear();
    }

    /// Fails every pause from now on.
    pub(in crate::tracking) fn fail_to_pause(&self) {
        self.0.locked()[0].fails_to_pause = true;
    }

    /// Has every entry count as sent under an earlier key of its issue.
    pub(in crate::tracking) fn remember_sent(&self) {
        self.0.locked()[0].was_sent = true;
    }

    /// Links the first project's one entry to `issue` afresh, under a new
    /// comment id, after a try whose answer was lost.
    pub(in crate::tracking) fn relink(&self, issue: &str) {
        let project = &mut self.0.locked()[0];
        let (tried, _) = project.waiting.remove(0);
        project.doubted.push(tried.comment().clone());
        project.queue(issue, tried.entry().detail().as_ref());
    }
}

impl DeliveryQueue for FakeQueue {
    fn sending_projects(&self) -> Result<Vec<ProjectRoot>, ConfigError> {
        Ok(self
            .0
            .locked()
            .iter()
            .filter(|project| !project.paused)
            .map(|project| project.root.clone())
            .collect())
    }

    fn due_delivery(
        &self,
        root: &ProjectRoot,
        now: EpochSeconds,
    ) -> Result<Option<DueDelivery>, ConfigError> {
        let projects = self.0.locked();
        let Some(project) = projects
            .iter()
            .find(|project| project.root == *root && !project.paused)
        else {
            return Ok(None);
        };
        Ok(project
            .waiting
            .iter()
            .enumerate()
            .find(|(place, (held, due))| {
                *due <= now
                    && !project.waiting[..*place]
                        .iter()
                        .any(|(older, _)| older.link().issue() == held.link().issue())
            })
            .map(|(_, (held, _))| project.read(held, *held.tries())))
    }

    fn is_wanted(&self, delivery: &DueDelivery) -> Result<bool, ConfigError> {
        Ok(self
            .0
            .locked()
            .iter()
            .any(|project| project.place(delivery).is_some()))
    }

    fn count_try(&self, delivery: &DueDelivery) -> Result<bool, ConfigError> {
        Ok(self.0.locked().iter_mut().any(|project| {
            project.place(delivery).is_some_and(|place| {
                let tried = project.read(&project.waiting[place].0, delivery.tries() + 1);
                project.waiting[place].0 = tried;
                true
            })
        }))
    }

    fn was_sent(
        &self,
        _delivery: &DueDelivery,
        _issue: &TrackerIssueId,
    ) -> Result<bool, ConfigError> {
        Ok(self.0.locked()[0].was_sent)
    }

    fn doubted_comments(&self, _delivery: &DueDelivery) -> Result<Vec<CommentId>, ConfigError> {
        Ok(self.0.locked()[0].doubted.clone())
    }

    fn settle(&self, delivery: &DueDelivery, outcome: &DeliveryOutcome) -> Result<(), ConfigError> {
        let mut projects = self.0.locked();
        let Some(project) = projects
            .iter_mut()
            .find(|project| project.root == *delivery.entry().project())
        else {
            return Ok(());
        };
        project.outcomes.push(outcome.clone());
        match outcome {
            DeliveryOutcome::Again { due: until, .. } => {
                for (held, due) in &mut project.waiting {
                    if held.comment() == delivery.comment() {
                        *due = *until;
                    }
                }
            },
            DeliveryOutcome::Sent(_) | DeliveryOutcome::Refused(_) => project
                .waiting
                .retain(|(held, _)| held.comment() != delivery.comment()),
        }
        Ok(())
    }

    fn keep_issue(&self, _delivery: &DueDelivery, _found: &FoundIssue) -> Result<(), ConfigError> {
        Ok(())
    }

    fn pause(
        &self,
        root: &ProjectRoot,
        connection: &TrackerConnection,
        _reason: PauseReason,
    ) -> Result<bool, ConfigError> {
        let mut projects = self.0.locked();
        let Some(project) = projects.iter_mut().find(|project| project.root == *root) else {
            return Ok(false);
        };
        if project.fails_to_pause {
            return Err(ConfigError::CoordinationId("the disk is full".to_string()));
        }
        let pauses = !project.paused && project.connection == *connection;
        project.paused |= pauses;
        Ok(pauses)
    }
}
