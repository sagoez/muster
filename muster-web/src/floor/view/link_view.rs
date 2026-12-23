use std::collections::HashMap;

use getset::Getters;
use muster_client::LinkedIssueView;
use muster_domain::coordination::{LinkedThread, Todo, TodoId};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::thread_view::ThreadView;

/// A todo linked to a tracker's issue, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub(crate) struct LinkView {
    /// The todo, as the page heads its thread.
    thread: ThreadView,
    /// The issue, and how the entries' delivery stands.
    #[serde(flatten)]
    issue: LinkedIssueView,
}

impl LinkView {
    /// `linked` as the page shows it, its todo named from `threads`.
    pub(super) fn of(linked: &LinkedThread, threads: &HashMap<TodoId, Option<Todo>>) -> Self {
        Self::builder()
            .thread(ThreadView::of(linked.link().todo(), threads))
            .issue(linked.into())
            .build()
    }
}
