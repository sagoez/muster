use std::collections::HashMap;

use getset::Getters;
use muster_domain::coordination::{LedgerEntry, LedgerKind, Todo, TodoId};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::{shown_body::shown_body, thread_view::ThreadView};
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
    /// What it records.
    #[serde(with = "muster_protocol::wire::form")]
    entry: LedgerKind,
    /// What it says, as plain text.
    body: String,
    /// When it was written, in seconds since the Unix epoch.
    at: u64,
}

impl LedgerEntryView {
    /// `entry` as the page shows it, its thread named from `threads`.
    pub(super) fn of(entry: &LedgerEntry, threads: &HashMap<TodoId, Option<Todo>>) -> Self {
        Self::builder()
            .id(entry.position().into_inner())
            .author(AgentMark::of(&entry.agent().author()))
            .label(entry.agent().to_string())
            .thread(entry.todo().as_ref().map(|id| ThreadView::of(id, threads)))
            .entry(*entry.kind())
            .body(shown_body(entry.detail().as_ref()))
            .at(entry.at().into_inner())
            .build()
    }
}
