use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{IssueUrl, TrackerIssueId};

/// What looking an issue up gave: how the tracker itself names it, and where
/// people open it.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct FoundIssue {
    /// The tracker's own id for it.
    id: TrackerIssueId,
    /// Where people open it.
    url: IssueUrl,
}
