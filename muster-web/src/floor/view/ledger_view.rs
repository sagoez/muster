use getset::{CopyGetters, Getters};
use muster_client::TrackerView;
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::{ledger_entry_view::LedgerEntryView, link_view::LinkView};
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
    /// The tracker it is sent to, none while it stays on this machine.
    #[getset(get = "pub")]
    tracker: Option<TrackerView>,
    /// Every todo linked to one of that tracker's issues.
    #[getset(get = "pub")]
    links: Vec<LinkView>,
}

impl From<&LedgerReading> for LedgerView {
    fn from(reading: &LedgerReading) -> Self {
        Self::builder()
            .entries(
                reading
                    .entries()
                    .iter()
                    .map(|entry| LedgerEntryView::of(entry, reading.threads()))
                    .collect(),
            )
            .more(reading.more())
            .tracker(reading.tracker().clone())
            .links(
                reading
                    .links()
                    .iter()
                    .map(|linked| LinkView::of(linked, reading.threads()))
                    .collect(),
            )
            .build()
    }
}
