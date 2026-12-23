use std::{mem, sync::Mutex};

use muster_domain::{
    coordination::{
        CommentId, IssueKey, NewComment, TeamKey, TrackedIssue, TrackerFailure, TrackerToken,
    },
    port::IssueTracker,
};
use muster_os::locked::Locked;

/// The team the fake project is connected to.
pub(in crate::tracking) const TEAM: &str = "ENG";
/// The issue every reference finds.
const ISSUE: &str = "ENG-1";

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

impl IssueTracker for FakeTracker {
    fn issue(
        &self,
        token: &TrackerToken,
        _reference: &str,
    ) -> Result<TrackedIssue, TrackerFailure> {
        let mut state = self.0.locked();
        state.admit(token)?;
        Ok(TrackedIssue::builder()
            .id(ISSUE.to_string())
            .key(IssueKey::try_new(ISSUE).unwrap())
            .team(
                state
                    .team
                    .clone()
                    .unwrap_or_else(|| TeamKey::try_new(TEAM).unwrap()),
            )
            .url("https://linear.app/x".to_string())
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

    fn has_comment(&self, token: &TrackerToken, id: &CommentId) -> Result<bool, TrackerFailure> {
        let mut state = self.0.locked();
        state.admit(token)?;
        Ok(state.comments.iter().any(|(held, _)| held == id))
    }
}
