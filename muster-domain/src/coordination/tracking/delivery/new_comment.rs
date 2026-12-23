use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{CommentId, LedgerEntry, TrackerIssueId};

/// A comment to add to an issue: one ledger entry.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct NewComment {
    /// The id it is to have.
    id: CommentId,
    /// The tracker's own id for the issue.
    issue_id: TrackerIssueId,
    /// The entry it carries, which the adapter writes so that nothing in it
    /// formats the comment or mentions anyone.
    entry: LedgerEntry,
}
