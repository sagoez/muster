use crate::coordination::{
    CommentId, IssueReference, NewComment, TrackedIssue, Tracker, TrackerFailure, TrackerIssueId,
    TrackerToken,
};

/// Driven port: an issue tracker, asked with the token of the project whose
/// ledger is sent. Every call is bounded in time.
pub trait IssueTracker: Send + Sync {
    /// The issue `reference` names.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`] when the tracker gives no such issue.
    fn issue(
        &self,
        token: &TrackerToken,
        reference: IssueReference<'_>,
    ) -> Result<TrackedIssue, TrackerFailure>;

    /// Adds `comment` to its issue.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`]; after [`TrackerFailure::Unanswered`]
    /// the comment may still have been added.
    fn comment(&self, token: &TrackerToken, comment: &NewComment) -> Result<(), TrackerFailure>;

    /// Whether an earlier try added the comment `id` to `issue`.
    ///
    /// # Errors
    /// Returns a [`TrackerFailure`] when the tracker cannot say.
    fn has_comment(
        &self,
        token: &TrackerToken,
        issue: &TrackerIssueId,
        id: &CommentId,
    ) -> Result<bool, TrackerFailure>;
}

/// Driven port: every tracker a project may be connected to.
pub trait Trackers: Send + Sync {
    /// What asks `tracker`.
    fn at<'a>(&'a self, tracker: &'a Tracker) -> Box<dyn IssueTracker + 'a>;
}
