use getset::{CopyGetters, Getters};
use muster_domain::coordination::{EntryPage, LedgerEntry};
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::LedgerEntryView;

/// A page of kept ledger entries, as `ledger_read` shows it.
#[derive(Debug, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct LedgerPage {
    /// The entries on this page, oldest first.
    #[getset(get = "pub")]
    entries: Vec<LedgerEntryView>,
    /// Whether more entries follow.
    #[getset(get_copy = "pub")]
    more: bool,
    /// Where the next page starts, when more follow.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[getset(get = "pub")]
    cursor: Option<String>,
}

impl LedgerPage {
    /// The page `page` holds, with the cursor its next page starts after.
    pub fn of(page: &EntryPage<LedgerEntry>) -> Self {
        Self::builder()
            .entries(page.entries().iter().map(Into::into).collect())
            .more(page.next().is_some())
            .cursor(page.next().map(|next| next.to_string()))
            .build()
    }
}
