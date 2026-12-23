use getset::Getters;
use muster_domain::coordination::{Todo, TodoId};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// The todo a ledger entry belongs to, as the page heads its thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub(crate) struct ThreadView {
    /// The todo's id, which the page groups entries by.
    id: String,
    /// What the todo is; none once it was deleted.
    title: Option<String>,
    /// Where the todo stands; none once it was deleted.
    status: Option<String>,
}

impl ThreadView {
    /// The thread of the todo `id`, named and placed by its row in `todos`.
    pub(super) fn of(id: &TodoId, todos: &[Todo]) -> Self {
        let todo = todos.iter().find(|todo| todo.id() == id);
        Self::builder()
            .id(id.to_string())
            .title(todo.map(|todo| todo.title().to_string()))
            .status(todo.map(|todo| todo.status().to_string()))
            .build()
    }
}
