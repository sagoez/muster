use getset::{CopyGetters, Getters};
use muster_client::TodoView;
use muster_domain::{coordination::Todo, value::EpochSeconds};
use serde::Serialize;
use typed_builder::TypedBuilder;

/// What `todo_wait` answers: whether the caller now waits on the todo,
/// whether it is claimable now, and the todo, when there is one to show.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct WaitView {
    /// Whether the caller waits on the todo after the call.
    #[getset(get_copy = "pub")]
    waiting: bool,
    /// Whether the todo is claimable now, so nothing was stored.
    #[getset(get_copy = "pub")]
    ready: bool,
    /// The todo as it stands, absent after a cancel.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[getset(get = "pub")]
    todo: Option<TodoView>,
}

impl WaitView {
    /// The caller now waits on `todo`, as it stands at `now`.
    pub fn now_waiting(todo: &Todo, now: EpochSeconds) -> Self {
        Self::builder()
            .waiting(true)
            .ready(false)
            .todo(Some(TodoView::at(todo, now)))
            .build()
    }

    /// `todo` is claimable at `now`, so nothing was stored.
    pub fn now_ready(todo: &Todo, now: EpochSeconds) -> Self {
        Self::builder()
            .waiting(false)
            .ready(true)
            .todo(Some(TodoView::at(todo, now)))
            .build()
    }

    /// The caller no longer waits on the todo.
    pub fn cancelled() -> Self {
        Self::builder()
            .waiting(false)
            .ready(false)
            .todo(None)
            .build()
    }
}
