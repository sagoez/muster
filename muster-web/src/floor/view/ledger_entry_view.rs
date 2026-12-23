use getset::Getters;
use muster_domain::coordination::{LedgerEntry, Todo};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::thread_view::ThreadView;
use crate::AgentMark;

/// One thing an agent recorded about its work, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub(crate) struct LedgerEntryView {
    /// Its position, which the page keys it by.
    id: i64,
    /// The mark of the agent that wrote it.
    author: AgentMark,
    /// That agent's name.
    label: String,
    /// The todo it belongs to, if any.
    thread: Option<ThreadView>,
    /// What it records: `intent`, `status`, `decision` or `handover`.
    entry: String,
    /// What it says, as plain text.
    body: String,
    /// When it was written, in seconds since the Unix epoch.
    at: u64,
}

impl LedgerEntryView {
    /// `entry` as the page shows it, its thread named from `todos`.
    pub(super) fn of(entry: &LedgerEntry, todos: &[Todo]) -> Self {
        Self::builder()
            .id(entry.position().into_inner())
            .author(AgentMark::of(&entry.agent().author()))
            .label(entry.agent().to_string())
            .thread(entry.todo().as_ref().map(|id| ThreadView::of(id, todos)))
            .entry(entry.kind().to_string())
            .body(entry.detail().to_string())
            .at(entry.at().into_inner())
            .build()
    }
}
