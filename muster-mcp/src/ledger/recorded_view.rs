use getset::Getters;
use muster_domain::coordination::EntryPosition;
use serde::Serialize;
use typed_builder::TypedBuilder;

/// What `ledger_note` answers: the id the entry was recorded under.
#[derive(Debug, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct RecordedView {
    /// Where the entry stands among every entry written.
    recorded: String,
}

impl RecordedView {
    /// The answer for an entry recorded at `position`.
    pub(crate) fn of(position: EntryPosition) -> Self {
        Self::builder().recorded(position.to_string()).build()
    }
}
