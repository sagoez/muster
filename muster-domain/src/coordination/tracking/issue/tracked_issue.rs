use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{FoundIssue, TeamKey};

/// An issue as its tracker describes it now.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct TrackedIssue {
    /// Its id and address.
    found: FoundIssue,
    /// The team it belongs to now.
    team: TeamKey,
}
