use std::collections::HashMap;

use getset::Getters;
use muster_domain::{
    coordination::{Todo, TodoId, TodoStatus},
    value::printable,
};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// The todo a ledger entry belongs to, as the page heads its thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub(crate) struct ThreadView {
    /// The todo's id, which the page groups entries by.
    id: String,
    /// What the todo is, its id when it does not read; none once it was
    /// deleted.
    title: Option<String>,
    /// Where the todo stands; none once it was deleted or when it does not
    /// read.
    #[serde(with = "muster_protocol::wire::optional_form")]
    status: Option<TodoStatus>,
}

impl ThreadView {
    /// The thread of the todo `id`, named and placed by what `threads` holds
    /// of it.
    pub(super) fn of(id: &TodoId, threads: &HashMap<TodoId, Option<Todo>>) -> Self {
        let read = threads.get(id);
        let todo = read.and_then(Option::as_ref);
        Self::builder()
            .id(id.to_string())
            .title(match read {
                None => Some(printable(id.as_ref())),
                Some(_) => todo.map(|todo| printable(todo.title().as_ref())),
            })
            .status(todo.map(|todo| *todo.status()))
            .build()
    }
}
