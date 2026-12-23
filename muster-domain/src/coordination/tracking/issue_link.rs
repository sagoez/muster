use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{IssueKey, TodoId};

/// The issue a todo's ledger thread is sent to.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct IssueLink {
    /// The todo whose thread is sent.
    todo: TodoId,
    /// The issue, by the key it was linked with.
    issue: IssueKey,
    /// The tracker's own id for it, once it was looked up.
    issue_id: Option<String>,
    /// Where people open it, once it was looked up.
    url: Option<String>,
}
