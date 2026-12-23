use getset::{CopyGetters, Getters};
use typed_builder::TypedBuilder;

use crate::coordination::IssueLink;

/// A linked todo's thread, and how the delivery of its entries stands.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct LinkedThread {
    /// The todo and the issue it is linked to.
    #[getset(get = "pub")]
    link: IssueLink,
    /// How many entries still wait to be sent.
    #[getset(get_copy = "pub")]
    waiting: usize,
    /// How many are comments on the issue.
    #[getset(get_copy = "pub")]
    sent: usize,
    /// How many the tracker refused.
    #[getset(get_copy = "pub")]
    refused: usize,
    /// Why the newest entry that failed, refused or still waiting, did.
    #[getset(get = "pub")]
    failure: Option<String>,
}
