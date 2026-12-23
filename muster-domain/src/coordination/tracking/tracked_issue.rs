use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{IssueKey, TeamKey};

/// An issue as its tracker describes it.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct TrackedIssue {
    /// The tracker's own id for it, which no move or rename changes.
    id: String,
    /// The key it goes by now.
    key: IssueKey,
    /// The team it belongs to now.
    team: TeamKey,
    /// Where people open it.
    url: String,
}
