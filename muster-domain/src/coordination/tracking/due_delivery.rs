use getset::Getters;
use typed_builder::TypedBuilder;

use crate::coordination::{CommentId, IssueLink, LedgerEntry};

/// A ledger entry to send now.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct DueDelivery {
    /// The entry.
    entry: LedgerEntry,
    /// The id its comment has, the same on every try.
    comment: CommentId,
    /// The issue it goes to.
    link: IssueLink,
    /// How many times it was tried; past zero, an earlier try may have
    /// arrived with its answer lost.
    tries: u32,
}
