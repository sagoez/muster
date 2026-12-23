use getset::{CopyGetters, Getters};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::ledger_entry_view::LedgerEntryView;
use crate::floor::reading::LedgerReading;

/// The most ledger entries the view shows of one project: the newest.
pub(crate) const VIEW_LEDGER_MAX: usize = 100;

/// One project's ledger as the page shows it, empty until it is read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub(crate) struct LedgerView {
    /// Its newest entries, newest first, at most [`VIEW_LEDGER_MAX`].
    #[getset(get = "pub")]
    entries: Vec<LedgerEntryView>,
    /// Whether more entries are kept than `entries` holds.
    #[getset(get_copy = "pub")]
    more: bool,
}

impl From<&LedgerReading> for LedgerView {
    /// The newest [`VIEW_LEDGER_MAX`] of a reading that holds one past them
    /// when more are kept.
    fn from(reading: &LedgerReading) -> Self {
        Self::builder()
            .entries(
                reading
                    .entries()
                    .iter()
                    .take(VIEW_LEDGER_MAX)
                    .map(|entry| LedgerEntryView::of(entry, reading.todos()))
                    .collect(),
            )
            .more(reading.entries().len() > VIEW_LEDGER_MAX)
            .build()
    }
}
