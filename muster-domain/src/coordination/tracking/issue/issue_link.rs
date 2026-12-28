use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{FoundIssue, IssueKey, IssueReference, TodoId};

/// The issue a todo's ledger thread is sent to.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct IssueLink {
    /// The todo whose thread is sent.
    todo: TodoId,
    /// The issue, by the key it was linked with.
    issue: IssueKey,
    /// What the tracker knows it by, once it was looked up.
    found: Option<FoundIssue>,
}

impl IssueLink {
    /// What to ask the tracker for the issue by.
    pub fn reference(&self) -> IssueReference<'_> {
        self.found
            .as_ref()
            .map_or(IssueReference::Key(&self.issue), |found| {
                IssueReference::Id(found.id())
            })
    }
}
