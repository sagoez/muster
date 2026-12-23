use std::{mem, sync::Mutex};

use muster_domain::{
    coordination::{
        CommentId, FoundIssue, IssueReference, IssueUrl, NewComment, SoughtComments, TeamKey,
        TrackedIssue, Tracker, TrackerFailure, TrackerIssueId, TrackerToken,
    },
    port::{IssueTracker, Trackers},
};
use muster_os::locked::Locked;

/// The team the fake project is connected to.
pub(in crate::tracking) const TEAM: &str = "ENG";
/// The id it knows every issue by.
const ISSUE: &str = "issue-uuid";

/// The id the fake tracker knows every issue by.
pub(in crate::tracking) fn issue_id() -> TrackerIssueId {
    TrackerIssueId::try_new(ISSUE).unwrap()
}

/// What else happens while a fake is asked something.
pub(in crate::tracking) type Meanwhile = Box<dyn FnOnce() + Send>;

/// A tracker in memory.
#[derive(Default)]
pub(in crate::tracking) struct FakeTracker(Mutex<TrackerState>);

/// What the fake tracker holds and how it is to fail.
#[derive(Default)]
struct TrackerState {
    /// Each comment's id and what its entry said.
    comments: Vec<(CommentId, String)>,
    /// How the next comment fails, not being added.
    failure: Option<TrackerFailure>,
    /// Whether the next comment is added and its answer lost.
    loses_answer: bool,
    /// The token it rejects.
    rejected: Option<String>,
    /// The team its issues moved to.
    team: Option<TeamKey>,
    /// What happens while it is next asked for an issue.
    on_lookup: Option<Meanwhile>,
    /// How many requests it got.
    asked: usize,
}

impl FakeTracker {
    /// What each comment's entry said, oldest first.
    pub(in crate::tracking) fn comments(&self) -> Vec<String> {
        let state = self.0.locked();
        state
            .comments
            .iter()
            .map(|(_, said)| said.clone())
            .collect()
    }

    /// Fails the next comment with `failure`.
    pub(in crate::tracking) fn fail_next(&self, failure: TrackerFailure) {
        self.0.locked().failure = Some(failure);
    }

    /// Adds the next comment but loses its answer.
    pub(in crate::tracking) fn lose_answer(&self) {
        self.0.locked().loses_answer = true;
    }

    /// Rejects `token` from now on.
    pub(in crate::tracking) fn reject(&self, token: &str) {
        self.0.locked().rejected = Some(token.to_string());
    }

    /// Moves its issues to `team`.
    pub(in crate::tracking) fn move_to(&self, team: TeamKey) {
        self.0.locked().team = Some(team);
    }

    /// Has `happens` happen while it is next asked for an issue.
    pub(in crate::tracking) fn during_lookup(&self, happens: Meanwhile) {
        self.0.locked().on_lookup = Some(happens);
    }

    /// How many requests it got.
    pub(in crate::tracking) fn asked(&self) -> usize {
        self.0.locked().asked
    }
}

impl TrackerState {
    /// Counts a request made with `token`.
    ///
    /// # Errors
    /// Returns [`TrackerFailure::TokenRejected`] for the token it rejects.
    fn admit(&mut self, token: &TrackerToken) -> Result<(), TrackerFailure> {
        self.asked += 1;
        if self.rejected.as_deref() == Some(token.as_ref()) {
            return Err(TrackerFailure::TokenRejected);
        }
        Ok(())
    }
}

impl Trackers for FakeTracker {
    fn at<'a>(&'a self, _tracker: &'a Tracker) -> Box<dyn IssueTracker + 'a> {
        Box::new(self)
    }
}

impl IssueTracker for &FakeTracker {
    fn issue(
        &self,
        token: &TrackerToken,
        _reference: IssueReference<'_>,
    ) -> Result<TrackedIssue, TrackerFailure> {
        let mut state = self.0.locked();
        state.admit(token)?;
        if let Some(happens) = state.on_lookup.take() {
            happens();
        }
        Ok(TrackedIssue::builder()
            .found(
                FoundIssue::builder()
                    .id(issue_id())
                    .url(IssueUrl::try_new("https://linear.app/x").unwrap())
                    .build(),
            )
            .team(
                state
                    .team
                    .clone()
                    .unwrap_or_else(|| TeamKey::try_new(TEAM).unwrap()),
            )
            .build())
    }

    fn comment(&self, token: &TrackerToken, comment: &NewComment) -> Result<(), TrackerFailure> {
        let mut state = self.0.locked();
        state.admit(token)?;
        if let Some(failure) = state.failure.take() {
            return Err(failure);
        }
        state
            .comments
            .push((comment.id().clone(), comment.entry().detail().to_string()));
        if mem::take(&mut state.loses_answer) {
            return Err(TrackerFailure::Unanswered("lost".to_string()));
        }
        Ok(())
    }

    fn has_any(
        &self,
        token: &TrackerToken,
        sought: &SoughtComments,
    ) -> Result<bool, TrackerFailure> {
        let mut state = self.0.locked();
        state.admit(token)?;
        Ok(state
            .comments
            .iter()
            .any(|(held, _)| sought.ids().contains(held)))
    }
}
